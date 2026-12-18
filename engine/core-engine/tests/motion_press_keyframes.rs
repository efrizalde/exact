//! Regression tests for tactile press feedback (`Table::PressFeedback`) and CSS keyframe
//! animations (`Table::KeyframeAnim`), covering `exact-core-plan` admission, `exact-core-link`
//! P9 predicates & product emission, and `exact-core-engine` scene projection.

use exact_plan::Plan;
use std::path::Path;

fn compile(src: &str) -> Plan {
    let plan = contract::compile(src).unwrap_or_else(|e| panic!("compile failed: {e}\n{src}"));
    Plan::decode(&plan.encode()).unwrap()
}

#[test]
fn hello_uses_neither_press_feedback_nor_animations() {
    let hello_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/hello/app.contract");
    let compiled = contract::compile_path(&hello_path).expect("compile apps/hello");
    let plan = Plan::decode(&compiled.encode()).unwrap();
    assert!(!exact_core_link::plan_uses_press_feedback(&plan));
    assert!(!exact_core_link::plan_uses_animations(&plan));
}

#[test]
fn admits_press_feedback_and_closed_conditional_keyframes_and_emits_product_links() {
    let src = r##"keyframes onboardingIn
  from opacity=0 translate="0 12px"
  to opacity=1 translate="0 0"

keyframes cardExit
  from opacity=1 scale=1
  to opacity=0 scale=0.92

component App
  state still = false
  state firm = false
  action toggle
    still = !still
    firm = !firm
  view
    column
      box animation=(still ? "none" : "onboardingIn 400ms ease-out 120ms both") -exact-exit-animation="cardExit 200ms ease-in forwards" testId="hero"
        text "Welcome"
      button press=toggle -exact-press-opacity=0.72 testId="cta"
        :active
          scale=(firm ? 1 : 0.96)
          background-color="light-dark(#e5e7eb, #374151)"
        text "Continue"
"##;
    let plan = compile(src);
    assert!(exact_core_link::plan_uses_press_feedback(&plan));
    assert!(exact_core_link::plan_uses_animations(&plan));

    let admission = exact_core_link::admit(&plan).unwrap();
    assert!(
        admission.missing.is_empty(),
        "unexpected admission refusals: {:?}",
        admission.missing
    );

    let ios_admission = exact_core_link::admit_ios(&plan, false).unwrap();
    assert!(
        ios_admission.missing.is_empty(),
        "unexpected iOS admission refusals: {:?}",
        ios_admission.missing
    );

    let non_native_err = exact_core_link::emit(&plan).unwrap_err();
    assert!(
        non_native_err.contains("Table::PressFeedback") && non_native_err.contains("fix:"),
        "non-native emit must refuse press feedback with actionable fix, got: {non_native_err}"
    );
    let emitted = exact_core_link::emit_native(&plan, false, false, true, false)
        .expect("emit native product links");
    assert!(
        emitted.contains("KeyframeAnims(") && emitted.contains("EmptyAnim("),
        "expected KeyframeAnims and EmptyAnim arms in emitted links:\n{emitted}"
    );
    assert!(
        emitted.contains("press_opacity(")
            && emitted.contains("press_scale(")
            && emitted.contains("press_background_color("),
        "expected press feedback paint ops in emitted links:\n{emitted}"
    );
}

#[test]
fn refuses_unsupported_keyframe_property_fail_closed() {
    let src = r##"keyframes badBorder
  from border-top-color="#ff0000"
  to border-top-color="#0000ff"

component App
  view
    box animation="badBorder 300ms linear"
      text "Bad"
"##;
    let plan = compile(src);
    let admission = exact_core_link::admit(&plan).unwrap();
    assert!(
        admission.missing.contains_key("value.style.animation"),
        "unsupported keyframe property must be refused fail-closed, got: {:?}",
        admission.missing
    );
}

#[test]
fn static_default_press_and_none_animation_keep_predicates_false() {
    let src = r##"component App
  view
    column
      box animation="none"
        text "Still"
      button -exact-press-opacity=1
        :active
          scale=1
        text "Default"
      button -exact-press-opacity=0.9999995
        text "NearOne"
"##;
    let plan = compile(src);
    assert!(!exact_core_link::plan_uses_press_feedback(&plan));
    assert!(!exact_core_link::plan_uses_animations(&plan));
}

