use super::harness::*;
use exact_core_engine::CoreEngine;
use exact_engine_api::*;

type CapturedClock = CoreEngine;

const TIMER: &str = r#"component App:
  state identity = 1
  state count = 0
  state draft = "start"
  state visible = true
  action add:
    count = count + 1
  action edit(v: string):
    draft = v
  action hide:
    visible = false
  task tick when visible key=draft:
    after(10, add)
  view:
    column testId="root":
      input value=draft input=edit testId="field" aria-label="Draft"
      button press=add testId="add":
        text "Add"
      button press=hide testId="hide":
        text "Hide"
      text `${count}` testId="state"
"#;

fn wake(e: &mut impl Deadlines, arm: ArmedDeadline, now_ms: f64) -> Verdict {
    let posted = e.post_deadline(arm, now_ms);
    if posted == Verdict::Queued {
        e.run()
    } else {
        posted
    }
}

#[test]
fn completion_plain_deadline_receiver_keeps_legacy_seek_without_capturing() {
    let mut d = Drive::new(interim(TIMER, 7));
    assert_eq!(d.e.deadline().unwrap().at_ms, 10.);
    assert_eq!(d.e.armed_deadline(), None);
    let mut clock = Drive::new(captured::<true, false>(TIMER, 7));
    let arm = clock.e.armed_deadline().unwrap();
    assert_eq!(d.e.post_deadline(arm, 10.), Verdict::AppRefused);
    assert_eq!(d.e.run(), Verdict::Idle);
    assert_eq!(
        event(&mut d.e, Event::Clock { by_ms: Some(10.) }),
        Verdict::Accepted
    );
    assert_eq!(d.e.state(&["count".into()]).unwrap(), ["1"]);
}

#[test]
fn a_scroll_and_shown_selection_does_not_install_a_clock() {
    fn refuses_clock<E: Inspect>(d: &mut Drive<E>) -> Result<(), String> {
        let before = d.capture();
        let turns = d.e.turns(0);
        let verdict = d.e.post(Event::Clock { by_ms: Some(10.) });
        if verdict != Verdict::AppRefused {
            return Err(format!("raw clock post returned {verdict:?}"));
        }
        if d.e.run() != Verdict::Idle {
            return Err("clock refusal left work queued".into());
        }
        unchanged(&before, &d.capture(), verdict)?;
        if d.e.turns(0) != turns {
            return Err("clock refusal changed the journal".into());
        }
        Ok(())
    }

    let source = format!(
        "{SOURCE}      scroll overflow=\"auto\" width=64 height=32 testId=\"scroll\":\n        text \"On screen\"\n"
    );
    let engine = captured::<false, true>(&source, 7);
    let mut d = Drive::new(engine);
    refuses_clock(&mut d).unwrap();
    let node = node(&mut d.e, "scroll");
    let scroll = Event::Scroll {
        node,
        motion: ScrollMotion::End,
        position: None,
    };
    for queued in [1, 8] {
        for _ in 0..queued {
            assert_eq!(d.e.post(scroll.clone()), Verdict::Queued);
        }
        assert_eq!(
            d.e.post(Event::Clock { by_ms: Some(10.) }),
            Verdict::AppRefused
        );
        for _ in 0..queued {
            assert_eq!(d.e.run(), Verdict::Accepted);
        }
        assert_eq!(d.e.run(), Verdict::Idle);
    }
    d.usable();

    let mut seed = Drive::new(interim(&source, 7));
    assert_eq!(
        refuses_clock(&mut seed),
        Err("raw clock post returned Queued".into())
    );
}

