#![cfg(exact_native)]
//! End-to-end hostless CoreEngine verification for app-owned `NativeView` (`LLP 1024`):
//! - Admits a Contract plan placing a hyphenated custom element (`map-view`) declared in `app.json` `"modules"`.
//! - Projects `Kind::NativeView` and `Table::NativeViewData` (`"{tag}\0{props_json}"`) in Scene revisions.
//! - Updates `Table::NativeViewData` reactively when state-backed props change.
//! - Dispatches `NativeEvent::Load`, `NativeEvent::Message`, `NativeEvent::Submit`, and `NativeEvent::ControlChange`
//!   back into Contract actions and updates state.
//! - W1 negative control: an undeclared module tag is refused by Contract compilation.

use exact_core_engine::{CoreEngine, HostInputs};
use exact_core_plan::StyleColumn;
use exact_engine_api::{Answered, Engine, Event, Question, StyledPlatform, Verdict, Viewport};
use exact_plan::Plan;
use exact_scene::{Acknowledgement, Kind, Metrics, NativeEvent, NativeViewData, Snapshot, Target};

struct FixedMeasure;
impl StyledPlatform for FixedMeasure {
    fn measure(&self, r: &exact_scene::text::Measurement<'_>) -> Metrics {
        let text: String = r.runs.iter().map(|run| run.text.as_ref()).collect();
        Metrics::new((text.len() as f32 * 8.0).max(8.0), 20.0, 15.0)
    }
}

fn compile_app(manifest_json: &str, contract_src: &str) -> Result<Plan, String> {
    let temp = tempfile::tempdir().unwrap();
    let app = temp.path().join("app");
    std::fs::create_dir(&app).unwrap();
    std::fs::write(app.join("app.json"), manifest_json).unwrap();
    std::fs::write(app.join("app.contract"), contract_src).unwrap();
    let plan =
        contract::compile_path(&app.join("app.contract")).map_err(|errs| format!("{errs:?}"))?;
    Ok(Plan::decode(&plan.encode()).unwrap())
}

fn apply_next(engine: &mut CoreEngine, snapshot: &mut Snapshot) {
    let Some(rev) = engine.take_revision().unwrap() else {
        return;
    };
    snapshot.apply(&rev).unwrap();
    assert_eq!(
        engine.acknowledge(Acknowledgement {
            session: rev.header.session,
            generation: rev.header.generation,
            revision: rev.header.revision,
        }),
        Verdict::Accepted
    );
}

#[test]
fn native_surface_overflow_uses_the_padding_edge_even_without_contract_children() {
    let plan = compile_app(
        r#"{"name":"Panel","app":{"id":"dev.exact.panel","name":"Panel"},"modules":["clip-panel"]}"#,
        r##"component App:
  view:
    column:
      clip-panel testId="plain" width=120 height=80
      clip-panel testId="visible" width=120 height=80 overflow="visible"
      clip-panel testId="hidden" width=120 height=80 box-sizing="border-box" overflow="hidden" border-style="solid" border-width=4 border-color="#000000"
      clip-panel testId="clip" width=120 height=80 overflow="clip"
"##,
    ).unwrap();
    let mut engine = CoreEngine::new(
        plan,
        1,
        HostInputs {
            viewport: Viewport {
                width: 390.,
                height: 844.,
                font: 17.,
            },
            platform: Box::new(FixedMeasure),
            column: StyleColumn::Web,
        },
    )
    .unwrap();
    let mut snapshot = Snapshot::default();
    engine.open("/").unwrap();
    apply_next(&mut engine, &mut snapshot);
    for (name, expected) in [
        ("plain", None),
        ("visible", None),
        ("hidden", Some((4., 4., 112., 72.))),
        ("clip", Some((0., 0., 120., 80.))),
    ] {
        let Ok(Answered::Node(Some(id))) = engine.sync(Question::Find {
            test_id: name.into(),
        }) else {
            panic!("missing {name} surface");
        };
        let item = snapshot.item(id).unwrap();
        assert_eq!(item.node.kind, Kind::NativeView as u32);
        assert!(item.children.is_empty());
        let clip = snapshot
            .row::<exact_scene::ClipRect>(id)
            .map(|(r, _)| (r.x, r.y, r.width, r.height));
        assert_eq!(clip, expected, "{name}");
    }
}