#[test]
fn refuses_unresolved_keyframes_over_limits_and_f32_overflow_fail_closed() {
    let base = compile(
        r##"keyframes a
  from opacity=0
  to opacity=1

component App
  view
    box animation="a 100ms linear"
      text "Target"
"##,
    );
    // Helper: parse a direct `Value::str(...)` through `exact_core_link::parse_style` on `base`'s animation binding.
    let anim_binding = base
        .bindings
        .iter()
        .find(|b| {
            b.kind == exact_plan::BindingKind::Style
                && b.id == exact_kernel_style::StyleId::Animation as u16
        })
        .expect("animation binding");

    // 1. >8 animations refused fail-closed at plan link time (even if bypassing Contract frontend).
    let nine_anims = exact_plan::Value::str(
        "a 100ms, a 100ms, a 100ms, a 100ms, a 100ms, a 100ms, a 100ms, a 100ms, a 100ms",
    );
    assert!(
        exact_core_link::parse_style(&base, &anim_binding, &nine_anims).is_none(),
        ">8 animations must be refused fail-closed"
    );

    // 2. >32 stops refused fail-closed at admission / link time.
    let mut dense_css = String::new();
    for i in 0..33 {
        dense_css.push_str(&format!("{}%{{opacity:{:.3}}}", i * 3, (i as f32) / 33.0));
    }
    let mut dense_plan = base.clone();
    let css_id = exact_plan::StrId(dense_plan.strings.len() as u32);
    dense_plan.strings.push(dense_css);
    dense_plan.keyframes[0].css = css_id;
    let admission = exact_core_link::admit(&dense_plan).unwrap();
    assert!(
        admission.missing.contains_key("value.style.animation"),
        ">32 stops must be refused fail-closed, got: {:?}",
        admission.missing
    );

    // 3. Unresolved @keyframes name in closed plan refused fail-closed.
    let mut unresolved = base.clone();
    unresolved.keyframes.clear();
    let admission = exact_core_link::admit(&unresolved).unwrap();
    assert!(
        admission.missing.contains_key("value.style.animation"),
        "unresolved @keyframes name must be refused fail-closed, got: {:?}",
        admission.missing
    );

    // 4. f64 -> f32 overflow on duration*1000, delay*1000, iterations, scale, translate, rotate.
    for (label, anim_val) in [
        ("duration overflow", "a 1e38s linear"),
        ("delay overflow", "a 1s linear 1e38s"),
        ("iterations overflow", "a 1s linear 1e40"),
    ] {
        assert!(
            exact_core_link::parse_style(&base, &anim_binding, &exact_plan::Value::str(anim_val))
                .is_none(),
            "{label} must be refused fail-closed"
        );
    }
    for (label, css) in [
        ("scale overflow", "from{scale:1}to{scale:1e40}"),
        (
            "translate overflow",
            "from{translate:0 0}to{translate:1e40px 0}",
        ),
        ("rotate overflow", "from{rotate:0deg}to{rotate:1e40deg}"),
    ] {
        let mut p = base.clone();
        let id = exact_plan::StrId(p.strings.len() as u32);
        p.strings.push(css);
        p.keyframes[0].css = id;
        let admission = exact_core_link::admit(&p).unwrap();
        assert!(
            admission.missing.contains_key("value.style.animation"),
            "{label} must be refused fail-closed, got: {:?}",
            admission.missing
        );
    }
}

#[cfg(exact_native)]
mod native_projection {
    use super::compile;
    use exact_core_engine::{CoreEngine, HostInputs};
    use exact_core_plan::StyleColumn;
    use exact_engine_api::{Answered, Engine, Event, Question, StyledPlatform, Verdict, Viewport};
    use exact_scene::{
        motion::{anim_flag, press_flag},
        Acknowledgement, KeyframeAnim, Metrics, PressFeedback, Snapshot,
    };

    struct FixedMeasure;
    impl StyledPlatform for FixedMeasure {
        fn measure(&self, r: &exact_scene::text::Measurement<'_>) -> Metrics {
            let text: String = r.runs.iter().map(|run| run.text.as_ref()).collect();
            Metrics::new((text.len() as f32 * 8.0).max(8.0), 20.0, 15.0)
        }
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

    fn find_by_test_id(engine: &mut CoreEngine, id: &str) -> u32 {
        match engine.sync(Question::Find { test_id: id.into() }) {
            Ok(Answered::Node(Some(node))) => node,
            other => panic!("node with testId={id:?} not found: {other:?}"),
        }
    }

    #[cfg(exact_host_appkit)]
    #[test]
    fn appkit_rotation_keeps_the_signed_axis_on_every_mounted_box() {
        let plan = compile(
            r#"component App:
  view:
    column:
      for name in ["First", "Second"] key=name:
        text name testId=name rotate="0 0 -1 90deg"
      view testId="shared" gesture="pan" rotate="0 0 -1 90deg"
      text "Still" testId="still" rotate="none"
"#,
        );
        let host = HostInputs {
            viewport: exact_engine_api::DEFAULT_VIEWPORT,
            platform: Box::new(FixedMeasure),
            column: StyleColumn::Web,
        };
        let mut engine = CoreEngine::new(plan, 1, host).unwrap();
        let mut scene = Snapshot::default();
        engine.open("/").unwrap();
        apply_next(&mut engine, &mut scene);
        for label in ["First", "Second", "shared"] {
            let node = find_by_test_id(&mut engine, label);
            let (row, _) = scene
                .row::<exact_scene::Transform>(node)
                .unwrap_or_else(|| panic!("missing box transform on {label}"));
            assert_eq!(
                [row.axis_x, row.axis_y, row.axis_z, row.angle],
                [0., 0., -1., 90.]
            );
            assert!(scene.row::<exact_scene::Gesture>(node).is_none());
        }
        let still = find_by_test_id(&mut engine, "still");
        assert!(scene.row::<exact_scene::Transform>(still).is_none());
    }

    #[cfg(exact_host_appkit)]
    #[test]
    fn appkit_closed_computed_rotation_follows_its_state() {
        let plan = compile(
            r#"component App:
  state step = 0
  action next:
    step = step + 1
  view:
    column:
      button "Next" press=next testId="next"
      text "Chevron" testId="chevron" rotate=(step == 1 ? "0 0 -1 0.25turn" : step == 2 ? "none" : "0deg")
"#,
        );
        let host = HostInputs {
            viewport: exact_engine_api::DEFAULT_VIEWPORT,
            platform: Box::new(FixedMeasure),
            column: StyleColumn::Web,
        };
        let mut engine = CoreEngine::new(plan, 1, host).unwrap();
        let mut scene = Snapshot::default();
        engine.open("/").unwrap();
        apply_next(&mut engine, &mut scene);
        let [next, chevron] = ["next", "chevron"].map(|id| find_by_test_id(&mut engine, id));
        let mut poses = Vec::new();
        for press in 0..3 {
            let row = scene.row::<exact_scene::Transform>(chevron);
            poses.push(row.map(|(r, _)| [r.axis_x, r.axis_y, r.axis_z, r.angle]));
            if press < 2 {
                assert_eq!(engine.post(Event::Press { node: next }), Verdict::Queued);
                assert_eq!(engine.run(), Verdict::Accepted);
                apply_next(&mut engine, &mut scene);
            }
        }
        assert_eq!(poses[1], Some([0., 0., -1., 90.]));
        for still in [poses[0], poses[2]] {
            assert!(still.is_none_or(|pose| pose[3] == 0.), "{poses:?}");
        }
    }

