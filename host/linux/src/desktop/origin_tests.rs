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

#[test]
fn seeded_device_entry_keeps_input_on_its_visit() {
    let fixture =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/notes/fixtures/local");
    let project = tempfile::tempdir().unwrap();
    let root = project.path();
    std::fs::copy(fixture.join("app.json"), root.join("app.json")).unwrap();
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
        input value=draft input=edit aria-label="Title"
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
    let path = root.join("app.contract");
    std::fs::write(&path, source).unwrap();
    let compiled = contract::compile_path_collection_mapped(&path).unwrap();
    let (app, plan) = api::origin::describe(root, compiled.envelope, false).unwrap();
    let bytes = api::encode(&app, &plan).unwrap();
    let (app, envelope) = api::origin::decode(&bytes).unwrap();
    let entry = LaunchUrl::split(&["--url".into(), "/notes/1".into()])
        .unwrap()
        .0;
    entry.check(envelope.plan()).unwrap();
    let (frames, mut pages) = unbounded();
    let (input, events) = mpsc::channel();
    let channels = worker::Channels {
        drain_on_close: true,
        system: Default::default(),
        entry,
        #[cfg(feature = "commands")]
        commands: false,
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
    let first = page(&mut pages);
    assert_eq!(first.url, "/notes/1");
    let back = first.back.unwrap();
    let field = target(&first, "Title").unwrap();
    send(Action::Presented(first.receipt.id));
    send(Action::Press(target(&first, "Next").unwrap()));
    let second = wait_for(&input, &mut pages, |f| f.url == "/notes/2");
    // Every control has the same name and value. Only the visit changed.
    assert_ne!(second.back, Some(back));
    let current = second.back.unwrap();
    send(Action::Edit(field, 1, "old".into()));
    send(Action::Press(target(&first, "Done").unwrap()));
    send(Action::Back(back));
    send(Action::Size(520, 480));
    send(Action::Presented(second.receipt.id));
    let still = wait_for(&input, &mut pages, |f| f.size == (520, 480));
    assert_eq!(still.url, "/notes/2");
    assert_eq!(still.back, Some(current));
    assert!(target(&still, "Draft: old").is_none());
    send(Action::Presented(still.receipt.id));
    send(Action::Edit(
        target(&still, "Title").unwrap(),
        2,
        "new".into(),
    ));
    let edited = wait_for(&input, &mut pages, |f| target(f, "Draft: new").is_some());
    send(Action::Presented(edited.receipt.id));
    send(Action::Back(current));
    let returned = wait_for(&input, &mut pages, |f| f.url == "/notes/1");
    assert_ne!(returned.back, first.back);
    send(Action::Presented(returned.receipt.id));
    send(Action::Back(returned.back.unwrap()));
    let list = wait_for(&input, &mut pages, |f| target(f, "All notes").is_some());
    assert_eq!(list.url, "/");
    assert!(list.back.is_none());
    let search = target(&list, "Search").unwrap();
    send(Action::Presented(list.receipt.id));
    send(Action::Press(target(&list, "Reset").unwrap()));
    let fresh = wait_for(&input, &mut pages, |f| target(f, "Search: clean").is_some());
    assert!(fresh.back.is_none());
    send(Action::Edit(search, 3, "stale".into()));
    send(Action::Size(530, 480));
    send(Action::Presented(fresh.receipt.id));
    let settled = wait_for(&input, &mut pages, |f| f.size == (530, 480));
    assert!(target(&settled, "Search: clean").is_some());
    assert_ne!(search.visit, target(&settled, "Search").unwrap().visit);
    send(Action::End);
    handle.join().unwrap().unwrap();
}
