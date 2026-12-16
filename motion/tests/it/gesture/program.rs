//! Integration and W1 seeded-failure tests for `LLP 1215.001` Gesture Programs.

use super::observe_val;
use exact_motion::gesture::{
    rubber_band, rubber_band_inv, scale_rubber_band, scale_rubber_band_inv, swipe_displacement,
    CommitDirection, CompanionBinding, CrossingDirection, EdgeDistances, GestureError,
    GestureEventKind, GestureProgram, GestureProgramEvent, GestureRuntime, GestureScript,
    HapticKind, HapticThreshold, InputChannel, PointerPhase, PointerSample, RangeMap, ReleaseRule,
    ScriptAction, ScrollPolicy, SingleProgram, TransferBounds, SWIPE_KNEE, SWIPE_RESISTANCE,
};
use exact_motion::{
    Change, Engine, Property, SpringConfig, TimingFunction, Transition, TransitionProperty,
    Transitions, Value,
};
use std::f64::consts::FRAC_PI_2;

/// Property `1215.001/invertible-transfer-and-midflight-catch` (D1, E2, E5, P13).
#[test]
fn seeded_program_transfer_catch_and_refusals() {
    // 1. RubberBand shares scalar helper bit-for-bit with swipe_displacement.
    for &(base, delta) in &[
        (0.0, 40.0),
        (0.0, 164.0),
        (84.0, 0.0),
        (84.0, 10.0),
        (-90.0, -25.0),
    ] {
        let origin = rubber_band_inv(base, -SWIPE_KNEE, SWIPE_KNEE, SWIPE_RESISTANCE);
        let expected = if delta == 0.0 {
            base
        } else {
            rubber_band(origin + delta, -SWIPE_KNEE, SWIPE_KNEE, SWIPE_RESISTANCE)
        };
        assert_eq!(
            swipe_displacement(base, delta).to_bits(),
            expected.to_bits()
        );
    }

    // 2. Mid-flight spring catch has zero displacement jump at delta == 0,
    //    and PanX preserves Translate.{y, z(px), w(py)}.
    let mut engine = Engine::new();
    let initial_tr = Value::four(0.0, 42.0, 10.0, -5.0);
    observe_val(&mut engine, 10, Property::Translate, initial_tr, 0.0);
    let trs = Transitions(vec![Transition::new(
        TransitionProperty::All,
        0.0,
        TimingFunction::Spring(SpringConfig::default()),
    )]);
    engine.set_transitions(10, trs).expect("set_transitions");
    observe_val(
        &mut engine,
        10,
        Property::Translate,
        Value::four(200.0, 42.0, 10.0, -5.0),
        0.01,
    );
    let mid_t = 0.08;
    engine.advance(mid_t).unwrap();
    let mid_val = engine
        .value(10, Property::Translate)
        .expect("mid-flight value");
    assert!(
        mid_val.x > 5.0 && mid_val.x < 195.0,
        "expected mid-flight x, got {}",
        mid_val.x
    );

    let mut rt = GestureRuntime::new();
    rt.register(GestureProgram::default_swipe(10, CommitDirection::Positive))
        .unwrap();
    rt.step_down(
        PointerSample::new(1, PointerPhase::Down, 100.0, 50.0, mid_t),
        &[10],
        &mut engine,
    )
    .unwrap();
    let catch_t = mid_t + 0.01;
    let mut ref_eng = Engine::new();
    observe_val(&mut ref_eng, 10, Property::Translate, initial_tr, 0.0);
    ref_eng
        .set_transitions(
            10,
            Transitions(vec![Transition::new(
                TransitionProperty::All,
                0.0,
                TimingFunction::Spring(SpringConfig::default()),
            )]),
        )
        .unwrap();
    observe_val(
        &mut ref_eng,
        10,
        Property::Translate,
        Value::four(200.0, 42.0, 10.0, -5.0),
        0.01,
    );
    ref_eng.advance(catch_t).unwrap();
    let expected_caught = ref_eng.value(10, Property::Translate).unwrap();
    let began_evs = rt
        .step(
            PointerSample::new(1, PointerPhase::Move, 110.0, 50.0, catch_t),
            &mut engine,
        )
        .unwrap();
    let present_began = began_evs
        .iter()
        .find_map(|e| match e {
            GestureProgramEvent::Present { value, .. } => Some(*value),
            _ => None,
        })
        .expect("Present on Began");
    assert_eq!(
        present_began.x.to_bits(),
        expected_caught.x.to_bits(),
        "mid-flight catch must preserve x bit-for-bit at delta == 0"
    );
    assert_eq!(present_began.y, 42.0);
    assert_eq!(present_began.z, 10.0);
    assert_eq!(present_began.w, -5.0);

    let ch_evs = rt
        .step(
            PointerSample::new(1, PointerPhase::Move, 130.0, 50.0, catch_t + 0.016),
            &mut engine,
        )
        .unwrap();
    let ch_val = ch_evs
        .iter()
        .find_map(|e| match e {
            GestureProgramEvent::Present { value, .. } => Some(*value),
            _ => None,
        })
        .expect("Present on Changed");
    assert_eq!(ch_val.y, 42.0);
    assert_eq!(ch_val.z, 10.0);
    assert_eq!(ch_val.w, -5.0);
    rt.step(
        PointerSample::new(1, PointerPhase::Up, 130.0, 50.0, catch_t + 0.032),
        &mut engine,
    )
    .unwrap();

    // 3. Clamp overshoot catch: starting at caught = 120 > max = 100 must NOT teleport to 100 at Began.
    let mut clamp_eng = Engine::new();
    observe_val(
        &mut clamp_eng,
        21,
        Property::Translate,
        Value::new(120.0, 0.0),
        0.0,
    );
    let mut clamp_rt = GestureRuntime::new();
    clamp_rt
        .register(GestureProgram::Single(SingleProgram {
            node: 21,
            property: Property::Translate,
            channel: InputChannel::PanX,
            input_scale: 1.0,
            bounds: TransferBounds::Clamp {
                min: 0.0,
                max: 100.0,
            },
            release: ReleaseRule::ReturnToRest,
            spring: Some(SpringConfig::default()),
            scroll: ScrollPolicy::BlockScroll,
            haptics: Vec::new(),
            companions: Vec::new(),
            initial_value: None,
        }))
        .unwrap();
    clamp_rt
        .step_down(
            PointerSample::new(1, PointerPhase::Down, 200.0, 50.0, 0.0),
            &[21],
            &mut clamp_eng,
        )
        .unwrap();
    let ev_b = clamp_rt
        .step(
            PointerSample::new(1, PointerPhase::Move, 190.0, 50.0, 0.016),
            &mut clamp_eng,
        )
        .unwrap();
    let b_val = ev_b
        .iter()
        .find_map(|e| match e {
            GestureProgramEvent::Present { value, .. } => Some(*value),
            _ => None,
        })
        .unwrap();
    assert_eq!(b_val.x, 120.0, "Clamp catch beyond max must not teleport");
    let ev_m = clamp_rt
        .step(
            PointerSample::new(1, PointerPhase::Move, 180.0, 50.0, 0.032),
            &mut clamp_eng,
        )
        .unwrap();
    let m_val = ev_m
        .iter()
        .find_map(|e| match e {
            GestureProgramEvent::Present { value, .. } => Some(*value),
            _ => None,
        })
        .unwrap();
    assert!((m_val.x - 110.0).abs() < 1e-9);
    clamp_rt
        .step(
            PointerSample::new(1, PointerPhase::Up, 180.0, 50.0, 0.048),
            &mut clamp_eng,
        )
        .unwrap();

    // 4. RotateRadians -> Property::Rotate converts radians to degrees (+π/2 rad == +90°).
    let mut rot_eng = Engine::new();
    observe_val(&mut rot_eng, 30, Property::Rotate, Value::scalar(0.0), 0.0);
    let mut rot_rt = GestureRuntime::new();
    rot_rt
        .register(GestureProgram::Single(SingleProgram {
            node: 30,
            property: Property::Rotate,
            channel: InputChannel::RotateRadians,
            input_scale: 1.0,
            bounds: TransferBounds::Unbounded,
            release: ReleaseRule::ReturnToRest,
            spring: Some(SpringConfig::default()),
            scroll: ScrollPolicy::BlockScroll,
            haptics: Vec::new(),
            companions: Vec::new(),
            initial_value: None,
        }))
        .unwrap();
    let rot_script = GestureScript::new().two_finger(
        1,
        2,
        &[30],
        [100.0, 100.0],
        80.0,
        80.0,
        0.0,
        FRAC_PI_2,
        0.0,
        0.16,
        8,
        true,
    );
    let rot_evs = rot_script.run_runtime(&mut rot_rt, &mut rot_eng).unwrap();
    let peak_deg = rot_evs
        .iter()
        .filter_map(|e| match e {
            GestureProgramEvent::Present { value, .. } => Some(value.x),
            _ => None,
        })
        .fold(0.0_f64, f64::max);
    assert!(
        peak_deg > 70.0 && peak_deg <= 95.0,
        "RotateRadians must convert to degrees (~80-90°), got {peak_deg}"
    );

    // 5. Fail-closed parameter refusals (P13).
    let bad_programs = [
        // min > max
        GestureProgram::Single(SingleProgram {
            node: 1,
            property: Property::Translate,
            channel: InputChannel::PanX,
            input_scale: 1.0,
            bounds: TransferBounds::Clamp {
                min: 100.0,
                max: 0.0,
            },
            release: ReleaseRule::ReturnToRest,
            spring: None,
            scroll: ScrollPolicy::BlockScroll,
            haptics: Vec::new(),
            companions: Vec::new(),
            initial_value: None,
        }),
        // resistance < MIN_RESISTANCE
        GestureProgram::Single(SingleProgram {
            node: 1,
            property: Property::Translate,
            channel: InputChannel::PanX,
            input_scale: 1.0,
            bounds: TransferBounds::RubberBand {
                min: 0.0,
                max: 100.0,
                resistance: 0.0,
                hard_min: None,
                hard_max: None,
            },
            release: ReleaseRule::ReturnToRest,
            spring: None,
            scroll: ScrollPolicy::BlockScroll,
            haptics: Vec::new(),
            companions: Vec::new(),
            initial_value: None,
        }),
        // unsorted detents
        GestureProgram::Single(SingleProgram {
            node: 1,
            property: Property::Translate,
            channel: InputChannel::PanY,
            input_scale: 1.0,
            bounds: TransferBounds::Unbounded,
            release: ReleaseRule::SnapDetents {
                detents: vec![0.0, 200.0, 100.0],
                projection_tau_s: 0.15,
            },
            spring: None,
            scroll: ScrollPolicy::BlockScroll,
            haptics: Vec::new(),
            companions: Vec::new(),
            initial_value: None,
        }),
        // PanXY on scalar Height
        GestureProgram::Single(SingleProgram {
            node: 1,
            property: Property::Height,
            channel: InputChannel::PanXY,
            input_scale: 1.0,
            bounds: TransferBounds::Unbounded,
            release: ReleaseRule::ReturnToRest,
            spring: None,
            scroll: ScrollPolicy::BlockScroll,
            haptics: Vec::new(),
            companions: Vec::new(),
            initial_value: None,
        }),
        // Paint property Fill rejected
        GestureProgram::Single(SingleProgram {
            node: 1,
            property: Property::Fill,
            channel: InputChannel::PanX,
            input_scale: 1.0,
            bounds: TransferBounds::Unbounded,
            release: ReleaseRule::ReturnToRest,
            spring: None,
            scroll: ScrollPolicy::BlockScroll,
            haptics: Vec::new(),
            companions: Vec::new(),
            initial_value: None,
        }),
        // Degenerate companion RangeMap (in_min == in_max)
        GestureProgram::Single(SingleProgram {
            node: 1,
            property: Property::Translate,
            channel: InputChannel::PanY,
            input_scale: 1.0,
            bounds: TransferBounds::Unbounded,
            release: ReleaseRule::ReturnToRest,
            spring: None,
            scroll: ScrollPolicy::BlockScroll,
            haptics: Vec::new(),
            companions: vec![CompanionBinding {
                node: 2,
                property: Property::Opacity,
                map: RangeMap {
                    in_min: 100.0,
                    in_max: 100.0,
                    out_min: 0.0,
                    out_max: 1.0,
                    clamp: true,
                },
            }],
            initial_value: None,
        }),
    ];
    for (idx, p) in bad_programs.into_iter().enumerate() {
        assert!(
            matches!(rt.register(p), Err(GestureError::InvalidSpec(_))),
            "bad program #{idx} must be refused fail-closed"
        );
    }
}