    #[cfg(not(exact_host_appkit))]
    mod rotations {
        use super::*;

        fn build(source: &str, column: StyleColumn) -> Result<CoreEngine, String> {
            build_plan(compile(source), column)
        }

        fn build_plan(plan: exact_plan::Plan, column: StyleColumn) -> Result<CoreEngine, String> {
            let host = HostInputs {
                viewport: exact_engine_api::DEFAULT_VIEWPORT,
                platform: Box::new(FixedMeasure),
                column,
            };
            CoreEngine::new(plan, 1, host)
        }

        fn open_ios(source: &str) -> (CoreEngine, Snapshot) {
            let mut engine = build(source, StyleColumn::Ios).unwrap();
            let mut scene = Snapshot::default();
            engine.open("/").unwrap();
            apply_next(&mut engine, &mut scene);
            (engine, scene)
        }

        fn rotation(scene: &Snapshot, node: u32) -> Option<([f32; 3], f32)> {
            scene
                .row::<exact_scene::Transform>(node)
                .map(|(r, _)| ([r.axis_x, r.axis_y, r.axis_z], r.angle))
        }

        #[test]
        fn uikit_rotation_uses_the_selected_native_presenter() {
            let source = "component App:\n  view:\n    text \"Arrow\" rotate=\"45deg\"\n";
            let (_, scene) = open_ios(source);
            assert_eq!(
                rotation(&scene, scene.tables().roots[0]),
                Some(([0., 0., 1.], 45.))
            );
            if exact_core_plan::AdmissionHost::CURRENT == exact_core_plan::AdmissionHost::Portable {
                assert!(build(source, StyleColumn::Web)
                    .err()
                    .unwrap()
                    .contains("style.rotate"));
            }
            let gesture = r#"component App:
  state tilted = false
  view:
    view gesture="pan" rotate=(tilted ? "x 40deg" : "0 0 -1 30deg")
"#;
            assert!(build(gesture, StyleColumn::Ios)
                .err()
                .unwrap()
                .contains("value.style.rotate"));
        }

        #[test]
        fn uikit_rotation_ignores_an_escaped_quote_in_a_dataset_key() {
            let plan = contract::compile(
                r#"component App:
  state turned = false
  action toggle:
    turned = !turned
  view:
    column:
      button "Turn" press=toggle testId="turn"
      view data-a="pan" rotate=(turned ? "x 40deg" : "none") testId="target"
"#,
            )
            .unwrap();
            let mut builder = exact_plan::builder::PlanBuilder::from_plan(plan);
            let mut props = exact_plan::asm::Asm::new();
            props
                .str(builder.str("a\"exact-gesture"))
                .str(builder.str("pan"))
                .native_props(1);
            let expr = builder.code(props);
            let mut plan = builder.finish().unwrap();
            plan.bindings
                .to_mut()
                .iter_mut()
                .find(|b| {
                    b.kind == exact_plan::BindingKind::Prop
                        && b.id == exact_schema::PropId::Dataset as u16
                })
                .unwrap()
                .expr = expr;
            let wire = exact_plan::Plan::decode(&plan.encode()).unwrap();
            let mut engine = build_plan(wire, StyleColumn::Ios).unwrap();
            let mut scene = Snapshot::default();
            engine.open("/").unwrap();
            apply_next(&mut engine, &mut scene);
            let [turn, target] = ["turn", "target"].map(|id| find_by_test_id(&mut engine, id));
            assert_eq!(rotation(&scene, target), None);
            assert_eq!(engine.post(Event::Press { node: turn }), Verdict::Queued);
            assert_eq!(engine.run(), Verdict::Accepted);
            apply_next(&mut engine, &mut scene);
            assert_eq!(rotation(&scene, target), Some(([1., 0., 0.], 40.)));
            assert!(scene.row::<exact_scene::Gesture>(target).is_none());
        }

        #[test]
        fn uikit_rotation_in_a_stateless_fill_reads_its_callers_item() {
            let plan = contract::compile_at_tier(
                r#"component App:
  view:
    column:
      for name in ["Left", "Right"] key=name:
        Panel():
          text name testId=name rotate=(name == "Left" ? "90deg" : "none")
        Panel():
          text name
component Panel:
  slot
  view:
    view:
      children
"#,
                contract::ComponentTier::Frames,
            )
            .unwrap();
            assert_eq!(plan.component_use_frames.len(), 2);
            let mut engine = build_plan(plan, StyleColumn::Ios).unwrap();
            let mut scene = Snapshot::default();
            engine.open("/").unwrap();
            apply_next(&mut engine, &mut scene);
            let poses =
                ["Left", "Right"].map(|id| rotation(&scene, find_by_test_id(&mut engine, id)));
            assert_eq!(poses, [Some(([0., 0., 1.], 90.)), None]);
        }

