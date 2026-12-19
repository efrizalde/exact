use super::*;

fn compile(dir: &tempfile::TempDir, source: &str) -> Compiled {
    let entry = dir.path().join("app.contract");
    std::fs::write(&entry, source).unwrap();
    Compiled::new(&entry).unwrap()
}

fn find(engine: &mut CoreEngine, id: &str) -> u32 {
    match engine.sync(Question::Find { test_id: id.into() }).unwrap() {
        Answered::Node(Some(node)) => node,
        _ => panic!("{id} missing"),
    }
}

/// A design edit must leave menu choices available to the hostless runner.
#[test]
fn an_authored_menu_survives_a_design_edit() {
    let dir = tempfile::tempdir().unwrap();
    let app = compile(
        &dir,
        r#"component App:
  state picked = false
  action pick:
    picked = true
  view:
    main:
      button "Open" popovertarget="choices" testId="open"
      column id="choices" role="menu" popover="auto":
        button "Pick" press=pick testId="choice"
"#,
    );
    let mut engine = CoreEngine::compiled_for_test(&app, 1, false).unwrap();
    engine.open("/").unwrap();
    let node = find(&mut engine, "open");
    assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    engine.replace_design_plan(&app.plan().encode()).unwrap();
    let h = engine.take_revision().unwrap().unwrap().header;
    assert_eq!(
        engine.acknowledge(Acknowledgement::new(h.session, h.revision, h.generation)),
        Verdict::Accepted
    );
    let node = find(&mut engine, "choice");
    assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    assert_eq!(engine.state(&["picked".into()]).unwrap(), ["true"]);
}