/// Property `1215.001/velocity-projected-detents-and-haptics` (D2, E5, E16).
#[test]
fn seeded_detent_velocity_projection_spring_and_haptics() {
    // 1. Slow drag snaps back to 0.0; fast flick from same distance projects to 300.0!
    // Also verify Engine::end_hold_with_fallback starts an active spring with NO prior set_transitions.
    let mut eng = Engine::new();
    observe_val(&mut eng, 1, Property::Translate, Value::new(0.0, 0.0), 0.0);
    observe_val(&mut eng, 2, Property::Opacity, Value::scalar(0.0), 0.0);

    let prog =
        match GestureProgram::sheet_detents(1, Property::Translate, vec![0.0, 300.0, 600.0], 0.2) {
            GestureProgram::Single(mut s) => {
                s.companions.push(CompanionBinding {
                    node: 2,
                    property: Property::Opacity,
                    map: RangeMap {
                        in_min: 0.0,
                        in_max: 600.0,
                        out_min: 0.0,
                        out_max: 0.8,
                        clamp: true,
                    },
                });
                GestureProgram::Single(s)
            }
            _ => unreachable!(),
        };
    let mut rt = GestureRuntime::new();
    rt.register(prog).unwrap();

    // Slow drag: +100px over 0.50s -> snaps back to 0.0.
    let slow = GestureScript::new().drag(1, &[1], [50.0, 0.0], [50.0, 100.0], 0.0, 0.50, 10, true);
    let slow_evs = slow.run_runtime(&mut rt, &mut eng).unwrap();
    let slow_haptics: Vec<_> = slow_evs
        .iter()
        .filter(|e| matches!(e, GestureProgramEvent::Haptic(_)))
        .collect();
    assert!(
        slow_haptics.is_empty(),
        "starting on resting detent 0.0 must emit zero spurious haptics, got {slow_haptics:?}"
    );
    let slow_target = slow_evs
        .iter()
        .find_map(|e| match e {
            GestureProgramEvent::Lifecycle {
                kind: GestureEventKind::Ended,
                committed_target,
                ..
            } => *committed_target,
            _ => None,
        })
        .expect("slow drag committed detent");
    assert_eq!(slow_target.y, 0.0);
    assert!(
        eng.is_active(1, Property::Translate),
        "end_hold_with_fallback must start an Engine spring even without prior set_transitions"
    );

    // Fast flick: +100px over 0.06s -> velocity projects past 150 midpoint onto 300.0!
    observe_val(&mut eng, 1, Property::Translate, Value::new(0.0, 0.0), 2.0);
    let fast = GestureScript::new().drag(1, &[1], [50.0, 0.0], [50.0, 100.0], 2.0, 2.06, 6, true);
    let fast_evs = fast.run_runtime(&mut rt, &mut eng).unwrap();
    let fast_target = fast_evs
        .iter()
        .find_map(|e| match e {
            GestureProgramEvent::Lifecycle {
                kind: GestureEventKind::Ended,
                committed_target,
                ..
            } => *committed_target,
            _ => None,
        })
        .expect("fast flick committed detent");
    assert_eq!(
        fast_target.y, 300.0,
        "fast flick should project velocity onto detent 300.0"
    );
    assert!(
        eng.value(2, Property::Opacity).unwrap().x > 0.05,
        "companion scrim opacity should track sheet translation"
    );

    // 2. Abort-flick opposite commit direction cancels cleanly; Cancelled restores pre-gesture target.
    let mut sw_eng = Engine::new();
    observe_val(
        &mut sw_eng,
        5,
        Property::Translate,
        Value::new(0.0, 0.0),
        0.0,
    );
    let mut sw_rt = GestureRuntime::new();
    let sw = match GestureProgram::swipe(
        5,
        CommitDirection::Positive,
        SWIPE_KNEE,
        SWIPE_RESISTANCE,
        Some(200.0),
    ) {
        GestureProgram::Single(mut s) => {
            if let ReleaseRule::CommitThreshold {
                projection_tau_s, ..
            } = &mut s.release
            {
                *projection_tau_s = 0.15;
            }
            GestureProgram::Single(s)
        }
        _ => unreachable!(),
    };
    sw_rt.register(sw).unwrap();
    // Drag well past knee (+160px over 0.20s), then flick sharply back while still past knee
    // (+80px => presented 67.2 > 64.0) so negative velocity projects below 64.0 and aborts!
    let abort = GestureScript::new()
        .push(ScriptAction::Down {
            sample: PointerSample::new(1, PointerPhase::Down, 100.0, 50.0, 0.0),
            hit_chain: vec![5],
        })
        .push(ScriptAction::Sample(PointerSample::new(
            1,
            PointerPhase::Move,
            110.0,
            50.0,
            0.02,
        )))
        .push(ScriptAction::Sample(PointerSample::new(
            1,
            PointerPhase::Move,
            270.0,
            50.0,
            0.20,
        )))
        .push(ScriptAction::Sample(PointerSample::new(
            1,
            PointerPhase::Move,
            270.0,
            50.0,
            0.30,
        )))
        .push(ScriptAction::Sample(PointerSample::new(
            1,
            PointerPhase::Move,
            230.0,
            50.0,
            0.316,
        )))
        .push(ScriptAction::Sample(PointerSample::new(
            1,
            PointerPhase::Move,
            190.0,
            50.0,
            0.332,
        )))
        .push(ScriptAction::Sample(PointerSample::new(
            1,
            PointerPhase::Up,
            190.0,
            50.0,
            0.340,
        )));
    let abort_evs = abort.run_runtime(&mut sw_rt, &mut sw_eng).unwrap();
    let (abort_committed, abort_target) = abort_evs
        .iter()
        .find_map(|e| match e {
            GestureProgramEvent::Lifecycle {
                kind: GestureEventKind::Ended,
                committed,
                committed_target,
                ..
            } => Some((*committed, *committed_target)),
            _ => None,
        })
        .expect("abort Ended event");
    assert!(
        !abort_committed,
        "abort-flick back toward rest must NOT commit swipe"
    );
    assert_eq!(abort_target.unwrap().x, 0.0);

    // Cancel mid-drag past knee: zero commit, zero release haptics, pre-gesture target preserved.
    let cancel_script = GestureScript::new()
        .push(ScriptAction::Down {
            sample: PointerSample::new(1, PointerPhase::Down, 100.0, 50.0, 1.0),
            hit_chain: vec![5],
        })
        .push(ScriptAction::Sample(PointerSample::new(
            1,
            PointerPhase::Move,
            110.0,
            50.0,
            1.01,
        )))
        .push(ScriptAction::Sample(PointerSample::new(
            1,
            PointerPhase::Move,
            200.0,
            50.0,
            1.03,
        )))
        .push(ScriptAction::Sample(PointerSample::new(
            1,
            PointerPhase::Cancel,
            200.0,
            50.0,
            1.04,
        )));
    let cancel_evs = cancel_script.run_runtime(&mut sw_rt, &mut sw_eng).unwrap();
    let (c_committed, c_target) = cancel_evs
        .iter()
        .find_map(|e| match e {
            GestureProgramEvent::Lifecycle {
                kind: GestureEventKind::Cancelled,
                committed,
                committed_target,
                ..
            } => Some((*committed, *committed_target)),
            _ => None,
        })
        .expect("Cancelled event");
    assert!(!c_committed);
    assert!(c_target.is_none());
    assert_eq!(sw_eng.target(5, Property::Translate).unwrap().x, 0.0);

    // 3. 3-state Schmitt-trigger haptic chatter immunity + W1 fault-injected double comparison.
    let mut hap_eng = Engine::new();
    observe_val(
        &mut hap_eng,
        9,
        Property::Translate,
        Value::new(0.0, 0.0),
        0.0,
    );
    let mut hap_rt = GestureRuntime::new();
    hap_rt
        .register(GestureProgram::Single(SingleProgram {
            node: 9,
            property: Property::Translate,
            channel: InputChannel::PanX,
            input_scale: 1.0,
            bounds: TransferBounds::Unbounded,
            release: ReleaseRule::ReturnToRest,
            spring: Some(SpringConfig::default()),
            scroll: ScrollPolicy::BlockScroll,
            haptics: vec![HapticThreshold {
                value: 50.0,
                kind: HapticKind::Selection,
                hysteresis: 6.0,
                direction: CrossingDirection::Both,
            }],
            companions: Vec::new(),
            initial_value: None,
        }))
        .unwrap();
    let jitter_positions = [51.0, 49.0, 52.0, 48.0, 53.0, 40.0, 51.0];
    let mut js = GestureScript::new()
        .push(ScriptAction::Down {
            sample: PointerSample::new(1, PointerPhase::Down, 100.0, 50.0, 0.0),
            hit_chain: vec![9],
        })
        .push(ScriptAction::Sample(PointerSample::new(
            1,
            PointerPhase::Move,
            110.0,
            50.0,
            0.01,
        )));
    let mut t = 0.02;
    for &x in &jitter_positions {
        js = js.push(ScriptAction::Sample(PointerSample::new(
            1,
            PointerPhase::Move,
            110.0 + x,
            50.0,
            t,
        )));
        t += 0.01;
    }
    js = js.push(ScriptAction::Sample(PointerSample::new(
        1,
        PointerPhase::Up,
        161.0,
        50.0,
        t,
    )));
    let hap_evs = js.run_runtime(&mut hap_rt, &mut hap_eng).unwrap();
    let fired_count = hap_evs
        .iter()
        .filter(|e| matches!(e, GestureProgramEvent::Haptic(_)))
        .count();
    assert_eq!(
        fired_count, 2,
        "Schmitt trigger must fire exactly twice (initial crossing + after re-arming below 44), got {fired_count}"
    );

    // W1 fault-injected double WITHOUT hysteresis: fires on every crossing (6 times > 2) and is refused!
    let mut naive_fires = 0usize;
    let mut prev = 0.0;
    for &x in &jitter_positions {
        if (prev < 50.0 && x >= 50.0) || (prev >= 50.0 && x < 50.0) {
            naive_fires += 1;
        }
        prev = x;
    }
    assert!(
        naive_fires > 2,
        "W1 seeded failure: naive zero-hysteresis double must chatter ({naive_fires} fires)"
    );
}