        #[test]
        fn uikit_rotation_in_a_slot_fill_changes_with_its_callers_item() {
            let plan = contract::compile_at_tier(
                r#"component App:
  state turned = false
  action toggle:
    turned = !turned
  view:
    column:
      for name in ["Left", "Right"] key=name:
        Panel():
          text name testId=name rotate=(turned == (name == "Left") ? "90deg" : "none")
        Panel():
          button "Turn" press=toggle testId=`${name}-turn`
component Panel:
  slot
  view:
    view:
      children
"#,
                contract::ComponentTier::Frames,
            )
            .unwrap();
            assert_eq!(plan.component_use_frames.len(), 2);
            let mut engine = build_plan(plan, StyleColumn::Ios).unwrap();
            let mut scene = Snapshot::default();
            engine.open("/").unwrap();
            apply_next(&mut engine, &mut scene);
            let [turn, left, right] =
                ["Left-turn", "Left", "Right"].map(|s| find_by_test_id(&mut engine, s));
            let pose = Some(([0., 0., 1.], 90.));
            assert_eq!([left, right].map(|n| rotation(&scene, n)), [None, pose]);
            assert_eq!(engine.post(Event::Press { node: turn }), Verdict::Queued);
            assert_eq!(engine.run(), Verdict::Accepted);
            apply_next(&mut engine, &mut scene);
            assert_eq!([left, right].map(|n| rotation(&scene, n)), [pose, None]);
        }

        #[test]
        fn uikit_rotation_preserves_literal_axes_and_the_planar_gesture_sign() {
            let (mut engine, scene) = open_ios(
                r#"component App:
  view:
    column:
      text "a" rotate="1 2 3 0.25turn" testId="first"
      text "b" rotate="0.25turn 1 2 3" testId="last"
      text "c" rotate="none" testId="idle"
      view gesture="pan" rotate="0 0 -1 30deg" testId="pan"
"#,
            );
            for id in ["first", "last"] {
                let node = find_by_test_id(&mut engine, id);
                assert_eq!(rotation(&scene, node), Some(([1., 2., 3.], 90.)));
            }
            assert_eq!(rotation(&scene, find_by_test_id(&mut engine, "idle")), None);
            let pan = find_by_test_id(&mut engine, "pan");
            assert_eq!(rotation(&scene, pan), None);
            assert_eq!(
                scene.row::<exact_scene::Gesture>(pan).unwrap().0.rotate,
                -30.
            );
        }

        #[test]
        fn uikit_rotation_tracks_short_circuit_inputs_when_the_active_guard_changes() {
            let (mut engine, mut scene) = open_ios(
                r#"component App:
  state enabled = false
  state turned = false
  state expected = true
  action enable:
    enabled = !enabled
  action turn:
    turned = !turned
  view:
    column:
      button "Enable" press=enable testId="enable"
      button "Turn" press=turn testId="turn"
      text "Both" testId="both" rotate=(enabled && turned ? "90deg" : "none")
      text "Either" testId="either" rotate=(enabled || turned ? "30deg" : "none")
      text "Pair" testId="pair" rotate=(expected == (enabled && turned) ? "90deg" : "none")
      text "Single" testId="single" rotate=(expected == (enabled || turned) ? "30deg" : "none")
"#,
            );
            let [enable, turn, both, either, pair, single] =
                ["enable", "turn", "both", "either", "pair", "single"]
                    .map(|id| find_by_test_id(&mut engine, id));
            assert!(rotation(&scene, both).is_none() && rotation(&scene, either).is_none());
            for (node, and, or) in [
                (turn, false, true),
                (enable, true, true),
                (turn, false, true),
                (enable, false, false),
                (enable, false, true),
                (turn, true, true),
            ] {
                assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
                assert_eq!(engine.run(), Verdict::Accepted);
                apply_next(&mut engine, &mut scene);
                assert_eq!(rotation(&scene, both), and.then_some(([0., 0., 1.], 90.)));
                assert_eq!(rotation(&scene, either), or.then_some(([0., 0., 1.], 30.)));
                assert_eq!(rotation(&scene, pair), rotation(&scene, both));
                assert_eq!(rotation(&scene, single), rotation(&scene, either));
            }
        }

        #[test]
        fn uikit_rotation_checks_the_sign_of_literal_items_and_payloads() {
            let (mut engine, scene) = open_ios(
                r#"component App:
  view:
    column:
      for n in [-1, 1] key=n:
        text "Item" testId=(n < 0 ? "negative" : "positive") rotate=(n < 0 ? 90 : 30)
      match some(-1):
        some(n):
          text "Value" testId="payload" rotate=(n < 0 ? 60 : 30)
        none:
          text "Empty"
"#,
            );
            for (id, angle) in [("negative", 90.), ("positive", 30.), ("payload", 60.)] {
                let node = find_by_test_id(&mut engine, id);
                assert_eq!(rotation(&scene, node), Some(([0., 0., 1.], angle)));
            }
        }

        #[test]
        fn uikit_rotation_preserves_the_single_result_of_a_choice() {
            let (mut engine, mut scene) = open_ios(
                r#"component App:
  state turned = false
  action turn:
    turned = !turned
  view:
    column:
      button (turned ? "Back" : "Turn") press=turn testId="turn"
      text "Fixed" testId="fixed" rotate=(turned ? "30deg" : "30deg")
"#,
            );
            let node = find_by_test_id(&mut engine, "turn");
            let fixed = find_by_test_id(&mut engine, "fixed");
            let expected = Some(([0., 0., 1.], 30.));
            assert_eq!(rotation(&scene, fixed), expected);
            assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
            assert_eq!(engine.run(), Verdict::Accepted);
            apply_next(&mut engine, &mut scene);
            assert_eq!(rotation(&scene, fixed), expected);
        }

