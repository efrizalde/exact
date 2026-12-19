use super::{host, received, Engine, Event, Snapshot, Verdict, Viewport, VIEWPORT};

#[test]
fn relative_percent_offset_tracks_the_parent_height_and_the_inset() {
    for (insets, sign) in [
        (r#"top=(far ? "50%" : "25%")"#, 1.),
        (r#"bottom=(far ? "50%" : "25%")"#, -1.),
        (
            r#"bottom=(tall ? "8px" : "40px") top=(far ? "50%" : "25%")"#,
            1.,
        ),
    ] {
        let source = format!(
            r#"component App:
  state tall = false
  state far = false
  action grow:
    tall = !tall
  action moveMark:
    far = !far
  view:
    view height=(tall ? "80px" : "40px"):
      view position="relative" {insets} height=8
      button "Grow" press=grow
      button "Move" press=moveMark
"#
        );
        let plan = contract::compile(&source).unwrap();
        let mut engine = exact_core_engine::CoreEngine::new(&plan, 1, host(VIEWPORT)).unwrap();
        engine.open("/").unwrap();
        let mut scene = Snapshot::default();
        for (height, offset, next) in [
            (40., 10., 1),
            (80., 20., 2),
            (80., 40., 1),
            (40., 20., 2),
            (40., 10., 0),
        ] {
            super::present(&mut engine, &mut scene);
            #[cfg(feature = "development")]
            if next == 2 {
                super::replace_layout(&mut engine, &mut scene, &plan.encode());
            }
            let root = scene.item(scene.tables().roots[0]).unwrap();
            assert_eq!(root.node.height, height);
            let mark = &scene.item(root.children[0]).unwrap().node;
            assert_eq!(mark.y, sign * offset, "{insets} at {height}");
            if next != 0 {
                let node = root.children[next];
                assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
                assert_eq!(engine.run(), Verdict::Accepted);
            }
        }
    }
}

#[test]
fn relative_percent_offset_uses_the_padded_content_height() {
    let source = r#"component App:
  state tall = false
  state h = 96
  derive inset = tall ? "75%" : "25%"
  action grow:
    h = 160
    tall = true
  view:
    view height=h padding=12 box-sizing="border-box":
      view position="relative" top=inset bottom=(tall ? "8px" : "16px") height=8
      button "Grow" press=grow
"#;
    let plan = contract::compile(source).unwrap();
    let mut web = exact_core_engine::CoreEngine::new(&plan, 1, host(VIEWPORT)).unwrap();
    web.open("/").unwrap();
    let terminal = source
        .replace("state h = 96", "derive h = tall ? 160 : 96")
        .replace("    h = 160\n", "");
    let plan = contract::compile(&terminal).unwrap();
    let mut terminal = exact_core_engine::CoreEngine::open_terminal(
        plan.clone(),
        1,
        host(VIEWPORT).platform,
        VIEWPORT,
        exact_core_link::terminal(),
    )
    .unwrap();
    let initial = terminal
        .open_terminal_with_surface("/", Default::default())
        .unwrap();
    let frame = |engine: &mut exact_core_engine::CoreEngine, scene: &mut Snapshot| {
        let ack = received(engine, scene);
        assert_eq!(engine.acknowledge(ack), Verdict::Accepted);
        let root = scene.item(scene.tables().roots[0]).unwrap();
        let y = scene.item(root.children[0]).unwrap().node.y;
        ([root.node.height, y], root.children[1])
    };
    // The terminal snaps each vertical padding to a 16 px row.
    for (engine, padding) in [(&mut web, 12.), (&mut terminal, 16.)] {
        let mut scene = Snapshot::default();
        for (height, fraction) in [(96., 0.25), (160., 0.75)] {
            let (actual, node) = frame(engine, &mut scene);
            assert_eq!(
                actual,
                [height, padding + fraction * (height - 2. * padding)]
            );
            if height == 96. {
                assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
                assert_eq!(engine.run(), Verdict::Accepted);
            }
        }
    }
    let (mut reloaded, _, report) = terminal
        .reload_terminal_plan(plan, 2, &initial, Default::default())
        .unwrap();
    assert_eq!(report.carried_slots, ["tall"]);
    assert_eq!(
        frame(&mut reloaded, &mut Snapshot::default()).0,
        [160., 112.]
    );
}

#[test]
fn viewport_zero_minima_distinguish_a_theme_entry_from_a_literal() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("app.forma"),
        "forma viewport\n\ntheme\n  box.zero: length = 0px\n",
    )
    .unwrap();
    let source = r#"component App:
  view:
    view width="100%" height="100%" min-width="box.zero":
      view position="absolute" right=0 bottom=0 width=20 height=20
"#;
    let build = |src: &str| {
        let plan = contract::compile_path_source(&dir.path().join("app.contract"), src).unwrap();
        exact_core_engine::CoreEngine::new(&plan, 1, host(VIEWPORT))
    };
    build(&source.replace("box.zero", "0px")).unwrap();
    let refusal = build(source).err().unwrap();
    assert!(
        refusal.contains("layout.positioned-viewport-geometry"),
        "{refusal}"
    );
}

#[test]
fn viewport_zero_minima_refuse_a_margin_that_can_move_the_root() {
    let source = r#"component App:
  view:
    view width="100%" height="100%" min-width=0 min-height=0:
      view height=10 margin-top=8
      view position="absolute" right=0 bottom=0 width=20 height=20
"#;
    let plan = contract::compile(source).unwrap();
    let refusal = exact_core_engine::CoreEngine::new(&plan, 1, host(VIEWPORT))
        .err()
        .unwrap();
    assert!(
        refusal.contains("layout.positioned-viewport-geometry"),
        "{refusal}"
    );
}

#[test]
fn viewport_zero_minima_keep_an_absolute_child_at_the_resized_corner() {
    let source = r#"component App:
  view:
    view width="100%" height="100%" min-width=0 min-height=0:
      view position="absolute" right=0 bottom=0 width=20 height=20
      text "Box"
"#;
    let plan = contract::compile(source).unwrap();
    let mut engine = exact_core_engine::CoreEngine::new(&plan, 1, host(VIEWPORT)).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    let resized = Viewport {
        width: 481.5,
        height: 240.25,
        ..VIEWPORT
    };
    for (step, size) in [VIEWPORT, resized, VIEWPORT].into_iter().enumerate() {
        if step != 0 {
            assert_eq!(engine.resize(size), Verdict::Accepted);
        }
        let (width, height) = (size.width, size.height);
        super::present(&mut engine, &mut scene);
        let root = scene.item(scene.tables().roots[0]).unwrap();
        assert_eq!((root.node.x, root.node.y), (0., 0.));
        assert_eq!((root.node.width, root.node.height), (width, height));
        let child = &scene.item(root.children[0]).unwrap().node;
        assert_eq!((child.x, child.y), (width - 20., height - 20.));
        assert_eq!((child.width, child.height), (20., 20.));
    }
}
