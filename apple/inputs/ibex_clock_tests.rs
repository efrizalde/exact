#[cfg(not(exact_apple_canvas))]
use crate::captured;
use crate::entries::{host_deadline_ms, project_deadline};
#[cfg(not(exact_apple_canvas))]
use exact_apple_session::captured_session::Session;
use exact_engine_api::*;
use exact_scene::Metrics;
use std::sync::atomic::{AtomicU64, Ordering};

struct Measured;

impl Platform for Measured {
    fn measure(&self, text: &str, size: f32, _: f32) -> Metrics {
        Metrics {
            width: text.chars().count() as f32 * size * 0.5,
            height: size * 1.2,
            baseline: size * 0.8,
        }
    }
}

static HOST_UPTIME_BITS: AtomicU64 = AtomicU64::new(0);

unsafe extern "C" fn host_uptime() -> f64 {
    f64::from_bits(HOST_UPTIME_BITS.load(Ordering::SeqCst))
}

#[cfg(all(not(exact_apple_canvas), feature = "ibex-carrier"))]
unsafe extern "C" fn fixed_uptime() -> f64 {
    250_000_000.0
}

#[cfg(feature = "ibex-carrier")]
unsafe extern "C" fn nan_uptime() -> f64 {
    f64::NAN
}

#[cfg(feature = "ibex-carrier")]
unsafe extern "C" fn inf_uptime() -> f64 {
    f64::INFINITY
}

fn frame_wall_plan() -> Vec<u8> {
    let source = "\
type Time = { epochAtZero: number, utcOffset: number }

component App
  state ticks = 0
  state wall = 0
  resource time = exactTime() as shape Time
  action onTick
    ticks = ticks + 1
    wall = time.epochAtZero + performanceNow()
  task tick mount
    every(frame, onTick)
  view
    text `${ticks}:${floor(wall)}`
";
    contract::compile(source).unwrap().encode()
}

fn ack_revision<E: Engine>(
    session: &mut exact_apple_session::SessionState<E>,
    rev: &exact_scene::Revision,
) {
    assert_eq!(
        session.engine().unwrap().acknowledge(Acknowledgement::new(
            rev.header.session,
            rev.header.revision,
            rev.header.generation,
        )),
        Verdict::Accepted
    );
}

#[test]
fn host_deadline_ms_survives_ieee754_and_swift_nanosecond_roundtrip() {
    assert_eq!(host_deadline_ms(16.666666666666668, 0.), 16.666666666666668);
    let (when, tol) = project_deadline(
        Deadline {
            at_ms: 150.0,
            now_ms: 50.0,
            tolerance_ms: 2.0,
        },
        250_000_050.0,
        250_000_000.0,
    );
    assert!(when - 250_000_000.0 >= 150.0);
    assert!((tol - 10.0).abs() < 1e-6);

    // Witness where direct binary64 subtraction passes but Swift ns ceiling roundtrip fails.
    let swift_base = 5_000_000_000.0_f64;
    let swift_at = 50.00001049041748_f64;
    let unguarded = swift_base + swift_at;
    assert!(
        unguarded - swift_base >= swift_at,
        "witness must already pass direct subtraction"
    );
    assert!(
        ((unguarded * 1_000_000.).ceil() / 1_000_000.) - swift_base < swift_at,
        "witness must fail Swift ns roundtrip without the guard"
    );
    let guarded = host_deadline_ms(swift_at, swift_base);
    assert!(guarded - swift_base >= swift_at);
    assert!(((guarded * 1_000_000.).ceil() / 1_000_000.) - swift_base >= swift_at);

    let bases = [
        250_000_000.0_f64,
        864_000_000.0,
        2_592_000_000.0,
        8_640_000_000.0,
        swift_base,
    ];
    let deadlines = [
        1000.0 / 60.0,
        100.3,
        16.666666666666668 * 3.0,
        5_000.0 + 1000.0 / 60.0,
        swift_at,
    ];
    for base in bases {
        for at_ms in deadlines {
            let when = host_deadline_ms(at_ms, base);
            assert!(
                when - base >= at_ms,
                "direct roundtrip fell short for base={base} at_ms={at_ms}: when={when}"
            );
            let swift_quantized = (when * 1_000_000.).ceil() / 1_000_000.;
            assert!(
                swift_quantized - base >= at_ms,
                "Swift ns roundtrip fell short for base={base} at_ms={at_ms}: when={when}"
            );
            assert!(
                when - (at_ms + base) < 0.001,
                "rounding guard overshot by more than 1us for base={base} at_ms={at_ms}"
            );
        }
    }
}

