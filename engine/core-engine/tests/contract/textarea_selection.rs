use super::*;

const EDITOR: &str = r#"component App:
  state draft = "B🌊c"
  state report = ""
  action edit(v: string):
    draft = v
  action moved(e: InputEvent):
    report = `${e.value} ${e.selectionStart} ${e.selectionEnd} ${e.selectionDirection}`
  view:
    column:
      textarea aria-label="Notes" value=draft input=edit selectionchange=moved
      textarea aria-label="Other" value=draft input=edit
      text report
"#;

fn open(source: &str) -> Result<exact_core_engine::CoreEngine, String> {
    let plan = contract::compile(source).unwrap();
    let mut inputs = host(VIEWPORT);
    inputs.column = if cfg!(exact_host_appkit) {
        exact_core_plan::StyleColumn::Mac
    } else {
        exact_core_plan::StyleColumn::Ios
    };
    let mut engine = exact_core_engine::CoreEngine::new(&plan, 1, inputs)?;
    engine.open("/").unwrap();
    Ok(engine)
}

fn show(engine: &mut impl Engine, scene: &mut Snapshot) {
    let ack = received(engine, scene);
    assert_eq!(engine.acknowledge(ack), Verdict::Accepted);
}

fn select(engine: &mut impl Engine, target: exact_scene::Target, start: u32, end: u32) -> Verdict {
    let event = Event::Native {
        target,
        kind: exact_scene::NativeEvent::FieldSelection,
        request: (u64::from(start) << 32) | u64::from(end),
        value: "B🌊c".into(),
    };
    assert_eq!(engine.post(event), Verdict::Queued);
    engine.run()
}

#[test]
fn textarea_selection_reports_source_offsets_only_to_its_editor() {
    let mut engine = open(EDITOR).unwrap();
    let mut scene = Snapshot::default();
    show(&mut engine, &mut scene);
    let kids = &scene.item(scene.tables().roots[0]).unwrap().children;
    let (field, other, result) = (kids[0], kids[1], kids[2]);
    let listens = |node| {
        scene
            .row::<exact_scene::FieldHints>(node)
            .unwrap()
            .0
            .selection_change
    };
    assert_eq!((listens(field), listens(other)), (1, 0));
    for (start, end, expected) in [(1, 3, "B🌊c 1 3 none"), (4, 4, "B🌊c 4 4 none")] {
        let target = exact_scene::Target::new(
            scene.header.revision,
            field,
            scene.item(field).unwrap().node.generation,
        );
        assert_eq!(select(&mut engine, target, start, end), Verdict::Accepted);
        show(&mut engine, &mut scene);
        assert_eq!(scene.row::<Text>(result).unwrap().1, expected);
        assert_eq!(scene.row::<Text>(field).unwrap().1, "B🌊c");
    }
}

#[test]
fn malformed_or_stale_selection_produces_no_revision() {
    let mut engine = open(EDITOR).unwrap();
    let mut scene = Snapshot::default();
    show(&mut engine, &mut scene);
    let kids = &scene.item(scene.tables().roots[0]).unwrap().children;
    let (field, other) = (kids[0], kids[1]);
    let target = |node| {
        exact_scene::Target::new(
            scene.header.revision,
            node,
            scene.item(node).unwrap().node.generation,
        )
    };
    let mut stale = target(field);
    stale.generation += 1;
    for (t, start, end) in [
        (target(field), 3, 1),
        (target(field), 1, 5),
        (target(field), 2, 3),
        (target(field), 0, 2),
        (target(other), 1, 3),
        (stale, 1, 3),
    ] {
        assert_eq!(select(&mut engine, t, start, end), Verdict::Dropped);
        assert!(engine.take_revision().unwrap().is_none());
    }
}

#[test]
fn selection_requires_multiline_editor() {
    let input = EDITOR.replace("textarea", "input");
    let reader = r#"component App:
  state changed = false
  action moved(e: Selection):
    changed = true
  view:
    text "Rain" selectionchange=moved
"#;
    for source in [input.as_str(), reader] {
        let err = open(source).err().expect("unsupported target admitted");
        assert!(err.contains("handlers.selectionchange-target"), "{err}");
    }
}