        #[test]
        fn uikit_rotation_replays_nested_numeric_alternatives() {
            let (mut engine, mut scene) = open_ios(
                r#"component App:
  state a = true
  state b = false
  action first:
    a = !a
  action second:
    b = !b
  view:
    column:
      button "First" press=first testId="first"
      button "Second" press=second testId="second"
      text "Arrow" testId="arrow" rotate=(a ? -30 : (b ? 30 : 0))
"#,
            );
            let [first, second, arrow] =
                ["first", "second", "arrow"].map(|id| find_by_test_id(&mut engine, id));
            assert_eq!(rotation(&scene, arrow), Some(([0., 0., 1.], -30.)));
            for (node, degrees) in [(first, None), (second, Some(30.)), (first, Some(-30.))] {
                assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
                assert_eq!(engine.run(), Verdict::Accepted);
                apply_next(&mut engine, &mut scene);
                assert_eq!(rotation(&scene, arrow), degrees.map(|d| ([0., 0., 1.], d)));
            }
        }

        #[test]
        fn photo_release_distinguishes_zero_rotation_from_an_unbound_angle() {
            let (mut engine, scene) = open_ios(
                r#"component App:
  state size = 1
  action released(x: number, y: number, s: number, vx: number, vy: number, vs: number):
    size = s
  view:
    column:
      view testId="free" gesture="photo-transform()" transformrelease=released scale=size
      view testId="upright" gesture="photo-transform()" transformrelease=released scale=size rotate=0
"#,
            );
            for (name, bound) in [("free", false), ("upright", true)] {
                let id = find_by_test_id(&mut engine, name);
                let row = scene.row::<exact_scene::Gesture>(id).unwrap().0;
                assert_eq!(row.style_mask & 4 != 0, bound, "{name}");
                assert_eq!(row.rotate, 0.);
            }
        }

        #[test]
        fn uikit_rotation_selects_numeric_degrees_and_resets_a_gesture() {
            let (mut engine, mut scene) = open_ios(
                r#"component App:
  state turned = false
  action toggle:
    turned = !turned
  view:
    column:
      button "Turn" press=toggle testId="turn"
      text "Arrow" testId="arrow" rotate=(turned ? -22.5 : 45)
      view gesture="pan" testId="pan" rotate=(turned ? "none" : "0 0 -1 30deg")
"#,
            );
            let [turn, arrow, pan] =
                ["turn", "arrow", "pan"].map(|id| find_by_test_id(&mut engine, id));
            for (i, (degrees, gesture)) in [(45., -30.), (-22.5, 0.), (45., -30.)]
                .into_iter()
                .enumerate()
            {
                if i != 0 {
                    assert_eq!(engine.post(Event::Press { node: turn }), Verdict::Queued);
                    assert_eq!(engine.run(), Verdict::Accepted);
                    apply_next(&mut engine, &mut scene);
                }
                assert_eq!(rotation(&scene, arrow), Some(([0., 0., 1.], degrees)));
                assert_eq!(rotation(&scene, pan), None);
                let row = scene.row::<exact_scene::Gesture>(pan).unwrap().0;
                assert_ne!(row.style_mask & 4, 0);
                assert_eq!(row.rotate, gesture);
            }
        }

        #[test]
        fn uikit_rotation_turns_only_the_expanded_keyed_disclosure() {
            let (mut engine, mut scene) = open_ios(
                r#"component App:
  state rows = ["a", "b"]
  state selected = ""
  action toggle(key: string):
    selected = selected == key ? "" : key
  view:
    column:
      for r in rows key=r:
        button r testId=`toggle-${r}` press=toggle(r)
        Disclosure(label=r, expanded=(r == selected))
component Disclosure(label: string, expanded: bool):
  view:
    image "symbol:forward-chevron" width=10 height=10 testId=label rotate=(expanded ? "90deg" : "0deg")
"#,
            );
            let [toggle, a, b] = ["toggle-b", "a", "b"].map(|id| find_by_test_id(&mut engine, id));
            let poses = |scene: &Snapshot| [a, b].map(|node| rotation(scene, node));
            assert_eq!(poses(&scene), [None, None]);
            for expected in [Some(([0., 0., 1.], 90.)), None] {
                assert_eq!(engine.post(Event::Press { node: toggle }), Verdict::Queued);
                assert_eq!(engine.run(), Verdict::Accepted);
                apply_next(&mut engine, &mut scene);
                assert_eq!(poses(&scene), [None, expected]);
            }
        }

        #[test]
        fn uikit_rotation_choices_follow_each_mounted_label() {
            let (mut engine, mut scene) = open_ios(
                r#"component App:
  state turned = false
  action toggle:
    turned = !turned
  view:
    column:
      button "Turn" press=toggle testId="turn"
      text "Arrow" testId="arrow" rotate=(turned ? "0.25turn 1 2 3" : "-45deg")
      for name in ["left", "right"] key=name:
        text name testId=name rotate=(turned == (name == "left") ? "y 90deg" : "none")
"#,
            );
            let [turn, arrow, left, right] =
                ["turn", "arrow", "left", "right"].map(|id| find_by_test_id(&mut engine, id));
            for (step, turned) in [false, true, false].into_iter().enumerate() {
                if step > 0 {
                    assert_eq!(engine.post(Event::Press { node: turn }), Verdict::Queued);
                    assert_eq!(engine.run(), Verdict::Accepted);
                    apply_next(&mut engine, &mut scene);
                }
                let expected = if turned {
                    ([1., 2., 3.], 90.)
                } else {
                    ([0., 0., 1.], -45.)
                };
                assert_eq!(rotation(&scene, arrow), Some(expected));
                let (active, idle) = if turned { (left, right) } else { (right, left) };
                assert_eq!(rotation(&scene, active), Some(([0., 1., 0.], 90.)));
                assert_eq!(rotation(&scene, idle), None);
                assert_eq!(
                    scene
                        .row::<exact_scene::PaintOrder>(active)
                        .map(|(r, _)| r.rank),
                    Some(1)
                );
                assert!(scene.row::<exact_scene::PaintOrder>(idle).is_none());
            }
        }

