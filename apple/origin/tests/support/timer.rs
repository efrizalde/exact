//! A timed origin's live clock through the presentation entries the product binds.
use super::*;
use crate::clock::Seed;
use crate::startup_tests::{clock_fixture, listing, product, Styled, CLOCK_FIXTURE};
use exact_engine_api::{Revision, DEFAULT_VIEWPORT};
use exact_engine_origin::CollectionLinks;
use exact_origin_start::Progress;
use exact_plan::Value;
use std::{sync::mpsc, time::Duration};

const VIEW: &str = "  view:\n";
const SAMPLE: &str = "      button \"Sample\" press=sample testId=\"sample\"\n";

/// The clock fixture with `timer` before its view, and a Close button beside Sample.
fn timed(timer: &str) -> contract::CompiledCollection {
    timed_view(
        timer,
        "      button \"Close\" press=close testId=\"close\"\n",
    )
}

/// The clock fixture with `declarations` before its view and `controls` after Sample.
fn timed_view(declarations: &str, controls: &str) -> contract::CompiledCollection {
    assert_eq!(CLOCK_FIXTURE.matches(VIEW).count(), 1);
    assert_eq!(CLOCK_FIXTURE.matches(SAMPLE).count(), 1);
    let source = CLOCK_FIXTURE
        .replace(VIEW, &format!("{declarations}{VIEW}"))
        .replace(SAMPLE, &format!("{SAMPLE}{controls}"));
    clock_fixture(&source)
}

/// Start `app` on a fresh directory and mount the certified session it hands over, with the
/// calibration fault `seed` (none in the product).
fn seeded(
    app: &contract::CompiledCollection,
    seed: Option<Seed>,
) -> (*mut c_void, tempfile::TempDir) {
    let (raw, directory) = mounted(app);
    unsafe { (*raw.cast::<Presentation>()).clock.seed = seed };
    (raw, directory)
}

/// Start `app` on a fresh directory and mount the certified session it hands over.
fn mounted(app: &contract::CompiledCollection) -> (*mut c_void, tempfile::TempDir) {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().canonicalize().unwrap().join("timer");
    let (wake, wakes) = mpsc::channel();
    let envelope = app.envelope.clone();
    let mut starting = crate::collection::projected(
        CollectionLinks::for_admitted_plan(&app.plan),
        app.envelope.clone(),
        path,
        1,
        Box::new(Styled),
        DEFAULT_VIEWPORT,
        Duration::from_secs(10),
        Box::new(move || {
            let _ = wake.send(());
        }),
        move || product(&envelope, listing()),
    )
    .unwrap()
    .joining();
    let live = loop {
        wakes.recv_timeout(Duration::from_secs(10)).unwrap();
        match starting.pump() {
            Progress::Waiting(next) => starting = next,
            Progress::Ready(live) => break live,
            Progress::Refused(why) => panic!("{}", why.message()),
        }
    };
    (Presentation::new(live), temp)
}

unsafe fn open(raw: *mut c_void, clocked: bool) {
    let root = b"/";
    let opened = if clocked {
        exact_origin_view_open_clocked(raw, root.as_ptr(), root.len())
    } else {
        exact_origin_view_open_monotonic(raw, root.as_ptr(), root.len())
    };
    assert!(opened, "{}", (*raw.cast::<Presentation>()).error);
}

unsafe fn deadline(raw: *mut c_void, now: f64) -> Option<(f64, f64)> {
    let (mut at, mut leeway) = (0., 0.);
    exact_origin_view_deadline(raw, now, &mut at, &mut leeway).then_some((at, leeway))
}

unsafe fn slot(raw: *mut c_void, name: &str) -> Option<Value> {
    (*raw.cast::<Presentation>()).runner_slot(name).cloned()
}

macro_rules! host_clock {
    ($name:ident, $first:expr, $later:expr) => {
        static READS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        static LATER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        READS.store(0, std::sync::atomic::Ordering::SeqCst);
        LATER.store(f64::to_bits($later), std::sync::atomic::Ordering::SeqCst);
        extern "C" fn $name() -> f64 {
            use std::sync::atomic::Ordering::SeqCst;
            match READS.fetch_add(1, SeqCst) {
                0 => $first,
                _ => f64::from_bits(LATER.load(SeqCst)),
            }
        }
        #[allow(unused_macros)]
        macro_rules! set_host {
            ($ms:expr) => {
                LATER.store(f64::to_bits($ms), std::sync::atomic::Ordering::SeqCst)
            };
        }
    };
}