/// Property `1215.001/multi-owner-recipes-unified` (D3, P12).
#[test]
fn seeded_multi_owner_recipes_and_transform_pair() {
    // 1. Two independent height_drag panels run concurrently on separate nodes in one session!
    let mut eng = Engine::new();
    observe_val(&mut eng, 10, Property::Height, Value::scalar(200.0), 0.0);
    observe_val(&mut eng, 20, Property::Height, Value::scalar(200.0), 0.0);
    let mut rt = GestureRuntime::new();
    let p1 = rt
        .register(GestureProgram::height_drag(
            10,
            100.0,
            500.0,
            vec![120.0, 300.0, 480.0],
        ))
        .unwrap();
    let p2 = rt
        .register(GestureProgram::height_drag(
            20,
            100.0,
            500.0,
            vec![120.0, 300.0, 480.0],
        ))
        .unwrap();
    assert_ne!(p1, p2);

    rt.step_down(
        PointerSample::new(1, PointerPhase::Down, 50.0, 300.0, 0.0),
        &[10],
        &mut eng,
    )
    .unwrap();
    rt.step_down(
        PointerSample::new(2, PointerPhase::Down, 250.0, 300.0, 0.005),
        &[20],
        &mut eng,
    )
    .unwrap();
    rt.step(
        PointerSample::new(1, PointerPhase::Move, 50.0, 290.0, 0.016),
        &mut eng,
    )
    .unwrap();
    rt.step(
        PointerSample::new(2, PointerPhase::Move, 250.0, 310.0, 0.020),
        &mut eng,
    )
    .unwrap();
    let m1 = rt
        .step(
            PointerSample::new(1, PointerPhase::Move, 50.0, 170.0, 0.050),
            &mut eng,
        )
        .unwrap();
    let m2 = rt
        .step(
            PointerSample::new(2, PointerPhase::Move, 250.0, 370.0, 0.054),
            &mut eng,
        )
        .unwrap();
    let v1 = m1
        .iter()
        .find_map(|e| match e {
            GestureProgramEvent::Present { value, .. } => Some(value.x),
            _ => None,
        })
        .unwrap();
    let v2 = m2
        .iter()
        .find_map(|e| match e {
            GestureProgramEvent::Present { value, .. } => Some(value.x),
            _ => None,
        })
        .unwrap();
    assert!((v1 - 320.0).abs() < 1e-6);
    assert!((v2 - 140.0).abs() < 1e-6);
    let u1 = rt
        .step(
            PointerSample::new(1, PointerPhase::Up, 50.0, 170.0, 0.250),
            &mut eng,
        )
        .unwrap();
    let u2 = rt
        .step(
            PointerSample::new(2, PointerPhase::Up, 250.0, 370.0, 0.254),
            &mut eng,
        )
        .unwrap();
    let t1 = u1
        .iter()
        .find_map(|e| match e {
            GestureProgramEvent::Lifecycle {
                committed_target, ..
            } => *committed_target,
            _ => None,
        })
        .unwrap();
    let t2 = u2
        .iter()
        .find_map(|e| match e {
            GestureProgramEvent::Lifecycle {
                committed_target, ..
            } => *committed_target,
            _ => None,
        })
        .unwrap();
    assert_eq!(t1.x, 300.0);
    assert_eq!(t2.x, 120.0);

    // 2. Log-space scale rubber-band invertibility & strict positivity.
    for &s in &[0.1, 0.5, 1.0, 2.0, 4.0, 12.0] {
        let p = scale_rubber_band(s, 1.0, 4.0, 0.35);
        assert!(p > 0.0, "scale rubber-band must stay strictly positive");
        let inv = scale_rubber_band_inv(p, 1.0, 4.0, 0.35);
        assert!(
            (inv - s).abs() < 1e-9,
            "scale_rubber_band inverse mismatch for {s}: {inv}"
        );
    }

    // 3. TransformPair photo_transform: simultaneous pan + pinch with focal-point coupling,
    //    log-space scale clamping/rubber-band, and clean release of both tokens.
    let mut photo_eng = Engine::new();
    observe_val(
        &mut photo_eng,
        30,
        Property::Translate,
        Value::four(0.0, 0.0, 5.0, -5.0),
        0.0,
    );
    observe_val(&mut photo_eng, 30, Property::Scale, Value::scalar(1.0), 0.0);
    let mut photo_rt = GestureRuntime::new();
    photo_rt
        .register(GestureProgram::photo_transform(
            30,
            [200.0, 200.0],
            1.0,
            4.0,
        ))
        .unwrap();

    // Pinch centered off-origin at (300, 200) (100px right of center [200, 200]), expanding 1x -> 2x.
    let pinch_script = GestureScript::new().two_finger(
        1,
        2,
        &[30],
        [300.0, 200.0],
        40.0,
        80.0,
        0.0,
        0.0,
        0.0,
        0.16,
        8,
        true,
    );
    let evs = pinch_script
        .run_runtime(&mut photo_rt, &mut photo_eng)
        .unwrap();
    let last_scale = evs
        .iter()
        .rev()
        .find_map(|e| match e {
            GestureProgramEvent::Present {
                property: Property::Scale,
                value,
                ..
            } => Some(value.x),
            _ => None,
        })
        .expect("scale Present event");
    let last_tr = evs
        .iter()
        .rev()
        .find_map(|e| match e {
            GestureProgramEvent::Present {
                property: Property::Translate,
                value,
                ..
            } => Some(*value),
            _ => None,
        })
        .expect("translate Present event");
    assert!(
        last_scale > 1.8 && last_scale <= 2.1,
        "expected ~2.0 scale, got {last_scale}"
    );
    assert!(
        (last_tr.x + 100.0 * (last_scale - 1.0)).abs() < 1e-6 && last_tr.y.abs() < 1e-6,
        "the contact midpoint must stay fixed while scaling around (300,200), got {:?}",
        last_tr
    );
    assert_eq!(last_tr.z, 5.0, "Translate px (z) preserved");
    assert_eq!(last_tr.w, -5.0, "Translate py (w) preserved");
    assert!(!photo_eng.is_held(30, Property::Translate));
    assert!(!photo_eng.is_held(30, Property::Scale));
}

