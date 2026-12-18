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
    let (input, mut pages, handle) = launch(root, source, entry);
    check(&input, &mut pages);
    input.send(Action::End).unwrap();
    handle.join().unwrap().unwrap();
}

pub(in crate::desktop) fn channels(
    entry: LaunchUrl,
    #[cfg(feature = "commands")] commands: bool,
) -> (worker::Channels, Pages) {
    let (frames, pages) = unbounded();
    let (input, events) = mpsc::channel();
    let channels = worker::Channels {
        scale: 1,
        drain_on_close: true,
        system: Default::default(),
        entry,
        #[cfg(feature = "commands")]
        commands,
        #[cfg(feature = "commands")]
        port: None,
        frames,
        input,
        events,
    };
    (channels, pages)
}

fn launch(
    root: &std::path::Path,
    source: &str,
    entry: LaunchUrl,
) -> (
    Sender<Action>,
    Pages,
    std::thread::JoinHandle<Result<(), String>>,
) {
    let fixture =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/notes/fixtures/local");
    std::fs::copy(fixture.join("app.json"), root.join("app.json")).unwrap();
    let path = root.join("app.contract");
    std::fs::write(&path, source).unwrap();
    let compiled = contract::compile_path_collection_mapped(&path).unwrap();
    let (app, plan) = match std::fs::read_to_string(root.join("app.ts")) {
        #[cfg(feature = "script")]
        Ok(source) => {
            let module = exact_js_ibex_compile::compile_module("app.ts", &source)
                .unwrap()
                .bytes;
            api::origin::describe_script(root, compiled.envelope, false, module)
        }
        _ => api::origin::describe(root, compiled.envelope, false),
    }
    .unwrap();
    let bytes = api::encode(&app, &plan).unwrap();
    let (app, envelope) = decode(&bytes, app.provider(&plan)).unwrap();
    entry.check(envelope.plan()).unwrap();
    #[cfg(feature = "commands")]
    let commands = app.provider(&plan) != api::Provider::Origin;
    let (channels, pages) = channels(
        entry,
        #[cfg(feature = "commands")]
        commands,
    );
    let input = channels.input.clone();
    let store = root.join("data");
    let handle = std::thread::spawn(move || {
        let font = text::Font {
            row: 20.,
            round: true,
            description: "Sans 12".into(),
        };
        run(
            store,
            app,
            envelope,
            Default::default(),
            font,
            channels,
            false,
        )
    });
    input.send(Action::Size(540, 480)).unwrap();
    (input, pages, handle)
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
  action visit(tag: string, e: FocusEvent):
    log = log + tag + e.target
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
    column focusin=visit("+") focusout=visit("-"):
      if !pending(notes):
        input id="t" value=draft input=typeDraft change=commit focus=enter blur=leave submit=save aria-label="Title"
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
            assert!(target(&log, "Events: F+tCAshB-tF+tB-t").is_some());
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

#[cfg(feature = "commands")]
fn saved_by_controls(
    declarations: &str,
    controls: &str,
    edit: impl FnOnce(&Frame, &Sender<Action>),
) -> Vec<String> {
    let project = tempfile::tempdir().unwrap();
    let source = include_str!("../../../../apps/notes/fixtures/local/app.contract")
        .replace("  action add:", &format!("{declarations}\n  action add:"))
        .replace(r#"button "Add note" press=add testId="add""#, controls);
    device(
        project.path(),
        &source,
        LaunchUrl::default(),
        |input, pages| {
            let list = wait_for(input, pages, |f| target(f, "New note").is_some());
            input.send(Action::Presented(list.receipt.id)).unwrap();
            edit(&list, input);
        },
    );
    let mut saved = vec![];
    device(
        project.path(),
        &source,
        LaunchUrl::default(),
        |input, pages| {
            let list = wait_for(input, pages, |f| target(f, "New note").is_some());
            saved = list
                .controls
                .iter()
                .filter_map(|c| c.meta.test_id.as_deref()?.strip_prefix("open-"))
                .map(str::to_owned)
                .collect();
        },
    );
    saved.sort();
    saved
}

#[cfg(feature = "commands")]
#[test]
fn seeded_collection_hover_writes_only_from_live_pointer_targets() {
    let saved = saved_by_controls(
        r#"  state trace = ""
  state locked = false
  action mark(tag: string, inside: bool):
    trace = trace + tag + (inside ? "+" : "-")
  action lock(inside: bool):
    locked = true
    trace = trace + (inside ? "L" : "!")
  action keep(inside: bool):
    write notes.add(Note(title=trace + (inside ? "in" : "out"), updatedAt=1))"#,
        r#"column testId="group" hover=mark("G"):
          button "Lock" hover=lock disabled=locked
        column pointer-events="none":
          button "Blocked" hover=mark("B")
          button "Keep" pointer-events="auto" hover=keep"#,
        |list, input| {
            let group = list
                .controls
                .iter()
                .find(|c| c.meta.test_id.as_deref() == Some("group"))
                .unwrap();
            assert!(group.group && !group.meta.has_press);
            let lock = target(list, "Lock").unwrap();
            let keep = target(list, "Keep").unwrap();
            let stale = Target {
                generation: keep.generation + 1,
                ..keep
            };
            for (t, inside) in [
                (stale, true),
                (group.target, true),
                (lock, true),
                (lock, false),
                (group.target, false),
                (target(list, "Blocked").unwrap(), true),
                (keep, true),
                (keep, false),
            ] {
                input.send(Action::Hover(t, inside)).unwrap();
            }
        },
    );
    assert_eq!(saved, ["G+LG-in", "G+LG-out"]);
}

#[cfg(feature = "commands")]
#[test]
fn seeded_collection_range_saves_one_normalized_commit_before_close() {
    use exact_core_engine::forms::ControlEdit::Adjust;
    let saved = saved_by_controls(
        r#"  state level = 0
  state inputs = 0
  action preview(v: number):
    level = v
    inputs = inputs + 1
  action commit(v: number):
    write notes.add(Note(title=`${level}/${v}/${inputs}`, updatedAt=1))"#,
        r#"input type="range" value=level min=0 max=10 step=2 input=preview change=commit aria-label="Level""#,
        |list, input| {
            let t = target(list, "Level").unwrap();
            for (value, commit) in [(3.8, false), (7.8, false), (7.8, true)] {
                input
                    .send(Action::Control(t, Adjust { value, commit }))
                    .unwrap();
            }
        },
    );
    assert_eq!(saved, ["8/8/3"]);
}

#[cfg(feature = "commands")]
#[test]
fn seeded_collection_toggle_keeps_only_accepted_writes() {
    use exact_core_engine::forms::ControlEdit::Toggle;
    // Eight more writes exceed the public turn's limit only if input already wrote.
    let extra = "    write notes.add(Note(title=\"Overflow\", updatedAt=1))\n".repeat(8);
    let saved = saved_by_controls(
        &format!(
            r#"  state locked = false
  action lock(v: bool):
    locked = v
  action skip(v: bool):
    write notes.add(Note(title="Disabled", updatedAt=1))
  action accept(v: bool):
    write notes.add(Note(title="Input", updatedAt=1))
  action overflow(v: bool):
{extra}"#
        ),
        r#"input type="checkbox" checked=locked input=lock change=skip disabled=locked aria-label="Lock"
        input type="checkbox" switch input=accept change=overflow aria-label="Confirm""#,
        |list, input| {
            for label in ["Lock", "Confirm"] {
                input
                    .send(Action::Control(target(list, label).unwrap(), Toggle))
                    .unwrap();
            }
        },
    );
    assert_eq!(saved, ["Input"]);
}

#[cfg(feature = "commands")]
#[test]
fn seeded_collection_pickers_validate_ranges_and_consume_each_selection_once() {
    let saved = saved_by_controls(
        r#"  action remember(v: string):
    write notes.add(Note(title=v, updatedAt=1))"#,
        r#"input type="date" value="2028-02-01" min="2028-02-01" change=remember aria-label="Date"
        input type="time" value="22:00" min="21:00" max="02:00" change=remember aria-label="Time"
        input type="date" min="2028-02-01" change=remember aria-label="Later""#,
        |list, input| {
            for (name, value) in [
                ("Date", "2028-02-29"),
                ("Time", "01:30"),
                ("Later", "2028-01-31"),
            ] {
                let control = list.controls.iter().find(|c| c.name == name).unwrap();
                let picker = control.picker.as_ref().unwrap();
                for _ in 0..2 {
                    input
                        .send(Action::Pick(control.target, picker.clone(), value.into()))
                        .unwrap();
                }
            }
        },
    );
    assert_eq!(saved, ["01:30", "2028-02-29"]);
}

#[cfg(feature = "commands")]
#[test]
fn seeded_collection_files_publish_only_accepted_selections() {
    let folder = tempfile::tempdir().unwrap();
    let one = folder.path().join("one.txt");
    let two = folder.path().join("two.txt");
    std::fs::write(&one, "1").unwrap();
    std::fs::write(&two, "22").unwrap();
    let extra = "    write notes.add(Note(title=\"Overflow\", updatedAt=1))\n".repeat(8);
    let saved = saved_by_controls(
        &format!(
            r#"  action record(files: Picked[]):
    write notes.add(Note(title=files.slice(0, 2).map(f => f.name).join("+"), updatedAt=2))
  action overflow(files: Picked[]):
{extra}"#
        ),
        r#"input type="file" input=record aria-label="Single"
        input type="file" multiple input=record change=overflow aria-label="Save""#,
        |frame, input| {
            let choose = |name, paths| {
                let c = frame.controls.iter().find(|c| c.name == name).unwrap();
                forms::files::tests::pick(input, c, paths, None)
            };
            assert_eq!(
                choose("Single", vec![two.clone(), one.clone()]).unwrap_err(),
                "This control cannot receive the selection."
            );
            assert_eq!(choose("Save", vec![two, one]).unwrap(), "2 files selected");
        },
    );
    assert_eq!(saved, ["two.txt+one.txt"]);
}

#[cfg(feature = "commands")]
#[test]
fn seeded_collection_files_allow_a_caption_without_writing_a_row() {
    let file = tempfile::NamedTempFile::new().unwrap();
    let saved = saved_by_controls(
        "",
        r#"input type="file" aria-label="Display only""#,
        |frame, input| {
            let control = frame
                .controls
                .iter()
                .find(|c| c.name == "Display only")
                .unwrap();
            let name =
                forms::files::tests::pick(input, control, vec![file.path().into()], None).unwrap();
            assert_eq!(name, file.path().file_name().unwrap().to_str().unwrap());
        },
    );
    assert!(saved.is_empty());
}

#[cfg(feature = "commands")]
#[test]
fn seeded_collection_dialogs_keep_accepted_writes_and_reject_retired_presses() {
    let project = tempfile::tempdir().unwrap();
    let source = include_str!("../../../../apps/notes/fixtures/local/app.contract")
        .replace(
            "  action add:",
            r#"  state guard = true
  state attempts = 0
  action blocked:
    attempts = attempts + 1
    preventDefault()
  action check:
    if guard:
      guard = false
      preventDefault()
    else:
      write notes.add(Note(title="Cancel", updatedAt=2))
  action confirmed:
    write notes.add(Note(title="Press", updatedAt=1))
  action finished:
    write notes.add(Note(title="Close", updatedAt=3))
  action add:"#,
        )
        .replace(
            r#"button "Add note" press=add testId="add""#,
            r#"button "Ask" commandfor="ask" command="show-modal"
        dialog id="ask" width=340 height=300 aria-label="Save?" cancel=check close=finished:
          text `Attempts ${attempts}`
          button "Blocked" press=blocked commandfor="ask" command="close"
          button "Save" press=confirmed commandfor="ask" command="request-close"
          button "Keep" commandfor="ask" command="close""#,
        );
    device(
        project.path(),
        &source,
        LaunchUrl::default(),
        |input, pages| {
            let send = |a| input.send(a).unwrap();
            let show = |pages: &mut Pages| {
                let frame = wait_for(input, pages, |f| {
                    target(f, "Ask").is_some() && f.dialog.is_none()
                });
                send(Action::Presented(frame.receipt.id));
                send(Action::Press(target(&frame, "Ask").unwrap()));
                let dialog = wait_for(input, pages, |f| f.dialog.is_some());
                send(Action::Presented(dialog.receipt.id));
                dialog
            };
            let first = show(pages);
            let old = target(&first, "Save").unwrap();
            send(Action::Press(target(&first, "Blocked").unwrap()));
            let blocked = wait_for(input, pages, |f| target(f, "Attempts 1").is_some());
            assert_eq!(blocked.back, first.back);
            send(Action::Presented(blocked.receipt.id));
            send(Action::Back(first.back.unwrap()));
            send(Action::Size(530, 470));
            let guarded = wait_for(input, pages, |f| f.size == (530, 470));
            assert!(guarded.dialog.is_some());
            send(Action::Presented(guarded.receipt.id));
            send(Action::Press(target(&guarded, "Keep").unwrap()));
            let second = show(pages);
            assert_ne!(second.back, first.back);
            send(Action::Press(old));
            send(Action::Back(first.back.unwrap()));
            send(Action::Size(510, 460));
            let current = wait_for(input, pages, |f| f.size == (510, 460));
            assert_eq!(current.back, second.back);
            send(Action::Presented(current.receipt.id));
            send(Action::Press(target(&current, "Save").unwrap()));
            let done = wait_for(input, pages, |f| f.dialog.is_none());
            assert!(target(&done, "Ask").is_some());
        },
    );
    device(
        project.path(),
        &source,
        LaunchUrl::default(),
        |input, pages| {
            let page = wait_for(input, pages, |f| target(f, "Ask").is_some());
            let mut titles: Vec<_> = page
                .controls
                .iter()
                .filter_map(|c| c.meta.test_id.as_deref()?.strip_prefix("open-"))
                .collect();
            titles.sort_unstable();
            assert_eq!(titles, ["Cancel", "Close", "Close", "Press"]);
        },
    );
}

#[cfg(feature = "commands")]
#[test]
fn seeded_collection_dialogs_reopen_in_place_and_keep_a_write_if_close_refuses() {
    let project = tempfile::tempdir().unwrap();
    let extra = "    write notes.add(Note(title=\"Overflow\", updatedAt=1))\n".repeat(8);
    let source = include_str!("../../../../apps/notes/fixtures/local/app.contract")
        .replace("  action add:", &format!(r#"  action reopen:
    close("ask")
    showModal("ask")
  action keep:
    write notes.add(Note(title="Kept", updatedAt=1))
  action overflow:
{extra}  action add:"#))
        .replace(r#"button "Add note" press=add testId="add""#, r#"button "Ask" commandfor="ask" command="show-modal" -exact-menu="file" aria-keyshortcuts="Control+S"
        dialog id="ask" role="alertdialog" aria-label="Save?" cancel=reopen close=overflow:
          button "Confirm" press=keep commandfor="ask" command="close""#);
    device(
        project.path(),
        &source,
        LaunchUrl::default(),
        |input, pages| {
            let send = |a| input.send(a).unwrap();
            let list = wait_for(input, pages, |f| target(f, "Ask").is_some());
            let ask = target(&list, "Ask").unwrap();
            let key = commands::Chord::authored("Control+S").unwrap();
            assert!(list.commands.owns(ask, Some(&key)));
            send(Action::Presented(list.receipt.id));
            send(Action::Command(ask, Some(key)));
            let first = wait_for(input, pages, |f| f.dialog.is_some());
            assert!(!first.commands.owns(ask, None));
            send(Action::Presented(first.receipt.id));
            send(Action::Back(first.back.unwrap()));
            let reopened = page(pages);
            assert!(reopened.dialog.is_some());
            assert_ne!(reopened.back, first.back);
            send(Action::Presented(reopened.receipt.id));
            send(Action::Press(target(&first, "Confirm").unwrap()));
            send(Action::Size(510, 460));
            let current = wait_for(input, pages, |f| f.size == (510, 460));
            assert_eq!(current.back, reopened.back);
            send(Action::Presented(current.receipt.id));
            send(Action::Press(target(&current, "Confirm").unwrap()));
            let done = wait_for(input, pages, |f| f.dialog.is_none());
            assert!(done.commands.owns(ask, None));
        },
    );
    device(
        project.path(),
        &source,
        LaunchUrl::default(),
        |input, pages| {
            let list = wait_for(input, pages, |f| target(f, "Ask").is_some());
            assert!(target(&list, "Kept").is_some());
            assert!(target(&list, "Overflow").is_none());
        },
    );
}

#[cfg(feature = "commands")]
pub(in crate::desktop) fn click(
    frame: &Frame,
    name: &str,
) -> (Action, futures_channel::oneshot::Receiver<links::Grant>) {
    let control = frame.controls.iter().find(|c| c.name == name).unwrap();
    control.link.as_ref().unwrap().request(control.target)
}

#[cfg(feature = "commands")]
pub(in crate::desktop) fn approval(input: &Sender<Action>, frame: &Frame) -> links::Grant {
    let (help, reply) = click(frame, "Help");
    input.send(help).unwrap();
    glib::MainContext::new().block_on(async {
        match select(reply, glib::timeout_future(Duration::from_secs(8))).await {
            Either::Left((Ok(grant), _)) => grant,
            _ => panic!("No browser approval for the displayed link"),
        }
    })
}

#[cfg(feature = "commands")]
#[test]
fn seeded_collection_links_recheck_the_destination_after_an_edit() {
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
  state draft = "1"
  action edit(v: string):
    draft = v
  action mark:
    write notes.add(Note(title=draft))
  view:
    column:
      if top(nav).name == "note":
        text `Detail ${top(nav).params.id}`
      else:
        if !pending(notes):
          text "Ready"
        input value=draft input=edit aria-label="Number"
        link href=path("note", draft) aria-label="Read note":
          text "Read note"
        link href="https://example.com/help" aria-label="Help":
          text "Help"
        link href=draft aria-label="Preview":
          text "Preview"
        link href="/notes/3" press=mark aria-label="Mark note":
          text "Mark note"
        list virtualized=true height=200 estimated-item-height=48:
          for n in notes:
            row height=48:
              text `Saved ${n.title}`
"#;
    let project = tempfile::tempdir().unwrap();
    device(
        project.path(),
        source,
        LaunchUrl::default(),
        |input, pages| {
            let send = |a| input.send(a).unwrap();
            // Opening the list changes the revision and retires the link's handler.
            let list = wait_for(input, pages, |f| target(f, "Ready").is_some());
            send(Action::Presented(list.receipt.id));
            let row = list
                .controls
                .iter()
                .find(|c| c.name == "Read note")
                .unwrap();
            assert!(row.enabled);
            let old = row.target;
            send(Action::Edit(
                target(&list, "Number").unwrap(),
                1,
                "2".into(),
            ));
            send(click(&list, "Read note").0);
            send(click(&list, "Mark note").0);
            send(Action::Size(517, 480));
            let edited = wait_for(input, pages, |f| f.size == (517, 480));
            assert_eq!(edited.url, "/");
            assert_eq!(target(&edited, "Read note"), Some(old));
            assert!(target(&edited, "Saved 2").is_none());
            send(Action::Presented(edited.receipt.id));
            send(click(&edited, "Mark note").0);
            let marked = wait_for(input, pages, |f| target(f, "Saved 2").is_some());
            assert_eq!(marked.url, "/");
            send(Action::Presented(marked.receipt.id));
            send(click(&marked, "Read note").0);
            let detail = wait_for(input, pages, |f| target(f, "Detail 2").is_some());
            assert_eq!(detail.url, "/notes/2");
            send(Action::Presented(detail.receipt.id));
            send(Action::Back(detail.back.unwrap()));
            let list = wait_for(input, pages, |f| target(f, "Read note").is_some());
            assert_eq!(list.url, "/");
            send(Action::Presented(list.receipt.id));
            send(Action::Edit(
                target(&list, "Number").unwrap(),
                2,
                "https://example.com/help?note=private".into(),
            ));
            send(Action::Size(518, 480));
            let edited = wait_for(input, pages, |f| f.size == (518, 480));
            send(Action::Presented(edited.receipt.id));
            assert!(
                !edited
                    .controls
                    .iter()
                    .find(|c| c.name == "Preview")
                    .unwrap()
                    .enabled
            );
            let (unknown, mut denied) = click(&edited, "Preview");
            send(unknown);
            let mut opened = None;
            approval(input, &edited).submit(|url| opened = Some(url.to_owned()));
            assert!(denied.try_recv().is_err());
            assert_eq!(opened.as_deref(), Some("https://example.com/help"));
        },
    );
}

#[test]
fn seeded_device_recovery_preserves_the_route_and_rejects_duplicate_retry() {
    let root = tempfile::tempdir().unwrap();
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
  view:
    column:
      if top(nav).name == "note":
        text `Note ${top(nav).params.id}`
      else:
        text "All notes"
      list virtualized=true height=200 estimated-item-height=48:
        for n in notes:
          text n.title
"#;
    let (owner, mut first, handle) = launch(root.path(), source, LaunchUrl::default());
    let list = page(&mut first);
    assert!(target(&list, "All notes").is_some());
    owner.send(Action::Presented(list.receipt.id)).unwrap();
    let route = "/notes/7";
    let entry = LaunchUrl::split(&["--url".into(), route.into()]).unwrap().0;
    let (input, mut pages, other) = launch(root.path(), source, entry);
    let denied = page(&mut pages);
    assert!(denied.controls.is_empty());
    assert_eq!(denied.receipt.id, 0);
    let prompt = denied.refusal.unwrap();
    assert!(prompt.message.contains("store is busy"));
    let send = |a| input.send(a).unwrap();
    send(Action::Size(512, 440));
    send(Action::Retry(prompt.id));
    send(Action::Retry(prompt.id));
    let again = page(&mut pages).refusal.unwrap();
    assert_ne!(again.id, prompt.id);
    owner.send(Action::End).unwrap();
    handle.join().unwrap().unwrap();
    send(Action::Retry(prompt.id));
    send(Action::Size(525, 445));
    send(Action::Retry(again.id));
    let opened = page(&mut pages);
    assert_eq!(opened.size, (525, 445));
    assert_eq!(opened.url, route);
    assert!(target(&opened, "Note 7").is_some());
    send(Action::Presented(opened.receipt.id));
    send(Action::Retry(again.id));
    send(Action::Back(opened.back.unwrap()));
    let list = wait_for(&input, &mut pages, |f| target(f, "All notes").is_some());
    assert_eq!(list.url, "/");
    send(Action::End);
    other.join().unwrap().unwrap();
}

#[cfg(feature = "commands")]
#[test]
fn seeded_text_commands_reach_an_unchanged_device_frame() {
    let project = tempfile::tempdir().unwrap();
    let source = include_str!("../../../../apps/notes/fixtures/local/app.contract")
        .replace(
            "  action add:",
            "  action choose:\n    selectText(\"note\")\n  action add:",
        )
        .replace("input value=draft", "input id=\"note\" value=draft")
        .replace(
            r#"button "Add note" press=add"#,
            r#"button "Choose" press=choose"#,
        );
    device(
        project.path(),
        &source,
        LaunchUrl::default(),
        |input, pages| {
            let first = wait_for(input, pages, |f| target(f, "Choose").is_some());
            let button = target(&first, "Choose").unwrap();
            let field = target(&first, "New note").unwrap();
            input.send(Action::Presented(first.receipt.id)).unwrap();
            input.send(Action::Press(button)).unwrap();
            let command = page(pages);
            assert_eq!(
                command.aim,
                [(
                    field.node,
                    crate::host::Aimed::Edit(exact_core_engine::EditorCommand::Select)
                )]
            );
            input.send(Action::Presented(command.receipt.id)).unwrap();
            input.send(Action::Size(522, 462)).unwrap();
            let resized = wait_for(input, pages, |f| f.size == (522, 462));
            assert!(resized.aim.is_empty());
        },
    );
}

#[cfg(feature = "script")]
#[test]
fn seeded_notebook_script_recovers_and_closing_still_saves_the_note() {
    let root = tempfile::tempdir().unwrap();
    let source = include_str!("../../../../apps/notes/fixtures/local/app.contract")
        .replace("  resource wall", "  resource summary = heading(draft) as shape string else empty()\n  resource wall")
        .replace("    column gap=8:", "    column gap=8:\n      text summary\n      if failed(summary):\n        text \"Preview failed\"");
    std::fs::write(
        root.path().join("app.ts"),
        r#"
        export function heading(s: string): string {
            if (s === "fail") throw new Error("No preview");
            return "Title " + (s || "empty");
        }"#,
    )
    .unwrap();
    device(
        root.path(),
        &source,
        LaunchUrl::default(),
        |input, pages| {
            let first = wait_for(input, pages, |f| {
                target(f, "New note").is_some() && target(f, "Title empty").is_some()
            });
            let field = target(&first, "New note").unwrap();
            let send = |action| input.send(action).unwrap();
            send(Action::Presented(first.receipt.id));
            send(Action::Editor(field, 1, true));
            send(Action::Edit(field, 1, "fail".into()));
            let failed = wait_for(input, pages, |f| target(f, "Preview failed").is_some());
            send(Action::Presented(failed.receipt.id));
            send(Action::Edit(field, 2, "Elm".into()));
            send(Action::Edit(field, 3, "Oak".into()));
            let ready = wait_for(input, pages, |f| target(f, "Title Oak").is_some());
            assert!(target(&ready, "Preview failed").is_none());
            send(Action::Presented(ready.receipt.id));
            send(Action::Edit(field, 4, "Pine".into()));
            send(Action::Press(target(&ready, "Add note").unwrap()));
        },
    );
    device(
        root.path(),
        &source,
        LaunchUrl::default(),
        |input, pages| {
            wait_for(input, pages, |f| {
                f.controls
                    .iter()
                    .any(|c| c.meta.test_id.as_deref() == Some("open-Pine"))
            });
        },
    );
}
