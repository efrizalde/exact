//! Integration and W1 seeded-failure tests for declarative `gesture="..."` DSL (`LLP 1215.002` D1).

use super::observe_val;
use exact_motion::gesture::{
    parse_gesture_dsl, GestureClause, GestureError, GestureEventKind, GestureProgramEvent,
    GestureRuntime, GestureScript, PointerPhase, PointerSample, ScrollPolicy,
};
use exact_motion::{Engine, Property, Value};

/// Property `1215.002/contract-gesture-dsl-validation` (motion DSL half).
#[test]
fn seeded_dsl_parse_and_refusals() {
    // 1. Valid programs & combinator declarations parse and execute end to end.
    let parsed =
        parse_gesture_dsl("detents(translate, 0, 300, 600, resistance=0.25, scroll=yield)")
            .expect("valid detent sheet DSL");
    assert_eq!(parsed.clauses.len(), 1);
    assert!(parsed.relations.is_empty());

    let combo =
        parse_gesture_dsl("long-press(duration=0.3); pan(any, scroll=block); sequence(0, 1)")
            .expect("valid long-press -> pan sequence");
    assert_eq!(combo.clauses.len(), 2);
    assert_eq!(combo.relations.len(), 1);
    assert!(matches!(
        combo.clauses[1],
        GestureClause::Recognizer {
            scroll: ScrollPolicy::BlockScroll,
            ..
        }
    ));

    let taps = parse_gesture_dsl("tap(taps=1); tap(taps=2); require-failure(0, 1)")
        .expect("single vs double tap");
    assert_eq!(taps.clauses.len(), 2);
    assert_eq!(taps.relations.len(), 1);

    // 2. Register DSL into GestureRuntime and drive a live detent flick end to end!
    let mut eng = Engine::new();
    observe_val(&mut eng, 10, Property::Translate, Value::new(0.0, 0.0), 0.0);
    let mut rt = GestureRuntime::new();
    let pids = rt
        .register_dsl(10, "detents(translate, 0, 300, 600, resistance=0.2)")
        .expect("register DSL");
    assert_eq!(pids.len(), 1);
    assert_eq!(rt.touch_action_for_node(10).as_css(), "pan-x pinch-zoom");

    let flick = GestureScript::new().drag(1, &[10], [50.0, 0.0], [50.0, 100.0], 0.0, 0.06, 6, true);
    let evs = flick.run_runtime(&mut rt, &mut eng).unwrap();
    let committed = evs
        .iter()
        .find_map(|e| match e {
            GestureProgramEvent::Lifecycle {
                kind: GestureEventKind::Ended,
                committed_target,
                ..
            } => *committed_target,
            _ => None,
        })
        .expect("detent target");
    assert_eq!(committed.y, 300.0);

    // 3. Swipe + height-drag + photo-transform + scroll=handoff recipes parse cleanly.
    parse_gesture_dsl("swipe(both, knee=72, resistance=0.25, commit=220)").unwrap();
    parse_gesture_dsl("height-drag(min=100, max=500, detents=120 300 480)").unwrap();
    parse_gesture_dsl("photo-transform(min-scale=1, max-scale=4, cx=200, cy=150)").unwrap();
    parse_gesture_dsl("pinch(min-delta=0.05); rotate(min-deg=6); simultaneous(0, 1)").unwrap();
    let mut handoff_rt = GestureRuntime::new();
    handoff_rt.set_platform_feel(exact_motion::gesture::PlatformFeel::ios());
    let handoff_pids = handoff_rt
        .register_dsl(
            11,
            "detents(translate, -240, -120, 0, resistance=0.2, scroll=handoff)",
        )
        .expect("scroll=handoff detent DSL");
    let handoff_gid = handoff_rt
        .primary_gesture_id(handoff_pids[0])
        .expect("primary gesture id");
    assert_eq!(handoff_rt.handoff_detent_bounds(11), Some((-240.0, 0.0)));
    let dec = handoff_rt
        .arena()
        .scroll_arbitration(handoff_gid, exact_motion::gesture::ScrollAxes::Vertical)
        .expect("scroll arbitration");
    assert!(dec.allow_simultaneous && !dec.require_scroll_failure && !dec.block_scroll_intercept);

    // 4. W1 seeded refusals: malformed syntax, unsorted detents, bad resistance,
    //    bad scroll policy, out-of-bounds index, contradiction, and combinator cycle!
    let bad_inputs = [
        "",
        "   ",
        "unknown-clause()",
        "swipe(up)",
        "swipe(right, resistance=0)",
        "detents(translate, 0, 300, 200)",
        "detents(translate, 0, 300, scroll=teleport)",
        "height-drag(min=400, max=100, detents=200)",
        "photo-transform(min-scale=0, max-scale=4)",
        "tap(taps=1); tap(taps=2); require-failure(0, 5)",
        "tap(); pan(); simultaneous(0, 1); exclusive(0, 1)",
        "tap(); pan(); sequence(0, 1); require-failure(0, 1)",
        "swipe(right",
    ];
    for bad in bad_inputs {
        let res = parse_gesture_dsl(bad);
        assert!(
            res.is_err(),
            "malformed gesture DSL {bad:?} must fail closed"
        );
        let msg = res.unwrap_err().to_string();
        assert!(!msg.is_empty(), "error Display must be actionable");
    }

    // Verify cycle refusal specifically returns CyclicRelation.
    assert!(matches!(
        parse_gesture_dsl("tap(); pan(); sequence(0, 1); require-failure(0, 1)"),
        Err(GestureError::CyclicRelation)
    ));

    // Verify failed register_dsl leaves runtime state cleanly untouched.
    let before_ta = rt.touch_action_for_node(10);
    assert!(rt.register_dsl(10, "detents(translate, 300, 100)").is_err());
    assert_eq!(rt.touch_action_for_node(10), before_ta);
    let _ = PointerSample::new(1, PointerPhase::Down, 0.0, 0.0, 0.0);
}

#[test]
fn a_refused_declaration_leaves_scrolling_and_slots_unchanged() {
    use exact_motion::gesture::MAX_RECOGNIZERS;

    let mut rt = GestureRuntime::new();
    for node in 1..=MAX_RECOGNIZERS - 3 {
        rt.register_dsl(node as u64, "pan(y)").unwrap();
    }
    let before = rt.touch_action_for_node(1);
    for dsl in [
        "pan(y); pan(y); swipe(right); pan(y)",
        "photo-transform(); pan(y)",
        "swipe(right); photo-transform()",
    ] {
        assert_eq!(
            rt.register_dsl(1, dsl),
            Err(GestureError::RecognizerLimitExceeded)
        );
        assert_eq!(rt.touch_action_for_node(1), before);
    }
    let pid = rt.register_dsl(1, "photo-transform()").unwrap()[0];
    assert_eq!(pid.0 as usize, MAX_RECOGNIZERS - 2);
    assert_eq!(rt.primary_gesture_id(pid).unwrap().0, pid.0);
}