#[test]
fn a_selected_wake_and_scroll_keep_their_queue_order() {
    let source = format!(
        "{TIMER}      scroll overflow=\"auto\" width=64 height=32 testId=\"scroll\":\n        text \"On screen\"\n"
    );
    for wake_first in [false, true] {
        let engine = captured::<true, true>(&source, 7);
        let mut d = Drive::new(engine);
        let node = node(&mut d.e, "scroll");
        let arm = d.e.armed_deadline().unwrap();
        let scroll = Event::Scroll {
            node,
            motion: ScrollMotion::End,
            position: None,
        };
        if wake_first {
            assert_eq!(d.e.post_deadline(arm, 10.), Verdict::Queued);
            assert_eq!(d.e.post(scroll), Verdict::Queued);
        } else {
            assert_eq!(d.e.post(scroll), Verdict::Queued);
            assert_eq!(d.e.post_deadline(arm, 10.), Verdict::Queued);
        }
        assert_eq!(d.e.run(), Verdict::Accepted);
        let second = if wake_first {
            Verdict::Accepted
        } else {
            Verdict::OwnerGone
        };
        assert_eq!(d.e.run(), second);
        assert_eq!(d.e.run(), Verdict::Idle);
        if !wake_first {
            let current = d.e.armed_deadline().unwrap();
            assert_eq!(wake(&mut d.e, current, 10.), Verdict::Accepted);
        }
        assert_eq!(d.e.state(&["count".into()]).unwrap(), ["1"]);
    }
}

#[test]
fn completion_accepted_turn_retires_an_arm_at_the_same_deadline() {
    let mut d = Drive::new(captured::<true, false>(TIMER, 7));
    let arm = d.e.armed_deadline().unwrap();
    assert_eq!(
        event(&mut d.e, Event::Clock { by_ms: Some(0.) }),
        Verdict::Accepted
    );
    let next = d.e.armed_deadline().unwrap();
    assert_eq!(next.time, arm.time);
    assert_ne!(next.owner, arm.owner);
    no_clock_change(&mut d, |e| wake(e, arm, 10.), Verdict::OwnerGone);
    assert_eq!(wake(&mut d.e, next, 10.), Verdict::Accepted);
    assert_eq!(d.e.state(&["count".into()]).unwrap(), ["1"]);
}

fn clocks(real: bool) {
    let mut d = Drive::new(captured::<true, false>(TIMER, 7));
    let start = std::time::Instant::now();
    if real {
        assert_eq!(
            d.e.live_clock(Box::new(
                move || 1000. + start.elapsed().as_secs_f64() * 1000.
            )),
            Verdict::Accepted
        );
    }
    let deadline = d.e.deadline().unwrap();
    assert!(deadline.at_ms.is_finite());
    assert!(deadline.tolerance_ms >= 0.);
    let before = d.capture();
    let verdict = event(&mut d.e, Event::Clock { by_ms: Some(-1.) });
    let after = d.capture();
    unchanged(&before, &after, verdict).unwrap();
    assert_eq!(d.e.state(&["count".into()]).unwrap(), ["0"]);
    if real {
        let node = node(&mut d.e, "add");
        assert_eq!(
            d.e.post_at(Event::Press { node }, deadline.now_ms),
            Verdict::Queued
        );
        assert_eq!(d.e.run(), Verdict::Accepted);
        assert_eq!(d.e.state(&["count".into()]).unwrap(), ["1"]);
    } else {
        d.usable();
        assert_eq!(d.e.state(&["count".into()]).unwrap(), ["1"]);
    }
    if real {
        let due = d.e.armed_deadline().unwrap();
        let wait = due.time.at_ms - (1000. + start.elapsed().as_secs_f64() * 1000.);
        if wait > 0. {
            std::thread::sleep(std::time::Duration::from_secs_f64(wait / 1000.));
        }
        let now = 1000. + start.elapsed().as_secs_f64() * 1000.;
        assert_eq!(wake(&mut d.e, due, now), Verdict::Accepted);
        assert_eq!(d.e.state(&["count".into()]).unwrap(), ["2"]);
        assert_eq!(d.e.deadline(), None);
    }
    if !real {
        // Cancel the task's owner before its previously armed wake. Clock is current input:
        // it is accepted, but the cancelled task cannot act.
        assert_eq!(press(&mut d.e, "hide"), Verdict::Accepted);
        d.capture();
        let before = d.capture();
        assert_eq!(
            event(&mut d.e, Event::Clock { by_ms: Some(10.) }),
            Verdict::Accepted
        );
        let after = d.capture();
        assert_eq!(before.state, after.state);
        assert_eq!(before.scene.header.revision, after.scene.header.revision);
        assert_eq!(d.e.deadline(), None);
    }
}
#[test]
pub(super) fn completion_deadlines_use_both_seek_and_platform_monotonic_clocks() {
    clocks(false);
    clocks(true);
}

