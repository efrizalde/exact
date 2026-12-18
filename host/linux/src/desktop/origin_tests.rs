use super::*;
use futures_channel::mpsc::UnboundedReceiver;

pub(in crate::desktop) type Pages = UnboundedReceiver<Result<Frame, String>>;

pub(in crate::desktop) fn page(frames: &mut Pages) -> Frame {
    glib::MainContext::new().block_on(async {
        let limit = glib::timeout_future(Duration::from_secs(8));
        match select(frames.next(), limit).await {
            Either::Left((Some(frame), _)) => frame.unwrap(),
            _ => panic!("collection worker did not present a frame"),
        }
    })
}

pub(in crate::desktop) fn target(frame: &Frame, name: &str) -> Option<Target> {
    frame
        .controls
        .iter()
        .find(|c| c.name == name)
        .map(|c| c.target)
}

pub(in crate::desktop) fn wait_for(
    input: &Sender<Action>,
    pages: &mut Pages,
    ready: fn(&Frame) -> bool,
) -> Frame {
    loop {
        let frame = page(pages);
        if ready(&frame) {
            return frame;
        }
        input.send(Action::Presented(frame.receipt.id)).unwrap();
    }
}

fn device(
    root: &std::path::Path,
    source: &str,
    entry: LaunchUrl,
    check: impl FnOnce(&Sender<Action>, &mut Pages),
) {
    let fixture =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/notes/fixtures/local");
    std::fs::copy(fixture.join("app.json"), root.join("app.json")).unwrap();
    let path = root.join("app.contract");
    std::fs::write(&path, source).unwrap();
    let compiled = contract::compile_path_collection_mapped(&path).unwrap();
    let (app, plan) = api::origin::describe(root, compiled.envelope, false).unwrap();
    let bytes = api::encode(&app, &plan).unwrap();
    let (app, envelope) = api::origin::decode(&bytes).unwrap();
    entry.check(envelope.plan()).unwrap();
    let (frames, mut pages) = unbounded();
    let (input, events) = mpsc::channel();
    let channels = worker::Channels {
        drain_on_close: true,
        system: Default::default(),
        entry,
        #[cfg(feature = "commands")]
        commands: app.provider(&plan) == api::Provider::OriginCommands,
        #[cfg(feature = "commands")]
        port: None,
        frames,
        input: input.clone(),
        events,
    };
    let store = root.join("data");
    let handle = std::thread::spawn(move || {
        let font = text::Font {
            row: 20.,
            round: true,
            description: "Sans 12".into(),
        };
        run(store, app, envelope, Default::default(), font, channels)
    });
    let send = |action| input.send(action).unwrap();
    send(Action::Size(540, 480));
    check(&input, &mut pages);
    send(Action::End);
    handle.join().unwrap().unwrap();
}