#[test]
#[cfg(all(exact_native, exact_geometry_observers))]
fn geometry_origin_delivers_both_native_readings_only_to_the_displayed_mount() {
    use exact_scene::NativeEvent;
    let app = timed_view(
        r#"  state measured = 0
  state fraction = 0
  action refuse(e: IntersectionObserverEntry):
    write broken = notes.add(Note(updatedAt=sampled / 0))
  action measure(w: number, h: number):
    measured = measured + w
  action see(e: IntersectionObserverEntry):
    fraction = fraction + e.intersectionRatio
"#,
        "      view testId=\"bad\" width=80 height=20 intersect=refuse\n      view testId=\"marker\" width=80 height=20 resize=measure intersect=see\n",
    );
    let (raw, _directory) = mounted(&app);
    host_clock!(now, 50_000., 50_000.);
    unsafe {
        assert!(exact_origin_view_live_clock(raw, now));
        open(raw, true);
        let frame = exact_origin_view_take(raw).cast::<Revision>();
        assert!(!frame.is_null());
        let frame = Box::from_raw(frame);
        let marker = target(raw, &frame, "marker");
        let h = &frame.header;
        assert!(exact_origin_view_acknowledge(
            raw,
            &Acknowledgement::new(h.session, h.revision, h.generation)
        ));
        let bad = target(raw, &frame, "bad");
        let value = b"1,1";
        assert!(exact_origin_view_native(
            raw,
            &bad,
            NativeEvent::Intersect as u32,
            0,
            value.as_ptr(),
            value.len()
        ));
        assert!(!exact_origin_view_run(raw));
        let mut len = 0;
        let message = exact_origin_view_error(raw, &mut len);
        let error = std::str::from_utf8(std::slice::from_raw_parts(message, len)).unwrap();
        assert!(error.contains("Refused"), "{error}");
        exact_origin_view_error(raw, &mut len);
        assert_eq!(len, 0);
        for (kind, value) in [(NativeEvent::Resize, ""), (NativeEvent::Intersect, "1,0.5")] {
            for t in [
                Target {
                    generation: marker.generation + 1,
                    ..marker
                },
                marker,
            ] {
                assert!(exact_origin_view_native(
                    raw,
                    &t,
                    kind as u32,
                    0,
                    value.as_ptr(),
                    value.len()
                ));
                assert!(exact_origin_view_run(raw));
            }
        }
        let result = (slot(raw, "measured"), slot(raw, "fraction"));
        exact_origin_view_free(raw);
        assert_eq!(result, (Some(Value::Number(80.)), Some(Value::Number(0.5))));
    }
}

#[test]
fn a_timer_origin_session_arms_its_deadline_and_fires_its_wake_on_the_host_clock() {
    extern "C" fn record(context: *mut c_void, code: u8) {
        unsafe { (*context.cast::<Vec<u8>>()).push(code) }
    }
    let mut cues = Vec::<u8>::new();
    let context = std::ptr::from_mut(&mut cues).cast();
    let app = timed(
        "  state fired = false\n  action tick\n    fired = true\n    haptic(\"success\")\n  action close\n    fired = false\n  task wait when !fired key=fired\n    after(250, tick)\n",
    );
    let (raw, _directory) = mounted(&app);
    host_clock!(now, 50_000., 50_000.);
    unsafe {
        assert!(exact_origin_view_live_clock(raw, now));
        open(raw, true);
        assert_eq!(deadline(raw, 50_000.), Some((50_250., 25.)));
        exact_origin_view_take_haptics(raw, context, Some(record));
        assert!(cues.is_empty());
        set_host!(50_250.);
        assert!(exact_origin_view_wake(raw, 50_250.));
        assert_eq!(deadline(raw, 50_250.), None);
        assert_eq!(slot(raw, "fired"), Some(Value::Bool(true)));
        exact_origin_view_take_haptics(raw, context, Some(record));
        assert_eq!(cues.len(), 1);
        exact_origin_view_take_haptics(raw, context, Some(record));
        exact_origin_view_free(raw);
    }
    assert_eq!(cues.len(), 1);
    assert_eq!(exact_plan::HAPTIC_KINDS[usize::from(cues[0])], "success");
}

