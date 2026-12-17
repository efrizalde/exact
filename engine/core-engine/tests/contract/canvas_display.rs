use super::{host, Engine, Event, Verdict, VIEWPORT};
use exact_core_engine::{CoreDrawing, CoreEngine, TerminalCompanion};
use exact_engine_api::{CanvasPublication, DrawList, DrawSession, Draws, Reply};

fn take(engine: &mut CoreDrawing, display: &mut TerminalCompanion) -> CanvasPublication {
    let frame = engine
        .take_canvas_with_display(display)
        .unwrap()
        .expect("canvas revision");
    assert_eq!(display.revision, frame.scene.header.revision);
    frame
}

#[test]
fn seeded_canvas_display_tracks_the_published_revision() {
    let plan = contract::compile(
        r#"component App:
  state target = "before"
  action rename:
    target = "after"
  view:
    canvas surface=chart(1) width=120 height=80:
      button "Find" id=target testId="find" press=rename
"#,
    )
    .unwrap();
    let core = CoreEngine::new(plan, 1, host(VIEWPORT)).unwrap();
    let mut engine = CoreDrawing::new(core, DrawSession::new(1).advance(), &["chart"], 1.).unwrap();
    let mut display = TerminalCompanion::default();
    engine.open("/").unwrap();
    let initial = take(&mut engine, &mut display);
    let (&node, _) = display
        .nodes
        .iter()
        .find(|(_, m)| m.id.as_deref() == Some("before"))
        .unwrap();
    assert_eq!(
        engine.acknowledge_canvas(&initial.acknowledgement),
        Verdict::Accepted
    );
    let draw = engine.take_draws().unwrap().pop().unwrap();
    let reply = Reply::Drawn(Ok(DrawList {
        lists: vec![],
        wants_frame: false,
    }));
    assert_eq!(engine.deliver(&draw.capability, reply), Verdict::Accepted);
    let painted = take(&mut engine, &mut display);
    assert!(engine.drawing_only());
    assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    assert!(engine
        .take_canvas_with_display(&mut display)
        .unwrap()
        .is_none());
    assert_eq!(display.nodes[&node].id.as_deref(), Some("before"));
    assert_eq!(
        engine.acknowledge_canvas(&painted.acknowledgement),
        Verdict::Accepted
    );
    let renamed = take(&mut engine, &mut display);
    assert_eq!(display.nodes[&node].id.as_deref(), Some("after"));
    assert_eq!(
        engine.refuse_canvas(&renamed.acknowledgement),
        Verdict::Accepted
    );
    display = TerminalCompanion::default();
    let retry = take(&mut engine, &mut display);
    assert_eq!(retry.scene.header.whole, 1);
    assert_eq!(display.nodes[&node].id.as_deref(), Some("after"));
}

#[test]
fn seeded_surface_arguments_publish_without_a_draw_or_scene_change() {
    let plan = contract::compile(
        r#"component App:
  state material = "glass"
  action change:
    material = "ink"
  view:
    canvas surface=sky(material) width=200 height=200:
      canvas surface=cards(2, false) width=200 height=80:
        button "Change" id="change" press=change
      canvas surface=chart(1) width=120 height=80
"#,
    )
    .unwrap();
    let core = CoreEngine::new(plan, 1, host(VIEWPORT)).unwrap();
    let mut engine = CoreDrawing::new(core, DrawSession::new(1).advance(), &["chart"], 1.).unwrap();
    let mut display = TerminalCompanion::default();
    engine.open("/").unwrap();
    use exact_plan::Value;
    let mut bindings = Vec::new();
    let providers = ["sky".to_owned(), "cards".to_owned()].into();
    let mut next = |engine: &mut CoreDrawing, bindings: &mut Vec<_>| {
        let frame = engine
            .take_canvas_with_bindings(&mut display, &providers, bindings)
            .unwrap();
        if let Some(frame) = &frame {
            assert_eq!(frame.scene.header.revision, display.revision);
        }
        frame
    };
    let first = next(&mut engine, &mut bindings).unwrap();
    let mut scene = exact_scene::Snapshot::default();
    scene.apply(&first.scene).unwrap();
    let [sky, cards] = bindings.as_slice() else {
        panic!("expected both host surfaces")
    };
    assert_eq!(sky.name, "sky");
    assert_eq!(sky.values, [Value::str("glass")]);
    assert_eq!(cards.name, "cards");
    assert_eq!(cards.values, [Value::Number(2.), Value::Bool(false)]);
    let parent = scene.item(sky.node).unwrap();
    assert_eq!(parent.node.generation, sky.generation);
    assert_eq!(parent.children[0], cards.node);
    let stack = scene.item(cards.node).unwrap();
    assert_eq!(stack.node.generation, cards.generation);
    let [node] = stack.children[..] else {
        panic!("missing button")
    };
    assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    assert!(next(&mut engine, &mut bindings).is_none());
    assert_eq!(bindings[0].values, [Value::str("glass")]);
    assert_eq!(
        engine.acknowledge_canvas(&first.acknowledgement),
        Verdict::Accepted
    );
    let changed = next(&mut engine, &mut bindings).unwrap();
    assert!(changed.drawings.is_empty());
    assert_eq!(changed.scene.header.tables, 0);
    assert_eq!(bindings[0].values, [Value::str("ink")]);
    assert_eq!(
        engine.refuse_canvas(&changed.acknowledgement),
        Verdict::Accepted
    );
    bindings.clear();
    let retry = next(&mut engine, &mut bindings).unwrap();
    assert_eq!(retry.scene.header.whole, 1);
    assert_eq!(bindings[0].values, [Value::str("ink")]);
    assert_eq!(
        engine.acknowledge_canvas(&retry.acknowledgement),
        Verdict::Accepted
    );
    assert!(next(&mut engine, &mut bindings).is_none());
    assert!(engine
        .take_canvas_with_bindings(&mut display, &["chart".to_owned()].into(), &mut bindings)
        .is_err());
}