#[test]
pub(super) fn completion_captured_clock_checks_session_and_keeps_the_current_arm() {
    let mut origin = Drive::new(captured::<true, false>(TIMER, 8));
    let mut target = Drive::new(captured::<true, false>(TIMER, 7));
    let old = origin.e.armed_deadline().unwrap();
    let unselected = target.e.turns(0);
    assert_eq!(
        target.e.post_deadline(old, old.time.at_ms),
        Verdict::WrongSession
    );
    assert_eq!(target.e.run(), Verdict::Idle);
    assert_eq!(target.e.turns(0), unselected);
    let current = target.e.armed_deadline().unwrap();
    let before = target.capture();
    let turns = target.e.turns(0);
    assert_eq!(
        wake(&mut target.e, old, old.time.at_ms),
        Verdict::WrongSession
    );
    let after = target.capture();
    unchanged(&before, &after, Verdict::WrongSession).unwrap();
    assert_eq!(target.e.turns(0), turns);
    assert_eq!(target.e.armed_deadline(), Some(current));
    assert_eq!(
        wake(&mut target.e, current, current.time.at_ms),
        Verdict::Accepted
    );
    target.usable();
    // An invalid clock refusal did not poison either engine.
    origin.usable();
}

fn no_clock_change(
    d: &mut Drive<CapturedClock>,
    input: impl FnOnce(&mut CapturedClock) -> Verdict,
    expected: Verdict,
) {
    let before = d.capture();
    let arm = d.e.armed_deadline();
    let turns = d.e.turns(0);
    let verdict = input(&mut d.e);
    assert_eq!(verdict, expected);
    let after = d.capture();
    unchanged(&before, &after, verdict).unwrap();
    assert_eq!(d.e.turns(0), turns);
    assert_eq!(d.e.armed_deadline(), arm);
}

#[test]
fn completion_clock_refuses_aliased_reopen_and_consumes_each_repeating_arm_once() {
    let timer = TIMER.replace("after(10, add)", "every(10, add)");
    let mut origin = Drive::new(captured::<true, false>(&timer, 7));
    let mut target = Drive::new(captured::<true, false>(&timer, 7));
    let old = origin.e.armed_deadline().unwrap();
    let first = target.e.armed_deadline().unwrap();
    assert_eq!(first.time, old.time);
    assert_eq!(first.owner, old.owner);
    let at = old.time.at_ms;
    no_clock_change(&mut target, |e| wake(e, old, at), Verdict::StaleGeneration);
    for beat in 1..=3 {
        let current = target.e.armed_deadline().unwrap();
        let at = current.time.at_ms;
        assert_eq!(at, 10. * f64::from(beat));
        assert_eq!(wake(&mut target.e, current, at), Verdict::Accepted);
        assert_eq!(
            target.e.state(&["count".into()]).unwrap(),
            [beat.to_string()]
        );
        no_clock_change(&mut target, |e| wake(e, current, at), Verdict::OwnerGone);
    }
}

#[test]
fn completion_clock_refuses_earlier_later_equal_and_cancelled_rearms() {
    let timer = TIMER.replace(
        "  task tick when visible key=draft:
    after(10, add)",
        r#"  task base when visible key=draft:
    after(20, add)
  task earlier when visible && draft == "early":
    after(10, add)"#,
    );
    let mut d = Drive::new(captured::<true, false>(&timer, 7));
    let field = node(&mut d.e, "field");
    for (text, from, to) in [("early", 20., 10.), ("late", 10., 20.), ("same", 20., 20.)] {
        let old = d.e.armed_deadline().unwrap();
        assert_eq!(old.time.at_ms, from);
        let edit = Event::Text {
            node: field,
            text: text.into(),
        };
        assert_eq!(d.e.post(edit), Verdict::Queued);
        assert_eq!(d.e.post_deadline(old, from), Verdict::Queued);
        assert_eq!(d.e.run(), Verdict::Accepted);
        let current = d.e.armed_deadline().unwrap();
        assert_eq!(current.time.at_ms, to);
        let turns = d.e.turns(0);
        assert_eq!(d.e.run(), Verdict::OwnerGone);
        assert_eq!(d.e.turns(0), turns);
        assert_eq!(d.e.armed_deadline(), Some(current));
        assert_eq!(d.e.state(&["count".into()]).unwrap(), ["0"]);
    }
    let old = d.e.armed_deadline().unwrap();
    assert_eq!(press(&mut d.e, "hide"), Verdict::Accepted);
    assert_eq!(d.e.deadline(), None);
    no_clock_change(&mut d, |e| wake(e, old, 20.), Verdict::OwnerGone);
}