const AFTER_250: &str = "  state fired = false\n  action tick\n    fired = true\n  action close\n    fired = false\n  task wait when !fired key=fired\n    after(250, tick)\n";

/// What a boot under the host clock reads: when its timer is due, the deadline the host is
/// given, whether a wake before it fires, and the clock a press samples.
type BootReading = (Option<f64>, Option<f64>, Option<Value>, Option<Value>);

/// The host clock reads 50,000 when the open starts and 50,300 for the rest of it, as if the
/// open waited 300 ms before its boot, with the calibration fault `seed`.
fn boot_reading(seed: Option<Seed>) -> BootReading {
    let (raw, _directory) = seeded(&timed(AFTER_250), seed);
    host_clock!(now, 50_000., 50_300.);
    unsafe {
        assert!(exact_origin_view_live_clock(raw, now));
        open(raw, true);
        let due = (*raw.cast::<Presentation>())
            .started
            .engine
            .0
            .timer_deadline()
            .map(|(due, _)| due);
        let at = deadline(raw, 50_300.).map(|(at, _)| at);
        assert!(exact_origin_view_wake(raw, 50_300.));
        let early = slot(raw, "fired");
        let revision = Box::from_raw(exact_origin_view_take(raw).cast::<Revision>());
        assert!(exact_origin_view_press(
            raw,
            &target(raw, &revision, "sample")
        ));
        assert!(exact_origin_view_run(raw));
        let sampled = slot(raw, "sampled");
        set_host!(50_550.);
        assert!(exact_origin_view_wake(raw, 50_550.));
        assert_eq!(slot(raw, "fired"), Some(Value::Bool(true)));
        exact_origin_view_free(raw);
        (due, at, early, sampled)
    }
}

/// What the boot arms is due 250 ms from its start: the deadline is 250 ms after the arm, an
/// early wake fires nothing, and the live clock reads where the boot started plus what
/// passed since, 300.
#[test]
fn a_timer_armed_by_the_boot_is_due_from_where_the_boot_starts() {
    let expected = (
        Some(550.),
        Some(50_550.),
        Some(Value::Bool(false)),
        Some(Value::Number(300.)),
    );
    assert_eq!(boot_reading(None), expected);
    // Seeds, refused by the same reading: a boot at zero arms its timer for 250; a live
    // clock that counts the boot's reading twice does not sample 300.
    let at_zero = boot_reading(Some(Seed::BootAtZero));
    assert_eq!(at_zero.0, Some(250.));
    assert_ne!(at_zero, expected);
    let doubled = boot_reading(Some(Seed::DoubleCounted));
    assert_ne!(doubled.3, expected.3);
    assert_ne!(doubled, expected);
}

/// A host that supplied the launch clock (1,000 ms at host 50,000): when the timer is due,
/// its deadline in host time, and whether the wake at that deadline fires it.
fn supplied_clock(seed: Option<Seed>) -> (Option<f64>, Option<f64>, Option<Value>) {
    use exact_origin_state::time::{launching_with, Launch};
    let (raw, _directory) = seeded(&timed(AFTER_250), seed);
    host_clock!(now, 50_000., 50_000.);
    unsafe {
        assert!(exact_origin_view_live_clock(raw, now));
        let launch = Launch {
            clock: Some(1_000.),
            ..Launch::NONE
        };
        launching_with(launch, || open(raw, false));
        let due = (*raw.cast::<Presentation>())
            .started
            .engine
            .0
            .timer_deadline()
            .map(|(due, _)| due);
        let at = deadline(raw, 50_000.).map(|(at, _)| at);
        set_host!(50_250.);
        assert!(exact_origin_view_wake(raw, 50_250.));
        let fired = slot(raw, "fired");
        exact_origin_view_free(raw);
        (due, at, fired)
    }
}

