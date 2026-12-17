use super::*;
use exact_engine_api::{DrawBox, DrawIdentity, DrawList};

fn canvas_frame() -> CanvasDrawing {
    CanvasDrawing {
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
    }
}

#[test]
fn seeded_canvas_reuses_the_painter_only_within_one_recorder() {
    let mut drawing = canvas_frame();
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
        update(&mut layers, &mut painter, std::slice::from_ref(&drawing)).unwrap();
        assert_eq!(layers[&(7, generation)].1.rgba[0], expected);
        drawing.revision += 1;
    }
    drawing.list.lists.clear();
    update(&mut layers, &mut painter, std::slice::from_ref(&drawing)).unwrap();
    assert!(!layers.contains_key(&(7, 2)));
    assert!(layers.contains_key(&(7, 1)));
    drawing.list.lists.push(vec![]);
    drawing.scale = f64::MAX;
    assert!(update(&mut layers, &mut painter, std::slice::from_ref(&drawing)).is_err());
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
    assert!(update(&mut layers, &mut short, std::slice::from_ref(&drawing)).is_err());
}

#[test]
fn seeded_canvas_rescale_releases_the_batch_before_allocating() {
    let mut drawings = [canvas_frame(), canvas_frame()];
    drawings[1].identity.node = 8;
    let mut layers = Backings::default();
    let device = Rc::new(());
    let mut batch = |scale: f64, expected: [u32; 2]| {
        for drawing in &mut drawings {
            drawing.scale = scale;
        }
        let mut created = 0;
        let mut painter = |[width, height]: [u32; 2]| -> Result<Render, String> {
            assert_eq!(Rc::strong_count(&device), 1 + created);
            assert_eq!([width, height], expected);
            created += 1;
            let target = device.clone();
            Ok(Box::new(move |_| {
                let _live = &target;
                Ok(api::Raster {
                    width,
                    height,
                    rgba: vec![0; (width * height * 4) as usize],
                })
            }))
        };
        update(&mut layers, &mut painter, &drawings).unwrap();
        assert_eq!(created, 2);
        layers[&(7, 1)].1.clone()
    };
    let original = batch(1., [10, 6]);
    batch(1.5, [15, 9]);
    batch(2., [20, 12]);
    assert_eq!(original.rgba.len(), 10 * 6 * 4);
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
    let layer = |targets: &[Target]| Buttons {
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

fn drawing(source: &str) -> CoreDrawing {
    drawing_plan(contract::compile(source).unwrap())
}

fn drawing_plan(plan: exact_plan::Plan) -> CoreDrawing {
    let inputs = HostInputs {
        viewport: viewport((400, 500)),
        platform: Box::new(crate::font::Measurer),
        column: exact_core_plan::StyleColumn::Neutral,
    };
    let core: CoreEngine = CoreEngine::product(plan, 1, inputs, api::desktop_links()).unwrap();
    let mut engine = CoreDrawing::new(core, DrawSession::new(1).advance(), &["chart"], 1.).unwrap();
    engine.open("/").unwrap();
    engine
}

#[test]
fn seeded_canvas_projects_only_the_visible_route() {
    let mut engine = drawing(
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
    );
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
            let node = named(&display, id);
            assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
            assert_eq!(engine.run(), Verdict::Accepted);
        }
    }
}

fn publish(
    engine: &mut CoreDrawing,
    display: &mut TerminalCompanion,
    scene: &mut exact_scene::Snapshot,
) {
    let frame = engine.take_canvas_with_display(display).unwrap().unwrap();
    scene.apply(&frame.scene).unwrap();
    assert_eq!(
        engine.acknowledge_canvas(&frame.acknowledgement),
        Verdict::Accepted
    );
}

fn named(display: &TerminalCompanion, id: &str) -> u32 {
    display
        .nodes
        .iter()
        .find_map(|(&node, meta)| (meta.id.as_deref() == Some(id)).then_some(node))
        .unwrap()
}