#[test]
fn seeded_device_entry_keeps_input_on_its_visit() {
    let source = r#"routes nav:
  home "/":
    note "/notes/:id"
type Note = {
  id: string,
  title: string,
}
collection notes: Note key id origin:
  order (id)
component Notebook:
  state draft = ""
  action edit(v: string):
    draft = v
  action next:
    nav = go(nav, path("note", "2"))
  action restart:
    draft = "clean"
    nav = reset(nav, path("home"))
  action home:
    nav = go(nav, path("home"))
  view:
    column:
      if top(nav).name == "note":
        input value=draft input=edit submit=home aria-label="Title"
        button "Next" press=next
        button "Done" press=home
        text `Draft: ${draft}`
      else:
        text "All notes"
        input value=draft input=edit aria-label="Search"
        button "Reset" press=restart
        text `Search: ${draft}`
      list virtualized=true height=200 estimated-item-height=48:
        for n in notes:
          row height=48:
            text n.title
"#;
    let entry = LaunchUrl::split(&["--url".into(), "/notes/1".into()])
        .unwrap()
        .0;
    let project = tempfile::tempdir().unwrap();
    device(project.path(), source, entry, |input, pages| {
        let send = |action| input.send(action).unwrap();
        let first = page(pages);
        assert_eq!(first.url, "/notes/1");
        let back = first.back.unwrap();
        let field = target(&first, "Title").unwrap();
        send(Action::Presented(first.receipt.id));
        send(Action::Press(target(&first, "Next").unwrap()));
        let second = wait_for(input, pages, |f| f.url == "/notes/2");
        // Every control has the same name and value. Only the visit changed.
        assert_ne!(second.back, Some(back));
        let current = second.back.unwrap();
        send(Action::Editor(field, 1, true));
        send(Action::Edit(field, 1, "old".into()));
        send(Action::Submit(field, 1));
        send(Action::Editor(field, 1, false));
        send(Action::Press(target(&first, "Done").unwrap()));
        send(Action::Back(back));
        send(Action::Size(520, 480));
        send(Action::Presented(second.receipt.id));
        let still = wait_for(input, pages, |f| f.size == (520, 480));
        assert_eq!(still.url, "/notes/2");
        assert_eq!(still.back, Some(current));
        assert!(target(&still, "Draft: old").is_none());
        send(Action::Presented(still.receipt.id));
        send(Action::Edit(
            target(&still, "Title").unwrap(),
            2,
            "new".into(),
        ));
        let edited = wait_for(input, pages, |f| target(f, "Draft: new").is_some());
        send(Action::Presented(edited.receipt.id));
        send(Action::Back(current));
        let returned = wait_for(input, pages, |f| f.url == "/notes/1");
        assert_ne!(returned.back, first.back);
        send(Action::Presented(returned.receipt.id));
        send(Action::Back(returned.back.unwrap()));
        let list = wait_for(input, pages, |f| target(f, "All notes").is_some());
        assert_eq!(list.url, "/");
        assert!(list.back.is_none());
        let search = target(&list, "Search").unwrap();
        send(Action::Presented(list.receipt.id));
        send(Action::Press(target(&list, "Reset").unwrap()));
        let fresh = wait_for(input, pages, |f| target(f, "Search: clean").is_some());
        assert!(fresh.back.is_none());
        send(Action::Edit(search, 3, "stale".into()));
        send(Action::Size(530, 480));
        send(Action::Presented(fresh.receipt.id));
        let settled = wait_for(input, pages, |f| f.size == (530, 480));
        assert!(target(&settled, "Search: clean").is_some());
        assert_ne!(search.visit, target(&settled, "Search").unwrap().visit);
    });
}

#[test]
fn seeded_device_fields_commit_in_order_and_survive_close() {
    let project = tempfile::tempdir().unwrap();
    let source = r#"type Note = {
  id: string,
  title: string,
}
collection notes: Note key id origin:
  order (id)
component Notebook:
  state draft = ""
  state log = ""
  action enter:
    log = log + "F"
  action typeDraft(v: string):
    draft = v
  action commit(v: string):
    log = log + "C" + v
  action leave:
    log = log + "B"
  action save:
    write saved = notes.add(Note(title=draft))
  view:
    column:
      if !pending(notes):
        input value=draft input=typeDraft change=commit focus=enter blur=leave submit=save aria-label="Title"
        text `Events: ${log}`
      list virtualized=true height=240 estimated-item-height=48:
        for n in notes:
          row height=48:
            text n.title
"#;
    device(
        project.path(),
        source,
        LaunchUrl::default(),
        |input, pages| {
            let send = |a| input.send(a).unwrap();
            let first = wait_for(input, pages, |f| target(f, "Title").is_some());
            let t = target(&first, "Title").unwrap();
            send(Action::Presented(first.receipt.id));
            send(Action::Editor(t, 1, true));
            send(Action::Edit(t, 1, "A".into()));
            send(Action::Edit(t, 2, "Ash".into()));
            send(Action::Editor(t, 1, false));
            send(Action::Editor(t, 1, false));
            send(Action::Editor(t, 1, true));
            send(Action::Editor(t, 2, true));
            send(Action::Editor(t, 1, false));
            send(Action::Edit(t, 3, "other".into()));
            send(Action::Edit(t, 4, "Ash".into()));
            send(Action::Editor(t, 2, false));
            send(Action::Size(520, 470));
            let log = wait_for(input, pages, |f| f.size == (520, 470));
            assert!(target(&log, "Events: FCAshBFB").is_some());
            send(Action::Presented(log.receipt.id));
            send(Action::Editor(t, 3, true));
            send(Action::Edit(t, 5, "Oak".into()));
            send(Action::Submit(t, 3));
        },
    );
    device(
        project.path(),
        source,
        LaunchUrl::default(),
        |input, pages| {
            let list = wait_for(input, pages, |f| target(f, "Title").is_some());
            assert_eq!(list.controls.iter().filter(|c| c.name == "Oak").count(), 1);
            assert!(target(&list, "Ash").is_none());
        },
    );
}

