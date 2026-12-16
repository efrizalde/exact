use super::*;
use exact_engine_api::{DrawBox, DrawIdentity, DrawList};

#[test]
fn seeded_canvas_reuses_the_painter_only_within_one_recorder() {
    let mut drawing = CanvasDrawing {
        identity: DrawIdentity {
            session: 1,
            incarnation: DrawSession::new(1).advance().stamp().clone(),
            node: 7,
            generation: 1,
            version: 1,
        },
        content: DrawBox {
            x: 0.,
            y: 0.,
            width: 10.,
            height: 6.,
        },
        scale: 1.5,
        revision: 1,
        reset: true,
        list: DrawList {
            lists: vec![vec![]],
            wants_frame: false,
        },
    };
    let mut layers = Backings::default();
    let mut painter = |[width, height]: [u32; 2]| -> Result<Render, String> {
        assert_eq!([width, height], [15, 9]);
        let mut count = 0;
        Ok(Box::new(move |_| {
            count += 1;
            Ok(api::Raster {
                width,
                height,
                rgba: vec![count; 15 * 9 * 4],
            })
        }))
    };
    for (generation, reset, expected) in [(1, true, 1), (1, false, 2), (1, true, 1), (2, true, 1)] {
        drawing.identity.generation = generation;
        drawing.reset = reset;
        update(&mut layers, &mut painter, &drawing).unwrap();
        assert_eq!(layers[&(7, generation)].1.rgba[0], expected);
        drawing.revision += 1;
    }
    drawing.list.lists.clear();
    update(&mut layers, &mut painter, &drawing).unwrap();
    assert!(!layers.contains_key(&(7, 2)));
    assert!(layers.contains_key(&(7, 1)));
    drawing.list.lists.push(vec![]);
    drawing.scale = f64::MAX;
    assert!(update(&mut layers, &mut painter, &drawing).is_err());
    drawing.scale = 1.5;
    let mut short = |_| -> Result<Render, String> {
        Ok(Box::new(|_| {
            Ok(api::Raster {
                width: 15,
                height: 9,
                rgba: vec![],
            })
        }))
    };
    assert!(update(&mut layers, &mut short, &drawing).is_err());
}

#[test]
fn seeded_canvas_projected_buttons_keep_their_mount_and_paint_rank() {
    let owner = Target {
        visit: 2,
        node: 6,
        generation: 1,
    };
    let child = |node| Target {
        node,
        generation: 2,
        ..owner
    };
    let pose = Placement {
        homography: [1., 0., 4., 0., 1., 20., 0., 0.002, 1.],
        depth: -12.,
        opacity: 0.82,
    };
    let children = [
        (child(7), [120., 80.]),
        (child(8), [120., 80.]),
        (child(9), [120., 80.]),
    ];
    let front = Placement { depth: 1., ..pose };
    let result = ordered(&children, vec![Some(front), None, Some(pose)]).unwrap();
    let visible = result
        .iter()
        .filter_map(|(t, p)| p.as_ref().map(|_| *t))
        .collect::<Vec<_>>();
    assert_eq!(visible, [child(9), child(7)]);
    assert!(result.contains(&(child(8), None)));
    let tied = ordered(
        &children[..2],
        vec![
            Some(Placement { depth: 0., ..pose }),
            Some(Placement { depth: -0., ..pose }),
        ],
    )
    .unwrap();
    assert_eq!(tied[0].0, child(7));
    assert!(ordered(&children, vec![Some(pose)]).is_err());
    for (index, bad) in [(0, f32::NAN), (0, 0.), (7, -0.02), (8, 0.)] {
        let mut broken = pose;
        broken.homography[index] = bad;
        assert!(ordered(&children[..1], vec![Some(broken)]).is_err());
    }
    for invalid in [
        Placement {
            depth: f32::INFINITY,
            ..pose
        },
        Placement {
            opacity: 0.,
            ..pose
        },
    ] {
        assert!(ordered(&children[..1], vec![Some(invalid)]).is_err());
    }
}