#[test]
fn seeded_canvas_field_events_follow_the_current_edit() {
    let mut engine = drawing(
        r#"component App:
  state trace = ""
  action record(name: string):
    trace = trace + name
  action over(inside: bool):
    trace = trace + (inside ? "+" : "-")
  view:
    column:
      input id="search" aria-label="Search" focus=record("in") blur=record("out") keydown=record
      button "Pick" id="pick" hover=over
      text trace id="trace"
      canvas surface=chart(1) width=140 height=80
"#,
    );
    let mut scene = exact_scene::Snapshot::default();
    let mut display = TerminalCompanion::default();
    publish(&mut engine, &mut display, &mut scene);
    let target = |id: &str| {
        let node = named(&display, id);
        Target {
            visit: 1,
            node,
            generation: scene.item(node).unwrap().node.generation,
        }
    };
    let field = target("search");
    let button = target("pick");
    let trace = target("trace");
    let mut edit = FieldEvents::default();
    let stale = Target {
        generation: field.generation + 1,
        ..field
    };
    for action in [
        Action::Editor(stale, 1, true),
        Action::FieldKey(field, "wrong".into()),
        Action::Editor(field, 2, true),
        Action::Editor(field, 2, true),
        Action::Editor(field, 1, true),
        Action::Editor(field, 1, false),
        Action::FieldKey(field, "A".into()),
        Action::Hover(button, true),
        Action::Hover(button, false),
        Action::Editor(field, 2, false),
        Action::FieldKey(field, "late".into()),
    ] {
        edit.apply(&mut engine, &display, action).unwrap();
    }
    publish(&mut engine, &mut display, &mut scene);
    assert_eq!(crate::paint::label(&scene, trace.node), "inA+-out");
}

#[test]
fn seeded_canvas_names_editing_keys_and_leaves_shortcuts_to_gtk() {
    use gdk::{Key as K, ModifierType as M};
    for (key, mods, name) in [
        (K::A, M::SHIFT_MASK, Some("A")),
        (K::eacute, M::empty(), Some("é")),
        (K::KP_Left, M::empty(), Some("ArrowLeft")),
        (K::BackSpace, M::empty(), Some("Backspace")),
        (K::c, M::CONTROL_MASK, None),
        (K::Left, M::ALT_MASK, None),
        (K::Shift_L, M::SHIFT_MASK, None),
    ] {
        assert_eq!(field_key(key, mods).as_deref(), name);
    }
}