#[test]
fn bidirectional_swipe_commits_both_ways_and_drags_back_without_sticking() {
    let mut eng = Engine::new();
    observe_val(&mut eng, 41, Property::Translate, Value::ZERO, 0.0);
    let mut rt = GestureRuntime::new();
    rt.register_dsl(41, "swipe(both, knee=64, resistance=0.2, commit=120)")
        .unwrap();

    // Swipe right past knee -> commits to +120.
    let right = GestureScript::new().drag(1, &[41], [0.0, 0.0], [100.0, 0.0], 0.0, 0.2, 10, true);
    right.run_runtime(&mut rt, &mut eng).unwrap();
    eng.advance(2.0).unwrap();
    let _ = eng.frame();
    let after_right = eng.value(41, Property::Translate).unwrap().x;
    assert!(
        (after_right - 120.0).abs() < 1.0,
        "expected commit to +120, got {after_right}"
    );

    // Drag left by 90px from +120 -> must track 1:1 (not 0.2x resistance) and settle back to 0.
    let pull_back =
        GestureScript::new().drag(2, &[41], [120.0, 0.0], [30.0, 0.0], 2.1, 2.3, 10, true);
    pull_back.run_runtime(&mut rt, &mut eng).unwrap();
    eng.advance(4.5).unwrap();
    let _ = eng.frame();
    let after_pull = eng.value(41, Property::Translate).unwrap().x;
    assert!(
        after_pull.abs() < 1.0,
        "expected pull-back from +120 to return to 0, got {after_pull}"
    );

    // Swipe left past -knee -> commits to -120 (not +120).
    let left = GestureScript::new().drag(3, &[41], [0.0, 0.0], [-100.0, 0.0], 4.6, 4.8, 10, true);
    left.run_runtime(&mut rt, &mut eng).unwrap();
    eng.advance(7.0).unwrap();
    let _ = eng.frame();
    let after_left = eng.value(41, Property::Translate).unwrap().x;
    assert!(
        (after_left + 120.0).abs() < 1.0,
        "expected left swipe to commit to -120, got {after_left}"
    );
}