/// The supplied clock converts deadlines and wakes both ways by the one host reading where
/// the session clock reads zero.
#[test]
fn a_supplied_launch_clock_converts_deadlines_and_wakes_by_one_zero() {
    let expected = (Some(1_250.), Some(50_250.), Some(Value::Bool(true)));
    assert_eq!(supplied_clock(None), expected);
    // Seed: a zero that leaves out the offset puts the deadline 1,000 ms late, and the wake
    // at the true deadline fires nothing.
    assert_eq!(
        supplied_clock(Some(Seed::IgnoredOffset)),
        (Some(1_250.), Some(51_250.), Some(Value::Bool(false)))
    );
}

/// A supplied launch clock 1 ms below the clock range, opened 2 ms later, is refused by
/// name: the boot does not restart at zero under a live clock that keeps the offset.
fn past_the_range(seed: Option<Seed>) -> (bool, String, Option<f64>) {
    use exact_origin_state::time::{launching_with, Launch};
    let (raw, _directory) = seeded(&timed(AFTER_250), seed);
    host_clock!(now, 50_000., 50_002.);
    unsafe {
        assert!(exact_origin_view_live_clock(raw, now));
        let launch = Launch {
            clock: Some(exact_origin_state::MAX_CLOCK_MS - 1.),
            ..Launch::NONE
        };
        let root = b"/";
        let opened = launching_with(launch, || {
            exact_origin_view_open_monotonic(raw, root.as_ptr(), root.len())
        });
        let session = &*raw.cast::<Presentation>();
        let engine = &session.started.engine.0;
        let clock = engine.is_open().then(|| engine.now_ms());
        let read = (opened, session.error.clone(), clock);
        exact_origin_view_free(raw);
        read
    }
}

#[test]
fn a_launch_clock_past_the_clock_range_refuses_the_open() {
    let (opened, error, clock) = past_the_range(None);
    assert!(!opened, "the open past the clock range was accepted");
    assert_eq!(
        error,
        "the launch clock reads 9007199254740992 ms as the boot starts, past the clock range of 9007199254740991 ms; launch with a smaller clock"
    );
    assert_eq!(clock, None, "the refused open booted a runner");
    // Seed: handed to the boot unchecked, the out-of-range clock is dropped and the boot
    // restarts at zero.
    let (opened, error, clock) = past_the_range(Some(Seed::UncheckedRange));
    assert_eq!((opened, error.as_str()), (true, ""));
    assert_eq!(
        clock,
        Some(0.),
        "the unchecked open did not restart at zero"
    );
}

/// The displayed target of the button `test_id` names, on the revision the open published.
unsafe fn target(raw: *mut c_void, revision: &Revision, test_id: &str) -> Target {
    use exact_engine_api::{Answered, Question};
    let session = &mut *raw.cast::<Presentation>();
    let Ok(Answered::Node(Some(node))) = session.started.engine.0.sync(Question::Find {
        test_id: test_id.into(),
    }) else {
        panic!("{test_id} is mounted");
    };
    let mounted = revision.nodes.iter().find(|row| row.node == node).unwrap();
    Target::new(revision.header.revision, node, mounted.generation)
}

#[cfg(all(exact_native, exact_host_appkit))]
#[test]
fn appkit_click_count_reaches_the_displayed_collection_button() {
    let app = timed_view(
        "  state clicks = 0\n  action pick(e: MouseEvent)\n    clicks = e.detail\n",
        "      button \"Pick\" press=pick testId=\"pick\"\n",
    );
    let (raw, _directory) = mounted(&app);
    host_clock!(now, 0., 0.);
    unsafe {
        assert!(exact_origin_view_live_clock(raw, now));
        open(raw, true);
        let revision = Box::from_raw(exact_origin_view_take(raw).cast::<Revision>());
        let pick = target(raw, &revision, "pick");
        let click = b"0,0,0,2";
        assert!(exact_origin_view_native(
            raw,
            &pick,
            exact_scene::NativeEvent::Activate as u32,
            0,
            click.as_ptr(),
            click.len(),
        ));
        assert!(exact_origin_view_run(raw));
        assert_eq!(slot(raw, "clicks"), Some(Value::Number(2.)));
        exact_origin_view_free(raw);
    }
}

