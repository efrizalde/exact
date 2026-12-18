use crate::{captured, entries::arm};
use captured::both::{
    exact_session_acknowledge, exact_session_free, exact_session_run, fire, read_deadline, E,
};
use exact_apple_session::captured_session::Session;
use exact_engine_api::*;
use exact_scene::{Metrics, Target};
use std::{cell::Cell, ffi::c_void, rc::Rc};
type SelectedSession = Session<E>;
struct Measured;
impl Platform for Measured {
    fn measure(&self, text: &str, size: f32, _: f32) -> Metrics {
        let w = text.chars().count() as f32 * size * 0.5;
        Metrics {
            width: w,
            height: size * 1.2,
            baseline: size * 0.8,
        }
    }
}
fn list() -> (*mut c_void, Rc<Cell<f64>>) {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/apple-list/app.contract");
    let plan = contract::compile_path(&path).unwrap().encode();
    let engine = exact_apple_session::core_engine(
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
    let mut session = Session::prepared::<true>(engine).unwrap();
    let clock = fixture_clock(&mut session, 10_000.);
    (Box::into_raw(Box::new(session)).cast(), clock)
}
fn fixture_clock(session: &mut SelectedSession, start: f64) -> Rc<Cell<f64>> {
    let clock = Rc::new(Cell::new(start));
    lend_fixture_clock(session, &clock);
    clock
}
fn lend_fixture_clock(session: &mut SelectedSession, clock: &Rc<Cell<f64>>) {
    let now = clock.clone();
    assert_eq!(
        session
            .engine()
            .unwrap()
            .engine
            .live_clock(Box::new(move || now.get())),
        Verdict::Accepted,
    );
}
fn typed(raw: *mut c_void, text: &str) -> Vec<String> {
    let s = unsafe { &mut *raw.cast::<SelectedSession>() };
    let field = match s.engine().unwrap().sync(Question::Find {
        test_id: "search".into(),
    }) {
        Ok(Answered::Node(Some(n))) => n,
        other => panic!("{other:?}"),
    };
    assert!(s.post(Event::Text {
        node: field,
        text: text.into()
    }));
    assert!(unsafe { exact_session_run(raw) });
    s.engine()
        .unwrap()
        .take_work()
        .into_iter()
        .map(|w| w.url)
        .collect()
}
fn deadline(raw: *mut c_void, now: f64) -> Option<(ArmedDeadline, f64)> {
    let (mut at, mut leeway) = (0.0, 0.0);
    let mut arm = std::ptr::null_mut();
    if !unsafe { read_deadline(raw, now, &mut at, &mut leeway, &mut arm) } {
        return None;
    }
    let deadline = unsafe { *arm };
    assert_eq!(at, deadline.time.at_ms);
    unsafe { captured::exact_armed_deadline_release(arm) };
    Some((deadline, leeway))
}

extern "C" {
    fn exact_clock_shown_shown_identity(raw: *mut c_void) -> *mut c_void;
    fn exact_clock_shown_press(
        raw: *mut c_void,
        target: *const Target,
        shown: *const c_void,
        queued: *mut bool,
    ) -> bool;
    fn exact_clock_shown_run_shown(raw: *mut c_void, ran: *mut bool) -> bool;
    fn exact_clock_shown_take_haptics(
        raw: *mut c_void,
        context: *mut c_void,
        emit: extern "C" fn(*mut c_void, u8),
    );
}

#[derive(Debug, PartialEq)]
enum RecordedInput {
    Timer(f64),
    Press(f64),
}

#[derive(Clone, Copy)]
enum Dispatch {
    Press,
    Wake,
    AbortedWake,
    RetiredWake,
}

fn captured_order(dispatch: Dispatch, presses: usize) -> (Vec<RecordedInput>, Option<f64>) {
    let abort = matches!(dispatch, Dispatch::AbortedWake);
    let fault = if abort {
        "    divisor = 1 / (divisor - divisor)\n"
    } else {
        ""
    };
    let plan = contract::compile(&format!(
        r#"component App
  state count = 0
  state divisor = 1
  action add
    haptic("selection")
    count = count + 1
  action press
    haptic("warning")
    count = count + 1
{fault}  task first mount
    after(5, add)
  task second mount
    after(9, add)
  view
    button "Add" press=press testId="add"
"#,
    ))
    .unwrap()
    .encode();
    let engine =
        exact_apple_session::core_engine(&plan, 3, Box::new(Measured), DEFAULT_VIEWPORT).unwrap();
    let mut session = Session::prepared::<true>(engine).unwrap();
    let clock = fixture_clock(&mut session, 0.);
    let frame = session.take().unwrap();
    let h = frame.header;
    let engine = session.engine().unwrap();
    let Ok(Answered::Node(Some(node))) = engine.sync(Question::Find {
        test_id: "add".into(),
    }) else {
        panic!("the press target was not shown");
    };
    let generation = frame
        .nodes
        .iter()
        .find(|n| n.node == node)
        .unwrap()
        .generation;
    let before = engine.turns(0).len();
    let raw = (&mut session as *mut SelectedSession).cast();
    let mut queued = false;
    let mut ran = false;
    unsafe {
        captured::both::exact_session_keep_turns(raw);
        assert!(exact_session_acknowledge(
            raw,
            &Acknowledgement::new(h.session, h.revision, h.generation),
        ));
    }
    let arm = (!matches!(dispatch, Dispatch::Press)).then(|| deadline(raw, clock.get()).unwrap().0);
    if matches!(dispatch, Dispatch::RetiredWake) {
        lend_fixture_clock(&mut session, &clock);
    }
    unsafe {
        let shown = exact_clock_shown_shown_identity(raw);
        assert!(!shown.is_null());
        clock.set(8.);
        let target = Target::new(h.revision, node, generation);
        let accepted = (0..presses)
            .all(|_| exact_clock_shown_press(raw, &target, shown, &mut queued) && queued);
        captured::exact_shown_identity_release(shown.cast());
        assert!(accepted, "every shown press must queue");
    }
    assert_eq!(session.engine().unwrap().turns(0).len(), before);
    clock.set(10.);
    let accepted = unsafe {
        match arm {
            Some(arm) => {
                assert_eq!(arm.time.at_ms, 5.);
                fire(raw, &arm, clock.get(), &mut ran)
            }
            None => exact_clock_shown_run_shown(raw, &mut ran),
        }
    };
    if abort {
        assert!(!accepted && ran, "the captured press must abort");
        assert_eq!(
            session.error_output(),
            b"turn CommitRefused; inspect the engine record"
        );
        assert!(unsafe { exact_clock_shown_run_shown(raw, &mut ran) });
        assert!(!ran, "the aborted drain must not leave a queued wake");
    } else {
        assert!(
            accepted && ran,
            "{}",
            String::from_utf8_lossy(session.error_output())
        );
    }
    let recorded = |turns: Vec<Turn>| {
        turns[before..]
            .iter()
            .map(|turn| match &turn.cause {
                Cause::ClockFired(firing) => {
                    assert_eq!(turn.verdict, Verdict::Accepted, "{turn:?}");
                    RecordedInput::Timer(
                        firing
                            .step
                            .expect("the wake records its step")
                            .scheduled_ms
                            .expect("the wake records its scheduled time"),
                    )
                }
                Cause::Event(Event::Shown { input, .. }) if **input == (Event::Press { node }) => {
                    if abort {
                        assert_eq!(turn.verdict, Verdict::CommitRefused);
                        assert!(turn.writes.is_empty());
                    } else {
                        assert_eq!(turn.verdict, Verdict::Accepted, "{turn:?}");
                    }
                    RecordedInput::Press(turn.arrival.unwrap().ms())
                }
                other => panic!("unexpected recorded cause {other:?}"),
            })
            .collect::<Vec<_>>()
    };
    let first = recorded(session.engine().unwrap().turns(0));
    extern "C" fn record(context: *mut c_void, code: u8) {
        unsafe { (*context.cast::<Vec<u8>>()).push(code) }
    }
    let mut cues = Vec::<u8>::new();
    unsafe { exact_clock_shown_take_haptics(raw, std::ptr::from_mut(&mut cues).cast(), record) }
    let kinds: Vec<_> = cues
        .into_iter()
        .map(|code| exact_plan::HAPTIC_KINDS[usize::from(code)])
        .collect();
    let mut expected = vec!["selection"];
    if !abort {
        expected.extend(std::iter::repeat_n("warning", presses));
    }
    assert_eq!(kinds, expected, "only committed timer and press cues play");
    let next = deadline(raw, clock.get()).map(|(arm, _)| arm);
    if !matches!(dispatch, Dispatch::Wake) {
        return (first, next.map(|arm| arm.time.at_ms));
    }
    let mut expected = vec![RecordedInput::Timer(5.)];
    expected.extend((0..presses).map(|_| RecordedInput::Press(8.)));
    assert_eq!(
        first, expected,
        "the first wake runs the earlier timer and presses only"
    );
    let next =
        next.expect("the captured deadline export must report the second arm after the first wake");
    assert_eq!(next.time.at_ms, 9.);
    assert!(
        next.time.at_ms <= clock.get(),
        "the second arm is already due"
    );
    ran = false;
    assert!(unsafe { fire(raw, &next, clock.get(), &mut ran) } && ran);
    (
        recorded(session.engine().unwrap().turns(0)),
        deadline(raw, clock.get()).map(|(arm, _)| arm.time.at_ms),
    )
}

#[test]
fn the_captured_wake_orders_timers_around_the_posted_press() {
    use RecordedInput::*;
    for presses in [1, 16] {
        let start = std::time::Instant::now();
        let mut expected = vec![Timer(5.)];
        expected.extend((0..presses).map(|_| Press(8.)));
        expected.push(Timer(9.));
        let observed = captured_order(Dispatch::Wake, presses);
        assert_eq!(
            observed,
            (expected, None),
            "the second wake must run the later timer and leave no deadline"
        );
        eprintln!("{presses} presses: {observed:?} in {:?}", start.elapsed());
    }
}

#[test]
fn the_captured_press_runs_earlier_due_work_without_a_wake() {
    use RecordedInput::*;
    assert_eq!(
        captured_order(Dispatch::Press, 1),
        (vec![Timer(5.), Press(8.)], Some(9.)),
        "the press runs earlier work and leaves later work to the wake"
    );
}

#[test]
fn a_retired_wake_does_not_acquire_the_later_timer() {
    use RecordedInput::*;
    assert_eq!(
        captured_order(Dispatch::RetiredWake, 1),
        (vec![Timer(5.), Press(8.)], Some(9.)),
        "a retired arm must leave the later timer to a fresh wake"
    );
}

#[test]
fn a_press_aborted_in_the_wake_drain_leaves_no_queued_wake() {
    use RecordedInput::*;
    assert_eq!(
        captured_order(Dispatch::AbortedWake, 1),
        (vec![Timer(5.), Press(8.)], Some(9.)),
        "a refused drain must leave the later timer to a new wake"
    );
}

#[test]
fn the_wake_exports_refuse_early_and_ask_once() {
    let (raw, clock) = list();
    assert_eq!(
        deadline(raw, clock.get()),
        None,
        "an idle list arms nothing"
    );
    assert_eq!(typed(raw, "a"), ["https://list.example/rows/1"]);
    clock.set(10_100.0);
    assert!(typed(raw, "ab").is_empty());
    let (arm, leeway) = deadline(raw, clock.get()).unwrap();
    assert_eq!((arm.time.at_ms, leeway), (10_400., 30.));
    let mut ran = true;
    assert!(!unsafe { fire(raw, &arm, 10_399., &mut ran) });
    assert!(!ran, "an early reading records no turn");
    assert_eq!(deadline(raw, clock.get()), Some((arm, leeway)));

    clock.set(10_412.);
    assert!(unsafe { fire(raw, &arm, clock.get(), &mut ran) });
    assert!(ran);
    let session = unsafe { &mut *raw.cast::<SelectedSession>() };
    assert_eq!(
        session
            .engine()
            .unwrap()
            .take_work()
            .into_iter()
            .map(|work| work.url)
            .collect::<Vec<_>>(),
        ["https://list.example/search/ab"],
    );
    assert_eq!(deadline(raw, clock.get()), None);
    assert!(unsafe { fire(raw, &arm, clock.get(), &mut ran) });
    assert!(!ran, "the released arm cannot fire again");
    unsafe { exact_session_free(raw) };
}

#[test]
fn the_leeway_is_a_tenth_of_the_wait_or_the_declared_tolerance() {
    let d = |at_ms, tolerance_ms| {
        Some(Deadline {
            at_ms,
            now_ms: 0.0,
            tolerance_ms,
        })
    };
    assert_eq!(arm(d(1_300.0, 0.0), 1_000.0), Some((1_300.0, 30.0)));
    assert_eq!(arm(d(1_300.0, 50.0), 1_000.0), Some((1_300.0, 50.0)));
    assert_eq!(
        arm(d(900.0, 0.0), 1_000.0),
        Some((900.0, 0.0)),
        "a past deadline wakes now"
    );
    assert_eq!(arm(None, 1_000.0), None);
}

#[cfg(exact_native)]
const BOTH_READERS: &str = r#"component App
  state during = ""
  state after = ""
  state edits = 0
  state changes = 0
  action edit(value: string)
    during = value
    edits = edits + 1
  action finish(value: string)
    after = value
    changes = changes + 1
  view
    column
      input input=edit change=finish testId="field" aria-label="Field"
"#;

#[test]
#[cfg(exact_native)]
fn a_field_with_both_readers_observes_input_then_change() {
    field_completion_law(1);
}

#[test]
#[cfg(exact_native)]
#[should_panic(expected = "completed value turn bound")]
fn a_redundant_completion_fails_the_turn_bound() {
    field_completion_law(2);
}

#[test]
#[cfg(exact_native)]
#[should_panic(expected = "the settled value must reach Change")]
fn an_omitted_completion_leaves_change_unsettled() {
    field_completion_law(0);
}

#[cfg(exact_native)]
fn field_completion_law(completions: usize) {
    // One turn per delivered edit and one per completion, regardless of retained labels.
    for labels in [1, 8] {
        let mut source = BOTH_READERS.to_string();
        for index in 0..labels {
            source.push_str(&format!("      text \"Label {index}\"\n"));
        }
        let (mut session, shown, target, ack) = field_reader_plan(&source, None);
        let raw = (&mut session as *mut SelectedSession).cast();
        let from = session.engine().unwrap().engine.next_turn_index();
        let start = std::time::Instant::now();
        for text in ["draft", "settled"] {
            let mut queued = false;
            assert!(unsafe {
                captured::both::text(raw, &target, &shown, text.as_ptr(), text.len(), &mut queued)
            });
            assert!(queued && unsafe { exact_session_run(raw) });
        }
        assert_eq!(
            field_slots(&mut session),
            [r#""settled""#, r#""""#, "2", "0"]
        );
        for _ in 0..completions {
            assert_eq!(
                post_field(raw, shown, target, ack.generation, "settled", false),
                (true, true)
            );
            let mut ran = false;
            assert!(unsafe { captured::both::run_shown(raw, &mut ran) } && ran);
        }
        let turns = session.engine().unwrap().engine.next_turn_index() - from;
        eprintln!(
            "{labels} retained labels, {} turns in {:?}",
            turns,
            start.elapsed()
        );
        assert!(turns <= 3, "completed value turn bound");
        assert_eq!(
            field_slots(&mut session),
            [r#""settled""#, r#""settled""#, "2", "1"],
            "the settled value must reach Change",
        );
        assert_eq!(turns, 3, "completed value turn bound");
    }
}

#[cfg(exact_native)]
fn both_readers() -> (SelectedSession, ShownIdentity, Target, Acknowledgement) {
    let (mut session, shown, target, ack) = field_reader_plan(BOTH_READERS, None);
    assert_eq!(field_slots(&mut session), [r#""""#, r#""""#, "0", "0"]);
    (session, shown, target, ack)
}

#[cfg(exact_native)]
fn field_slots(session: &mut SelectedSession) -> Vec<String> {
    session
        .engine()
        .unwrap()
        .engine
        .state(&["during", "after", "edits", "changes"].map(String::from))
        .unwrap()
}

#[cfg(exact_native)]
fn post_field(
    raw: *mut c_void,
    shown: ShownIdentity,
    target: Target,
    generation: u32,
    text: &str,
    secure: bool,
) -> (bool, bool) {
    let arena = format!("{FIELD_STARTING_TEXT}{text}");
    let mut queued = false;
    let mut cursor = 0;
    let accepted = unsafe {
        captured::exact_clock_shown_field_completed_with_cursor(
            raw,
            &target,
            &shown,
            generation,
            1,
            FIELD_STARTING_TEXT.len() as u32,
            arena.as_ptr(),
            arena.len(),
            secure,
            &mut queued,
            &mut cursor,
        )
    };
    (accepted, queued)
}

#[cfg(exact_native)]
const FIELD_STARTING_TEXT: &str = "initial-é";

#[test]
#[cfg(exact_native)]
fn captured_field_completion_refuses_foreign_and_stale_owners() {
    let (mut session, shown, target, ack) = both_readers();
    let raw = (&mut session as *mut SelectedSession).cast();
    let (_, foreign, _, _) = both_readers();
    let from = session.engine().unwrap().engine.next_turn_index();
    assert_eq!(
        post_field(raw, foreign, target, ack.generation, "not shown", false),
        (false, false)
    );
    let error = String::from_utf8_lossy(session.error_output());
    assert!(error.contains("StaleGeneration"), "{error}");
    assert!(session.engine().unwrap().turns(from).is_empty());
    let stale = Target::new(
        target.revision,
        target.node,
        target.generation.wrapping_add(1),
    );
    let mut cursor = from as usize;
    let mut accepted = true;
    for (target, generation, expected) in [
        (stale, ack.generation, Verdict::Dropped),
        (
            target,
            ack.generation.wrapping_sub(1),
            Verdict::StaleGeneration,
        ),
    ] {
        assert_eq!(
            post_field(raw, shown, target, generation, "not shown", false),
            (true, true)
        );
        assert!(!unsafe {
            captured::exact_clock_shown_field_verdict(raw, 1, &mut cursor, &mut accepted)
        });
        assert_eq!(session.engine().unwrap().run(), expected);
        assert!(unsafe {
            captured::exact_clock_shown_field_verdict(raw, 1, &mut cursor, &mut accepted)
        });
        assert!(!accepted);
        assert!(session
            .engine()
            .unwrap()
            .turns(from)
            .iter()
            .all(|turn| turn.writes.is_empty()));
        assert_eq!(field_slots(&mut session), [r#""""#, r#""""#, "0", "0"]);
    }
    assert_eq!(
        post_field(raw, shown, target, ack.generation, "current", false),
        (true, true)
    );
    let mut ran = false;
    assert!(unsafe { captured::both::run_shown(raw, &mut ran) } && ran);
    let mut wrong_cursor = cursor;
    assert!(!unsafe {
        captured::exact_clock_shown_field_verdict(raw, 2, &mut wrong_cursor, &mut accepted)
    });
    assert!(unsafe {
        captured::exact_clock_shown_field_verdict(raw, 1, &mut cursor, &mut accepted)
    });
    assert!(accepted);
    assert_eq!(
        field_slots(&mut session),
        [r#""""#, r#""current""#, "0", "1"]
    );
    assert_eq!(
        post_field(
            raw,
            shown,
            target,
            ack.generation,
            FIELD_STARTING_TEXT,
            false
        ),
        (true, true)
    );
    assert!(unsafe { captured::both::run_shown(raw, &mut ran) } && ran);
    assert_eq!(
        field_slots(&mut session),
        [r#""""#, r#""current""#, "0", "1"],
        "the editor's nonempty starting text suppresses Change"
    );
}

#[test]
#[cfg(exact_native)]
fn captured_field_completion_masks_the_cause_and_writes() {
    field_completion_privacy(false);
}

#[test]
#[cfg(exact_native)]
#[should_panic(expected = "completed value bytes in the cause")]
fn an_omitted_capture_bit_exposes_the_completed_value() {
    field_completion_privacy(true);
}

#[cfg(exact_native)]
fn field_completion_privacy(omit_capture: bool) {
    const SAMPLE: &str = "settled-é-63";
    for secure in [false, true] {
        let (mut session, shown, target, ack) = both_readers();
        let raw = (&mut session as *mut SelectedSession).cast();
        assert_eq!(
            post_field(
                raw,
                shown,
                target,
                ack.generation,
                SAMPLE,
                secure && !omit_capture
            ),
            (true, true)
        );
        let mut ran = false;
        assert!(unsafe { captured::both::run_shown(raw, &mut ran) } && ran);
        let turn = session.engine().unwrap().turns(0).pop().unwrap();
        assert_eq!(turn.verdict, Verdict::Accepted);
        let Cause::Event(Event::Observed { record, value }) = turn.cause else {
            panic!("expected a completed value in the cause");
        };
        let public_bytes = format!("{FIELD_STARTING_TEXT}{SAMPLE}");
        assert_eq!(
            value,
            if secure { &[] } else { public_bytes.as_bytes() },
            "completed value bytes in the cause"
        );
        assert_eq!(
            record.value_offset,
            if secure {
                0
            } else {
                FIELD_STARTING_TEXT.len() as u32
            }
        );
        assert_eq!(
            record.value_count as usize,
            value.len() - record.value_offset as usize
        );
        let write = turn
            .writes
            .iter()
            .find(|write| write.slot == "after")
            .unwrap();
        assert_eq!(write.value.contains(SAMPLE), !secure);
        assert_eq!(
            field_slots(&mut session),
            [
                r#""""#.to_owned(),
                format!("{SAMPLE:?}"),
                "0".into(),
                "1".into()
            ]
        );
    }
}

#[cfg(exact_native)]
fn secure_field_session() -> (SelectedSession, ShownIdentity, exact_scene::Target) {
    field_session_with_reader(Some(true), "password")
}

#[cfg(exact_native)]
fn field_session_with_reader(
    key: Option<bool>,
    field_type: &str,
) -> (SelectedSession, ShownIdentity, exact_scene::Target) {
    let reader = match key {
        Some(true) => "keydown=save",
        Some(false) => "hover=show",
        None => "",
    };
    let source = format!(
        r#"component App
  state saved = ""
  action save(value: string)
    saved = value
  action show(entered: bool)
    saved = "hover"
  view
    input type="{field_type}" {reader} input=save testId="field" aria-label="Field"
"#,
    );
    let (session, identity, target, _) = field_reader_plan(&source, key);
    (session, identity, target)
}

#[cfg(exact_native)]
fn field_reader_plan(
    source: &str,
    key: Option<bool>,
) -> (SelectedSession, ShownIdentity, Target, Acknowledgement) {
    let plan = contract::compile(source).unwrap().encode();
    let mut engine = exact_apple_session::core_engine(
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
    engine.install_field_policy();
    match key {
        Some(true) => engine.install_key_receiver(),
        Some(false) => engine.install_hover_receiver(),
        None => {}
    }
    let mut session = Session::prepared::<true>(engine).unwrap();
    let revision = session.take().unwrap();
    let mut shown = exact_scene::Snapshot::default();
    shown.apply(&revision).unwrap();
    let engine = session.engine().unwrap();
    let header = revision.header;
    assert_eq!(
        engine.acknowledge(Acknowledgement::new(
            header.session,
            header.revision,
            header.generation
        )),
        Verdict::Accepted
    );
    let Ok(Answered::Node(Some(node))) = engine.sync(Question::Find {
        test_id: "field".into(),
    }) else {
        panic!("secure field was not mounted");
    };
    let target = exact_scene::Target::new(
        header.revision,
        node,
        shown.item(node).unwrap().node.generation,
    );
    let identity = engine.engine.shown_identity();
    (
        session,
        identity,
        target,
        Acknowledgement::new(header.session, header.revision, header.generation),
    )
}

#[cfg(exact_native)]
fn post_key(
    session: &mut SelectedSession,
    identity: &ShownIdentity,
    target: &exact_scene::Target,
    key: &[u8],
) -> (bool, bool) {
    let mut queued = false;
    let accepted = unsafe {
        captured::both::exact_session_native(
            (session as *mut SelectedSession).cast(),
            target,
            identity,
            exact_scene::NativeEvent::Key as u32,
            0,
            key.as_ptr(),
            key.len(),
            &mut queued,
        )
    };
    (accepted, queued)
}

#[test]
#[cfg(exact_native)]
fn oversized_key_is_refused_without_disclosing_it_in_diagnostics() {
    let (mut session, shown, target) = secure_field_session();
    let key = "é".repeat(128);
    let oversized = format!("{key}x");
    assert_eq!(
        post_key(&mut session, &shown, &target, oversized.as_bytes()),
        (false, false)
    );
    let diagnostic = std::str::from_utf8(session.error_output()).unwrap();
    assert!(diagnostic.contains("256"));
    assert!(!diagnostic.contains(&key));
    assert_eq!(session.engine().unwrap().run(), Verdict::Idle);
    assert_eq!(
        post_key(&mut session, &shown, &target, key.as_bytes()),
        (true, true)
    );
    assert!(session.run());
    assert_eq!(session.engine().unwrap().engine.next_turn_index(), 2);
}

#[test]
#[cfg(exact_native)]
fn oversized_native_key_is_refused_with_no_key_receiver() {
    for reader in [Some(false), None] {
        let (mut session, shown, target) = field_session_with_reader(reader, "password");
        for oversized in [[b'A'; 257], [0xff; 257]] {
            assert_eq!(
                post_key(&mut session, &shown, &target, &oversized),
                (false, false)
            );
            let diagnostic = std::str::from_utf8(session.error_output()).unwrap();
            assert!(diagnostic.contains("256"), "{diagnostic}");
            assert_eq!(session.engine().unwrap().run(), Verdict::Idle);
            assert_eq!(session.engine().unwrap().turns(0).len(), 1);
        }
        let engine = session.engine().unwrap();
        let input = Event::Native {
            target,
            kind: exact_scene::NativeEvent::Key,
            request: 0,
            value: "A".repeat(257),
        };
        assert_eq!(
            engine
                .engine
                .post_shown(shown, target.revision, target.generation, input),
            Verdict::AppRefused
        );
        assert_eq!(engine.run(), Verdict::Idle);
    }
}

#[test]
#[cfg(exact_native)]
fn secure_key_payload_is_absent_from_session_recorder_json() {
    let (mut session, shown, target) = secure_field_session();
    let key = "private-chord";
    assert_eq!(
        post_key(&mut session, &shown, &target, key.as_bytes()),
        (true, true)
    );
    let turn = assert_private_turn(&mut session, key);
    assert_eq!(turn["cause"]["Event"]["Native"]["kind"], "Key");
    assert_eq!(turn["cause"]["Event"]["Native"]["value"], "");
}

#[cfg(all(exact_native, any(exact_host_appkit, exact_key_routes)))]
mod keyboard;

#[test]
#[cfg(exact_native)]
fn secure_text_payload_is_absent_from_session_recorder_json() {
    let (mut session, shown, target) = secure_field_session();
    let text = "private-edit";
    let mut queued = false;
    assert!(unsafe {
        captured::both::text(
            (&mut session as *mut SelectedSession).cast(),
            &target,
            &shown,
            text.as_ptr(),
            text.len(),
            &mut queued,
        )
    });
    assert!(queued);
    let turn = assert_private_turn(&mut session, text);
    assert_eq!(
        turn["cause"]["Event"]["Shown"]["input"]["Text"]["node"],
        target.node
    );
    assert_eq!(turn["cause"]["Event"]["Shown"]["input"]["Text"]["text"], "");
}

#[test]
#[cfg(exact_native)]
fn captured_text_uses_the_supplied_privacy_of_a_revealed_editor() {
    const SAMPLE: &str = "delayed-edit-7c9f";
    for private in [false, true] {
        let (mut session, shown, target) = field_session_with_reader(None, "text");
        session.keep_turns();
        let mut queued = false;
        assert!(unsafe {
            captured::exact_clock_shown_text_with_capture(
                (&mut session as *mut SelectedSession).cast(),
                &target,
                &shown,
                SAMPLE.as_ptr(),
                SAMPLE.len(),
                private,
                &mut queued,
            )
        });
        assert!(queued && session.run());
        let record = session
            .drive(&serde_json::json!({ "inspect": true }))
            .unwrap();
        let turns = record["turns"].as_array().unwrap();
        let [_, turn] = turns.as_slice() else {
            panic!("a captured value must produce one edit turn");
        };
        assert_eq!(turn["verdict"], "Accepted");
        assert_eq!(turn["writes"][0]["slot"], "saved");
        assert_eq!(
            turn["cause"].to_string().contains(SAMPLE),
            !private,
            "cause"
        );
        assert_eq!(
            turn["writes"].to_string().contains(SAMPLE),
            !private,
            "writes"
        );
        assert_eq!(
            session
                .engine()
                .unwrap()
                .engine
                .state(&["saved".into()])
                .unwrap(),
            [format!("{SAMPLE:?}")]
        );
    }
}

#[cfg(exact_native)]
fn assert_private_turn(session: &mut SelectedSession, payload: &str) -> serde_json::Value {
    session.keep_turns();
    assert!(session.run());
    let record = session
        .drive(&serde_json::json!({ "inspect": true }))
        .unwrap();
    let turn = &record["turns"][1];
    assert_eq!(turn["verdict"], "Accepted");
    assert_eq!(turn["writes"][0]["slot"], "saved");
    assert!(
        !turn["writes"].to_string().contains(payload),
        "the write exposes secure input"
    );
    assert!(
        !record.to_string().contains(payload),
        "the recorder exposes secure input"
    );
    turn.clone()
}

#[cfg(exact_native)]
fn scroll_session(
    dialogs: bool,
    rows: u32,
) -> (SelectedSession, Acknowledgement, exact_scene::Target) {
    let source = include_str!("scroll_generation.contract");
    let command = r#"showModal("details")"#;
    assert_eq!(source.matches(command).count(), 1);
    let source = if dialogs {
        source.to_owned()
    } else {
        source.replacen(command, "edges = edges", 1)
    };
    let range = "range(12)";
    assert_eq!(source.matches(range).count(), 1);
    let source = source.replacen(range, &format!("range({rows})"), 1);
    let plan = contract::compile(&source).unwrap().encode();
    let mut engine =
        exact_apple_session::core_engine(&plan, 3, Box::new(Measured), DEFAULT_VIEWPORT).unwrap();
    assert_eq!(engine.select_dialog_commands().unwrap(), dialogs);
    let mut session = Session::prepared::<true>(engine).unwrap();
    let revision = session.take().unwrap();
    let h = revision.header;
    let ack = Acknowledgement::new(h.session, h.revision, h.generation);
    acknowledge_scroll(&mut session, ack, dialogs);
    let Ok(Answered::Node(Some(id))) = session.engine().unwrap().sync(Question::Find {
        test_id: "list".into(),
    }) else {
        panic!("list was not shown");
    };
    let list = revision.nodes.iter().find(|node| node.node == id).unwrap();
    let target = exact_scene::Target::new(h.revision, id, list.generation);
    (session, ack, target)
}

#[cfg(exact_native)]
fn acknowledge_scroll(session: &mut SelectedSession, ack: Acknowledgement, dialogs: bool) {
    let engine = session.engine().unwrap();
    if dialogs {
        assert!(engine.engine.acknowledge_dialogs(ack).unwrap().is_empty());
    } else {
        assert_eq!(engine.acknowledge(ack), Verdict::Accepted);
    }
}

#[cfg(exact_native)]
fn report_scroll(
    session: &mut SelectedSession,
    ack: Acknowledgement,
    target: &exact_scene::Target,
    offset: f64,
) -> bool {
    unsafe {
        captured::both::scrolled(
            (session as *mut SelectedSession).cast(),
            ack.session,
            ack.generation,
            target,
            offset,
            offset,
            false,
        )
    }
}

#[cfg(exact_native)]
fn scroll_turn_count(session: &mut SelectedSession, from: u64) -> u64 {
    session.engine().unwrap().engine.next_turn_index() - from
}

#[cfg(exact_native)]
fn list_scroll(dialogs: bool) {
    for rows in [12, 96] {
        let (mut session, ack, target) = scroll_session(dialogs, rows);
        let engine = session.engine().unwrap();
        assert_eq!(engine.engine.state(&["edges".into()]).unwrap(), ["0"]);
        let before = engine.engine.next_turn_index();
        let start = std::time::Instant::now();
        assert!(
            report_scroll(&mut session, ack, &target, f64::from(48 * rows - 240)),
            "{}",
            String::from_utf8_lossy(session.error_output())
        );
        let elapsed = start.elapsed();
        assert_eq!(scroll_turn_count(&mut session, before), 1);
        let engine = session.engine().unwrap();
        let turn = engine.engine.latest_turn().unwrap();
        assert_eq!(turn.verdict, Verdict::Accepted);
        assert!(matches!(
            turn.cause,
            Cause::Event(Event::Observed { record, .. })
                if (record.generation, record.revision, record.node, record.node_generation)
                    == (ack.generation, target.revision, target.node, target.generation)
        ));
        assert_eq!(engine.engine.state(&["edges".into()]).unwrap(), ["1"]);
        assert!(
            session.take().is_some(),
            "the end action publishes its result"
        );
        assert!(
            session.take().is_none(),
            "one report has one result to publish"
        );
        eprintln!(
            "dialogs={dialogs}, {rows} rows: one report, one turn, one revision, {elapsed:?}"
        );
    }
}

#[test]
#[cfg(exact_native)]
fn list_scroll_without_dialog_commands_reaches_the_end() {
    list_scroll(false);
}

#[test]
#[cfg(exact_native)]
fn list_scroll_with_dialog_commands_reaches_the_end() {
    list_scroll(true);
}

#[test]
#[cfg(exact_native)]
fn list_scroll_work_bound_refuses_duplicate_delivery() {
    for rows in [12, 96] {
        let (mut session, stamp, target) = scroll_session(true, rows);
        let before = session.engine().unwrap().engine.next_turn_index();
        let offset = f64::from(48 * rows - 240);
        let started = std::time::Instant::now();
        assert!(report_scroll(&mut session, stamp, &target, offset));
        assert!(report_scroll(&mut session, stamp, &target, offset));
        assert_eq!(scroll_turn_count(&mut session, before), 2);
        eprintln!(
            "{rows} rows: duplicate delivery exceeded the one-turn bound in {:?}",
            started.elapsed()
        );
    }
}

#[test]
#[cfg(exact_native)]
fn list_scroll_from_a_replaced_publication_is_refused() {
    stale_scroll(false);
    stale_scroll(true);
}

#[cfg(exact_native)]
fn stale_scroll(dialogs: bool) {
    let (first, old, target) = scroll_session(dialogs, 12);
    drop(first);
    let (mut session, current, replacement) = scroll_session(dialogs, 12);
    assert_eq!(old.session, current.session);
    assert_ne!(old.generation, current.generation);
    assert_eq!(
        target, replacement,
        "only the publication generation changed"
    );
    assert!(!report_scroll(&mut session, old, &target, 336.));
    assert_eq!(
        session.error_output(),
        b"turn StaleGeneration; inspect the engine record"
    );
    let engine = session.engine().unwrap();
    let turns = engine.turns(0);
    let turn = turns.last().unwrap();
    assert_eq!(turn.verdict, Verdict::StaleGeneration);
    assert!(turn.writes.is_empty());
    assert_eq!(engine.engine.state(&["edges".into()]).unwrap(), ["0"]);
    assert!(session.take().is_none());
    assert!(report_scroll(&mut session, current, &replacement, 336.));
    assert_eq!(
        session
            .engine()
            .unwrap()
            .engine
            .state(&["edges".into()])
            .unwrap(),
        ["1"]
    );
}

#[cfg(not(exact_apple_canvas))]
#[path = "suspension_carrier_tests.rs"]
mod suspension_carrier;

#[path = "suspension_wake_tests.rs"]
mod suspension_wake;

#[path = "tests/turn_retention.rs"]
mod turn_retention;
#[cfg(all(exact_native, not(exact_apple_canvas)))]
mod window_dialogs;

#[test]
#[cfg(exact_native)]
fn scroll_observation_uses_active_dialog_generation() {
    unsafe extern "C" fn measure(_: *const u8, len: usize, size: f32, _: f32, out: *mut Metrics) {
        *out = Metrics {
            width: len as f32 * size * 0.5,
            height: size * 1.2,
            baseline: size * 0.8,
        };
    }
    let plan = contract::compile(
        r#"component App
  action openDialog
    showModal("dlg")
  view
    column width=390 height=400
      button "Open" press=openDialog
      dialog id="dlg" width=240 height=120
        text "Modal"
      list virtualized=true height=120 estimated-item-height=44 testId="scroller"
        for item in range(10) key=item
          text `${item}` height=44
"#,
    )
    .unwrap()
    .encode();

    // 1. Captured shown+dialog constructor + exact_clock_shown_scrolled
    let mut registry = exact_apple_session::links::Registry::core();
    registry.select_lists();
    let links_raw = registry.into_raw();
    let raw = unsafe {
        captured::dialogs::exact_clock_shown_create_inputs_dialogs(
            plan.as_ptr(),
            plan.len(),
            7,
            390.,
            400.,
            17.,
            Some(measure),
            links_raw,
        )
    };
    let session = unsafe { &mut *raw.cast::<SelectedSession>() };
    let revision = session.take().unwrap_or_else(|| {
        panic!(
            "initial revision: {}",
            String::from_utf8_lossy(session.error_output())
        )
    });
    let header = revision.header;
    assert!(
        header.generation >= 2,
        "dialog commands must select generation >= 2, got {}",
        header.generation
    );
    let mut snapshot = exact_scene::Snapshot::default();
    snapshot.apply(&revision).unwrap();
    let ack = Acknowledgement::new(header.session, header.revision, header.generation);
    assert_eq!(
        session.engine().unwrap().acknowledge(ack),
        Verdict::Accepted
    );
    let Ok(Answered::Node(Some(node))) = session.engine().unwrap().sync(Question::Find {
        test_id: "scroller".into(),
    }) else {
        panic!("scroller was not mounted");
    };
    let target = exact_scene::Target::new(
        header.revision,
        node,
        snapshot.item(node).unwrap().node.generation,
    );
    let turns_before = session.engine().unwrap().next_turn_index();
    assert!(
        report_scroll(session, ack, &target, 50.),
        "scroll failed: {}",
        std::str::from_utf8(session.error_output()).unwrap()
    );
    let engine = session.engine().unwrap();
    let turns = engine.turns(0);
    assert_eq!(engine.next_turn_index(), turns_before + 1);
    assert_eq!(turns.last().unwrap().verdict, Verdict::Accepted);
    unsafe { exact_session_free(raw) };

    // 2. Plain exact_session_scrolled with dialog commands selected on Session
    #[cfg(not(exact_apple_canvas))]
    {
        let mut engine = exact_apple_session::core_engine(
            &plan,
            9,
            Box::new(Measured),
            Viewport {
                width: 390.,
                height: 400.,
                font: 17.,
            },
        )
        .unwrap();
        assert!(engine.select_dialog_commands().unwrap());
        let mut plain = exact_apple_session::Session::prepared::<true>(engine).unwrap();
        let revision = plain.take().expect("initial revision");
        let header = revision.header;
        assert!(header.generation >= 2);
        let mut snapshot = exact_scene::Snapshot::default();
        snapshot.apply(&revision).unwrap();
        assert_eq!(
            plain.engine().unwrap().acknowledge(Acknowledgement::new(
                header.session,
                header.revision,
                header.generation,
            )),
            Verdict::Accepted
        );
        let Ok(Answered::Node(Some(node))) = plain.engine().unwrap().sync(Question::Find {
            test_id: "scroller".into(),
        }) else {
            panic!("scroller was not mounted");
        };
        let target = exact_scene::Target::new(
            header.revision,
            node,
            snapshot.item(node).unwrap().node.generation,
        );
        let turns_before = plain.engine().unwrap().next_turn_index();
        let raw = (&mut plain as *mut exact_apple_session::Session).cast();
        assert!(
            unsafe {
                crate::entries::exact_session_scrolled(
                    raw,
                    header.session,
                    header.generation,
                    &target,
                    50.0,
                    100.,
                    false,
                )
            },
            "plain scroll failed"
        );
        let engine = plain.engine().unwrap();
        let turns = engine.turns(0);
        assert_eq!(engine.next_turn_index(), turns_before + 1);
        assert_eq!(turns.last().unwrap().verdict, Verdict::Accepted);
    }
}

#[test]
#[cfg(all(exact_apple_canvas, exact_canvas_seek, exact_canvas_field_events))]
fn canvas_wake_drains_queued_input_without_owner_gone_refusal() {
    use exact_apple_session::canvas::Interim as CanvasEngine;
    use exact_core_engine::CoreDrawing;
    extern "C" {
        fn exact_canvas_shown_identity(raw: *mut c_void) -> *mut c_void;
        fn exact_canvas_shown_identity_release(raw: *mut c_void);
        fn exact_canvas_post_press(
            raw: *mut c_void,
            target: *const exact_scene::Target,
            identity: *const c_void,
            queued: *mut bool,
        ) -> bool;
        fn exact_canvas_run_native(raw: *mut c_void, ran: *mut bool) -> bool;
    }

    let plan = contract::compile(
        r#"component App
  state ticks = 0
  state taps = 0
  action tick
    ticks = ticks + 1
  action tap
    taps = taps + 1
  task expiry when ticks == 0
    after(50, tick)
  view
    column
      canvas surface=tile width=40 height=40
      button "Tap" press=tap testId="btn"
      text `${taps}:${ticks}` testId="read"
"#,
    )
    .unwrap()
    .encode();

    for use_live_clock in [true, false] {
        let core = exact_apple_session::core_engine(
            &plan,
            11,
            Box::new(Measured),
            Viewport {
                width: 390.,
                height: 700.,
                font: 17.,
            },
        )
        .unwrap();
        let engine: CanvasEngine =
            CoreDrawing::new(core, DrawSession::new(11).advance(), &["tile"], 1.).unwrap();
        let mut session = exact_apple_session::Session::prepared::<true>(engine).unwrap();
        let now_ms = Rc::new(Cell::new(1_000.0));
        if use_live_clock {
            let clock = now_ms.clone();
            assert_eq!(
                session
                    .engine()
                    .unwrap()
                    .engine
                    .live_clock(Box::new(move || clock.get())),
                Verdict::Accepted
            );
        }
        let publication = session
            .engine()
            .unwrap()
            .engine
            .take_canvas_revision()
            .unwrap()
            .unwrap();
        let mut snapshot = exact_scene::Snapshot::default();
        snapshot.apply(&publication.scene).unwrap();
        assert_eq!(
            session
                .engine()
                .unwrap()
                .engine
                .acknowledge_canvas(&publication.acknowledgement),
            Verdict::Accepted
        );
        let h = publication.scene.header;
        let Ok(Answered::Node(Some(btn))) = session.engine().unwrap().sync(Question::Find {
            test_id: "btn".into(),
        }) else {
            panic!("missing btn");
        };
        let Ok(Answered::Node(Some(read))) = session.engine().unwrap().sync(Question::Find {
            test_id: "read".into(),
        }) else {
            panic!("missing read");
        };
        let target =
            exact_scene::Target::new(h.revision, btn, snapshot.item(btn).unwrap().node.generation);
        let raw = (&mut session as *mut exact_apple_session::Session).cast::<c_void>();
        unsafe {
            let shown = exact_canvas_shown_identity(raw);
            assert!(!shown.is_null());

            // Arm the timer, then queue a press before the wake fires.
            let (mut at, mut leeway) = (0.0, 0.0);
            let mut arm = std::ptr::null_mut();
            assert!(crate::entries::exact_canvas_deadline(
                raw,
                now_ms.get(),
                &mut at,
                &mut leeway,
                &mut arm
            ));
            let mut queued = false;
            assert!(exact_canvas_post_press(raw, &target, shown, &mut queued));
            assert!(queued);

            // Wake fires while the press is still queued.
            now_ms.set(now_ms.get().max(at) + 1.0);
            let mut ran = false;
            assert!(
                crate::entries::exact_canvas_wake(raw, arm, now_ms.get(), &mut ran),
                "live={use_live_clock}: exact_canvas_wake refused"
            );
            assert!(
                ran,
                "live={use_live_clock}: drained press must record a turn"
            );

            // Follow-up async run must NOT fail with OwnerGone.
            let mut follow_ran = true;
            assert!(
                exact_canvas_run_native(raw, &mut follow_ran),
                "live={use_live_clock}: follow-up exact_canvas_run_native refused with OwnerGone"
            );
            assert!(!follow_ran);
            let mut err_len = 0;
            let _ = exact_apple_session::exact_session_error(raw, &mut err_len);
            assert_eq!(err_len, 0);

            // A stale/dropped queued press with the retired arm must report ran == false.
            let stale_target = exact_scene::Target::new(h.revision, btn, target.generation + 99);
            assert!(exact_canvas_post_press(
                raw,
                &stale_target,
                shown,
                &mut queued
            ));
            let mut stale_ran = true;
            assert!(crate::entries::exact_canvas_wake(
                raw,
                arm,
                now_ms.get(),
                &mut stale_ran
            ));
            assert!(
                !stale_ran,
                "live={use_live_clock}: dropped input + retired arm must not set ran=true"
            );
            captured::exact_armed_deadline_release(arm);

            // Re-arm and fire the timer cleanly after the drained press.
            let mut next_arm = std::ptr::null_mut();
            assert!(crate::entries::exact_canvas_deadline(
                raw,
                now_ms.get(),
                &mut at,
                &mut leeway,
                &mut next_arm
            ));
            now_ms.set(now_ms.get().max(at) + 1.0);
            assert!(crate::entries::exact_canvas_wake(
                raw,
                next_arm,
                now_ms.get(),
                &mut ran
            ));
            assert!(ran, "live={use_live_clock}: re-armed timer must fire");
            captured::exact_armed_deadline_release(next_arm);
            exact_canvas_shown_identity_release(shown);
        }
        let Ok(Answered::Texts(texts)) = session
            .engine()
            .unwrap()
            .sync(Question::Text { node: read })
        else {
            panic!("missing read text");
        };
        assert_eq!(texts, ["1:1"], "live={use_live_clock}");
    }
}