#[test]
fn photo_transform_rotates_and_pans_without_double_counting() {
    let mut eng = Engine::new();
    for (prop, val) in [
        (Property::Translate, Value::ZERO),
        (Property::Scale, Value::scalar(1.0)),
        (Property::Rotate, Value::scalar(0.0)),
    ] {
        eng.observe(Change {
            node: 42,
            property: prop,
            value: val,
            velocity: None,
        })
        .unwrap();
    }
    let _ = eng.frame();

    let mut rt = GestureRuntime::new();
    rt.register_dsl(42, "photo-transform(min-scale=0.6, max-scale=3.0)")
        .unwrap();

    // Two-finger twist + pinch around center [0, 0]: Rotate ~ 45 deg, Scale ~ 1.5, Translate ~ (0, 0).
    let twist = GestureScript::new().two_finger(
        1,
        2,
        &[42],
        [0.0, 0.0],
        40.0,
        60.0,
        0.0,
        std::f64::consts::FRAC_PI_4,
        0.0,
        0.2,
        10,
        true,
    );
    twist.run_runtime(&mut rt, &mut eng).unwrap();
    eng.advance(1.5).unwrap();
    let _ = eng.frame();
    let scale = eng.value(42, Property::Scale).unwrap().x;
    let rot_deg = eng.value(42, Property::Rotate).unwrap().x;
    let tr = eng.value(42, Property::Translate).unwrap();
    assert!(
        scale > 1.35 && scale < 1.65,
        "expected ~1.5 scale, got {scale}"
    );
    assert!(
        rot_deg > 30.0 && rot_deg <= 46.0,
        "expected positive rotation degrees, got {rot_deg}"
    );
    assert!(
        tr.x.abs() < 5.0 && tr.y.abs() < 5.0,
        "centered pinch+rotate should keep translate near (0,0), got {tr:?}"
    );

    // Two-finger pure translation (+50, 0) with tiny zoom: must NOT double-count pan delta.
    let mut t = 2.0;
    let hit = [42u64];
    rt.step_down(
        PointerSample {
            pointer_id: 10,
            phase: PointerPhase::Down,
            x: -40.0,
            y: 0.0,
            time_s: t,
            edge: EdgeDistances::default(),
        },
        &hit,
        &mut eng,
    )
    .unwrap();
    rt.step_down(
        PointerSample {
            pointer_id: 11,
            phase: PointerPhase::Down,
            x: 40.0,
            y: 0.0,
            time_s: t,
            edge: EdgeDistances::default(),
        },
        &hit,
        &mut eng,
    )
    .unwrap();
    for step in 1..=10 {
        t += 0.016;
        let dx = 5.0 * step as f64;
        let ds = 0.6 * step as f64;
        rt.step(
            PointerSample {
                pointer_id: 10,
                phase: PointerPhase::Move,
                x: -40.0 + dx - ds,
                y: 0.0,
                time_s: t,
                edge: EdgeDistances::default(),
            },
            &mut eng,
        )
        .unwrap();
        rt.step(
            PointerSample {
                pointer_id: 11,
                phase: PointerPhase::Move,
                x: 40.0 + dx + ds,
                y: 0.0,
                time_s: t,
                edge: EdgeDistances::default(),
            },
            &mut eng,
        )
        .unwrap();
    }
    let after_pan_x = eng.value(42, Property::Translate).unwrap().x;
    assert!(
        after_pan_x > 30.0 && after_pan_x < 60.0,
        "2-finger pan+pinch must move ~50px (not double-counted ~100px), got {after_pan_x}"
    );
}