/// A timer due at 5 ms and a press that closes its gate arriving at 8 ms, before the host's
/// wake for 5 ms has fired. `ordered` posts the press through the product's entry; otherwise
/// it is posted as the entry posted it before arrivals were ordered (the seed).
fn delayed_press(ordered: bool) -> (Option<Value>, Option<Value>) {
    let app = timed(
        "  state open = true\n  state fired = false\n  action tick\n    fired = true\n  action close\n    open = false\n  task gate when open key=open\n    after(5, tick)\n",
    );
    let (raw, _directory) = mounted(&app);
    host_clock!(now, 50_000., 50_000.);
    unsafe {
        assert!(exact_origin_view_live_clock(raw, now));
        open(raw, true);
        assert_eq!(deadline(raw, 50_000.).map(|(at, _)| at), Some(50_005.));
        let revision = Box::from_raw(exact_origin_view_take(raw).cast::<Revision>());
        let close = target(raw, &revision, "close");
        set_host!(50_008.);
        if ordered {
            assert!(exact_origin_view_press(raw, &close));
        } else {
            let session = &mut *raw.cast::<Presentation>();
            let press = Event::Press { node: close.node };
            assert!(session.post_input(close, press));
        }
        assert!(exact_origin_view_run(raw));
        // The host's wake for the old deadline arrives late; it finds nothing due.
        assert!(exact_origin_view_wake(raw, 50_009.));
        let read = (slot(raw, "fired"), slot(raw, "open"));
        exact_origin_view_free(raw);
        read
    }
}

#[test]
fn a_press_arriving_after_a_due_timer_runs_after_it() {
    let closed = Some(Value::Bool(false));
    assert_eq!(
        delayed_press(true),
        (Some(Value::Bool(true)), closed.clone())
    );
    // Seed: posted without its arrival, the press closes the gate and drops the timer.
    assert_eq!(delayed_press(false), (Some(Value::Bool(false)), closed));
}

/// A timer and no authored elapsed read: the product opens on the live clock, and the timer
/// arms and fires through the wake entries.
#[test]
fn a_timer_without_an_elapsed_read_arms_and_fires() {
    // The clock fixture's only elapsed read is its Sample action's.
    let read = "sampled = performanceNow()";
    assert_eq!(CLOCK_FIXTURE.matches(read).count(), 1);
    let source = CLOCK_FIXTURE.replace(read, "sampled = 1").replace(
        VIEW,
        "  state fired = false\n  action tick\n    fired = true\n  task wait when !fired key=fired\n    after(40, tick)\n  view:\n",
    );
    let app = clock_fixture(&source);
    assert!(!exact_engine_origin::reads_elapsed_clock(&app.plan));
    let entries = exact_engine_origin::ClockEntries::for_plan(&app.plan);
    assert_eq!(
        (entries.wall, entries.elapsed, entries.wake),
        (true, true, true)
    );
    let (raw, _directory) = mounted(&app);
    host_clock!(now, 7_000., 7_000.);
    unsafe {
        assert!(exact_origin_view_live_clock(raw, now));
        open(raw, true);
        assert_eq!(deadline(raw, 7_000.).map(|(at, _)| at), Some(7_040.));
        set_host!(7_040.);
        assert!(exact_origin_view_wake(raw, 7_040.));
        assert_eq!(slot(raw, "fired"), Some(Value::Bool(true)));
        exact_origin_view_free(raw);
    }
}