#[test]
fn seeded_canvas_motion_follows_a_mount_and_rejects_a_bad_tick() {
    let parent = Target {
        visit: 2,
        node: 3,
        generation: 1,
    };
    let a = Target { node: 4, ..parent };
    let b = Target { node: 5, ..parent };
    let remount = Target { generation: 2, ..a };
    let motion = || {
        Motion::new(|age: &mut u64, elapsed| {
            *age += elapsed.map_or(100, |dt| dt.as_millis() as u64);
            let p = Placement {
                homography: [1., 0., 0., 0., 1., 0., 0., 0., 1.],
                depth: *age as f32,
                opacity: if *age == 50 { f32::NAN } else { 1. },
            };
            (Some(p), *age < 100)
        })
    };
    let layer = |targets: &[Target]| Layer {
        parent,
        children: targets.iter().map(|&t| (t, [20., 30.])).collect(),
        motions: targets.iter().map(|_| motion()).collect(),
    };
    let mut previous = layer(&[a, b]);
    let dt = Some(Duration::from_millis(25));
    assert!(previous.sample(dt).unwrap().1);
    let mut next = layer(&[b, remount]);
    next.inherit(previous);
    let (positions, moving) = next.sample(Some(Duration::ZERO)).unwrap();
    assert!(moving);
    assert_eq!(positions[0].0, remount);
    assert_eq!(positions[0].1.unwrap().depth, 0.);
    assert_eq!(positions[1].0, b);
    assert_eq!(positions[1].1.unwrap().depth, 25.);
    assert!(next.sample(dt).is_err());
    assert!(!next.sample(None).unwrap().1);
    let mut wrong = layer(&[b]);
    wrong.motions.clear();
    assert!(wrong.sample(dt).is_err());
}

#[test]
fn seeded_canvas_projects_only_the_visible_route() {
    let plan = contract::compile(
        r#"routes nav:
  home "/":
    picker "/picker"
component App:
  action choose:
    nav = push(nav, path("picker"))
  action leave:
    nav = back(nav)
  view:
    main navigationBack="back" width="100%" height="100%":
      for e in stack(nav) key=e.id:
        column navigationKey=`${e.id}` position="absolute" inset=0 navigationBar="none":
          if e.name == "home":
            canvas surface=deck(1) width=160 height=90:
              button "Choose" press=choose id="choose"
            canvas surface=chart(1) width=160 height=90
          else:
            button "Back" press=leave id="back"
"#,
    )
    .unwrap();
    let inputs = HostInputs {
        viewport: viewport((400, 500)),
        platform: Box::new(crate::font::Measurer),
        column: exact_core_plan::StyleColumn::Neutral,
    };
    let core: CoreEngine = CoreEngine::product(plan, 1, inputs, api::desktop_links()).unwrap();
    let mut engine = CoreDrawing::new(core, DrawSession::new(1).advance(), &["chart"], 1.).unwrap();
    engine.open("/").unwrap();
    let mut scene = exact_scene::Snapshot::default();
    let mut display = TerminalCompanion::default();
    let mut bindings = Vec::new();
    let providers = ["deck".to_owned()].into();
    for (visible, press) in [(true, Some("choose")), (false, Some("back")), (true, None)] {
        let frame = engine
            .take_canvas_with_bindings(&mut display, &providers, &mut bindings)
            .unwrap()
            .unwrap();
        scene.apply(&frame.scene).unwrap();
        let nav = Navigation::read(&scene, &display, None);
        let [binding] = bindings.as_slice() else {
            panic!("expected the retained deck")
        };
        assert_eq!(
            projection_canvas(&scene, &nav, binding).unwrap().is_some(),
            visible
        );
        let mut stale = binding.clone();
        stale.generation += 1;
        assert!(projection_canvas(&scene, &nav, &stale).is_err());
        assert_eq!(
            engine.acknowledge_canvas(&frame.acknowledgement),
            Verdict::Accepted
        );
        if let Some(id) = press {
            let (&node, _) = display
                .nodes
                .iter()
                .find(|(_, m)| m.id.as_deref() == Some(id))
                .unwrap();
            assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
            assert_eq!(engine.run(), Verdict::Accepted);
        }
    }
}