#[test]
fn completion_captured_live_clock_refuses_raw_and_invalid_firings() {
    let mut d = Drive::new(captured::<true, false>(TIMER, 7));
    assert_eq!(d.e.live_clock(Box::new(|| 10.)), Verdict::Accepted);
    let current = d.e.armed_deadline().unwrap();
    for by_ms in [None, Some(10.)] {
        no_clock_change(
            &mut d,
            |e| e.post(Event::Clock { by_ms }),
            Verdict::AppRefused,
        );
    }
    no_clock_change(&mut d, |e| wake(e, current, -1.), Verdict::AppRefused);

    let mut queued = 0;
    while d.e.post(Event::Back) == Verdict::Queued {
        queued += 1;
    }
    assert!(queued > 0);
    assert_eq!(
        d.e.post_deadline(current, current.time.at_ms),
        Verdict::QueueFull
    );
    assert_eq!(d.e.armed_deadline(), Some(current));
    for _ in 0..queued {
        assert_eq!(d.e.run(), Verdict::Accepted);
    }
    assert_eq!(d.e.run(), Verdict::Idle);
    assert_eq!(d.e.state(&["count".into()]).unwrap(), ["1"]);
    assert_eq!(d.e.deadline(), None);
    no_clock_change(
        &mut d,
        |e| wake(e, current, current.time.at_ms),
        Verdict::OwnerGone,
    );
    let turns = d.e.turns(0);
    let Cause::ClockFired(firing) = &turns[1].cause else {
        panic!("the equal-time timer runs before the first queued input");
    };
    super::closed_clock((**firing).clone());
    assert_eq!(d.e.replay_clock_step(firing), Verdict::AppRefused);
    assert_eq!(d.e.turns(0), turns);

    let mut quiet = Drive::new(captured::<true, false>(SOURCE, 7));
    assert_eq!(quiet.e.live_clock(Box::new(|| 10.)), Verdict::Accepted);
    assert_eq!(quiet.e.armed_deadline(), None);
    no_clock_change(
        &mut quiet,
        |e| e.post(Event::Clock { by_ms: Some(10.) }),
        Verdict::AppRefused,
    );
}

#[test]
pub(super) fn completion_explorer_restored_timer_instance_alias() {
    use exact_model::{Answer, Call, Command, Schedule};
    use std::collections::BTreeMap;
    let source = include_str!("../../../../explore-engine/apps/timer.contract");
    for (script, expected, text) in [
        (
            "schedule",
            Verdict::StaleGeneration,
            include_str!(
                "../../../../explore-engine/tests/regression/restored-timer-instance-alias.schedule"
            ),
        ),
        (
            "control",
            Verdict::Accepted,
            include_str!(
                "../../../../explore-engine/tests/regression/restored-timer-instance-alias.control"
            ),
        ),
    ] {
        let schedule = Schedule::from_text(text).unwrap();
        let boot = || {
            let mut e = captured::<true, false>(source, 7);
            e.open("/").unwrap();
            e
        };
        let mut engine = Some(boot());
        let mut arms = BTreeMap::new();
        let mut queued = None;
        let mut deliveries = 0;
        for command in schedule.commands {
            match command {
                Command::Create { .. } => {} // The named fixture mounts its own owner.
                Command::Call {
                    call: Call::Posted,
                    action: 0,
                    ..
                } => {
                    let e = engine.as_mut().unwrap();
                    assert!(queued.replace(node(e, "ask")).is_none());
                }
                Command::Drain => {
                    let e = engine.as_mut().unwrap();
                    assert_eq!(
                        event(
                            e,
                            Event::Press {
                                node: queued.take().unwrap()
                            }
                        ),
                        Verdict::Accepted
                    );
                    let arm = e.armed_deadline().unwrap();
                    let ticket = arms.len() as u64 + 1;
                    arms.insert(ticket, arm);
                }
                Command::End => assert!(engine.take().is_some()),
                Command::Restore => assert!(engine.replace(boot()).is_none()),
                Command::Deliver { ticket, completion } => {
                    assert_eq!(completion.answer, Answer::Value(1));
                    assert_eq!(completion.sequence, 0);
                    assert_eq!(arms[&1].time, arms[&2].time);
                    let e = engine.as_mut().unwrap();
                    let arm = &arms[&ticket];
                    let verdict = wake(e, *arm, arm.time.at_ms);
                    assert_eq!(verdict, expected);
                    let p0 = if verdict == Verdict::Accepted {
                        "1"
                    } else {
                        "0"
                    };
                    assert_eq!(e.state(&["p0".into()]).unwrap(), [p0]);
                    deliveries += 1;
                }
                other => panic!("unexpected clock explorer command {other:?}"),
            }
        }
        assert_eq!(deliveries, 1);
        println!("restored-timer-instance-alias {script}: {expected:?}");
    }
}