/// Timers due at 5 and 12 ms. A press arrives at 4 ms and waits for the deferred run; the
/// host's wake for 5 ms arrives at 8 ms behind it. Returns what fired, the session clock
/// after the deferred run, and how many arrivals waited for it. `seeded` queues the wake's
/// interval measured when it arrived (8 ms from the boot's 0) in place of its cutoff.
fn wake_behind_a_press(seeded: bool) -> (Option<Value>, Option<Value>, f64, usize) {
    let app = timed(
        "  state first = false\n  state second = false\n  action fireFirst\n    first = true\n  action fireSecond\n    second = true\n  action close\n    first = false\n  task early when !first key=first\n    after(5, fireFirst)\n  task late when !second key=second\n    after(12, fireSecond)\n",
    );
    let (raw, _directory) = mounted(&app);
    host_clock!(now, 50_000., 50_000.);
    unsafe {
        assert!(exact_origin_view_live_clock(raw, now));
        open(raw, true);
        assert_eq!(deadline(raw, 50_000.).map(|(at, _)| at), Some(50_005.));
        let revision = Box::from_raw(exact_origin_view_take(raw).cast::<Revision>());
        let sample = target(raw, &revision, "sample");
        set_host!(50_004.);
        assert!(exact_origin_view_press(raw, &sample));
        set_host!(50_008.);
        if seeded {
            let session = &mut *raw.cast::<Presentation>();
            let from = session.started.engine.0.now_ms();
            session
                .clock
                .waiting
                .push_back(Arrival::Interval(8. - from));
        } else {
            assert!(exact_origin_view_wake(raw, 50_008.));
        }
        let waited = (*raw.cast::<Presentation>()).clock.waiting.len();
        assert!(exact_origin_view_run(raw));
        let clock = (*raw.cast::<Presentation>()).started.engine.0.now_ms();
        let read = (slot(raw, "first"), slot(raw, "second"), clock, waited);
        exact_origin_view_free(raw);
        read
    }
}

#[test]
fn a_wake_behind_a_waiting_press_moves_the_clock_to_its_cutoff() {
    // At host time 8 the timer due at 5 has fired and the one due at 12 has not.
    assert_eq!(
        wake_behind_a_press(false),
        (Some(Value::Bool(true)), Some(Value::Bool(false)), 8., 2)
    );
    // Seed: the interval measured at the wake runs after the press moved the clock to 8, so
    // the clock reaches 16 and fires the 12 ms timer early.
    assert_eq!(
        wake_behind_a_press(true),
        (Some(Value::Bool(true)), Some(Value::Bool(true)), 16., 2)
    );
}

/// A press whose action writes a row with a non-finite number, refused at its turn, then
/// text into a field,
/// both posted before the deferred run. Returns whether the run succeeded, its error, the
/// field's state after it, and what the input entries left: arrivals waiting, posted
/// engine input and whether the field held its edit.
fn refused_press_then_text(
    seed: Option<Seed>,
) -> (bool, String, Option<Value>, (usize, usize, bool)) {
    let app = timed_view(
        &format!("{AFTER_250}  state draft = \"\"\n  action typeDraft(v: string)\n    draft = v\n  action burst\n    write broken = notes.add(Note(updatedAt=sampled / 0))\n"),
        "      button \"Burst\" press=burst testId=\"burst\"\n      input value=draft input=typeDraft aria-label=\"Draft\" testId=\"draft\"\n",
    );
    let (raw, _directory) = seeded(&app, seed);
    host_clock!(now, 50_000., 50_000.);
    unsafe {
        assert!(exact_origin_view_live_clock(raw, now));
        open(raw, true);
        let revision = Box::from_raw(exact_origin_view_take(raw).cast::<Revision>());
        let (burst, draft) = (
            target(raw, &revision, "burst"),
            target(raw, &revision, "draft"),
        );
        set_host!(50_001.);
        assert!(exact_origin_view_press(raw, &burst));
        set_host!(50_002.);
        let text = b"kept";
        assert!(exact_origin_view_text(
            raw,
            &draft,
            text.as_ptr(),
            text.len()
        ));
        let (waiting, queued) = {
            let session = &*raw.cast::<Presentation>();
            (
                session.clock.waiting.len(),
                session.started.engine.0.engine().posted_len(),
            )
        };
        let posted = (
            waiting,
            queued,
            exact_origin_view_field_edit_queued(raw, draft.node, draft.generation),
        );
        let ran = exact_origin_view_run(raw);
        let error = std::mem::take(&mut (*raw.cast::<Presentation>()).error);
        let read = (ran, error, slot(raw, "draft"), posted);
        exact_origin_view_free(raw);
        read
    }
}

