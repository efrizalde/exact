use super::{host, received, sample, Engine, Event, Snapshot, Text, Verdict, VIEWPORT};

#[test]
fn zero_list_padding_preserves_row_width_and_scroll_extent_in_a_flex_row() {
    use exact_engine_api::{Cause, ScrollMotion};
    let plan = contract::compile(
        r#"component App:
  state padded = false
  action toggle:
    padded = !padded
  view:
    row:
      list listStyle="none" width=120 height=48 box-sizing="border-box" padding-left=(padded ? "4px" : "0%") padding-right=(padded ? "8px" : "0%") overflow-y="auto":
        for i in range(4) key=i:
          view height=24
      button "Toggle" press=toggle
"#,
    )
    .unwrap();
    let mut engine = exact_core_engine::CoreEngine::new(&plan, 1, host(VIEWPORT)).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    let mut check = |engine: &mut exact_core_engine::CoreEngine, x, width| {
        let ack = received(engine, &mut scene);
        assert_eq!(engine.acknowledge(ack), Verdict::Accepted);
        let root = scene.item(scene.tables().roots[0]).unwrap();
        let list = scene.item(root.children[0]).unwrap();
        let toggle = scene.item(root.children[1]).unwrap();
        assert_eq!((list.node.width, toggle.node.x), (120., 120.));
        assert_eq!(list.children.len(), 4);
        for &id in list.children.iter() {
            let row = &scene.item(id).unwrap().node;
            assert_eq!((row.x, row.width), (x, width));
        }
        let end = Event::Scroll {
            node: list.node.node,
            motion: ScrollMotion::End,
            position: None,
        };
        assert_eq!(engine.post(end), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Accepted);
        let Cause::Event(Event::Scroll {
            position: Some(pos),
            ..
        }) = engine.turns(0).last().unwrap().cause
        else {
            panic!("missing scroll position");
        };
        assert_eq!((pos.offset, pos.maximum), (48., 48.));
        toggle.node.node
    };
    check(&mut engine, 0., 120.);
    assert_eq!(engine.resize(sample(237.)), Verdict::Accepted);
    let node = check(&mut engine, 0., 120.);
    for (x, width) in [(4., 108.), (0., 120.)] {
        assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Accepted);
        check(&mut engine, x, width);
    }
}

#[test]
fn bound_scroll_overflow_keeps_the_clip_and_horizontal_position() {
    for port in [r#"list listStyle="none""#, "scroll"] {
        for terminal in [false, true] {
            check_scroll_row(port, "", 140., terminal);
            check_scroll_row(
                port,
                "\n        view width=20 height=20 flex-shrink=0",
                160.,
                terminal,
            );
        }
    }
}

#[test]
fn bound_scroll_overflow_refuses_extents_missing_from_child_frames() {
    for extra in [" margin-right=20", ":\n        view width=300 height=10"] {
        let plan = contract::compile(&format!(
            r#"component App:
  state automatic = true
  view:
    scroll display="flex" flex-direction="row" width=100 height=40 overflow-x=(automatic ? "auto" : "scroll") overflow-y="hidden":
      view width=240 height=20 flex-shrink=0{extra}
"#
        ))
        .unwrap();
        for terminal in [false, true] {
            let error = open_row(&plan, terminal).err();
            assert!(
                error
                    .as_deref()
                    .is_some_and(|e| e.contains("style-binding.computed")),
                "{extra} {terminal} {error:?}"
            );
        }
    }
}

fn open_row(
    plan: &exact_plan::Plan,
    terminal: bool,
) -> Result<exact_core_engine::CoreEngine, String> {
    if terminal {
        exact_core_engine::CoreEngine::open_terminal(
            plan.clone(),
            1,
            host(VIEWPORT).platform,
            VIEWPORT,
            exact_core_link::terminal(),
        )
    } else {
        exact_core_engine::CoreEngine::new(plan, 1, host(VIEWPORT))
    }
}