        #[cfg(exact_vectors)]
        #[test]
        fn uikit_rotation_keeps_the_three_bound_svg_metrics_distinct() {
            let (mut engine, mut scene) = open_ios(
                r#"component App:
  state r = 4
  action bump:
    r = r + 1
  view:
    column:
      svg width=40 height=40 viewBox="0 0 100 100" testId="dial" rotate=(r == 5 ? "y 60deg" : "none"):
        circle testId="dot" cx=20 cy=20 r=r stroke="gray" stroke-width=(r + 2) stroke-opacity=(r == 5 ? 1 : 0.4)
      button "Change" testId="bump" press=bump
"#,
            );
            let [dial, dot, bump] =
                ["dial", "dot", "bump"].map(|id| find_by_test_id(&mut engine, id));
            for r in [4., 5., 6.] {
                if r != 4. {
                    assert_eq!(engine.post(Event::Press { node: bump }), Verdict::Queued);
                    assert_eq!(engine.run(), Verdict::Accepted);
                    apply_next(&mut engine, &mut scene);
                }
                let (circle, _) = scene.row::<exact_scene::VectorPaint>(dot).unwrap();
                assert_eq!(circle.radius, r);
                assert_eq!(circle.stroke_width, r + 2.);
                assert_eq!(circle.stroke_opacity, if r == 5. { 1. } else { 0.4 });
                assert_eq!(
                    rotation(&scene, dial),
                    (r == 5.).then_some(([0., 1., 0.], 60.))
                );
            }
        }

        #[test]
        fn uikit_rotation_zero_stacks_and_none_restores_flow() {
            let (mut engine, mut scene) = open_ios(
                r#"component App:
  state idle = true
  action toggle:
    idle = !idle
  view:
    column:
      button "Turn" press=toggle testId="turn"
      text "A" testId="label" rotate=(idle ? "none" : "0deg")
      text "B"
"#,
            );
            let turn = find_by_test_id(&mut engine, "turn");
            let label = find_by_test_id(&mut engine, "label");
            for (step, rank) in [None, Some(1), None].into_iter().enumerate() {
                if step > 0 {
                    assert_eq!(engine.post(Event::Press { node: turn }), Verdict::Queued);
                    assert_eq!(engine.run(), Verdict::Accepted);
                    apply_next(&mut engine, &mut scene);
                }
                assert_eq!(rotation(&scene, label), None);
                assert_eq!(
                    scene
                        .row::<exact_scene::PaintOrder>(label)
                        .map(|(r, _)| r.rank),
                    rank
                );
            }
        }

        #[test]
        #[cfg(feature = "development")]
        fn uikit_rotation_preserves_the_current_choice_during_design_replacement() {
            let source = r#"component App:
  state turned = false
  action toggle:
    turned = !turned
  view:
    column:
      button "Turn" press=toggle testId="turn"
      text "Arrow" rotate=(turned ? "90deg" : "none") testId="label"
      view height="17px" testId="marker"
"#;
            let mut plan = compile(source);
            let height = plan.strings.iter().position(|s| s == "17px").unwrap();
            plan.strings.set(height, "box.height");
            let mut builder = exact_plan::builder::PlanBuilder::from_plan(plan);
            let token = builder.theme_token("box.height", "", "17px", 1, &[]);
            let mut plan = builder.finish().unwrap();
            let host = HostInputs {
                viewport: exact_engine_api::DEFAULT_VIEWPORT,
                platform: Box::new(FixedMeasure),
                column: StyleColumn::Ios,
            };
            let mut engine = CoreEngine::new(&plan, 1, host).unwrap();
            let mut scene = Snapshot::default();
            engine.open("/").unwrap();
            apply_next(&mut engine, &mut scene);
            let marker = find_by_test_id(&mut engine, "marker");
            assert_eq!(scene.item(marker).unwrap().node.height, 17.);
            let turn = find_by_test_id(&mut engine, "turn");
            let label = find_by_test_id(&mut engine, "label");
            assert_eq!(engine.post(Event::Press { node: turn }), Verdict::Queued);
            assert_eq!(engine.run(), Verdict::Accepted);
            apply_next(&mut engine, &mut scene);
            assert_eq!(rotation(&scene, label), Some(([0., 0., 1.], 90.)));
            plan.strings
                .set(plan.theme[token.0 as usize].value.0 as usize, "29px");
            engine.replace_design_plan(&plan.encode()).unwrap();
            apply_next(&mut engine, &mut scene);
            assert_eq!(scene.item(marker).unwrap().node.height, 29.);
            assert_eq!(find_by_test_id(&mut engine, "label"), label);
            assert_eq!(rotation(&scene, label), Some(([0., 0., 1.], 90.)));
            assert_eq!(engine.post(Event::Press { node: turn }), Verdict::Queued);
            assert_eq!(engine.run(), Verdict::Accepted);
            apply_next(&mut engine, &mut scene);
            assert_eq!(rotation(&scene, label), None);
        }

