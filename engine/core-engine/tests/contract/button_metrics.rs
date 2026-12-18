use super::*;
use exact_core::layout_seam::ButtonMetrics;

#[test]
fn style_and_environment_replace_the_face_on_the_first_revision() {
    let plan = contract::compile(r#"component App:
  state phase = 0
  derive size = phase == 0 ? "small" : "regular"
  action toggle:
    phase = phase + 1
  view:
    column align-items="flex-start":
      button "Go" press=toggle buttonStyle=(phase == 2 ? "bordered" : "plain") -exact-control-size=size
      button "Go" -exact-control-size="regular"
"#).unwrap();
    let mut inputs = host(VIEWPORT);
    inputs.column = exact_core_plan::StyleColumn::Ios;
    let mut engine = exact_core_engine::CoreEngine::new(&plan, 1, inputs).unwrap();
    engine.set_native_button_sizing(true);
    let capture = |generation, extra: f32| {
        ButtonMetrics::new(generation, move |r| {
            assert_eq!(r.title, "Go");
            let width = match r.configuration {
                [1, 1] => 10.,
                [6, 2] => 18.,
                [1, 2] => 22.,
                other => panic!("unexpected button {other:?}"),
            };
            [width + extra, 9. + extra, 7.]
        })
    };
    assert_eq!(engine.set_button_metrics(capture(1, 0.)), Verdict::Accepted);
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    for (style, size, width, extra) in [
        (1, 1, 10., 0.),
        (1, 2, 22., 0.),
        (6, 2, 18., 0.),
        (6, 2, 18., 4.),
    ] {
        let ack = received(&mut engine, &mut scene);
        assert_eq!(engine.acknowledge(ack), Verdict::Accepted);
        let kids = &scene.item(scene.tables().roots[0]).unwrap().children;
        for (node, style, size, w) in [(kids[0], style, size, width), (kids[1], 1, 2, 22.)] {
            let material = scene.row::<exact_scene::Material>(node).unwrap().0;
            assert_eq!(
                (material.button_style, material.control_size),
                (style, size)
            );
            let frame = &scene.item(node).unwrap().node;
            assert_eq!((frame.width, frame.height), (w + extra, 9. + extra));
        }
        assert!(engine.take_revision().unwrap().is_none());
        if style == 1 {
            assert_eq!(engine.post(Event::Press { node: kids[0] }), Verdict::Queued);
            assert_eq!(engine.run(), Verdict::Accepted);
        } else if extra == 0. {
            assert_eq!(engine.set_button_metrics(capture(2, 4.)), Verdict::Accepted);
            assert_eq!(engine.set_button_metrics(capture(1, 40.)), Verdict::Idle);
        }
    }
}

#[test]
fn prominent_and_clear_glass_use_their_native_face_on_the_first_pass() {
    let plan = contract::compile(
        r#"component App:
  view:
    column align-items="flex-start":
      button "Go" buttonStyle="prominent-glass" -exact-control-size="small"
      button "Go" buttonStyle="prominent-glass" -exact-control-size="regular"
      button "Go" buttonStyle="prominent-glass" -exact-control-size="large"
      button "Go" buttonStyle="clear-glass" -exact-control-size="small"
      button "Go" buttonStyle="clear-glass" -exact-control-size="regular"
      button "Go" buttonStyle="clear-glass" -exact-control-size="large"
      button "Go" buttonStyle="prominent-clear-glass" -exact-control-size="small"
      button "Go" buttonStyle="prominent-clear-glass" -exact-control-size="regular"
      button "Go" buttonStyle="prominent-clear-glass" -exact-control-size="large"
"#,
    )
    .unwrap();
    let mut inputs = host(VIEWPORT);
    inputs.column = exact_core_plan::StyleColumn::Ios;
    let mut engine = exact_core_engine::CoreEngine::new(&plan, 1, inputs).unwrap();
    engine.set_native_button_sizing(true);
    let measured = std::rc::Rc::new(std::cell::RefCell::new(std::collections::BTreeSet::new()));
    let seen = measured.clone();
    let face = |[style, size]: [u32; 2]| (10. * style as f32 + 2. * size as f32, 9. + size as f32);
    let metrics = ButtonMetrics::new(1, move |r| {
        seen.borrow_mut().insert(r.configuration);
        let (width, height) = face(r.configuration);
        [width, height, 7.]
    });
    assert_eq!(engine.set_button_metrics(metrics), Verdict::Accepted);
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    let ack = received(&mut engine, &mut scene);
    let kids = &scene.item(scene.tables().roots[0]).unwrap().children;
    let faces = (10..=12).flat_map(|style| (1..=3).map(move |size| [style, size]));
    assert_eq!(kids.len(), faces.clone().count());
    for (&node, configuration) in kids.iter().zip(faces.clone()) {
        let material = scene.row::<exact_scene::Material>(node).unwrap().0;
        assert_eq!(
            [material.button_style, material.control_size],
            configuration
        );
        let frame = &scene.item(node).unwrap().node;
        assert_eq!((frame.width, frame.height), face(configuration));
    }
    assert_eq!(*measured.borrow(), faces.collect());
    assert_eq!(engine.acknowledge(ack), Verdict::Accepted);
    assert!(engine.take_revision().unwrap().is_none());
}

#[cfg(exact_canvas_images)]
#[test]
fn the_first_pass_sees_symbol_dimensions_without_image_feedback() {
    let plan = contract::compile(
        r#"component App:
  view:
    column align-items="flex-start":
      button aria-label="Favorite" -exact-control-size="small":
        image "symbol:star-fill"
      button buttonStyle="bordered" -exact-control-size="large":
        image "symbol:star-fill"
        text "Save"
"#,
    )
    .unwrap();
    let mut inputs = host(VIEWPORT);
    inputs.column = exact_core_plan::StyleColumn::Ios;
    let mut engine = exact_core_engine::CoreEngine::new(&plan, 1, inputs).unwrap();
    engine.set_native_button_sizing(true);
    let metrics = ButtonMetrics::with_symbols(
        1,
        |r| {
            assert_eq!(r.symbol, [11 * 64, 13 * 64]);
            match (r.configuration, r.title) {
                ([1, 1], "") => [15., 17., 17.],
                ([6, 3], "Save") => [40., 20., 16.],
                _ => panic!("unexpected caption"),
            }
        },
        |name| (name == "star-fill").then_some((11., 13.)),
    );
    assert_eq!(engine.set_button_metrics(metrics), Verdict::Accepted);
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    let ack = received(&mut engine, &mut scene);
    let kids = &scene.item(scene.tables().roots[0]).unwrap().children;
    for (node, size) in [(kids[0], (15., 17.)), (kids[1], (40., 20.))] {
        let frame = &scene.item(node).unwrap().node;
        assert_eq!((frame.width, frame.height), size);
    }
    assert_eq!(engine.acknowledge(ack), Verdict::Accepted);
    assert!(engine.take_revision().unwrap().is_none());
}