#[test]
fn seeded_change_rechecks_the_visit_before_blur() {
    let project = tempfile::tempdir().unwrap();
    let source = r#"routes nav:
  home "/":
    done "/done"
type Note = {
  id: string,
  title: string,
}
collection notes: Note key id origin:
  order (id)
component Notebook:
  state title = ""
  state left = 0
  action edit(v: string):
    title = v
  action commit(v: string):
    nav = push(nav, path("done"))
  action leave:
    left = left + 1
  action clear:
    title = ""
  view:
    column:
      input value=title input=edit change=commit blur=leave submit=clear aria-label="Title"
      text `Blurs: ${left}`
      text top(nav).name
      list virtualized=true height=100 estimated-item-height=48:
        for n in notes:
          row height=48:
            text n.title
"#;
    device(
        project.path(),
        source,
        LaunchUrl::default(),
        |input, pages| {
            let send = |a| input.send(a).unwrap();
            let first = page(pages);
            let field = target(&first, "Title").unwrap();
            send(Action::Presented(first.receipt.id));
            send(Action::Editor(field, 1, true));
            send(Action::Edit(field, 1, "clear".into()));
            send(Action::Submit(field, 1));
            send(Action::Editor(field, 1, false));
            send(Action::Size(510, 470));
            let cleared = wait_for(input, pages, |f| f.size == (510, 470));
            assert_eq!(cleared.url, "/");
            assert!(target(&cleared, "Blurs: 1").is_some());
            send(Action::Presented(cleared.receipt.id));
            send(Action::Editor(field, 2, true));
            send(Action::Edit(field, 2, "leave".into()));
            send(Action::Editor(field, 2, false));
            send(Action::Size(520, 470));
            let done = wait_for(input, pages, |f| f.size == (520, 470));
            assert_eq!(done.url, "/done");
            assert_ne!(field.visit, target(&done, "Title").unwrap().visit);
            assert!(target(&done, "Blurs: 1").is_some());
        },
    );
}

#[cfg(feature = "commands")]
#[test]
fn seeded_collection_commands_recheck_the_winner_and_save_before_close() {
    let project = tempfile::tempdir().unwrap();
    let source = include_str!("../../../../apps/notes/fixtures/local/app.contract")
        .replace(r#"button "Add note" press=add"#, r#"button "First" disabled=(draft != "") press=add -exact-menu="file" aria-keyshortcuts="Meta+S"
        button "Add note" press=add -exact-menu="file" aria-keyshortcuts="Control+S""#);
    device(
        project.path(),
        &source,
        LaunchUrl::default(),
        |input, pages| {
            let send = |a| input.send(a).unwrap();
            let list = wait_for(input, pages, |f| target(f, "New note").is_some());
            let field = target(&list, "New note").unwrap();
            let first = target(&list, "First").unwrap();
            let save = target(&list, "Add note").unwrap();
            let key = commands::Chord::authored("Control+S").unwrap();
            assert!(list.commands.owns(first, Some(&key)));
            assert!(!list.commands.owns(save, Some(&key)));
            assert!(list.commands.owns(save, None));
            send(Action::Presented(list.receipt.id));
            send(Action::Editor(field, 1, true));
            send(Action::Edit(field, 1, "Ma".into()));
            send(Action::Command(first, Some(key.clone())));
            send(Action::Command(first, None));
            send(Action::Size(520, 420));
            let held = wait_for(input, pages, |f| f.size == (520, 420));
            assert!(!held.commands.owns(first, None));
            assert!(held.commands.owns(save, Some(&key)));
            // End arrives while the old spelling is still on screen.
            send(Action::Edit(field, 2, "Maple".into()));
            send(Action::Command(save, Some(key)));
            send(Action::Edit(field, 3, "unsaved".into()));
        },
    );
    device(
        project.path(),
        &source,
        LaunchUrl::default(),
        |input, pages| {
            let list = wait_for(input, pages, |f| target(f, "New note").is_some());
            let notes: Vec<_> = list
                .controls
                .iter()
                .filter_map(|c| c.meta.test_id.as_deref()?.strip_prefix("open-"))
                .collect();
            assert_eq!(notes, ["Maple"]);
        },
    );
}