        #[test]
        fn uikit_rotation_keeps_only_the_presenter_for_each_mounted_gesture() {
            let (mut engine, mut scene) = open_ios(
                r#"component App:
  state turned = true
  state optional = [some("pan"), none]
  action toggle:
    turned = !turned
  view:
    column:
      button "Turn" press=toggle testId="turn"
      for name in ["pan", "tap"] key=name:
        view testId=name gesture=name rotate=(turned ? "30deg" : "-15deg")
      for spec, i in optional key=i:
        view testId=`opt-${i}` gesture=spec rotate=(turned ? "30deg" : "-15deg")
"#,
            );
            let [turn, pan, tap, active, absent] =
                ["turn", "pan", "tap", "opt-0", "opt-1"].map(|s| find_by_test_id(&mut engine, s));
            for angle in [30., -15.] {
                if angle < 0. {
                    assert_eq!(engine.post(Event::Press { node: turn }), Verdict::Queued);
                    assert_eq!(engine.run(), Verdict::Accepted);
                    apply_next(&mut engine, &mut scene);
                }
                for node in [pan, tap, active] {
                    assert_eq!(
                        scene.row::<exact_scene::Gesture>(node).unwrap().0.rotate,
                        angle
                    );
                    assert!(rotation(&scene, node).is_none());
                }
                assert!(scene.row::<exact_scene::Gesture>(absent).is_none());
                assert_eq!(rotation(&scene, absent), Some(([0., 0., 1.], angle)));
            }
        }

        #[test]
        fn uikit_rotation_moves_with_an_optional_gesture() {
            let (mut engine, mut scene) = open_ios(
                r#"component App:
  state spec: string? = none
  action attach:
    spec = some("pan")
  action detach:
    spec = none
  view:
    column:
      button "Attach" press=attach testId="attach"
      button "Detach" press=detach testId="detach"
      view gesture=spec rotate="0 0 -1 45deg" scale=2 opacity=0.5 testId="target"
"#,
            );
            let target = find_by_test_id(&mut engine, "target");
            for id in [None, Some("attach"), Some("detach")] {
                if let Some(id) = id {
                    let node = find_by_test_id(&mut engine, id);
                    assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
                    assert_eq!(engine.run(), Verdict::Accepted);
                    apply_next(&mut engine, &mut scene);
                }
                let active = id == Some("attach");
                assert_eq!(
                    rotation(&scene, target),
                    (!active).then_some(([0., 0., -1.], 45.))
                );
                assert_eq!(
                    scene
                        .row::<exact_scene::Transform>(target)
                        .map(|(row, _)| row.scale),
                    (!active).then_some(2.)
                );
                assert_eq!(
                    scene.row::<exact_scene::Gesture>(target).map(|(row, _)| (
                        row.rotate,
                        row.scale,
                        row.opacity,
                        row.style_mask & 14
                    )),
                    active.then_some((-45., 2., 0.5, 14))
                );
                assert_eq!(
                    scene.row::<exact_scene::Effect>(target).unwrap().0.opacity,
                    0.5
                );
            }
        }

        #[test]
        fn uikit_rotation_mounts_the_current_choice_and_leaves_unrelated_edits_alone() {
            let (mut engine, mut scene) = open_ios(
                r#"component App:
  state shown = false
  state turned = false
  state label = "old"
  action show:
    shown = true
  action toggle:
    turned = !turned
  action edit:
    label = "new"
  view:
    column:
      button "Show" press=show testId="show"
      button "Turn" press=toggle testId="turn"
      button "Edit" press=edit testId="edit"
      text label testId="label"
      if shown:
        text "Arrow" testId="arrow" rotate=(turned ? "x 45deg" : "y 90deg")
        view gesture="pan" testId="pan" rotate=(turned ? "30deg" : "none")
        view gesture="pan" testId="fixed" rotate="5deg"
"#,
            );
            let [turn, show, edit, label] =
                ["turn", "show", "edit", "label"].map(|id| find_by_test_id(&mut engine, id));
            for node in [turn, show] {
                assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
                assert_eq!(engine.run(), Verdict::Accepted);
                apply_next(&mut engine, &mut scene);
            }
            let arrow = find_by_test_id(&mut engine, "arrow");
            assert_eq!(rotation(&scene, arrow), Some(([1., 0., 0.], 45.)));
            let angles = ["pan", "fixed"].map(|id| {
                let node = find_by_test_id(&mut engine, id);
                scene.row::<exact_scene::Gesture>(node).unwrap().0.rotate
            });
            assert_eq!(angles, [30., 5.]);
            assert_eq!(engine.post(Event::Press { node: edit }), Verdict::Queued);
            assert_eq!(engine.run(), Verdict::Accepted);
            let delta = engine.take_revision().unwrap().unwrap();
            assert!(delta.transforms.is_empty() && delta.gestures.is_empty());
            assert!(delta.stacking.is_empty());
            assert!(!delta
                .removals
                .iter()
                .any(|r| r.table == exact_scene::Table::Transform as u32
                    || r.table == exact_scene::Table::Gesture as u32
                    || r.table == exact_scene::Table::PaintOrder as u32));
            scene.apply(&delta).unwrap();
            assert_eq!(scene.row::<exact_scene::Text>(label).unwrap().1, "new");
        }
    }