#[test]
fn seeded_canvas_backing_scale_replaces_the_whole_batch_without_relayout() {
    let plan = contract::compile(
        r#"component App:
  state value = 1
  action bump:
    value = value + 1
  view:
    column align-items="flex-start":
      canvas surface=chart(value) width=120 height=80:
        button "One" press=bump
      canvas surface=chart(2) width=120 height=80:
        button "Two" press=bump
"#,
    )
    .unwrap();
    let core = CoreEngine::new(plan, 1, host(VIEWPORT)).unwrap();
    let mut engine = CoreDrawing::new(core, DrawSession::new(1).advance(), &["chart"], 1.).unwrap();
    let mut display = TerminalCompanion::default();
    engine.open("/").unwrap();
    let first = take(&mut engine, &mut display);
    let jobs = engine.take_draws().unwrap();
    assert_eq!(jobs.len(), 2);
    let reply = || {
        Reply::Drawn(Ok(DrawList {
            lists: vec![],
            wants_frame: false,
        }))
    };
    assert_eq!(
        engine.deliver(&jobs[0].capability, reply()),
        Verdict::Accepted
    );

    // The rounded pixel dimensions are unchanged. One old list is ready,
    // and its sibling still belongs to the previous recorder.
    engine.set_backing_scale(1.001).unwrap();
    assert_eq!(
        engine.deliver(&jobs[1].capability, reply()),
        Verdict::StaleGeneration
    );
    let mut retired = engine.take_draw_retirements();
    retired.sort();
    assert_eq!(retired, jobs.iter().map(|j| j.recorder).collect::<Vec<_>>());
    let next = engine.take_draws().unwrap();
    assert_eq!(next.len(), 2);
    for (old, new) in jobs.iter().zip(&next) {
        assert_eq!(new.scale, 1.001);
        assert_eq!(old.content, new.content);
        assert_eq!(old.identity.node, new.identity.node);
        assert_ne!(old.recorder, new.recorder);
    }
    assert_eq!(
        engine.deliver(&next[1].capability, reply()),
        Verdict::Accepted
    );
    assert!(engine
        .take_canvas_with_display(&mut display)
        .unwrap()
        .is_none());
    assert_eq!(
        engine.acknowledge_canvas(&first.acknowledgement),
        Verdict::Accepted
    );
    assert!(engine
        .take_canvas_with_display(&mut display)
        .unwrap()
        .is_none());
    for bad in [0., -1., f64::NAN, f64::INFINITY] {
        assert!(engine.set_backing_scale(bad).is_err());
    }
    engine.set_backing_scale(1.001).unwrap();
    assert!(engine.take_draws().unwrap().is_empty());
    assert_eq!(
        engine.deliver(&next[0].capability, reply()),
        Verdict::Accepted
    );
    let frame = take(&mut engine, &mut display);
    assert!(engine.drawing_only());
    assert_eq!(frame.drawings.len(), 2);
    assert!(frame.drawings.iter().all(|d| d.scale == 1.001 && d.reset));

    engine.set_backing_scale(2.).unwrap();
    let pending = engine.take_draws().unwrap();
    assert_eq!(pending.len(), 2);
    engine.set_backing_scale(1.5).unwrap();
    assert_eq!(
        engine.refuse_canvas(&frame.acknowledgement),
        Verdict::Accepted
    );
    let retry = engine.take_draws().unwrap();
    assert_eq!(retry.len(), 2);
    for job in retry {
        assert_eq!(job.scale, 1.5);
        assert_eq!(engine.deliver(&job.capability, reply()), Verdict::Accepted);
    }
    let whole = take(&mut engine, &mut display);
    assert_eq!(whole.scene.header.whole, 1);
    assert_eq!(whole.drawings.len(), 2);
    assert!(whole.drawings.iter().all(|d| d.reset && d.scale == 1.5));
    assert_eq!(
        engine.acknowledge_canvas(&whole.acknowledgement),
        Verdict::Accepted
    );
    engine.set_backing_scale(1.5).unwrap();
    assert!(engine.take_draws().unwrap().is_empty());
    assert!(engine
        .take_canvas_with_display(&mut display)
        .unwrap()
        .is_none());
}