#[cfg(feature = "guest-trial")]
#[test]
fn seeded_canvas_delivers_only_the_mounted_page_after_a_scheme_change() {
    let source = r#"component App:
  state dark = false
  state trace = ""
  action receive(payload):
    trace = trace + payload
  action toggle:
    dark = !dark
  view:
    column:
      button "Switch" press=toggle id="switch"
      text trace id="trace"
      canvas surface=chart(1) width=160 height=90
      Scheme(dark=dark):
        iframe id="page" src="/deck/index.html" sandbox="allow-scripts allow-same-origin" message=receive

component Scheme:
  props:
    dark: bool
  slot
  view:
    if dark:
      view color-scheme="dark":
        children
    else:
      children
"#;
    let plan = contract::compile(source).unwrap();
    let (sites, entry) = exact_core_link::reader::bundled_entry(&plan).unwrap();
    assert_eq!(sites.len(), 2);
    let entry = entry.to_owned();
    let mut engine = drawing_plan(plan);
    let mut scene = exact_scene::Snapshot::default();
    let mut display = TerminalCompanion::default();
    publish(&mut engine, &mut display, &mut scene);
    let switch = named(&display, "switch");
    let (old, first, _) = engine.webview_grant(named(&display, "page")).unwrap();
    assert_eq!(engine.post(Event::Press { node: switch }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    publish(&mut engine, &mut display, &mut scene);
    let (now, second, _) = engine.webview_grant(named(&display, "page")).unwrap();
    assert_ne!(first, second);
    for site in [first, second] {
        assert!(sites.contains(&(site as usize)));
    }
    engine
        .webview_message(1, old, first, &entry, "late")
        .unwrap();
    engine
        .webview_message(1, now, second, &entry, "ready")
        .unwrap();
    publish(&mut engine, &mut display, &mut scene);
    assert_eq!(
        crate::paint::label(&scene, named(&display, "trace")),
        "ready"
    );
}

#[test]
fn seeded_canvas_forgets_past_ticks_without_rewinding_the_board() {
    let mut engine = drawing(
        r#"component App:
  state n = 0
  action tick:
    n = n + 1
  task ticker mount:
    every(1000, tick)
  view:
    column:
      text n.toString() id="ticks"
      canvas surface=chart(1) width=160 height=90
"#,
    );
    let mut scene = exact_scene::Snapshot::default();
    let mut display = TerminalCompanion::default();
    publish(&mut engine, &mut display, &mut scene);
    let start = engine.next_turn_index();
    for _ in 0..32 {
        let arm = engine.armed_deadline().unwrap();
        assert_eq!(engine.post_deadline(arm, arm.time.at_ms), Verdict::Queued);
        run_turns(&mut engine).unwrap();
        publish(&mut engine, &mut display, &mut scene);
    }
    assert_eq!(crate::paint::label(&scene, named(&display, "ticks")), "32");
    assert!(engine.next_turn_index() >= start + 32);
    assert_eq!(engine.turns(0).len(), 1);
}

#[test]
fn seeded_canvas_requests_a_new_session_only_on_bare_reload() {
    let mut engine = drawing(
        r#"component App:
  action refresh:
    reload("preview")
  action restart:
    reload()
  view:
    column:
      button "Refresh page" press=refresh id="refresh"
      iframe id="preview" src="about:blank" partition="test" width=120 height=100
      button "Reload" press=restart id="restart"
      canvas surface=chart(1) width=160 height=90
"#,
    );
    let mut scene = exact_scene::Snapshot::default();
    let mut display = TerminalCompanion::default();
    publish(&mut engine, &mut display, &mut scene);
    assert!(!take_reload(&mut engine));
    let frame = named(&display, "refresh");
    assert_eq!(engine.post(Event::Press { node: frame }), Verdict::Queued);
    run_turns(&mut engine).unwrap();
    assert!(!take_reload(&mut engine));
    let node = named(&display, "restart");
    assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
    run_turns(&mut engine).unwrap();
    assert!(take_reload(&mut engine));
    assert!(!take_reload(&mut engine));
}

#[cfg(feature = "guest-trial")]
#[test]
fn seeded_canvas_keeps_the_document_when_a_message_follows_a_timer() {
    let engine = drawing(
        r#"component App:
  state seconds = 0
  state message = ""
  action tick:
    seconds = seconds + 1
  action receive(value):
    message = value
  task ticker mount:
    every(1000, tick)
  view:
    column:
      iframe id="page" src="/deck/index.html" sandbox="allow-scripts allow-same-origin" message=receive
      text `${seconds} ${message}` id="status"
      if seconds > 1:
        canvas surface=chart(1) width=160 height=90
"#,
    );
    let (queries, thread) = crate::live::Queries::start(PathBuf::new()).unwrap();
    let mut app: Session<Motion> = Session {
        #[cfg(all(feature = "signed-network", feature = "vulkan-canvas"))]
        probe: None,
        engine,
        queries,
        pages: Pages {
            documents: Some(reader::Documents::default()),
        },
        #[cfg(feature = "activity-queries")]
        activities: None,
        hosts: Hosts {
            projector: None,
            artwork: None,
        },
        providers: Default::default(),
        bindings: Vec::new(),
        clock: None,
        size: (400, 500),
        mail: Default::default(),
        worker: DrawCarrier::start(|| (), |_, _| unreachable!()).unwrap(),
        results: mpsc::channel().1,
        painter: Box::new(|_| unreachable!()),
        pending: Default::default(),
        retire: Default::default(),
        backings: Default::default(),
        scene: Default::default(),
        display: Default::default(),
        nav: Default::default(),
        fields: Default::default(),
        typed: Default::default(),
        scroll: Default::default(),
        pictures: Default::default(),
        ack: None,
        shown: None,
        dirty: false,
    };
    app.settle().unwrap();
    app.picture(0.).unwrap();
    let page = named(&app.display, "page");
    let (target, site, source) = app.engine.webview_grant(page).unwrap();
    let first = crate::paint::paint(&app.surface().view);
    app.hold();
    let at = app.deadline().unwrap();
    app.wake(at).unwrap();
    app.present(first, &[]).unwrap();
    app.engine
        .webview_message(1, target, site, &source, "ready")
        .unwrap();
    app.settle().unwrap();
    app.picture(at).unwrap();
    assert!(app
        .pages
        .documents()
        .unwrap()
        .packet(&app.surface(), 1, page, 300)
        .is_some());
    assert_eq!(
        crate::paint::label(&app.scene, named(&app.display, "status")),
        "1 ready"
    );
    drop(app);
    thread.join().unwrap();
}

#[cfg(feature = "vulkan-canvas")]
#[test]
#[ignore = "requires Vulkan"]
fn seeded_canvas_vulkan_keeps_pixels_and_state_only_until_reset() {
    use exact_canvas::list::{Op, Writer};
    let mut drawing = canvas_frame();
    let mut layers = Backings::default();
    let mut factory = vulkan::factory().unwrap();
    let mut draw = |node, reset, list: Writer| {
        drawing.identity.node = node;
        drawing.reset = reset;
        drawing.list.lists = vec![list.finish()];
        update(&mut layers, &mut factory, std::slice::from_ref(&drawing)).unwrap();
        let image = layers[&(node, 1)].1.clone();
        assert_eq!((image.width, image.height, image.rgba.len()), (15, 9, 540));
        image
    };
    let mut first = Writer::new();
    first.op(Op::FillColor, &[255., 0., 0., 0.5]);
    first.op(Op::FillRect, &[0., 0., 4., 6.]);
    let pixel = |x: usize, y: usize| (y * 15 + x) * 4..(y * 15 + x + 1) * 4;
    let red = draw(7, true, first);
    assert_eq!(red.rgba[pixel(5, 8)], [255, 0, 0, 128]);
    assert_eq!(red.rgba[pixel(6, 8)], [0; 4]);

    let mut second = Writer::new();
    second.op(Op::FillRect, &[0., 0., 10., 6.]);
    let black = draw(8, true, second);
    assert_eq!(black.rgba[pixel(14, 8)], [0, 0, 0, 255]);

    let mut more = Writer::new();
    more.op(Op::FillRect, &[2., 0., 8., 6.]);
    let mixed = draw(7, false, more);
    assert_eq!(mixed.rgba[pixel(2, 8)], [255, 0, 0, 128]);
    // Source-over can round before or after combining the two half-alpha layers.
    assert!(matches!(mixed.rgba[pixel(3, 8)], [255, 0, 0, 191..=192]));
    assert_eq!(mixed.rgba[pixel(14, 8)], [255, 0, 0, 128]);

    let multiply = exact_canvas::COMPOSITE
        .iter()
        .position(|&s| s == "multiply")
        .unwrap();
    let mut overlay = Writer::new();
    overlay.op(Op::Composite, &[multiply as f64]);
    overlay.op(Op::FillColor, &[0., 0., 255., 1.]);
    overlay.op(Op::FillRect, &[0., 0., 10., 6.]);
    let multiplied = draw(7, false, overlay);
    assert_eq!(multiplied.rgba[pixel(0, 0)], [0, 0, 127, 255]);

    let mut reset = Writer::new();
    reset.op(Op::FillRect, &[0., 0., 2., 6.]);
    let cleared = draw(7, true, reset);
    assert_eq!(cleared.rgba[pixel(2, 8)], [0, 0, 0, 255]);
    assert_eq!(cleared.rgba[pixel(3, 8)], [0; 4]);
    assert_eq!(red.rgba[pixel(3, 8)], [255, 0, 0, 128]);
}