#[test]
fn a_refused_press_keeps_the_text_posted_behind_it() {
    let (ran, error, draft, posted) = refused_press_then_text(None);
    // The input entries only record: both wait for the deferred run and nothing reached the
    // engine, while the field keeps its edit.
    assert_eq!(posted, (2, 0, true));
    assert!(!ran, "the refused press was reported as run");
    assert!(error.contains("Refused"), "{error}");
    assert_eq!(draft, Some(Value::str("kept")));
    // Seed: a refusal that drops the arrivals behind it loses the text.
    let (ran, _, draft, _) = refused_press_then_text(Some(Seed::StopAtRefusal));
    assert!(!ran);
    assert_eq!(draft, Some(Value::str("")));
}

/// Timers due at 5 and 12 ms (the second gated by `open`). A press arrives at 4 ms, a wake
/// at 8 ms, and a close press at 9 ms; the deferred run is delayed until 20 ms, so the 4 ms
/// press moves the live clock to 20 ms before the 8 ms wake settles.
fn delayed_drain_before_cancel(
    seed: Option<Seed>,
) -> (Option<Value>, Option<Value>, Option<Value>) {
    let app = timed(
        "  state open = true\n  state first = false\n  state second = false\n  action fireFirst\n    first = true\n  action fireSecond\n    second = true\n  action close\n    open = false\n  task early when !first key=first\n    after(5, fireFirst)\n  task late when open key=open\n    after(12, fireSecond)\n",
    );
    let (raw, _directory) = seeded(&app, seed);
    host_clock!(now, 50_000., 50_000.);
    unsafe {
        assert!(exact_origin_view_live_clock(raw, now));
        open(raw, true);
        let revision = Box::from_raw(exact_origin_view_take(raw).cast::<Revision>());
        let (sample, close) = (
            target(raw, &revision, "sample"),
            target(raw, &revision, "close"),
        );
        set_host!(50_004.);
        assert!(exact_origin_view_press(raw, &sample));
        set_host!(50_008.);
        assert!(exact_origin_view_wake(raw, 50_008.));
        set_host!(50_009.);
        assert!(exact_origin_view_press(raw, &close));
        set_host!(50_020.);
        assert!(exact_origin_view_run(raw));
        let read = (slot(raw, "first"), slot(raw, "second"), slot(raw, "open"));
        exact_origin_view_free(raw);
        read
    }
}

#[test]
fn delayed_drain_does_not_fire_a_later_timer_ahead_of_its_cancellation() {
    assert_eq!(
        delayed_drain_before_cancel(None),
        (
            Some(Value::Bool(true)),
            Some(Value::Bool(false)),
            Some(Value::Bool(false)),
        )
    );
    // Seed: posting a zero relative interval when the live clock already reads 20 ms lets
    // the engine fire the 12 ms timer before the 9 ms close press cancels it.
    assert_eq!(
        delayed_drain_before_cancel(Some(Seed::IntervalClock)),
        (
            Some(Value::Bool(true)),
            Some(Value::Bool(true)),
            Some(Value::Bool(false)),
        )
    );
}

/// A 5 ms timer whose action refuses, a 6 ms timer gated by `open`, and a close press at
/// 8 ms. The refusal is kept while the 6 ms timer still runs before the close press cancels
/// its gate.
fn refused_timer_before_due_timer_and_press(
    seed: Option<Seed>,
) -> (bool, String, Option<Value>, Option<Value>) {
    let app = timed(
        "  state open = true\n  state fired = false\n  action burst\n    write broken = notes.add(Note(updatedAt=sampled / 0))\n  action tick\n    fired = true\n  action close\n    open = false\n  task bad when open key=open\n    after(5, burst)\n  task gate when open key=open\n    after(6, tick)\n",
    );
    let (raw, _directory) = seeded(&app, seed);
    host_clock!(now, 50_000., 50_000.);
    unsafe {
        assert!(exact_origin_view_live_clock(raw, now));
        open(raw, true);
        let revision = Box::from_raw(exact_origin_view_take(raw).cast::<Revision>());
        let close = target(raw, &revision, "close");
        set_host!(50_008.);
        assert!(exact_origin_view_press(raw, &close));
        let ran = exact_origin_view_run(raw);
        let error = std::mem::take(&mut (*raw.cast::<Presentation>()).error);
        let read = (ran, error, slot(raw, "fired"), slot(raw, "open"));
        exact_origin_view_free(raw);
        read
    }
}