#[test]
fn compiled_engine_reads_screen_state_scene_and_exclusions() {
    let dir = tempfile::tempdir().unwrap();
    let compiled = compile(
        &dir,
        r#"component App
  state count = 0
  state open = false
  action inc
    count = count + 1
    open = true
  view
    column
      text "Count: " + count.toString() testId="label"
      button "Bump" testId="bump" press=inc
      if open
        text "Opened" testId="opened"
"#,
    );
    let mut engine = CoreEngine::compiled(&compiled, 1).unwrap();
    engine.open("/").unwrap();
    assert_eq!(engine.screen().unwrap(), ["Count: 0", "Bump"]);
    assert_eq!(engine.state(&["count".into()]).unwrap(), ["0"]);
    assert!(engine.declared(Declaration::Slot, "count").is_some());
    assert!(engine.declared(Declaration::Action, "inc").is_some());
    assert!(engine
        .scene()
        .iter()
        .any(|m| m.test_id.as_deref() == Some("bump")));
    let excluded = engine.excluded("opened").unwrap();
    assert_eq!(excluded.len(), 1);
    assert_eq!(excluded[0].kind, "condition");
    assert_eq!(excluded[0].now, "false");
    assert_eq!(excluded[0].reads, ["open"]);

    let bump = find(&mut engine, "bump");
    let turn = engine.next_turn_index();
    assert_eq!(engine.post(Event::Press { node: bump }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    assert_eq!(engine.screen().unwrap(), ["Count: 1", "Bump", "Opened"]);
    assert_eq!(engine.state(&["count".into()]).unwrap(), ["1"]);
    let detail = engine.detail(turn).unwrap();
    assert_eq!(detail.target.as_deref(), Some("bump"));
    assert_eq!(detail.handler.as_deref(), Some("inc"));
    assert_eq!(detail.old[0].as_deref(), Some("0"));
    assert!(engine.excluded("opened").unwrap().is_empty());
}

#[test]
fn authored_tests_record_committed_clipboard_text_in_order() {
    let dir = tempfile::tempdir().unwrap();
    let app = compile(
        &dir,
        r#"component App:
  state label = "First"
  action copy:
    copyText(label)
    copyText("Second")
  view:
    button "Copy" press=copy testId="copy"
"#,
    );
    assert!(CoreEngine::compiled(&app, 1).is_err());
    std::fs::write(
        dir.path().join("app.json"),
        r#"{"grants":["clipboard.write"]}"#,
    )
    .unwrap();
    let mut engine = CoreEngine::compiled_for_test(&app, 1, false).unwrap();
    engine.open("/").unwrap();
    let node = find(&mut engine, "copy");
    assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    let mut writes = Vec::new();
    engine.take_clipboard_writes(|text| writes.push(text.to_owned()));
    assert_eq!(writes, ["First", "Second"]);
    engine.take_clipboard_writes(|_| panic!("delivered twice"));
}

#[test]
fn clipboard_package_writes_share_the_committed_command_order() {
    let dir = tempfile::tempdir().unwrap();
    let entry = dir.path().join("app.contract");
    use exact_core_plan::clipboard_identity::PACKAGE_ID;
    let manifest = serde_json::json!({
        "name": "Notes", "app": {"name":"Notes","id":"org.example.notes"},
        "packages": [PACKAGE_ID], "grants": ["clipboard.write"]
    });
    std::fs::write(dir.path().join("app.json"), manifest.to_string()).unwrap();
    std::fs::write(
        &entry,
        format!(
            r#"use writeText as copy from "{PACKAGE_ID}"

component App:
  state message = "second"
  action save:
    copyText("first")
    copy(text=message)
    copyText("third")
  view:
    button "Copy" press=save testId="copy"
"#
        ),
    )
    .unwrap();
    let app = Compiled::new(&entry).unwrap();
    let links = exact_core_link::emit_uikit(app.plan(), false, false, false, false).unwrap();
    assert!(links.contains("clipboard: Some(exact_core_plan::admit_clipboard::<true>)"));
    let mut other = app.plan().clone();
    assert!(exact_core_plan::clipboard_command(&other, "writeText"));
    let row = other.modules.first_mut().unwrap();
    row.package = row.extension;
    assert!(!exact_core_plan::clipboard_command(&other, "writeText"));
    let mut engine = CoreEngine::compiled_for_test(&app, 1, false).unwrap();
    engine.open("/").unwrap();
    let node = find(&mut engine, "copy");
    assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    let mut writes = Vec::new();
    engine.take_clipboard_writes(|text| writes.push(text.to_owned()));
    assert_eq!(writes, ["first", "second", "third"]);
    engine.take_clipboard_writes(|_| panic!("delivered twice"));

    let unused = std::fs::read_to_string(&entry)
        .unwrap()
        .replace(" press=save", "");
    std::fs::write(&entry, unused).unwrap();
    let dormant = Compiled::new(&entry).unwrap();
    assert!(!exact_core_plan::clipboard_writer_required(dormant.plan()));
    let links = exact_core_link::emit_uikit(dormant.plan(), false, false, false, false).unwrap();
    assert!(links.contains("clipboard: Some(exact_core_plan::admit_clipboard::<true>)"));
}

const SWITCH: &str = r#"component App:
  state shared = false
  action toggle(next: bool):
    shared = next
  view:
    column:
      input type="checkbox" switch aria-label="Share" checked=shared change=toggle testId="toggle"
"#;

#[test]
fn change_only_switch_press_toggles_and_records_handler_detail() {
    let dir = tempfile::tempdir().unwrap();
    let compiled = compile(&dir, SWITCH);
    let mut engine = if cfg!(exact_native) {
        CoreEngine::compiled_for_test(&compiled, 1, false)
    } else {
        CoreEngine::compiled(&compiled, 1)
    }
    .unwrap();
    engine.open("/").unwrap();
    let node = find(&mut engine, "toggle");
    let turn = engine.next_turn_index();
    assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    assert_eq!(engine.state(&["shared".into()]).unwrap(), ["true"]);
    let detail = engine.detail(turn).unwrap();
    assert_eq!(detail.target.as_deref(), Some("toggle"));
    assert_eq!(detail.handler.as_deref(), Some("toggle"));

    assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    assert_eq!(engine.state(&["shared".into()]).unwrap(), ["false"]);
}

#[cfg(exact_native)]
#[test]
fn change_only_switch_press_does_not_toggle_back_under_exact_native() {
    let dir = tempfile::tempdir().unwrap();
    let compiled = compile(&dir, SWITCH);
    let mut engine = CoreEngine::compiled(&compiled, 1).unwrap();
    let identity = engine.shown_identity();
    engine.open("/").unwrap();
    let mut scene = exact_scene::Snapshot::default();
    let sync_scene = |engine: &mut CoreEngine, scene: &mut exact_scene::Snapshot| {
        if let Some(rev) = engine.take_revision().unwrap() {
            scene.apply(&rev).unwrap();
            assert_eq!(
                engine.acknowledge(Acknowledgement::new(
                    rev.header.session,
                    rev.header.revision,
                    rev.header.generation,
                )),
                Verdict::Accepted
            );
        }
    };
    sync_scene(&mut engine, &mut scene);
    let node = find(&mut engine, "toggle");
    let generation = scene.item(node).expect("switch in scene").node.generation;
    let target = Target::new(scene.header.revision, node, generation);
    // UIKit `UISwitch` fires `.valueChanged` (`ControlInput`/`ControlChange`) and then
    // `.touchUpInside` (`Event::Shown { Press }`). The trailing press must not flip it back.
    for kind in [
        exact_scene::NativeEvent::ControlInput,
        exact_scene::NativeEvent::ControlChange,
    ] {
        assert_eq!(
            engine.post_shown(
                identity,
                target.revision,
                target.generation,
                ShownInput::from(Event::Native {
                    target,
                    kind,
                    value: "true".into(),
                    request: 0,
                }),
            ),
            Verdict::Queued
        );
        assert_eq!(engine.run(), Verdict::Accepted);
        sync_scene(&mut engine, &mut scene);
    }
    assert_eq!(engine.state(&["shared".into()]).unwrap(), ["true"]);

    let turn = engine.next_turn_index();
    assert_eq!(
        engine.post_shown(
            identity,
            scene.header.revision,
            scene.item(node).unwrap().node.generation,
            ShownInput::from(Event::Press { node }),
        ),
        Verdict::Queued
    );
    assert_eq!(engine.run(), Verdict::CommitRefused);
    assert_eq!(engine.state(&["shared".into()]).unwrap(), ["true"]);
    assert_eq!(engine.detail(turn).unwrap().handler, None);

    let direct_turn = engine.next_turn_index();
    assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::CommitRefused);
    assert_eq!(engine.state(&["shared".into()]).unwrap(), ["true"]);
    assert_eq!(engine.detail(direct_turn).unwrap().handler, None);
}

#[cfg(all(exact_native, exact_host_appkit))]
#[test]
fn native_toggle_records_the_popover_handler() {
    let dir = tempfile::tempdir().unwrap();
    let entry = dir.path().join("app.contract");
    std::fs::write(
        &entry,
        r#"component App:
  state visible = false
  action changed(e: ToggleEvent):
    visible = e.newState == "open"
  view:
    column:
      column id="options" popover="auto" toggle=changed testId="options":
        text "Options"
      text (visible ? "Open" : "Closed")
"#,
    )
    .unwrap();
    let mut engine = CoreEngine::from_app(&entry, 1).unwrap();
    engine.open("/").unwrap();
    let revision = engine.take_revision().unwrap().unwrap();
    let h = revision.header;
    let mut scene = exact_scene::Snapshot::default();
    scene.apply(&revision).unwrap();
    assert_eq!(
        engine.acknowledge(Acknowledgement::new(h.session, h.revision, h.generation)),
        Verdict::Accepted
    );
    let Ok(Answered::Node(Some(node))) = engine.sync(Question::Find {
        test_id: "options".into(),
    }) else {
        panic!("missing popover");
    };
    let generation = scene.item(node).unwrap().node.generation;
    let turn = engine.next_turn_index();
    let identity = engine.shown_identity();
    let event = Event::Native {
        target: Target::new(h.revision, node, generation),
        kind: exact_scene::NativeEvent::Toggle,
        value: "closed,open".into(),
        request: 0,
    };
    assert_eq!(
        engine.post_shown(identity, h.revision, generation, event),
        Verdict::Queued
    );
    assert_eq!(engine.run(), Verdict::Accepted);
    let detail = engine.detail(turn).unwrap();
    assert_eq!(detail.target.as_deref(), Some("options"));
    assert_eq!(detail.handler.as_deref(), Some("changed"));
    assert_eq!(engine.state(&["visible".into()]).unwrap(), ["true"]);
}