#[cfg(not(exact_apple_canvas))]
#[test]
fn captured_post_open_and_deferred_lends_preserve_wall_time_and_active_wakes() {
    let plan = frame_wall_plan();
    let known_epoch = 1_700_000_000_000.0_f64;
    let uptime = 250_000_000.0_f64;

    // 1. Open with launch wall time FIRST, then lend device uptime (the production startup order).
    let engine = exact_apple_session::core_engine(
        &plan,
        1,
        Box::new(Measured),
        Viewport {
            width: 390.,
            height: 700.,
            font: 17.,
        },
    )
    .unwrap();
    let mut session = Session::prepared::<true>(engine).unwrap();
    assert_eq!(
        session.engine().unwrap().engine.set_time(known_epoch, 0.),
        Verdict::Accepted
    );
    assert_eq!(session.engine().unwrap().engine.wall_time().0, known_epoch);
    let rev0 = session.take().unwrap();
    let mut snap = exact_scene::Snapshot::default();
    snap.apply(&rev0).unwrap();
    ack_revision(&mut session, &rev0);

    HOST_UPTIME_BITS.store(uptime.to_bits(), Ordering::SeqCst);
    #[cfg(feature = "ibex-carrier")]
    {
        assert!(!captured::lend(&mut session, nan_uptime, |e| e.now_ms()));
        assert!(!captured::lend(&mut session, inf_uptime, |e| e.now_ms()));
        assert_eq!(session.uptime_at_zero(), 0.);
    }
    assert!(captured::lend(&mut session, host_uptime, |e| e.now_ms()));
    let base = session.uptime_at_zero();
    #[cfg(feature = "ibex-carrier")]
    {
        let elapsed = uptime - base;
        assert!(
            elapsed >= 0. && elapsed < 5_000.,
            "post-open base must anchor near session creation: elapsed={elapsed}"
        );
    }

    let mut when = 0.0_f64;
    let mut leeway = 0.0_f64;
    let arm1_ptr = captured::deadline(&mut session, uptime, &mut when, &mut leeway);
    assert!(!arm1_ptr.is_null());
    let arm1 = unsafe { Box::from_raw(arm1_ptr) };

    // Invalid replacements after commit must fail without retiring the active arm (B1).
    #[cfg(feature = "ibex-carrier")]
    {
        assert!(!captured::lend(&mut session, nan_uptime, |e| e.now_ms()));
        assert!(!captured::lend(&mut session, inf_uptime, |e| e.now_ms()));
        assert_eq!(session.uptime_at_zero(), base);
        let mut when_check = 0.0_f64;
        let mut leeway_check = 0.0_f64;
        let arm_check_ptr =
            captured::deadline(&mut session, uptime, &mut when_check, &mut leeway_check);
        assert!(!arm_check_ptr.is_null());
        let arm_check = unsafe { Box::from_raw(arm_check_ptr) };
        assert!(unsafe { captured::exact_armed_deadline_same(&*arm1, &*arm_check) });
        assert_eq!(when_check, when);
    }

    // Firing the original arm at Swift-quantized host time succeeds and keeps wall time anchored.
    let swift_when = (when * 1_000_000.).ceil() / 1_000_000.;
    HOST_UPTIME_BITS.store(swift_when.to_bits(), Ordering::SeqCst);
    let mut ran = false;
    assert!(
        captured::run_wake(&mut session, *arm1, swift_when, &mut ran),
        "original arm must still fire after rejected replacement lends"
    );
    assert!(ran);
    let rev1 = session.take().unwrap();
    snap.apply(&rev1).unwrap();
    ack_revision(&mut session, &rev1);
    let text = snap
        .all_reading_order()
        .into_iter()
        .filter_map(|id| snap.row::<exact_scene::Text>(id).map(|(_, s)| s.clone()))
        .next()
        .expect("text row after post-open wake");
    let (ticks, wall) = text.split_once(':').unwrap();
    assert_eq!(ticks, "1");
    #[cfg(feature = "ibex-carrier")]
    {
        let diff = wall.parse::<f64>().unwrap() - known_epoch;
        assert!(
            diff >= 0. && diff < 10_000.,
            "post-open wall time must exclude 250M ms uptime; diff={diff}"
        );
    }

    // Repeated valid lend preserves base; early wake is still refused.
    HOST_UPTIME_BITS.store((swift_when + 25.0).to_bits(), Ordering::SeqCst);
    assert!(captured::lend(&mut session, host_uptime, |e| e.now_ms()));
    assert_eq!(session.uptime_at_zero(), base);
    let mut when2 = 0.0_f64;
    let mut leeway2 = 0.0_f64;
    let arm2_ptr = captured::deadline(&mut session, swift_when, &mut when2, &mut leeway2);
    assert!(!arm2_ptr.is_null());
    let arm2 = unsafe { Box::from_raw(arm2_ptr) };
    let mut ran_early = false;
    assert!(!captured::run_wake(
        &mut session,
        *arm2,
        when2 - 1.0,
        &mut ran_early
    ));
    assert!(!ran_early);

    // 2. Pre-open deferred lend refuses non-finite samples and anchors across open().
    let deferred_engine = exact_apple_session::core_engine(
        &plan,
        2,
        Box::new(Measured),
        Viewport {
            width: 390.,
            height: 700.,
            font: 17.,
        },
    )
    .unwrap();
    let mut deferred = Session::prepared::<false>(deferred_engine).unwrap();
    HOST_UPTIME_BITS.store(uptime.to_bits(), Ordering::SeqCst);
    #[cfg(feature = "ibex-carrier")]
    {
        assert!(!captured::lend(&mut deferred, nan_uptime, |e| e.now_ms()));
        assert_eq!(deferred.uptime_at_zero(), 0.);
    }
    assert!(captured::lend(&mut deferred, host_uptime, |e| e.now_ms()));
    assert!(deferred.open("/"));
    assert_eq!(
        deferred.engine().unwrap().engine.set_time(known_epoch, 0.),
        Verdict::Accepted
    );
    #[cfg(feature = "ibex-carrier")]
    {
        let boot_now = deferred.engine().unwrap().engine.now_ms();
        let expected_boot = uptime - deferred.uptime_at_zero();
        assert!(
            boot_now < 5_000. && (boot_now - expected_boot).abs() < 1e-6,
            "deferred open must boot at anchored elapsed time, got now={boot_now} expected={expected_boot}"
        );
    }
    let drev0 = deferred.take().unwrap();
    let mut dsnap = exact_scene::Snapshot::default();
    dsnap.apply(&drev0).unwrap();
    ack_revision(&mut deferred, &drev0);
    let mut dwhen = 0.0_f64;
    let mut dleeway = 0.0_f64;
    let darm_ptr = captured::deadline(&mut deferred, uptime, &mut dwhen, &mut dleeway);
    assert!(!darm_ptr.is_null());
    let darm = unsafe { Box::from_raw(darm_ptr) };
    #[cfg(feature = "ibex-carrier")]
    assert!(
        darm.time.at_ms < 5_000.,
        "deferred engine deadline must exclude 250M ms uptime: {}",
        darm.time.at_ms
    );
    HOST_UPTIME_BITS.store(dwhen.to_bits(), Ordering::SeqCst);
    let mut dran = false;
    assert!(captured::run_wake(&mut deferred, *darm, dwhen, &mut dran));
    assert!(dran);
    let drev1 = deferred.take().unwrap();
    dsnap.apply(&drev1).unwrap();
    let dtext = dsnap
        .all_reading_order()
        .into_iter()
        .filter_map(|id| dsnap.row::<exact_scene::Text>(id).map(|(_, s)| s.clone()))
        .next()
        .expect("deferred text row after wake");
    let (dticks, dwall) = dtext.split_once(':').unwrap();
    assert_eq!(dticks, "1");
    #[cfg(feature = "ibex-carrier")]
    {
        let diff = dwall.parse::<f64>().unwrap() - known_epoch;
        assert!(
            diff >= 0. && diff < 10_000.,
            "deferred wall time must exclude 250M ms uptime; diff={diff}"
        );
    }

    // 3. P13: Core Ended refusal on an unanchored retired engine leaves uptime_at_zero untouched.
    let retired_engine = exact_apple_session::core_engine(
        &plan,
        3,
        Box::new(Measured),
        Viewport {
            width: 390.,
            height: 700.,
            font: 17.,
        },
    )
    .unwrap();
    let mut retired = Session::prepared::<true>(retired_engine).unwrap();
    let mut steps = 0usize;
    while !retired.engine().unwrap().engine.retire_step() {
        steps += 1;
        assert!(steps < 10_000);
    }
    assert!(!captured::lend(&mut retired, host_uptime, |e| e.now_ms()));
    assert_eq!(retired.uptime_at_zero(), 0.);
    assert!(std::str::from_utf8(retired.error_output())
        .unwrap()
        .contains("Ended"));
}