#[test]
fn a_refused_timer_does_not_stop_a_later_due_timer_before_a_press() {
    let (ran, error, fired, open) = refused_timer_before_due_timer_and_press(None);
    assert!(!ran, "the refused timer was reported as run");
    assert!(error.contains("CommitRefused"), "{error}");
    assert_eq!(fired, Some(Value::Bool(true)));
    assert_eq!(open, Some(Value::Bool(false)));
    // Seed: stopping at the 5 ms refusal lets the 8 ms close press cancel the 6 ms timer.
    let (ran, error, fired, open) =
        refused_timer_before_due_timer_and_press(Some(Seed::IntervalClock));
    assert!(!ran);
    assert!(error.contains("CommitRefused"), "{error}");
    assert_eq!(fired, Some(Value::Bool(false)));
    assert_eq!(open, Some(Value::Bool(false)));
}

#[cfg(all(exact_native, exact_host_appkit))]
#[test]
fn an_appkit_origin_acknowledges_a_popover_and_its_toggle_handler() {
    extern "C" fn receive(
        ctx: *mut c_void,
        id: u32,
        action: u32,
        generation: u32,
        source: u32,
        mount: u32,
    ) {
        unsafe { (*ctx.cast::<Vec<[u32; 5]>>()).push([id, action, generation, source, mount]) }
    }
    let app = timed_view(
        r#"  state visible = false
  action show:
    showPopover("menu", source="anchor")
  action changed(e: ToggleEvent):
    visible = e.newState == "open"
    hidePopover("menu")
"#,
        r#"      button id="anchor" press=show testId="anchor":
        text "Open"
      column id="menu" popover="auto" toggle=changed testId="menu":
        text "Menu"
      text (visible ? "Open" : "Closed")
"#,
    );
    let (raw, _directory) = mounted(&app);
    host_clock!(now, 50_000., 50_000.);
    unsafe {
        let present = || {
            let revision = exact_origin_view_take(raw).cast::<Revision>();
            assert!(!revision.is_null(), "expected a revision");
            let revision = Box::from_raw(revision);
            let h = &revision.header;
            let ack = Acknowledgement::new(h.session, h.revision, h.generation);
            let mut commands = Vec::<[u32; 5]>::new();
            assert!(exact_origin_view_acknowledge_dialogs(
                raw,
                &ack,
                ptr::from_mut(&mut commands).cast(),
                receive
            ));
            (revision, commands)
        };
        assert!(exact_origin_view_live_clock(raw, now));
        open(raw, true);
        let (first, commands) = present();
        assert!(commands.is_empty());
        let anchor = target(raw, &first, "anchor");
        let mut menu = target(raw, &first, "menu");
        assert!(exact_origin_view_press(raw, &anchor));
        assert!(exact_origin_view_run(raw));
        let (shown, commands) = present();
        assert_eq!(
            commands,
            [[
                menu.node,
                4,
                menu.generation,
                anchor.node,
                anchor.generation
            ]]
        );
        exact_origin_view_set_presented_dialogs(raw, &menu.node, 1);
        menu.revision = shown.header.revision;
        let toggle = |target: Target| {
            let value = b"closed,open";
            assert!(exact_origin_view_native(
                raw,
                &target,
                exact_scene::NativeEvent::Toggle as u32,
                0,
                value.as_ptr(),
                value.len()
            ));
            assert!(exact_origin_view_run(raw));
        };
        toggle(Target::new(menu.revision, menu.node, menu.generation + 1));
        assert_eq!(slot(raw, "visible"), Some(Value::Bool(false)));
        toggle(Target::new(menu.revision + 1, menu.node, menu.generation));
        assert_eq!(slot(raw, "visible"), Some(Value::Bool(false)));
        toggle(menu);
        assert_eq!(slot(raw, "visible"), Some(Value::Bool(true)));
        assert_eq!(present().1, [[menu.node, 5, menu.generation, 0, 0]]);
        exact_origin_view_free(raw);
    }
}