fn check_scroll_row(port: &str, extra: &str, maximum: f64, terminal: bool) {
    use exact_engine_api::{Cause, ScrollMotion};
    let plan = contract::compile(&format!(
        r#"component App:
  state automatic = true
  state report = ""
  action moved(x: number, y: number, event: ScrollEvent):
    report = `${{x}}:${{y}}:${{event.scrollLeft}}:${{event.scrollWidth}}:${{event.clientWidth}}`
  action toggle:
    automatic = !automatic
  view:
    column:
      {port} display="flex" flex-direction="row" width=100 height=40 flex-shrink=0 class=(automatic ? A : B) scroll=moved:
        view width=240 height=20 flex-shrink=0{extra}
      button "Toggle" press=toggle
      text (automatic ? "Auto" : "Scroll")
      text report

style A:
  overflow-x="auto"
  overflow-y="hidden"

style B:
  overflow-x="scroll"
  overflow-y="hidden"
"#
    ))
    .unwrap();
    let mut engine = open_row(&plan, terminal).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    let mut toggle = None;
    for (label, motion, offset) in [
        ("Auto", ScrollMotion::End, maximum),
        ("Scroll", ScrollMotion::By(-25.), maximum - 25.),
        ("Auto", ScrollMotion::By(10.), maximum - 15.),
    ] {
        if let Some(node) = toggle {
            assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
            assert_eq!(engine.run(), Verdict::Accepted);
        }
        let ack = received(&mut engine, &mut scene);
        assert_eq!(engine.acknowledge(ack), Verdict::Accepted);
        let root = scene.item(scene.tables().roots[0]).unwrap();
        let port = root.children[0];
        let report = root.children[3];
        toggle = Some(root.children[1]);
        assert_eq!(scene.row::<Text>(root.children[2]).unwrap().1, label);
        let list = scene.item(port).unwrap();
        assert_ne!(list.node.flags & exact_scene::flag::SCROLLS, 0);
        let clip = scene.row::<exact_scene::ClipRect>(port).unwrap().0;
        assert_eq!(
            (clip.x, clip.y, clip.width, clip.height),
            (0., 0., 100., 40.)
        );
        let child = &scene.item(list.children[0]).unwrap().node;
        assert_eq!((child.width, child.height), (240., 20.));
        let last = &scene.item(*list.children.last().unwrap()).unwrap().node;
        assert_eq!(f64::from(last.x + last.width - list.node.width), maximum);
        let scroll = Event::Scroll {
            node: port,
            motion,
            position: None,
        };
        assert_eq!(engine.post(scroll), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Accepted);
        let Cause::Event(Event::Scroll {
            position: Some(pos),
            ..
        }) = engine.turns(0).last().unwrap().cause
        else {
            panic!("missing scroll position");
        };
        assert_eq!((pos.offset, pos.maximum), (offset, maximum), "{extra}");
        let ack = received(&mut engine, &mut scene);
        assert_eq!(engine.acknowledge(ack), Verdict::Accepted);
        assert_eq!(
            scene.row::<Text>(report).unwrap().1,
            format!("{offset}:0:{offset}:{}:100", maximum + 100.)
        );
    }
}

#[test]
fn bound_scroll_overflow_refuses_a_second_scroll_axis_and_cell_insets() {
    let normal = r#"component App:
  state automatic = true
  view:
    list listStyle="none" height=120:
      scroll display="flex" flex-direction="row" width=100 height=40 flex-shrink=0 overflow-x=(automatic ? "auto" : "scroll") overflow-y="hidden":
        view width=240 height=20 flex-shrink=0
"#;
    let open = |source: &str| {
        let plan = contract::compile(source).unwrap();
        let mut inputs = host(VIEWPORT);
        inputs.column = exact_kernel_style::style::metrics::Column::Ios;
        exact_core_engine::CoreEngine::new(&plan, 1, inputs)
    };
    open(normal).unwrap().open("/").unwrap();
    for invalid in [
        normal.replace("height=20", "height=80"),
        normal.replace("height=20", "height=(automatic ? 20 : 80)"),
        normal.replace(r#"listStyle="none""#, ""),
    ] {
        let error = open(&invalid).err();
        assert!(
            error
                .as_deref()
                .is_some_and(|e| e.contains("style-binding.computed")),
            "{invalid}: {error:?}"
        );
    }
}

#[test]
fn reverse_flex_needs_a_forward_scroll_container() {
    for direction in [r#""column-reverse""#, r#"(back ? "row-reverse" : "row")"#] {
        let plan = contract::compile(&format!(
            r#"component App:
  state back = false
  view:
    scroll display="flex" flex-direction={direction} width=80 height=80:
      view width=160 height=160 flex-shrink=0
"#
        ))
        .unwrap();
        let error = open_row(&plan, false).err();
        assert!(
            error
                .as_deref()
                .is_some_and(|e| e.contains("layout.reverse-scroll")),
            "{error:?}"
        );
    }
}

#[test]
fn a_reversed_scroll_update_refuses_the_turn_by_name() {
    let plan = contract::compile(
        r#"component App:
  state axis = "column"
  action toggle:
    axis = `${axis}-reverse`
  view:
    column:
      scroll display="flex" flex-direction=axis width=80 height=80:
        row flex-direction="row-reverse" height=160 flex-shrink=0:
          view width=10 height=10
      button "Toggle" press=toggle
"#,
    )
    .unwrap();
    let mut engine = open_row(&plan, false).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    let ack = received(&mut engine, &mut scene);
    assert_eq!(engine.acknowledge(ack), Verdict::Accepted);
    let node = scene.item(scene.tables().roots[0]).unwrap().children[1];
    assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::CommitRefused);
    let turn = engine.next_turn_index() - 1;
    assert_eq!(engine.refusal(turn), Some("layout.reverse-scroll"));
}

#[test]
fn either_class_can_reverse_the_scroll_port() {
    for port in ["scroll", r#"list listStyle="none""#] {
        for choice in ["back ? A : B", "back ? B : A"] {
            let plan = contract::compile(&format!(
                r#"component App:
  state back = false
  view:
    {port} display="flex" width=80 height=80 class=({choice}):
      view width=160 height=160 flex-shrink=0

style A:
  gap=2

style B:
  flex-direction="row-reverse"
"#
            ))
            .unwrap();
            let error = open_row(&plan, false).err();
            assert!(
                error
                    .as_deref()
                    .is_some_and(|e| e.contains("layout.reverse-scroll")),
                "{port} {choice} {error:?}"
            );
        }
    }
}