#[test]
fn native_view_projects_payload_updates_props_and_dispatches_events() {
    let manifest =
        r#"{"name":"MapApp","app":{"id":"dev.exact.map","name":"MapApp"},"modules":["map-view"]}"#;
    let source = r#"component App
  state level = 10
  state loaded = 0
  state last = ""
  action onLoad
    loaded = loaded + 1
  action onMsg(payload: string)
    last = payload
  action bump
    level = level + 1
  view
    column
      map-view city="sf" level=level load=onLoad message=onMsg width=240 height=160 testId="map"
      button press=bump testId="bump"
        text "Bump"
      text `${loaded}|${last}|${level}` testId="status"
"#;
    let plan = compile_app(manifest, source).expect("plan with declared module tag compiles");
    assert!(exact_core_link::plan_uses_native_views(&plan));
    assert!(!exact_core_link::plan_uses_video(&plan));
    let admission = exact_core_link::admit(&plan).unwrap();
    assert!(admission.missing.is_empty(), "{:?}", admission.missing);

    let host = HostInputs {
        viewport: Viewport {
            width: 390.0,
            height: 844.0,
            font: 16.0,
        },
        platform: Box::new(FixedMeasure),
        column: StyleColumn::Web,
    };
    let mut engine = CoreEngine::new(plan, 1, host).unwrap();
    let mut snapshot = Snapshot::default();
    engine.open("/").unwrap();
    apply_next(&mut engine, &mut snapshot);

    let Ok(Answered::Node(Some(map_node))) = engine.sync(Question::Find {
        test_id: "map".into(),
    }) else {
        panic!("missing map node");
    };
    let item = snapshot.item(map_node).expect("map item in snapshot");
    assert_eq!(item.node.kind, Kind::NativeView as u32);
    assert_eq!(item.node.width, 240.0);
    assert_eq!(item.node.height, 160.0);
    let (_, payload) = snapshot
        .row::<NativeViewData>(map_node)
        .expect("NativeViewData side row projected");
    assert_eq!(payload, "map-view\0{\"city\":\"sf\",\"level\":\"10\"}");

    // Dispatch Load and Message native events back into Contract actions.
    let target = Target::new(snapshot.header.revision, map_node, item.node.generation);
    assert_eq!(
        engine.post(Event::Native {
            target,
            kind: NativeEvent::Load,
            request: 0,
            value: String::new(),
        }),
        Verdict::Queued
    );
    assert_eq!(engine.run(), Verdict::Accepted);
    apply_next(&mut engine, &mut snapshot);

    let target = Target::new(
        snapshot.header.revision,
        map_node,
        snapshot.item(map_node).unwrap().node.generation,
    );
    assert_eq!(
        engine.post(Event::Native {
            target,
            kind: NativeEvent::Message,
            request: 0,
            value: "pin:37.77".into(),
        }),
        Verdict::Queued
    );
    assert_eq!(engine.run(), Verdict::Accepted);
    apply_next(&mut engine, &mut snapshot);

    // Bump reactive prop -> NativeViewData payload updates cleanly in place.
    let Ok(Answered::Node(Some(bump_node))) = engine.sync(Question::Find {
        test_id: "bump".into(),
    }) else {
        panic!("missing bump button");
    };
    assert_eq!(
        engine.post(Event::Press { node: bump_node }),
        Verdict::Queued
    );
    assert_eq!(engine.run(), Verdict::Accepted);
    apply_next(&mut engine, &mut snapshot);

    let (_, updated_payload) = snapshot
        .row::<NativeViewData>(map_node)
        .expect("updated NativeViewData side row");
    assert_eq!(
        updated_payload,
        "map-view\0{\"city\":\"sf\",\"level\":\"11\"}"
    );

    let Ok(Answered::Node(Some(status_node))) = engine.sync(Question::Find {
        test_id: "status".into(),
    }) else {
        panic!("missing status node");
    };
    let (_, status_text) = snapshot
        .row::<exact_scene::Text>(status_node)
        .expect("status text");
    assert_eq!(status_text, "1|pin:37.77|11");

    // W1 negative control: undeclared custom tag fails closed at compile time.
    let undeclared = compile_app(
        r#"{"name":"MapApp","app":{"id":"dev.exact.map","name":"MapApp"}}"#,
        source,
    );
    assert!(
        undeclared.is_err(),
        "undeclared custom module tag must be refused"
    );
}

#[test]
fn captured_shown_image_load_event_dispatches_action_and_rejects_stale_generation() {
    image_result(NativeEvent::Load, "loaded");
    image_result(NativeEvent::ImageError, "error");
}

fn image_result(kind: NativeEvent, expected: &str) {
    use exact_engine_api::{ShownInput, ShownInputs};

    let manifest = r#"{"name":"ImgLoad","app":{"id":"dev.exact.imgload","name":"ImgLoad"}}"#;
    let source = r#"component App
  state status = "pending"
  action onLoaded
    status = "loaded"
  action onFailure(message: string)
    status = message
  view
    column
      image "symbol:star" load=onLoaded error=onFailure testId="pic"
      text status testId="status"
"#;
    let plan = compile_app(manifest, source).expect("image load plan compiles");
    let host = HostInputs {
        viewport: Viewport {
            width: 390.0,
            height: 844.0,
            font: 16.0,
        },
        platform: Box::new(FixedMeasure),
        column: StyleColumn::Ios,
    };
    let mut engine = CoreEngine::new(plan, 1, host).unwrap();
    let mut snapshot = Snapshot::default();
    engine.open("/").unwrap();
    apply_next(&mut engine, &mut snapshot);

    let identity = engine.shown_identity();
    let Ok(Answered::Node(Some(pic_node))) = engine.sync(Question::Find {
        test_id: "pic".into(),
    }) else {
        panic!("missing pic node");
    };
    let Ok(Answered::Node(Some(status_node))) = engine.sync(Question::Find {
        test_id: "status".into(),
    }) else {
        panic!("missing status node");
    };
    let pic_gen = snapshot
        .item(pic_node)
        .expect("pic item in snapshot")
        .node
        .generation;
    let (_, initial_text) = snapshot
        .row::<exact_scene::Text>(status_node)
        .expect("initial status text");
    assert_eq!(initial_text, "pending");

    // Stale generation must not dispatch either image handler.
    let stale_target = Target::new(snapshot.header.revision, pic_node, pic_gen.wrapping_add(1));
    let _ = engine.post_shown(
        identity,
        stale_target.revision,
        stale_target.generation,
        ShownInput::from(Event::Native {
            target: stale_target,
            kind,
            request: 0,
            value: "internal transport detail".into(),
        }),
    );
    let _ = engine.run();
    apply_next(&mut engine, &mut snapshot);
    let (_, still_pending) = snapshot
        .row::<exact_scene::Text>(status_node)
        .expect("status remains pending after stale generation");
    assert_eq!(still_pending, "pending");

    // Live target via captured post_shown dispatches the bound handler and updates state.
    let target = Target::new(snapshot.header.revision, pic_node, pic_gen);
    assert_eq!(
        engine.post_shown(
            identity,
            target.revision,
            target.generation,
            ShownInput::from(Event::Native {
                target,
                kind,
                request: 0,
                value: "internal transport detail".into(),
            }),
        ),
        Verdict::Queued
    );
    assert_eq!(engine.run(), Verdict::Accepted);
    apply_next(&mut engine, &mut snapshot);

    let (_, loaded_text) = snapshot
        .row::<exact_scene::Text>(status_node)
        .expect("updated status text");
    assert_eq!(loaded_text, expected);
}

#[test]
fn field_insets_follow_the_content_box_through_restyle() {
    let manifest = r#"{"name":"Fields","app":{"id":"org.example.fields","name":"Fields"}}"#;
    let fields = include_str!("../../../apps/apple-fields/app.contract");
    check_field_insets(compile_app(manifest, fields).unwrap());
    let area = fields.replacen("input value=", "textarea value=", 1);
    assert_ne!(fields, area);
    check_field_insets(compile_app(manifest, &area).unwrap());
}