#[cfg(all(not(exact_apple_canvas), feature = "ibex-carrier"))]
#[test]
fn captured_lend_floors_committed_clock_even_without_pending_timer() {
    let source = "\
component App
  state armed = false
  state fired = 0
  action start
    armed = true
  action done
    fired = fired + 1
  task wait when armed
    after(100, done)
  view
    column
      button \"Start\" press=start testId=\"go\"
      text `${fired}`
";
    let plan = contract::compile(source).unwrap().encode();
    let mut engine = exact_apple_session::core_engine(
        &plan,
        4,
        Box::new(Measured),
        Viewport {
            width: 390.,
            height: 700.,
            font: 17.,
        },
    )
    .unwrap();
    engine.set_boot_clock(5_000.);
    let mut session = Session::prepared::<true>(engine).unwrap();
    assert_eq!(session.engine().unwrap().engine.now_ms(), 5_000.);
    assert!(session.engine().unwrap().engine.deadline().is_none());

    let rev = session.take().unwrap();
    let mut snap = exact_scene::Snapshot::default();
    snap.apply(&rev).unwrap();
    ack_revision(&mut session, &rev);

    let uptime = 250_000_000.0_f64;
    assert!(captured::lend(&mut session, fixed_uptime, |e| e.now_ms()));
    let base = session.uptime_at_zero();
    assert!(
        uptime - base >= 5_000.,
        "anchor must floor by committed now_ms even with no pending timer: elapsed={}",
        uptime - base
    );

    let Ok(Answered::Node(Some(go))) = session.engine().unwrap().sync(Question::Find {
        test_id: "go".into(),
    }) else {
        panic!("missing go button");
    };
    assert!(session.post(Event::Press { node: go }));
    assert!(session.run());

    let mut when = 0.0_f64;
    let mut leeway = 0.0_f64;
    let arm_ptr = captured::deadline(&mut session, uptime, &mut when, &mut leeway);
    assert!(!arm_ptr.is_null());
    let _arm = unsafe { Box::from_raw(arm_ptr) };
    let delay = when - uptime;
    assert!(
        delay >= 95. && delay < 200.,
        "100ms timer must project ~100ms ahead of uptime, not +5000ms: delay={delay}"
    );
}