#[test]
fn completion_clock_refuses_an_arm_cancelled_by_a_viewport_commit() {
    let timer = TIMER.replace(
        "component App:",
        "type Window = {\n  width: number,\n}\n\ncomponent App:\n  resource viewport = exactViewport() as shape Window",
    ).replace("when visible key=draft:", "when viewport.width < 400 key=draft:");
    fn check(timer: &str, resize: impl Fn(&mut CapturedClock, Viewport) -> Verdict) {
        let mut d = Drive::new(captured::<true, false>(timer, 7));
        let old = d.e.armed_deadline().unwrap();
        let at = old.time.at_ms;
        let mut wide = DEFAULT_VIEWPORT;
        wide.width = 600.;
        assert_eq!(resize(&mut d.e, wide), Verdict::Accepted);
        assert_eq!(d.e.deadline(), None);
        // The carrier has not yet read the cancellation or re-arm.
        let turns = d.e.turns(0);
        assert_eq!(wake(&mut d.e, old, at), Verdict::OwnerGone);
        assert_eq!(d.e.turns(0), turns);
        assert_eq!(resize(&mut d.e, DEFAULT_VIEWPORT), Verdict::Accepted);
        let current = d.e.armed_deadline().unwrap();
        assert_eq!(current.time, old.time);
        assert_eq!(wake(&mut d.e, old, at), Verdict::OwnerGone);
        assert_eq!(wake(&mut d.e, current, at), Verdict::Accepted);
        assert_eq!(d.e.state(&["count".into()]).unwrap(), ["1"]);
    }

    check(&timer, Engine::resize);
    #[cfg(exact_native)]
    check(&timer, |engine, viewport| {
        engine.resize_with_insets(viewport, SafeAreaInsets::default())
    });
    #[cfg(exact_native)]
    check(&timer, |engine, viewport| {
        engine.resize_with_window_insets(viewport, SafeAreaInsets::default(), Default::default())
    });
}

#[test]
fn timer_geometry_reads_the_last_published_size_on_mount_and_after_reflow() {
    let source = r#"component App:
  state identity = 1
  state count = 0
  state visible = false
  state draft = ""
  action sample:
    draft = `${frame("box").width}x${measure("box").height}`
  action grow:
    visible = true
  task observe when true key=(visible ? "visible" : "narrow"):
    after(10, sample)
  view:
    column:
      column id="box" width=(visible ? 310 : 160):
        view height=40
        view height=(visible ? 44 : 30)
      button "Grow" testId="grow" press=grow
      text draft
"#;
    let mut d = Drive::new(captured::<true, false>(source, 7));
    let mut replay = Drive::new(captured::<true, false>(source, 7));
    for (grow, size) in [(false, r#""160x70""#), (true, r#""310x84""#)] {
        if grow {
            for drive in [&mut d, &mut replay] {
                assert_eq!(press(&mut drive.e, "grow"), Verdict::Accepted);
                drive.capture();
            }
        }
        let arm = d.e.armed_deadline().unwrap();
        assert_eq!(wake(&mut d.e, arm, arm.time.at_ms), Verdict::Accepted);
        assert_eq!(d.e.state(&["draft".into()]).unwrap(), [size]);
        let turns = d.e.turns(0);
        let Cause::ClockFired(firing) = &turns.last().unwrap().cause else {
            panic!("expected the scheduled sample");
        };
        assert_eq!(replay.e.replay_clock_step(firing), Verdict::Accepted);
        assert_eq!(replay.e.state(&["draft".into()]).unwrap(), [size]);
        d.capture();
        replay.capture();
    }
}