#[test]
fn content_insets_include_borders_and_clear_in_place() {
    let manifest = r#"{"name":"Labels","app":{"id":"org.example.labels","name":"Labels"}}"#;
    let attributes = r##"testId="name" width=200 height=64 box-sizing="border-box"
        border-style="solid" border-color="#123456" border-width=(stage < 2 ? 1 : 0)
        padding-top=(stage == 0 ? 13 : stage == 1 ? 2 : 0)
        padding-right=(stage == 0 ? 13 : stage == 1 ? 6 : 0)
        padding-bottom=(stage == 0 ? 13 : stage == 1 ? 4 : 0)
        padding-left=(stage == 0 ? 13 : stage == 1 ? 18 : 0)"##
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    for control in [
        #[cfg(exact_select_control)]
        format!(
            r#"select aria-label="Size" {attributes}:
        option "Small" value="s""#
        ),
        format!(r#"text "Caption" {attributes}"#),
        format!(
            r##"text {attributes}:
        text "Caption"
        text "*" color="#cc0000""##
        ),
    ] {
        let source = format!(
            r#"component App:
  state stage = 0
  action advance:
    stage = stage + 1
  view:
    column:
      button "Next" press=advance testId="advance"
      {control}
"#
        );
        check_field_insets(compile_app(manifest, &source).unwrap());
    }
}

fn check_field_insets(plan: Plan) {
    let host = HostInputs {
        viewport: Viewport {
            width: 390.,
            height: 844.,
            font: 16.,
        },
        platform: Box::new(FixedMeasure),
        column: StyleColumn::Ios,
    };
    let mut engine = CoreEngine::new(plan, 1, host).unwrap();
    let mut snapshot = Snapshot::default();
    engine.open("/").unwrap();
    apply_next(&mut engine, &mut snapshot);
    let mut find = |name: &str| match engine
        .sync(Question::Find {
            test_id: name.into(),
        })
        .unwrap()
    {
        Answered::Node(Some(id)) => id,
        _ => panic!("missing {name}"),
    };
    let field = find("name");
    let advance = find("advance");
    for (i, expected) in [Some([14.; 4]), Some([3., 7., 5., 19.]), None]
        .into_iter()
        .enumerate()
    {
        if i != 0 {
            assert_eq!(engine.post(Event::Press { node: advance }), Verdict::Queued);
            assert_eq!(engine.run(), Verdict::Accepted);
            apply_next(&mut engine, &mut snapshot);
        }
        let row = snapshot.row::<exact_scene::FieldInsets>(field);
        assert_eq!(
            row.map(|(r, _)| [r.top, r.right, r.bottom, r.left]),
            expected
        );
    }
}

#[test]
fn completed_field_value_dispatches_change_once_without_repeating_input() {
    use exact_engine_api::ShownInput;
    use exact_scene::{Observation, Observed, Phase};
    let source = r#"component App:
  state edits = 0
  state changes = 0
  state last = ""
  action edit(value: string):
    edits = edits + 1
  action finish(value: string):
    last = value
    changes = changes + 1
  view:
    column:
      input aria-label="Editor" input=edit change=finish testId="editor"
      text `${edits}|${changes}|${last}` testId="status"
"#;
    let plan = contract::compile(source).unwrap();
    let host = HostInputs {
        viewport: exact_engine_api::DEFAULT_VIEWPORT,
        platform: Box::new(FixedMeasure),
        column: StyleColumn::Web,
    };
    let mut engine = CoreEngine::new(plan, 1, host).unwrap();
    engine.install_field_policy();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    apply_next(&mut engine, &mut scene);
    let mut find = |id: &str| {
        let Ok(Answered::Node(Some(node))) = engine.sync(Question::Find { test_id: id.into() })
        else {
            panic!("missing {id}")
        };
        node
    };
    let node = find("editor");
    let status = find("status");
    for (phase, start, settled, expected) in [
        (Phase::Changed, "", "café", "1|0|"),
        (Phase::Completed, "tea", "café", "1|1|café"),
        (Phase::Completed, "café", "café", "1|1|café"),
        (Phase::Completed, "café", "", "1|2|"),
    ] {
        let record = Observation {
            session: scene.header.session,
            generation: scene.header.generation,
            revision: scene.header.revision,
            node,
            node_generation: scene.item(node).unwrap().node.generation,
            interaction: 1,
            kind: Observed::Value as u32,
            phase: phase as u32,
            value_offset: start.len() as u32,
            value_count: settled.len() as u32,
        };
        let value = [start.as_bytes(), settled.as_bytes()].concat();
        assert_eq!(
            engine.post_observation(ShownInput::observation(record, value, false)),
            Verdict::Queued
        );
        assert_eq!(engine.run(), Verdict::Accepted);
        apply_next(&mut engine, &mut scene);
        assert_eq!(scene.row::<exact_scene::Text>(status).unwrap().1, expected);
    }
    // A malformed starting value and an unclaimed suffix both leave the field alone.
    for value in [vec![0xff, b'x'], b"axy".to_vec()] {
        let record = Observation {
            session: scene.header.session,
            generation: scene.header.generation,
            revision: scene.header.revision,
            node,
            node_generation: scene.item(node).unwrap().node.generation,
            interaction: 2,
            kind: Observed::Value as u32,
            phase: Phase::Completed as u32,
            value_offset: 1,
            value_count: 1,
        };
        assert_eq!(
            engine.post_observation(ShownInput::observation(record, value, false)),
            Verdict::Queued
        );
        assert_eq!(engine.run(), Verdict::Dropped);
        apply_next(&mut engine, &mut scene);
        assert_eq!(scene.row::<exact_scene::Text>(status).unwrap().1, "1|2|");
    }
}

#[test]
fn scale_origin_tracks_the_mounted_border_box() {
    let plan = contract::compile(r#"component App:
  state wide = false
  action resize:
    wide = !wide
  view:
    column:
      button "Resize" press=resize testId="resize"
      view testId="panel" width=(wide ? 240 : 180) height=100 scale=0.5 transform-origin="left center" transition="scale 200ms ease-in"
      view testId="badge" width=120 height=80 scale=1.25 transform-origin="75% 10px"
      view testId="default" width=120 height=80 scale=1.25
"#).unwrap();
    let host = HostInputs {
        viewport: Viewport {
            width: 390.,
            height: 844.,
            font: 16.,
        },
        platform: Box::new(FixedMeasure),
        column: StyleColumn::Ios,
    };
    let mut engine = CoreEngine::new(plan, 1, host).unwrap();
    let mut snapshot = Snapshot::default();
    engine.open("/").unwrap();
    apply_next(&mut engine, &mut snapshot);
    let mut find = |name: &str| match engine
        .sync(Question::Find {
            test_id: name.into(),
        })
        .unwrap()
    {
        Answered::Node(Some(id)) => id,
        _ => panic!("missing {name}"),
    };
    let resize = find("resize");
    let panel = find("panel");
    let badge = find("badge");
    let centered = find("default");
    let row = |s: &Snapshot, id| s.row::<exact_scene::Transform>(id).unwrap().0;
    let initial = row(&snapshot, panel);
    assert_eq!((initial.tx, initial.ty, initial.scale), (-45., 0., 0.5));
    assert_eq!(initial.transitions, 1 | 32);
    assert_eq!(initial.scale_timing.duration, 0.2);
    assert_eq!(initial.scale_timing.curve, 2);
    let corner = row(&snapshot, badge);
    assert_eq!((corner.tx, corner.ty), (-7.5, 7.5));
    let middle = row(&snapshot, centered);
    assert_eq!((middle.tx, middle.ty), (0., 0.));
    assert_eq!(engine.post(Event::Press { node: resize }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    apply_next(&mut engine, &mut snapshot);
    assert_eq!(row(&snapshot, panel).tx, -60.);
}

#[test]
fn transition_gates_keep_the_current_pose_for_release() {
    let plan = contract::compile(r#"style Fade:
  transition="opacity 125ms linear"
  -exact-layout-transition="250ms ease"

component App:
  state dragging = false
  action move(dx: number, dy: number):
    dragging = dx != 0 || dy != 0
  action toggle:
    dragging = !dragging
  view:
    column:
      button "Toggle" testId="trigger" press=toggle
      view testId="optional" width=(dragging ? 40 : 60) height=12 opacity=(dragging ? 0.5 : 1) style=[dragging ? Fade : none]
      view testId="panel" pan=move width=(dragging ? 220 : 100) height=80 opacity=(dragging ? 0.7 : 1) translate=(dragging ? "31px 0px" : "100px 0px") transition=(dragging ? "none" : "translate 220ms ease-out, rotate 250ms linear, opacity 100ms linear, background-color 350ms ease") -exact-layout-transition=(dragging ? "none" : "300ms ease-in")
      for name in ["badge", "peer"] key=name:
        view testId=name width=12 height=12 scale=(dragging ? 1.2 : 1)
          transition=(dragging == (name == "badge") ? "scale 450ms ease-in" : "none")
          -exact-layout-transition=(dragging ? "none" : "180ms ease")
"#).unwrap();
    let host = HostInputs {
        column: StyleColumn::Ios,
        platform: Box::new(FixedMeasure),
        viewport: Viewport {
            width: 390.,
            height: 844.,
            font: 16.,
        },
    };
    let mut engine = CoreEngine::new(plan, 1, host).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    apply_next(&mut engine, &mut scene);
    let mut find = |name: &str| match engine
        .sync(Question::Find {
            test_id: name.into(),
        })
        .unwrap()
    {
        Answered::Node(Some(id)) => id,
        _ => panic!("missing {name}"),
    };
    let trigger = find("trigger");
    let panel = find("panel");
    let badge = find("badge");
    let peer = find("peer");
    let optional = find("optional");
    for drag in [false, true, false] {
        let fade = scene.row::<exact_scene::Transform>(optional).unwrap().0;
        assert_eq!(fade.opacity_timing.duration, if drag { 0.125 } else { 0. });
        assert_eq!(fade.layout_timing.duration, if drag { 0.25 } else { 0. });
        let row = scene.row::<exact_scene::Transform>(panel).unwrap().0;
        let scale = scene.row::<exact_scene::Transform>(badge).unwrap().0;
        assert_eq!(row.transitions, 2 | 4 | 16 | 64 | 128);
        assert_eq!(row.rotate_timing.duration, if drag { 0. } else { 0.25 });
        assert_eq!(row.background_timing.duration, if drag { 0. } else { 0.35 });
        assert_eq!(row.touch_action, 4);
        assert_eq!(row.tx, if drag { 31. } else { 100. });
        assert_eq!(row.translate_timing.duration, if drag { 0. } else { 0.22 });
        assert_eq!(row.opacity_timing.duration, if drag { 0. } else { 0.1 });
        assert_eq!(row.opacity_timing.curve, if drag { u32::MAX } else { 0 });
        assert_eq!(row.background_timing.curve, if drag { u32::MAX } else { 1 });
        assert_eq!(row.layout_timing.duration, if drag { 0. } else { 0.3 });
        let other = scene.row::<exact_scene::Transform>(peer).unwrap().0;
        assert_eq!(scale.scale_timing.duration, if drag { 0.45 } else { 0. });
        assert_eq!(other.scale_timing.duration, if drag { 0. } else { 0.45 });
        assert_eq!(scale.layout_timing.duration, if drag { 0. } else { 0.18 });
        assert_eq!(other.layout_timing, scale.layout_timing);
        assert_eq!(engine.post(Event::Press { node: trigger }), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Accepted);
        apply_next(&mut engine, &mut scene);
    }
}

#[test]
fn layout_transition_publishes_the_duration_its_state_selects() {
    let plan = contract::compile(r#"component App:
  state ms = 0
  action step:
    ms = ms >= 400 ? 0 : ms + 100
  view:
    column:
      button "Step" testId="step" press=step
      view testId="panel" width=(100 + ms) height=80 -exact-layout-transition=(ms > 0 ? (ms <= 100 ? "100ms ease-out" : ms <= 200 ? "200ms ease-out" : "400ms ease-out") : "none")
"#).unwrap();
    let host = HostInputs {
        column: StyleColumn::Ios,
        platform: Box::new(FixedMeasure),
        viewport: Viewport {
            width: 390.,
            height: 844.,
            font: 16.,
        },
    };
    let mut engine = CoreEngine::new(plan, 1, host).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    apply_next(&mut engine, &mut scene);
    let mut find = |name: &str| match engine
        .sync(Question::Find {
            test_id: name.into(),
        })
        .unwrap()
    {
        Answered::Node(Some(id)) => id,
        _ => panic!("missing {name}"),
    };
    let (step, panel) = (find("step"), find("panel"));
    for duration in [0., 0.1, 0.2, 0.4, 0.4, 0.] {
        let row = scene.row::<exact_scene::Transform>(panel).unwrap().0;
        assert_eq!(row.transitions, 16);
        assert_eq!(row.layout_timing.duration, duration);
        assert_eq!(row.layout_timing.curve, if duration == 0. { 0 } else { 3 });
        assert_eq!(engine.post(Event::Press { node: step }), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Accepted);
        apply_next(&mut engine, &mut scene);
    }
}

#[test]
fn native_view_callbacks_keep_field_submit_and_refused_revisions_separate() {
    use exact_engine_api::{ShownInput, ShownInputs};
    let manifest =
        r#"{"name":"MapApp","app":{"id":"dev.exact.map","name":"MapApp"},"modules":["map-view"]}"#;
    let source = r#"component App:
  state log = ""
  action fieldSubmit:
    log = "field"
  action loaded:
    log = log + "L"
  action message(value: string):
    log = log + value
  action viewSubmit:
    log = log + "S"
  view:
    column:
      input aria-label="Search" submit=fieldSubmit testId="field"
      map-view load=loaded message=message submit=viewSubmit width=240 height=160 testId="map"
      text log testId="log"
"#;
    for captured in [false, true] {
        let plan = compile_app(manifest, source).unwrap();
        let host = HostInputs {
            viewport: exact_engine_api::DEFAULT_VIEWPORT,
            platform: Box::new(FixedMeasure),
            column: StyleColumn::Web,
        };
        let mut engine = CoreEngine::new(plan, 1, host).unwrap();
        let identity = captured.then(|| engine.shown_identity());
        let mut scene = Snapshot::default();
        engine.open("/").unwrap();
        apply_next(&mut engine, &mut scene);
        let mut find = |id: &str| {
            let Ok(Answered::Node(Some(node))) = engine.sync(Question::Find { test_id: id.into() })
            else {
                panic!("missing {id}")
            };
            node
        };
        let field = find("field");
        let map = find("map");
        let log = find("log");
        let target = |scene: &Snapshot, node| {
            Target::new(
                scene.header.revision,
                node,
                scene.item(node).unwrap().node.generation,
            )
        };
        let send = |engine: &mut CoreEngine, target: Target, kind| {
            let event = Event::Native {
                target,
                kind,
                request: 0,
                value: "M".into(),
            };
            let post = match identity {
                Some(identity) => engine.post_shown(
                    identity,
                    target.revision,
                    target.generation,
                    ShownInput::from(event),
                ),
                None => engine.post(event),
            };
            assert_eq!(post, Verdict::Queued);
            engine.run()
        };
        // A Return from the input belongs to Event::Submit and requires a
        // field receiver. These callbacks belong to the app-owned view.
        let callbacks = [NativeEvent::Load, NativeEvent::Message, NativeEvent::Submit];
        for kind in callbacks {
            assert_eq!(
                send(&mut engine, target(&scene, field), kind),
                Verdict::Dropped
            );
            assert_eq!(
                send(&mut engine, target(&scene, map), kind),
                Verdict::Accepted
            );
            apply_next(&mut engine, &mut scene);
        }
        assert_eq!(scene.row::<exact_scene::Text>(log).unwrap().1, "LMS");
        if !captured {
            continue;
        }
        // A refused frame can leave the same view mounted through recovery.
        let mut refused = target(&scene, map);
        assert_eq!(
            send(&mut engine, refused, NativeEvent::Submit),
            Verdict::Accepted
        );
        let frame = engine.take_revision().unwrap().unwrap();
        refused.revision = frame.header.revision;
        assert_eq!(
            engine.refuse(Acknowledgement {
                session: frame.header.session,
                generation: frame.header.generation,
                revision: refused.revision,
            }),
            Verdict::Accepted
        );
        apply_next(&mut engine, &mut scene);
        assert_eq!(target(&scene, map).generation, refused.generation);
        for kind in callbacks.into_iter().chain([
            NativeEvent::Activate,
            NativeEvent::Focus,
            NativeEvent::ControlChange,
        ]) {
            assert_eq!(
                send(&mut engine, refused, kind),
                Verdict::Dropped,
                "{kind:?}"
            );
        }
        assert_eq!(
            send(&mut engine, target(&scene, map), NativeEvent::Submit),
            Verdict::Accepted
        );
    }
}

#[test]
fn linear_background_keeps_the_alpha_ramp_and_removes_it_on_none() {
    let plan = contract::compile(r#"component App:
  state enabled = true
  action toggle:
    enabled = !enabled
  view:
    column:
      button "Toggle" testId="trigger" press=toggle
      view testId="panel" width=240 height=120 background-image=(enabled ? "linear-gradient(to top, rgba(0,0,0,0.8) 0%, transparent 50%)" : "none")
"#).unwrap();
    let host = HostInputs {
        column: StyleColumn::Ios,
        platform: Box::new(FixedMeasure),
        viewport: Viewport {
            width: 390.,
            height: 844.,
            font: 16.,
        },
    };
    let mut engine = CoreEngine::new(plan, 1, host).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    apply_next(&mut engine, &mut scene);
    let mut find = |name: &str| match engine
        .sync(Question::Find {
            test_id: name.into(),
        })
        .unwrap()
    {
        Answered::Node(Some(id)) => id,
        _ => panic!("missing {name}"),
    };
    let trigger = find("trigger");
    let panel = find("panel");
    for enabled in [true, false, true] {
        let row = scene.row::<exact_scene::LinearGradient>(panel);
        assert_eq!(row.is_some(), enabled);
        if let Some((line, _)) = row {
            assert_eq!(
                [line.start_x, line.start_y, line.end_x, line.end_y],
                [0.5, 1., 0.5, 0.]
            );
            assert_eq!(line.light.count, 3);
            assert_eq!(
                line.light.stops[..3],
                [(0., 204), (0.5, 0), (1., 0)].map(|(at, c)| exact_scene::GradientStop::new(at, c))
            );
            assert_eq!(line.light, line.dark);
        }
        assert_eq!(engine.post(Event::Press { node: trigger }), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Accepted);
        apply_next(&mut engine, &mut scene);
    }
}

#[test]
fn selectable_paragraph_survives_a_text_update_without_affecting_other_labels() {
    let plan = contract::compile(
        r#"component App:
  state enabled = true
  action toggle:
    enabled = !enabled
  view:
    column:
      button "Toggle" testId="trigger" press=toggle
      text (enabled ? "One mountain" : "Two lakes") testId="reader" user-select="text"
      text "Title" testId="label" user-select="none"
"#,
    )
    .unwrap();
    let host = HostInputs {
        column: StyleColumn::Ios,
        platform: Box::new(FixedMeasure),
        viewport: Viewport {
            width: 390.,
            height: 844.,
            font: 16.,
        },
    };
    let mut engine = CoreEngine::new(plan, 1, host).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    apply_next(&mut engine, &mut scene);
    let mut find = |name: &str| match engine
        .sync(Question::Find {
            test_id: name.into(),
        })
        .unwrap()
    {
        Answered::Node(Some(id)) => id,
        _ => panic!("missing {name}"),
    };
    let trigger = find("trigger");

    let reader = find("reader");
    let label = find("label");
    for expected in ["One mountain", "Two lakes", "One mountain"] {
        let (row, value) = scene.row::<exact_scene::Text>(reader).unwrap();
        assert_eq!(value, expected);
        assert_eq!(row.selectable, 1);
        assert_eq!(
            scene.row::<exact_scene::Text>(label).unwrap().0.selectable,
            0
        );
        assert_eq!(engine.post(Event::Press { node: trigger }), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Accepted);
        apply_next(&mut engine, &mut scene);
    }
}

#[test]
fn native_view_uses_reported_size_only_on_the_current_mount_and_auto_axes() {
    use exact_engine_api::{ShownInput, ShownInputs};
    let plan = compile_app(
        r#"{"name":"Panel","app":{"id":"dev.exact.panel","name":"Panel"},"modules":["native-toggle"]}"#,
        r#"component App:
  view:
    column align-items="flex-start":
      native-toggle testId="toggle"
      native-toggle testId="fixed" width=82 height=38
      native-toggle testId="wide" inert=true width=122
      text "Other" testId="label"
"#,
    ).unwrap();
    let mut engine = CoreEngine::new(
        plan,
        1,
        HostInputs {
            viewport: exact_engine_api::DEFAULT_VIEWPORT,
            platform: Box::new(FixedMeasure),
            column: StyleColumn::Web,
        },
    )
    .unwrap();
    let mut scene = Snapshot::default();
    engine.open("/").unwrap();
    apply_next(&mut engine, &mut scene);
    let identity = engine.shown_identity();
    let mut find = |id: &str| {
        let Ok(Answered::Node(Some(node))) = engine.sync(Question::Find { test_id: id.into() })
        else {
            panic!("missing {id}")
        };
        node
    };
    let toggle = find("toggle");
    let fixed = find("fixed");
    let wide = find("wide");
    let label = find("label");
    let target = |scene: &Snapshot, node| {
        Target::new(
            scene.header.revision,
            node,
            scene.item(node).unwrap().node.generation,
        )
    };
    let size = |scene: &Snapshot, node| {
        let n = &scene.item(node).unwrap().node;
        (n.width, n.height)
    };
    let send = |engine: &mut CoreEngine, target: Target, request, value: &str| {
        let post = engine.post_shown(
            identity,
            target.revision,
            target.generation,
            ShownInput::from(Event::Native {
                target,
                kind: NativeEvent::IntrinsicSize,
                request,
                value: value.into(),
            }),
        );
        if post == Verdict::Queued {
            engine.run()
        } else {
            post
        }
    };
    let initial = target(&scene, toggle);
    assert_eq!(size(&scene, toggle), (0., 0.));
    assert_eq!(send(&mut engine, initial, 0, "61,28"), Verdict::Accepted);
    apply_next(&mut engine, &mut scene);
    assert_eq!(size(&scene, toggle), (61., 28.));
    assert_eq!(send(&mut engine, initial, 0, "90,30"), Verdict::Dropped);
    let mut stale = target(&scene, toggle);
    stale.generation += 1;
    assert_eq!(send(&mut engine, stale, 0, "90,30"), Verdict::Dropped);
    assert_eq!(
        send(&mut engine, target(&scene, label), 0, "90,30"),
        Verdict::Dropped
    );
    for malformed in [
        "",
        "61",
        "61,28,1",
        "NaN,28",
        "61,inf",
        "-1,2",
        "0,28",
        "61,0",
        &"7".repeat(65),
    ] {
        assert_eq!(
            send(&mut engine, target(&scene, toggle), 0, malformed),
            Verdict::AppRefused,
            "{malformed}"
        );
    }
    assert_eq!(
        send(&mut engine, target(&scene, toggle), 1, "61,28"),
        Verdict::AppRefused
    );
    apply_next(&mut engine, &mut scene);
    assert_eq!(size(&scene, toggle), (61., 28.));
    for (node, value, expected) in [
        (fixed, "61,28", (82., 38.)),
        (wide, "61,28", (122., 56.)),
        (toggle, "71.5,32.25", (71.5, 32.25)),
        (toggle, "0,0", (0., 0.)),
    ] {
        assert_eq!(
            send(&mut engine, target(&scene, node), 0, value),
            Verdict::Accepted
        );
        apply_next(&mut engine, &mut scene);
        assert_eq!(size(&scene, node), expected);
    }
}

#[test]
fn date_picker_publishes_iso_dates_and_delivers_both_events() {
    check_picker(
        "date",
        Kind::Date,
        "2024-02-29",
        "2024-01-01",
        "2024-12-31",
        (19723., 20088.),
        "2024-03-10",
    );
}

#[test]
fn time_picker_publishes_clock_minutes_and_delivers_both_events() {
    check_picker(
        "time",
        Kind::Time,
        "12:30",
        "00:00",
        "23:59",
        (0., 1439.),
        "00:01",
    );
}

fn check_picker(
    control: &str,
    kind: Kind,
    initial: &str,
    min: &str,
    max: &str,
    limits: (f32, f32),
    changed: &str,
) {
    use exact_engine_api::{ShownInput, ShownInputs};
    let plan = contract::compile(&format!(r#"component App:
  state day = "{initial}"
  state log = ""
  action edit(v: string):
    day = v
    log = "input " + v
  action commit(v: string):
    log = log + " change " + v
  view:
    column:
      input type="{control}" value=day min="{min}" max="{max}" input=edit change=commit aria-label="Sample date" testId="day"
      text log testId="log"
"#)).unwrap();
    let mut engine = CoreEngine::new(
        plan,
        1,
        HostInputs {
            viewport: exact_engine_api::DEFAULT_VIEWPORT,
            platform: Box::new(FixedMeasure),
            column: StyleColumn::Ios,
        },
    )
    .unwrap();
    let identity = engine.shown_identity();
    let mut scene = Snapshot::default();
    engine.open("/").unwrap();
    apply_next(&mut engine, &mut scene);
    let mut find = |name: &str| {
        let Ok(Answered::Node(Some(id))) = engine.sync(Question::Find {
            test_id: name.into(),
        }) else {
            panic!("missing {name}")
        };
        id
    };
    let day = find("day");
    let log = find("log");
    let node = scene.item(day).unwrap().node;
    assert_eq!(node.kind, kind as u32);
    assert_eq!(
        scene.row::<exact_scene::Text>(day).map(|r| r.1.as_str()),
        Some(initial)
    );
    let bounds = scene.row::<exact_scene::FormControl>(day).unwrap().0;
    assert_eq!(
        (bounds.flags, bounds.min, bounds.max),
        (24, limits.0, limits.1)
    );
    let target = Target::new(scene.header.revision, day, node.generation);
    assert!(scene.accepts_target(&target));
    assert_eq!(scene.name(day).as_deref(), Some("Sample date"));
    for kind in [NativeEvent::ControlInput, NativeEvent::ControlChange] {
        let event = Event::Native {
            target,
            kind,
            value: changed.into(),
            request: 0,
        };
        assert_eq!(
            engine.post_shown(
                identity,
                target.revision,
                target.generation,
                ShownInput::from(event)
            ),
            Verdict::Queued
        );
    }
    for _ in 0..2 {
        assert_eq!(engine.run(), Verdict::Accepted);
        apply_next(&mut engine, &mut scene);
    }
    assert_eq!(scene.row::<exact_scene::Text>(day).unwrap().1, changed);
    assert_eq!(
        scene.row::<exact_scene::Text>(log).unwrap().1,
        format!("input {changed} change {changed}")
    );
}

#[test]
fn file_picker_publishes_filters_and_preserves_order_across_both_events() {
    use exact_engine_api::{ShownInput, ShownInputs};
    let plan=contract::compile(r#"component App:
  state log = ""
  action preview(files: Picked[]):
    log = files.map(f => f.name).join(",")
  action picked(files: Picked[]):
    log = log + " " + files.map(f => f.path + " " + f.type + " " + f.size.toString()).join(",")
  view:
    column:
      input type="file" accept="image/*" multiple input=preview change=picked aria-label="Choose Photos" testId="files"
      text log testId="log"
"#).unwrap();
    let mut engine = CoreEngine::new(
        plan,
        1,
        HostInputs {
            viewport: exact_engine_api::DEFAULT_VIEWPORT,
            platform: Box::new(FixedMeasure),
            column: StyleColumn::Ios,
        },
    )
    .unwrap();
    let identity = engine.shown_identity();
    let mut scene = Snapshot::default();
    engine.open("/").unwrap();
    apply_next(&mut engine, &mut scene);
    let mut find = |name: &str| {
        let Ok(Answered::Node(Some(id))) = engine.sync(Question::Find {
            test_id: name.into(),
        }) else {
            panic!("missing {name}")
        };
        id
    };
    let file = find("files");
    let log = find("log");
    let node = scene.item(file).unwrap().node;

    assert_eq!(node.kind, Kind::File as u32);
    assert_eq!(scene.row::<exact_scene::Text>(file).unwrap().1, "image/*");
    assert_eq!(
        scene.row::<exact_scene::FormControl>(file).unwrap().0.flags,
        32
    );
    let target = Target::new(scene.header.revision, file, node.generation);
    let wire = [
        "app:/tmp/picked/a/0",
        "one.png",
        "image/png",
        "15",
        "app:/tmp/picked/a/1",
        "two.jpg",
        "image/jpeg",
        "24",
    ]
    .join("\0");
    for kind in [NativeEvent::ControlInput, NativeEvent::ControlChange] {
        let event = Event::Native {
            target,
            kind,
            value: wire.clone(),
            request: 0,
        };
        assert_eq!(
            engine.post_shown(
                identity,
                target.revision,
                target.generation,
                ShownInput::from(event)
            ),
            Verdict::Queued
        );
    }
    for _ in 0..2 {
        assert_eq!(engine.run(), Verdict::Accepted);
        apply_next(&mut engine, &mut scene);
    }
    assert_eq!(
        scene.row::<exact_scene::Text>(log).unwrap().1,
        "one.png,two.jpg app:/tmp/picked/a/0 image/png 15,app:/tmp/picked/a/1 image/jpeg 24"
    );
}

#[cfg(exact_vectors)]
#[test]
fn bound_svg_path_changes_on_a_retained_node_and_clears_bad_data() {
    use base64::Engine as _;
    let plan = contract::compile(
        r#"component App:
  state d = "M0 0 L3 4"
  state r = 4
  action update():
    r = r + 1
    d = (d == "M0 0 L3 4" ? "M0 0 L7 8" : "M0 0 L3 4 Q")
  view:
    column:
      svg width=40 height=40 viewBox="0 0 100 100":
        path d=d fill="gray" testId="line"
        circle cx=20 cy=20 r=r stroke="gray" stroke-width=(r + 2) stroke-opacity=(r == 4 ? 0.4 : 1) testId="point"
      button "Change" press=update testId="bump"
"#,
    )
    .unwrap();
    let host = HostInputs {
        viewport: Viewport {
            width: 390.0,
            height: 844.0,
            font: 16.0,
        },
        platform: Box::new(FixedMeasure),
        column: StyleColumn::Web,
    };
    let mut engine = CoreEngine::new(plan, 1, host).unwrap();
    let mut snapshot = Snapshot::default();
    engine.open("/").unwrap();

    apply_next(&mut engine, &mut snapshot);
    let Ok(Answered::Node(Some(line))) = engine.sync(Question::Find {
        test_id: "line".into(),
    }) else {
        panic!("no line")
    };
    let Ok(Answered::Node(Some(button))) = engine.sync(Question::Find {
        test_id: "bump".into(),
    }) else {
        panic!("no button")
    };
    let Ok(Answered::Node(Some(point))) = engine.sync(Question::Find {
        test_id: "point".into(),
    }) else {
        panic!("no point")
    };
    for (i, d) in ["M0 0 L3 4", "M0 0 L7 8", ""].iter().enumerate() {
        if i != 0 {
            assert_eq!(engine.post(Event::Press { node: button }), Verdict::Queued);
            assert_eq!(engine.run(), Verdict::Accepted);
            apply_next(&mut engine, &mut snapshot);
        }
        let (_, payload) = snapshot
            .row::<exact_scene::VectorPaint>(line)
            .expect("path");
        let (circle, _) = snapshot
            .row::<exact_scene::VectorPaint>(point)
            .expect("point");
        assert_eq!(circle.radius, 4. + i as f32);
        assert_eq!(circle.stroke_width, 6. + i as f32);
        assert_eq!(circle.stroke_opacity, if i == 0 { 0.4 } else { 1. });
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(payload)
            .unwrap();
        assert_eq!(
            bytes,
            exact_vector::lower::path_wire(d).unwrap_or_default(),
            "{i}"
        );
    }
}

const VOICE: &str = include_str!("fixtures/voice/app.contract");

#[test]
fn transition_through_a_derive() {
    check_voice(VOICE, &["voice"]);
}

#[test]
fn transition_inline() {
    let source = VOICE.replace(
        "transition=motion",
        r#"transition=(pressed ? "opacity 110ms linear" : "opacity 500ms ease-out")"#,
    );
    check_voice(&source, &["voice"]);
}

#[test]
fn transition_through_two_styles() {
    let styles = r#"style Active:
  transition="opacity 110ms linear"
style Rest:
  transition="opacity 500ms ease-out"

"#;
    let source = VOICE.replace("transition=motion", "class=(pressed ? Active : Rest)");
    check_voice(&format!("{styles}{source}"), &["voice"]);
}

#[test]
fn transition_per_keyed_row() {
    check_voice(
        r#"component App:
  state pressed = false
  action toggle:
    pressed = !pressed
  view:
    column:
      for name in ["voice", "peer"] key=name:
        button "Voice" testId=name press=toggle opacity=(pressed ? 0.5 : 1)
          transition=(pressed == (name == "voice") ? "opacity 110ms linear" : "opacity 500ms ease-out")
"#,
        &["voice", "peer"],
    );
}

#[test]
fn transition_tracks_reduce_motion_without_changing_the_target() {
    let source = VOICE
        .replace("component App:", "type Media = { prefersReducedMotion: bool }\ncomponent App:\n  resource media = exactViewport() as shape Media")
        .replace("motion = ", r#"motion = media.prefersReducedMotion ? "none" : "#);
    let (mut engine, mut scene, nodes) = mount_voice(&source, &["voice"]);
    let node = nodes[0];
    let mut sample = engine.viewport_sample();
    for (preference, opacity, duration, curve) in [
        (Some(1), 1., 0., u32::MAX),
        (None, 0.5, 0., u32::MAX),
        (Some(0), 0.5, 0.11, 0),
        (None, 1., 0.5, 3),
    ] {
        if let Some(bits) = preference {
            sample.preferences = bits;
            assert_eq!(engine.resize_with_sample(sample), Verdict::Accepted);
        } else {
            assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
            assert_eq!(engine.run(), Verdict::Accepted);
        }
        apply_next(&mut engine, &mut scene);
        let target = scene
            .row::<exact_scene::Effect>(node)
            .map_or(1., |e| e.0.opacity);
        assert_eq!(target, opacity);
        let row = scene.row::<exact_scene::Transform>(node).unwrap().0;
        assert_eq!(row.transitions, 2);
        let t = row.opacity_timing;
        assert_eq!((t.duration, t.curve), (duration, curve));
    }
}

fn mount_voice(source: &str, names: &[&str]) -> (CoreEngine, Snapshot, Vec<u32>) {
    let plan =
        contract::compile(&source.replace(r#""Voice" press"#, r#""Voice" testId="voice" press"#))
            .unwrap();
    mount(plan, names)
}

fn mount(plan: Plan, names: &[&str]) -> (CoreEngine, Snapshot, Vec<u32>) {
    let host = HostInputs {
        column: StyleColumn::Ios,
        platform: Box::new(FixedMeasure),
        viewport: Viewport {
            width: 390.,
            height: 844.,
            font: 16.,
        },
    };
    let mut engine = CoreEngine::new(plan, 1, host).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    apply_next(&mut engine, &mut scene);
    let nodes: Vec<_> = names
        .iter()
        .map(|&name| {
            match engine
                .sync(Question::Find {
                    test_id: name.into(),
                })
                .unwrap()
            {
                Answered::Node(Some(id)) => id,
                _ => panic!("missing {name}"),
            }
        })
        .collect();
    (engine, scene, nodes)
}

fn check_voice(source: &str, names: &[&str]) {
    let (mut engine, mut scene, nodes) = mount_voice(source, names);
    for pressed in [false, true, false] {
        for (i, &node) in nodes.iter().enumerate() {
            let row = scene.row::<exact_scene::Transform>(node).unwrap().0;
            let opacity = scene
                .row::<exact_scene::Effect>(node)
                .map_or(1., |e| e.0.opacity);
            assert_eq!(opacity, if pressed { 0.5 } else { 1. });
            assert_eq!(row.transitions, 2);
            let t = row.opacity_timing;
            let fast = pressed == (i == 0);
            assert_eq!(
                (t.duration, t.curve),
                if fast { (0.11, 0) } else { (0.5, 3) }
            );
        }
        assert_eq!(
            engine.post(Event::Press { node: nodes[0] }),
            Verdict::Queued
        );
        assert_eq!(engine.run(), Verdict::Accepted);
        apply_next(&mut engine, &mut scene);
    }
}

#[test]
fn markdown_return_mode_tracks_the_live_editor() {
    let manifest = r#"{"name":"Notes","app":{"id":"org.example.notes","name":"Notes"},"data":["markdown-paragraphs"]}"#;
    let source = r#"component App:
  state body = "A note"
  state step = 0
  action advance:
    step = step + 1
  view:
    column:
      textarea bind=body testId="body" aria-label="Body" markup=(step == 2 ? "none" : "markdown") data-markdown-paragraphs=(step == 0 ? none : some(step == 3 ? "false" : "true"))
      button "Next" testId="next" press=advance
"#;
    let (mut engine, mut snapshot, nodes) =
        mount(compile_app(manifest, source).unwrap(), &["body", "next"]);
    let [body, next] = nodes[..] else {
        unreachable!()
    };
    for (step, expected) in [1, 2, 0, 1, 2].into_iter().enumerate() {
        if step > 0 {
            assert_eq!(engine.post(Event::Press { node: next }), Verdict::Queued);
            assert_eq!(engine.run(), Verdict::Accepted);
            apply_next(&mut engine, &mut snapshot);
        }
        let (row, _) = snapshot.row::<exact_scene::FieldHints>(body).unwrap();
        assert_eq!(row.markdown, expected, "step {step}");
    }
}