    #[test]
    fn projects_press_feedback_and_keyframe_anim_and_toggles_cleanly() {
        let src = r##"keyframes onboardingIn
  from opacity=0 translate="0 12px"
  to opacity=1 translate="0 0"

keyframes fadeOut
  from opacity=1
  to opacity=0

component App
  state still = false
  state firm = false
  action toggle
    still = !still
    firm = !firm
  view
    column
      box animation=(still ? "none" : "onboardingIn 400ms ease-out 120ms both") testId="animated"
        text "Hero"
      box -exact-exit-animation="fadeOut 200ms ease-in forwards" testId="exiting"
        text "Modal"
      button press=toggle -exact-press-opacity=0.75 testId="cta"
        :active
          scale=(firm ? 1 : 0.96)
          background-color="light-dark(#e5e7eb, #374151)"
        text "Tap"
      button -exact-press-opacity=1 testId="plain"
        :active
          scale=1
        text "Plain"
"##;
        let plan = compile(src);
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

        let animated = find_by_test_id(&mut engine, "animated");
        let exiting = find_by_test_id(&mut engine, "exiting");
        let cta = find_by_test_id(&mut engine, "cta");
        let plain = find_by_test_id(&mut engine, "plain");

        // Plain pressable with default opacity=1, scale=1 emits NO Table::PressFeedback row.
        assert!(
            snapshot.row::<PressFeedback>(plain).is_none(),
            "default press styles must not emit Table::PressFeedback"
        );

        // CTA emits Table::PressFeedback with opacity, scale, and light/dark bg.
        let (pf, _) = snapshot
            .row::<PressFeedback>(cta)
            .expect("cta emits Table::PressFeedback");
        assert_eq!(
            pf.flags,
            press_flag::HAS_OPACITY | press_flag::HAS_SCALE | press_flag::HAS_BG
        );
        assert!((pf.opacity - 0.75).abs() < 1e-4);
        assert!((pf.scale - 0.96).abs() < 1e-4);
        assert_eq!(pf.bg_light, 0xe5e7ebff);
        assert_eq!(pf.bg_dark, 0x374151ff);

        // Animated box emits Table::KeyframeAnim with HAS_ENTER and valid EXKA base64 wire.
        let (ka, wire) = snapshot
            .row::<KeyframeAnim>(animated)
            .expect("animated emits Table::KeyframeAnim");
        assert_eq!(ka.flags, anim_flag::HAS_ENTER);
        assert!(
            wire.starts_with("RVhLQQ"),
            "expected EXKA base64 prefix, got {wire}"
        );

        // Exiting box emits Table::KeyframeAnim with HAS_EXIT.
        let (xka, xwire) = snapshot
            .row::<KeyframeAnim>(exiting)
            .expect("exiting emits Table::KeyframeAnim");
        assert_eq!(xka.flags, anim_flag::HAS_EXIT);
        assert!(
            xwire.starts_with("RVhLQQ"),
            "expected EXKA base64 prefix, got {xwire}"
        );

        // Press CTA to toggle `still = true` and `firm = true`.
        assert_eq!(engine.post(Event::Press { node: cta }), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Accepted);
        apply_next(&mut engine, &mut snapshot);

        // `still == true` -> animation="none" removes Table::KeyframeAnim row cleanly.
        assert!(
            snapshot.row::<KeyframeAnim>(animated).is_none(),
            "animation=none must remove Table::KeyframeAnim row"
        );
        // `firm == true` -> press_scale=1 clears HAS_SCALE while keeping HAS_OPACITY and HAS_BG.
        let (pf2, _) = snapshot
            .row::<PressFeedback>(cta)
            .expect("cta retains PressFeedback for opacity + bg");
        assert_eq!(pf2.flags, press_flag::HAS_OPACITY | press_flag::HAS_BG);
        assert!((pf2.scale - 1.0).abs() < 1e-6);
    }

    #[test]
    fn press_opacity_near_one_and_inline_animation_none_override_match_predicates() {
        let src = r##"keyframes pulse
  from opacity=0.2
  to opacity=1

style Pulsing
  animation="pulse 300ms linear"

component App
  state clear = false
  action flip
    clear = !clear
  view
    column
      button press=flip -exact-press-opacity=0.9999995 testId="nearOne"
        text "Near"
      box class=Pulsing animation="none" testId="inlineNone"
        text "Cleared"
      box class=Pulsing animation=(clear ? "none" : "pulse 300ms linear") testId="dynNone"
        text "Dynamic"
"##;
        let plan = compile(src);
        assert!(!exact_core_link::plan_uses_press_feedback(&plan));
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

        let near_one = find_by_test_id(&mut engine, "nearOne");
        let inline_none = find_by_test_id(&mut engine, "inlineNone");
        let dyn_none = find_by_test_id(&mut engine, "dynNone");

        assert!(
            snapshot.row::<PressFeedback>(near_one).is_none(),
            "-exact-press-opacity=0.9999995 must agree with plan_uses_press_feedback (no row)"
        );
        assert!(
            snapshot.row::<KeyframeAnim>(inline_none).is_none(),
            "inline animation=none must clear earlier animation declaration"
        );
        assert!(
            snapshot.row::<KeyframeAnim>(dyn_none).is_some(),
            "dynamic animation starts active"
        );

        assert_eq!(
            engine.post(Event::Press { node: near_one }),
            Verdict::Queued
        );
        assert_eq!(engine.run(), Verdict::Accepted);
        apply_next(&mut engine, &mut snapshot);
        assert!(
            snapshot.row::<KeyframeAnim>(dyn_none).is_none(),
            "switching dynamic animation to none must clear Table::KeyframeAnim"
        );
    }
}