#[cfg(all(exact_apple_canvas, feature = "ibex-carrier"))]
#[test]
fn canvas_entries_anchor_live_clock_and_project_deadlines() {
    use exact_apple_session::canvas::Interim as CanvasEngine;
    use exact_core_engine::CoreDrawing;
    use std::ffi::c_void;

    let plan = contract::compile(
        "component App\n  state ticks = 0\n  action tick\n    ticks = ticks + 1\n  task wait when ticks == 0\n    after(50, tick)\n  view\n    column\n      canvas surface=tile width=40 height=40\n      text `${ticks}`\n",
    )
    .unwrap()
    .encode();
    let core = exact_apple_session::core_engine(
        &plan,
        12,
        Box::new(Measured),
        Viewport {
            width: 390.,
            height: 700.,
            font: 17.,
        },
    )
    .unwrap();
    let engine: CanvasEngine =
        CoreDrawing::new(core, DrawSession::new(12).advance(), &["tile"], 1.).unwrap();
    let mut session = exact_apple_session::Session::prepared::<true>(engine).unwrap();
    let pub0 = session
        .engine()
        .unwrap()
        .engine
        .take_canvas_revision()
        .unwrap()
        .unwrap();
    let mut snap = exact_scene::Snapshot::default();
    snap.apply(&pub0.scene).unwrap();
    assert_eq!(
        session
            .engine()
            .unwrap()
            .engine
            .acknowledge_canvas(&pub0.acknowledgement),
        Verdict::Accepted
    );

    let uptime = 250_000_000.0_f64;
    HOST_UPTIME_BITS.store(uptime.to_bits(), Ordering::SeqCst);
    let raw = (&mut session as *mut exact_apple_session::Session).cast::<c_void>();
    unsafe {
        assert!(!crate::entries::exact_session_live_clock(raw, nan_uptime));
        assert!(crate::entries::exact_session_live_clock(raw, host_uptime));
    }
    let base = session.uptime_at_zero();
    assert!(uptime - base >= 0. && uptime - base < 5_000.);

    #[cfg(not(exact_canvas_seek))]
    unsafe {
        let mut when = 0.0_f64;
        let mut leeway = 0.0_f64;
        assert!(crate::entries::exact_session_deadline(
            raw,
            uptime,
            &mut when,
            &mut leeway
        ));
        assert!(
            when - base >= 50.0 && when - base < 50.001,
            "Canvas deadline must project 50ms target without rounding short: {}",
            when - base
        );
        let fire_at = when.max(uptime);
        HOST_UPTIME_BITS.store(fire_at.to_bits(), Ordering::SeqCst);
        assert!(crate::entries::exact_session_wake(raw, fire_at));
        let now_after = session.engine().unwrap().engine.now_ms();
        assert!(
            (now_after - (fire_at - base)).abs() < 1.0,
            "non-seek Canvas wake must advance to translated time, got {now_after} vs {}",
            fire_at - base
        );
    }
    #[cfg(exact_canvas_seek)]
    unsafe {
        let mut when = 0.0_f64;
        let mut leeway = 0.0_f64;
        let mut token: *mut ArmedDeadline = std::ptr::null_mut();
        assert!(crate::entries::exact_canvas_deadline(
            raw,
            uptime,
            &mut when,
            &mut leeway,
            &mut token
        ));
        assert!(!token.is_null());
        let arm = Box::from_raw(token);
        assert!(
            when - base >= 50.0 && when - base < 50.001,
            "seek Canvas deadline must project 50ms target without rounding short: {}",
            when - base
        );
        let fire_at = when.max(uptime);
        HOST_UPTIME_BITS.store(fire_at.to_bits(), Ordering::SeqCst);
        let mut ran = false;
        assert!(crate::entries::exact_canvas_wake(
            raw, &*arm, fire_at, &mut ran
        ));
        assert!(ran);
    }
    let pub1 = session
        .engine()
        .unwrap()
        .engine
        .take_canvas_revision()
        .unwrap()
        .expect("Canvas publication after 50ms timer wake");
    snap.apply(&pub1.scene).unwrap();
    let text = snap
        .all_reading_order()
        .into_iter()
        .filter_map(|id| snap.row::<exact_scene::Text>(id).map(|(_, s)| s.clone()))
        .next()
        .expect("Canvas text after wake");
    assert_eq!(text, "1");
}