#[test]
fn clipped_photo_holds_its_pair_until_the_last_finger_lifts() {
    use PointerPhase::{Down, Move, Up};
    for initial_scale in [1.0, 1e-7] {
        let mut engine = Engine::new();
        for (property, value) in [
            (Property::Translate, Value::ZERO),
            (Property::Scale, Value::scalar(initial_scale)),
            (Property::Rotate, Value::ZERO),
        ] {
            observe_val(&mut engine, 42, property, value, 0.0);
        }
        let mut gestures = GestureRuntime::new();
        gestures.register_photo_drag(42).unwrap();
        let samples = [
            (1, Down, -20.0),
            (2, Down, 20.0),
            (2, Move, 22.0),
            (1, Move, -22.0),
            (2, Up, 22.0),
            (1, Move, -12.0),
            (1, Move, -2.0),
            (1, Up, 3.0),
        ];
        for (index, (id, phase, x)) in samples.into_iter().enumerate() {
            let sample = PointerSample::new(id, phase, x, 0.0, index as f64 / 60.0);
            let events = if phase == Down {
                gestures.step_down(sample, &[42], &mut engine)
            } else {
                gestures.step(sample, &mut engine)
            }
            .unwrap();
            let commits = events
                .iter()
                .filter(|event| matches!(event, GestureProgramEvent::Commit(_)))
                .count();
            assert_eq!(
                commits,
                usize::from(index == samples.len() - 1),
                "sample {index}"
            );
        }
        assert!((engine.value(42, Property::Translate).unwrap().x - 25.0).abs() < 0.001);
        assert!((engine.value(42, Property::Scale).unwrap().x / initial_scale - 1.1).abs() < 0.001);
        assert_eq!(engine.value(42, Property::Rotate).unwrap().x, 0.0);
    }
}
