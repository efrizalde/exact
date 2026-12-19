use super::harness;
use super::image_scene::{ImageScene, Imaged};
use exact_core_engine::{CoreEngine, Lifecycle};
use exact_engine_api::*;
use std::{cell::Cell, rc::Rc, time::Instant};

fn selected<const CLOCK: bool, const SHOWN: bool>(source: &str) -> Lifecycle<CoreEngine> {
    Lifecycle::select(harness::captured::<CLOCK, SHOWN>(source, 7))
}

fn show(engine: &mut impl Engine) -> Revision {
    let revision = engine.take_revision().unwrap().unwrap();
    let h = revision.header;
    assert_eq!(
        engine.acknowledge(Acknowledgement::new(h.session, h.revision, h.generation)),
        Verdict::Accepted
    );
    revision
}

fn node(engine: &mut impl Engine, id: &str) -> Node {
    let Ok(Answered::Node(Some(node))) = engine.sync(Question::Find { test_id: id.into() }) else {
        panic!("missing {id}");
    };
    node
}

const HTTP: &str = harness::SOURCE;

#[test]
pub(super) fn reply_replays_through_the_same_suspension_door() {
    fn exercise(replay: Option<&[SessionRecord]>) -> Vec<SessionRecord> {
        let mut engine = selected::<false, false>(HTTP);
        engine.open("/").unwrap();
        show(&mut engine);
        let work = engine.take_work().pop().expect("one HTTP request");
        let ticket = <CoreEngine as Engine>::info(&work.capability).ticket;
        let before = engine.turns(0);
        let reply = harness::response(3);
        if let Some(tape) = replay {
            for record in tape {
                assert_eq!(record.after_turns, engine.turns(0).len() as u64);
                let verdict = match record.input {
                    SessionInput::Activity(activity) => engine.post_session_activity(activity),
                    SessionInput::Reply(original) if original == ticket => {
                        engine.replay_delivery(&work.capability, reply.clone(), None)
                    }
                    ref input => panic!("unexpected recorded input {input:?}"),
                };
                assert_eq!(verdict, record.verdict);
            }
        } else {
            assert_eq!(
                engine.post_session_activity(SessionActivity::Suspended),
                Verdict::Accepted
            );
            assert_eq!(
                engine.post_session_activity(SessionActivity::Suspended),
                Verdict::Accepted
            );
            assert_eq!(engine.session_records().len(), 1);
            let held = engine.deliver(&work.capability, reply.clone());
            assert_eq!(held, Verdict::Suspended);
            assert!(!held.delivered());
            assert!(!Verdict::OwnerPaused.delivered());
            assert!(Verdict::CommitRefused.delivered());
            assert!(engine.take_work().is_empty());
            assert!(engine.take_cancelled().is_empty());
            assert_eq!(
                engine.post_session_activity(SessionActivity::Running),
                Verdict::Accepted
            );
        }
        assert_eq!(engine.turns(0), before);
        assert!(engine.take_revision().unwrap().is_none());
        assert_eq!(engine.session_records().len(), 3);
        let delivered = engine.deliver(&work.capability, reply.clone());
        assert_eq!(delivered, Verdict::Accepted);
        assert!(delivered.delivered());
        show(&mut engine);
        let duplicate = engine.deliver(&work.capability, reply);
        assert_eq!(duplicate, Verdict::Consumed);
        assert!(!duplicate.delivered());
        assert!(engine.take_revision().unwrap().is_none());
        assert_eq!(engine.turns(before.len() as u64).len(), 2);
        assert_eq!(
            engine.session_records()[1],
            SessionRecord {
                after_turns: before.len() as u64,
                input: SessionInput::Reply(ticket),
                verdict: Verdict::Suspended,
            }
        );
        engine.session_records().to_vec()
    }

    let recorded = exercise(None);
    let encoded = serde_json::to_vec(&recorded).unwrap();
    let tape: Vec<SessionRecord> = serde_json::from_slice(&encoded).unwrap();
    assert_eq!(exercise(Some(&tape)), tape);
}

const TIMER: &str = r#"
component App:
  state timerAt = -1
  action timer:
    timerAt = performanceNow()
  task due mount:
    after(5, timer)
  view:
    text `${timerAt}`
"#;

#[test]
fn captured_wake_keeps_its_arm_and_uses_the_resume_reading() {
    let clock = Rc::new(Cell::new(0.));
    let read = clock.clone();
    timer(|| 0., move || read.get(), |ms| clock.set(ms), 17.);
}

#[test]
fn suspension_runs_with_a_monotonic_clock() {
    let start = Instant::now();
    let now = move || 17. + start.elapsed().as_secs_f64() * 1_000.;
    timer(now, now, |_| {}, 17.);
}

fn timer(
    now: impl Fn() -> f64,
    live: impl FnMut() -> f64 + 'static,
    advance: impl Fn(f64),
    resumed_at: f64,
) {
    let mut engine = selected::<true, true>(TIMER);
    engine.open("/").unwrap();
    show(&mut engine);
    assert_eq!(engine.live_clock(Box::new(live)), Verdict::Accepted);
    let arm = engine.armed_deadline().unwrap();
    assert_eq!(arm.time.at_ms, 5.);
    assert_eq!(
        engine.post_session_activity(SessionActivity::Suspended),
        Verdict::Accepted
    );
    let turns = engine.turns(0);
    let first_arrival = now();
    assert_eq!(engine.post_deadline(arm, first_arrival), Verdict::Suspended);
    assert_eq!(engine.turns(0), turns);
    assert_eq!(
        engine.session_records()[1],
        SessionRecord {
            after_turns: turns.len() as u64,
            input: SessionInput::Wake {
                arm,
                now_ms: first_arrival
            },
            verdict: Verdict::Suspended,
        }
    );
    assert_eq!(engine.run(), Verdict::Suspended);
    assert!(engine.take_revision().unwrap().is_none());
    assert_eq!(engine.deadline(), Some(arm.time));
    assert_eq!(
        engine.post_session_activity(SessionActivity::Running),
        Verdict::Accepted
    );
    assert_eq!(engine.armed_deadline(), Some(arm));
    advance(resumed_at);
    let reading = resumed_at.max(now());
    assert_eq!(engine.post_deadline(arm, reading), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    show(&mut engine);
    let fired: Vec<_> = engine
        .turns(turns.len() as u64)
        .into_iter()
        .filter_map(|turn| match turn.cause {
            Cause::ClockFired(firing) if firing.step.unwrap().scheduled_ms.is_some() => {
                Some(firing)
            }
            _ => None,
        })
        .collect();
    assert_eq!(fired.len(), 1);
    assert_eq!(fired[0].arm, arm);
    assert_eq!(fired[0].arrival.unwrap().ms(), reading);
    assert!(fired[0].now_ms >= reading);
    assert_eq!(engine.post_deadline(arm, reading), Verdict::Consumed);
    assert!(engine.take_revision().unwrap().is_none());
}

const FIFO_APP: &str = r#"
component App:
  state value = 0
  action first:
    value = value + 1
  action second:
    value = value * 10 + 2
  view:
    column:
      button "First" press=first testId="first"
      button "Second" press=second testId="second"
      text `${value}`
"#;

#[test]
fn suspended_inputs_drain_on_resume_in_their_original_order() {
    fn run<const CLOCK: bool, const SHOWN: bool>(suspend: bool, reverse: bool) -> Vec<String> {
        let mut engine = selected::<CLOCK, SHOWN>(FIFO_APP);
        engine.open("/").unwrap();
        show(&mut engine);
        let first = node(&mut engine, "first");
        let second = node(&mut engine, "second");
        let original = engine.turns(0);
        if suspend {
            assert_eq!(
                engine.post_session_activity(SessionActivity::Suspended),
                Verdict::Accepted
            );
        }
        let nodes = if reverse {
            [second, first]
        } else {
            [first, second]
        };
        for node in nodes {
            assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
            if suspend {
                assert_eq!(engine.run(), Verdict::Suspended);
            }
        }
        if suspend {
            assert_eq!(
                engine.sync(Question::Find {
                    test_id: "first".into()
                }),
                Err(Verdict::Suspended)
            );
            assert_eq!(engine.turns(0), original);
            assert!(engine.take_revision().unwrap().is_none());
            assert!(engine.take_work().is_empty());
            assert!(!engine.session_records().is_empty());
            assert_eq!(
                engine.post_session_activity(SessionActivity::Running),
                Verdict::Accepted
            );
        }
        assert_eq!(engine.run(), Verdict::Accepted);
        show(&mut engine);
        assert_eq!(engine.run(), Verdict::Accepted);
        show(&mut engine);
        assert_eq!(engine.run(), Verdict::Idle);
        engine
            .turns(original.len() as u64)
            .into_iter()
            .flat_map(|turn| turn.writes)
            .map(|write| write.value)
            .collect()
    }

    let control = run::<false, false>(false, false);
    assert_eq!(control, ["1", "12"]);
    assert_eq!(run::<false, false>(true, false), control);
    assert_eq!(run::<false, true>(true, false), control);
    assert_eq!(run::<true, false>(true, false), control);
    assert_eq!(run::<true, true>(true, false), control);
    let seeded = run::<true, true>(true, true);
    assert_eq!(seeded, ["2", "3"]);
    assert_ne!(
        seeded, control,
        "the same settled-state check rejects reordered input"
    );
}

#[test]
fn suspension_preserves_foreign_authority_refusal_and_pending_work() {
    let mut other = selected::<false, false>(HTTP);
    let mut current = Lifecycle::select(harness::interim(HTTP, 8));
    other.open("/").unwrap();
    current.open("/").unwrap();
    show(&mut current);
    let foreign = other.take_work().pop().unwrap();
    assert_eq!(
        current.post_session_activity(SessionActivity::Suspended),
        Verdict::Accepted
    );
    assert!(
        current.take_work().is_empty(),
        "the call stays in the outbox"
    );
    let prefix = current.turns(0);
    let reply = harness::response(3);
    assert_eq!(
        current.deliver(&foreign.capability, reply.clone()),
        Verdict::WrongSession
    );
    assert_eq!(current.turns(0), prefix);
    assert_eq!(current.session_records().len(), 1);
    assert!(current.take_revision().unwrap().is_none());
    assert_eq!(
        current.post_session_activity(SessionActivity::Running),
        Verdict::Accepted
    );
    let pending = current
        .take_work()
        .pop()
        .expect("resume drains the retained work");
    assert!(current.take_work().is_empty());
    assert_eq!(
        current.deliver(&pending.capability, reply),
        Verdict::Accepted
    );
    show(&mut current);
}

#[test]
fn replay_posts_the_recorded_wake_refusal_against_fresh_authority() {
    let armed = || {
        let mut engine = selected::<true, false>(TIMER);
        engine.open("/").unwrap();
        show(&mut engine);
        let arm = engine.armed_deadline().unwrap();
        (engine, arm)
    };
    let (mut original, arm) = armed();
    original.post_session_activity(SessionActivity::Suspended);
    assert_eq!(original.post_deadline(arm, 10.), Verdict::Suspended);
    original.post_session_activity(SessionActivity::Running);
    let tape = serde_json::to_vec(original.session_records()).unwrap();
    let tape: Vec<SessionRecord> = serde_json::from_slice(&tape).unwrap();

    let (mut replay, fresh) = armed();
    for record in tape {
        assert_eq!(record.after_turns, replay.turns(0).len() as u64);
        let verdict = match record.input {
            SessionInput::Activity(activity) => replay.post_session_activity(activity),
            SessionInput::Wake { arm, now_ms } => {
                assert_eq!(fresh.owner, arm.owner);
                assert_eq!(fresh.time, arm.time);
                replay.post_deadline(fresh, now_ms)
            }
            SessionInput::Reply(_) => panic!("the timer fixture carries no reply"),
        };
        assert_eq!(verdict, record.verdict);
    }
    assert_eq!(replay.post_deadline(fresh, 17.), Verdict::Queued);
    assert_eq!(replay.run(), Verdict::Accepted);
    show(&mut replay);
    assert_eq!(replay.post_deadline(fresh, 17.), Verdict::Consumed);
}

#[test]
pub(super) fn suspension_before_open_keeps_boot_and_its_first_publication_available() {
    let mut engine = selected::<false, false>(FIFO_APP);
    assert_eq!(
        engine.post_session_activity(SessionActivity::Suspended),
        Verdict::OutOfOrder
    );
    assert!(engine.session_records().is_empty());
    assert!(engine.turns(0).is_empty());
    assert!(engine.take_revision().unwrap().is_none());

    engine.open("/").unwrap();
    assert_eq!(
        engine.post_session_activity(SessionActivity::Suspended),
        Verdict::OutOfOrder
    );
    let first = engine.take_revision().unwrap().unwrap().header;
    assert_eq!(first.revision, 1);
    assert_ne!(first.whole, 0);
    assert_eq!(
        engine.post_session_activity(SessionActivity::Suspended),
        Verdict::OutOfOrder
    );
    assert!(engine.session_records().is_empty());
    let rejected = Acknowledgement::new(first.session, first.revision, first.generation);
    assert_eq!(engine.refuse(rejected), Verdict::Accepted);
    assert_eq!(
        engine.post_session_activity(SessionActivity::Suspended),
        Verdict::OutOfOrder
    );
    let presented = show(&mut engine);
    assert_eq!(presented.header.base, 0);
    assert_eq!(
        engine.post_session_activity(SessionActivity::Suspended),
        Verdict::Accepted
    );
    assert_eq!(engine.run(), Verdict::Suspended);
    assert_eq!(
        engine.post_session_activity(SessionActivity::Running),
        Verdict::Accepted
    );
    assert_eq!(engine.run(), Verdict::Idle);
}

#[test]
pub(super) fn the_publication_door_settles_an_inflight_revision_while_suspended() {
    for refused in [false, true] {
        let mut engine = selected::<false, false>(FIFO_APP);
        engine.open("/").unwrap();
        show(&mut engine);
        let first = node(&mut engine, "first");
        assert_eq!(engine.post(Event::Press { node: first }), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Accepted);
        let pending = engine.take_revision().unwrap().unwrap().header;
        let receipt = Acknowledgement::new(pending.session, pending.revision, pending.generation);
        assert_eq!(
            engine.post_session_activity(SessionActivity::Suspended),
            Verdict::Accepted
        );
        let before = engine.turns(0);
        let session_records = engine.session_records().len();
        let bad = Acknowledgement::new(pending.session, pending.revision + 1, pending.generation);
        assert_eq!(engine.refuse(bad), Verdict::OutOfOrder);
        assert!(engine.take_revision().unwrap().is_none());
        let verdict = if refused {
            engine.refuse(receipt)
        } else {
            engine.acknowledge(receipt)
        };
        assert_eq!(verdict, Verdict::Accepted);
        assert_eq!(engine.refuse(receipt), Verdict::OutOfOrder);
        assert_eq!(engine.turns(0), before);
        assert_eq!(engine.session_records().len(), session_records);
        if refused {
            let retry = show(&mut engine);
            assert_eq!(retry.header.base, 0);
            assert_ne!(retry.header.whole, 0);
        } else {
            assert!(engine.take_revision().unwrap().is_none());
        }
        assert_eq!(
            engine.post_session_activity(SessionActivity::Running),
            Verdict::Accepted
        );
        assert_eq!(engine.run(), Verdict::Idle);
    }
}

#[test]
pub(super) fn the_image_companion_settles_its_own_flight_while_suspended() {
    for refused in [false, true] {
        let core = harness::interim(
            "component App:\n  view:\n    image \"picture.png\" width=\"100%\" height=20\n",
            7,
        );
        let mut engine = Imaged::new(core, 7).unwrap().with_lifecycle();
        engine.open("/").unwrap();
        let first = engine.take_publication().unwrap().unwrap().header;
        assert_eq!(
            engine.post_session_activity(SessionActivity::Suspended),
            Verdict::OutOfOrder
        );
        assert_eq!(
            engine.refuse(Acknowledgement::new(
                first.session,
                first.revision,
                first.generation
            )),
            Verdict::Accepted
        );
        assert_eq!(
            engine.post_session_activity(SessionActivity::Suspended),
            Verdict::OutOfOrder
        );
        assert!(engine.session_records().is_empty());
        let first = engine.take_publication().unwrap().unwrap().header;
        assert_eq!(first.base, 0);
        assert_ne!(first.whole, 0);
        assert_eq!(
            engine.acknowledge(Acknowledgement::new(
                first.session,
                first.revision,
                first.generation
            )),
            Verdict::Accepted
        );
        assert_eq!(
            engine.resize(Viewport {
                width: 240.,
                ..DEFAULT_VIEWPORT
            }),
            Verdict::Accepted
        );
        assert_eq!(
            engine.post_session_activity(SessionActivity::Suspended),
            Verdict::Accepted
        );
        let before = engine.turns(0);
        let next = engine.take_publication().unwrap().unwrap().header;
        let receipt = Acknowledgement::new(next.session, next.revision, next.generation);
        let verdict = if refused {
            engine.refuse(receipt)
        } else {
            engine.acknowledge(receipt)
        };
        assert_eq!(verdict, Verdict::Accepted);
        assert_eq!(engine.refuse(receipt), Verdict::OutOfOrder);
        assert_eq!(engine.turns(0), before);
        assert!(engine.take_work().is_empty());
        assert_eq!(
            engine.post_session_activity(SessionActivity::Running),
            Verdict::Accepted
        );
        assert_eq!(engine.run(), Verdict::Idle);
    }
}

fn routed_product(surface: &str, retained: usize) -> exact_plan::Plan {
    contract::compile(&format!(
        r#"type Answer = {{
  value: number,
}}
source read() -> Answer:
  url "https://fixture.example/answer"
routes nav:
  tab first "/":
    detail "/detail"
  tab second "/second"
component App:
  state fired = 0
  action tick:
    fired = fired + 1
  task due mount:
    after(5, tick)
  resource answer = read() as shape Answer else empty()
  view:
    main navigationKey=`${{top(nav).id}}` navigationBack="back" width="100%" testId="sized":
      for t in nav.tabs key=t.name:
        for e in t.stack key=e.id:
          column navigationKey=`${{e.id}}`:
            text e.name
      text `${{answer.value}}|${{fired}}` testId="outcome"
      {surface} testId="product-surface"
      for row in range({retained}) key=row:
        text `${{row}}`
"#
    ))
    .unwrap()
}

fn verdict(step: &str, actual: Verdict, expected: Verdict) {
    println!("{step} {actual:?}");
    assert_eq!(actual, expected, "{step}");
}

fn product_cycle<E: SessionLifecycle + Deadlines>(
    engine: &mut E,
    mut publish: impl FnMut(&mut E, Node) -> f32,
    ready: impl FnOnce(&mut E),
) {
    let start = Instant::now();
    let reading = Rc::new(Cell::new(0.));
    let clock = reading.clone();
    assert_eq!(engine.open("/detail").unwrap(), "/detail");
    verdict(
        "live clock",
        engine.live_clock(Box::new(move || clock.get())),
        Verdict::Accepted,
    );
    ready(engine);
    let sized = node(engine, "sized");
    let initial = publish(engine, sized);
    let work = engine.take_work().pop().expect("the HTTP request");
    let arm = engine.armed_deadline().expect("the timer arm");
    verdict(
        "suspend",
        engine.post_session_activity(SessionActivity::Suspended),
        Verdict::Accepted,
    );
    verdict("post Back", engine.post(Event::Back), Verdict::Queued);
    let width = 236.;
    assert_ne!(initial, width);
    verdict(
        "post viewport",
        engine.post_viewport(Viewport {
            width,
            ..DEFAULT_VIEWPORT
        }),
        Verdict::Queued,
    );
    let before = engine.turns(0);
    verdict(
        "offer reply",
        engine.deliver(&work.capability, harness::response(3)),
        Verdict::Suspended,
    );
    verdict(
        "offer wake",
        engine.post_deadline(arm, 7.),
        Verdict::Suspended,
    );
    verdict("run while suspended", engine.run(), Verdict::Suspended);
    assert_eq!(engine.url(), "/detail");
    assert_eq!(engine.turns(0), before);
    verdict(
        "resume",
        engine.post_session_activity(SessionActivity::Running),
        Verdict::Accepted,
    );
    verdict("run Back", engine.run(), Verdict::Accepted);
    assert_eq!(engine.url(), "/");
    verdict("run viewport", engine.run(), Verdict::Accepted);
    verdict("drain", engine.run(), Verdict::Idle);
    assert_eq!(publish(engine, sized), width);

    verdict(
        "retry reply",
        engine.deliver(&work.capability, harness::response(3)),
        Verdict::Accepted,
    );
    reading.set(7.);
    let retry = engine.post_deadline(arm, 7.);
    println!("retry wake {retry:?}");
    let current = if retry == Verdict::OwnerGone {
        let current = engine.armed_deadline().expect("the replacement arm");
        assert_ne!(current, arm);
        verdict(
            "post replacement wake",
            engine.post_deadline(current, 7.),
            Verdict::Queued,
        );
        current
    } else {
        assert_eq!(retry, Verdict::Queued);
        arm
    };
    verdict("run wake", engine.run(), Verdict::Accepted);
    verdict("final drain", engine.run(), Verdict::Idle);
    let fired: Vec<_> = engine
        .turns(before.len() as u64)
        .into_iter()
        .filter_map(|turn| match turn.cause {
            Cause::ClockFired(firing)
                if firing.step.is_some_and(|step| step.scheduled_ms.is_some()) =>
            {
                Some(firing.arm)
            }
            _ => None,
        })
        .collect();
    assert_eq!(fired, [current]);
    let outcome = node(engine, "outcome");
    assert_eq!(
        engine.sync(Question::Text { node: outcome }),
        Ok(Answered::Texts(vec!["3|1".into()])),
    );
    assert_eq!(publish(engine, sized), width);
    println!(
        "0 suspended turns, 2 retained inputs, 3 publications, 1 timer firing, {:?}",
        start.elapsed()
    );
}

fn image_publication(
    engine: &mut Lifecycle<CoreEngine, ImageScene>,
    held: &mut exact_scene_images::Snapshot,
    sized: Node,
) -> f32 {
    let revision = engine
        .take_publication()
        .unwrap()
        .expect("image publication");
    let h = revision.header;
    held.apply(&revision).unwrap();
    let image = node(engine, "product-surface");
    assert!(held.row::<exact_scene_images::ImageSource>(image).is_some());
    println!("take image revision {}", h.revision);
    verdict(
        "ack image",
        engine.acknowledge(Acknowledgement::new(h.session, h.revision, h.generation)),
        Verdict::Accepted,
    );
    held.item(sized).unwrap().node.width
}

#[test]
fn suspension_composes_with_the_image_door() {
    for retained in [8, 64] {
        let plan = routed_product("image \"picture.png\" width=20 height=20", retained);
        println!("{retained} retained rows");
        let mut core = harness::new_core(plan.clone(), 7);
        core.set_captured_mode(true, true);
        let mut apple_shape = ImageScene::new(7)
            .unwrap()
            .with_lifecycle(core, None)
            .unwrap();
        let mut held = exact_scene_images::Snapshot::default();
        println!("split companion");
        product_cycle(
            &mut apple_shape,
            |engine, sized| image_publication(engine, &mut held, sized),
            |_| {},
        );

        let mut core = harness::new_core(plan, 7);
        core.set_captured_mode(true, true);
        let mut claimed = Imaged::new(core, 7).unwrap().with_lifecycle();
        let mut held = exact_scene_images::Snapshot::default();
        println!("claimed companion");
        product_cycle(
            &mut claimed,
            |engine, sized| image_publication(engine, &mut held, sized),
            |_| {},
        );
    }
}

#[cfg(exact_canvas_draw)]
#[test]
fn suspension_composes_with_the_canvas_door() {
    use exact_core_engine::CoreDrawing;

    for retained in [8, 64] {
        let plan = routed_product("canvas surface=rectangle(2) width=20 height=10", retained);
        println!("{retained} retained rows");
        let mut core = harness::new_core(plan, 7);
        core.set_captured_mode(true, true);
        let canvas =
            CoreDrawing::new(core, DrawSession::new(7).advance(), &["rectangle"], 2.).unwrap();
        let mut engine = Lifecycle::select(canvas);
        let mut held = exact_scene::Snapshot::default();
        product_cycle(
            &mut engine,
            |engine, sized| {
                let publication = engine
                    .take_canvas_revision()
                    .unwrap()
                    .expect("canvas publication");
                println!("take canvas revision {}", publication.scene.header.revision);
                held.apply(&publication.scene).unwrap();
                verdict(
                    "ack canvas",
                    engine.acknowledge_canvas(&publication.acknowledgement),
                    Verdict::Accepted,
                );
                held.item(sized).unwrap().node.width
            },
            |engine| {
                let draw = engine.take_draws().unwrap().pop().expect("initial draw");
                verdict(
                    "initial draw reply",
                    engine.deliver(
                        &draw.capability,
                        Reply::Drawn(Ok(DrawList {
                            lists: vec![],
                            wants_frame: false,
                        })),
                    ),
                    Verdict::Accepted,
                );
            },
        );
    }
}

const SIZED: &str = r#"
component App:
  state label = "before"
  action mark:
    label = "between"
  view:
    column width="100%" testId="sized":
      button press=mark testId="mark":
        text label
"#;

#[test]
pub(super) fn posted_viewport_samples_keep_their_place_among_suspended_inputs() {
    fn drive<const CLOCK: bool, const SHOWN: bool>(widths: [f32; 2]) -> [f32; 2] {
        let mut engine = selected::<CLOCK, SHOWN>(SIZED);
        engine.open("/").unwrap();
        let mut scene = exact_scene::Snapshot::default();
        scene.apply(&show(&mut engine)).unwrap();
        let sized = node(&mut engine, "sized");
        let mark = node(&mut engine, "mark");
        assert_eq!(
            engine.post_session_activity(SessionActivity::Suspended),
            Verdict::Accepted
        );
        let before = engine.turns(0);
        assert_eq!(
            engine.post_viewport(Viewport {
                width: f32::NAN,
                ..DEFAULT_VIEWPORT
            }),
            Verdict::AppRefused
        );
        assert_eq!(
            engine.post_viewport(Viewport {
                width: widths[0],
                ..DEFAULT_VIEWPORT
            }),
            Verdict::Queued
        );
        assert_eq!(engine.post(Event::Press { node: mark }), Verdict::Queued);
        assert_eq!(
            engine.post_viewport(Viewport {
                width: widths[1],
                ..DEFAULT_VIEWPORT
            }),
            Verdict::Queued
        );
        assert_eq!(engine.run(), Verdict::Suspended);
        assert_eq!(engine.turns(0), before);
        assert!(engine.take_revision().unwrap().is_none());
        assert_eq!(
            engine.post_session_activity(SessionActivity::Running),
            Verdict::Accepted
        );
        assert_eq!(engine.run(), Verdict::Accepted);
        scene.apply(&show(&mut engine)).unwrap();
        let intermediate = scene.item(sized).unwrap().node.width;
        assert_eq!(engine.turns(0), before);

        assert_eq!(engine.run(), Verdict::Accepted);
        scene.apply(&show(&mut engine)).unwrap();
        assert_eq!(scene.item(sized).unwrap().node.width, intermediate);
        assert_eq!(
            engine.turns(before.len() as u64)[0].writes[0].value,
            "\"between\""
        );

        assert_eq!(engine.run(), Verdict::Accepted);
        scene.apply(&show(&mut engine)).unwrap();
        let final_width = scene.item(sized).unwrap().node.width;
        assert_eq!(engine.run(), Verdict::Idle);

        let mut cold = selected::<CLOCK, SHOWN>(SIZED);
        assert_eq!(
            cold.resize(Viewport {
                width: widths[1],
                ..DEFAULT_VIEWPORT
            }),
            Verdict::Accepted
        );
        cold.open("/").unwrap();
        let cold_node = node(&mut cold, "sized");
        let mut cold_scene = exact_scene::Snapshot::default();
        cold_scene.apply(&show(&mut cold)).unwrap();
        assert_eq!(cold_scene.item(cold_node).unwrap().node.width, final_width);
        [intermediate, final_width]
    }

    let expected = [216., 344.];
    assert_eq!(drive::<false, false>(expected), expected);
    assert_eq!(drive::<false, true>(expected), expected);
    assert_eq!(drive::<true, false>(expected), expected);
    assert_eq!(drive::<true, true>(expected), expected);
    let reversed = drive::<true, true>([expected[1], expected[0]]);
    assert_ne!(
        reversed, expected,
        "the publication check refuses swapped samples"
    );
}

#[test]
fn a_full_viewport_queue_keeps_all_admitted_samples() {
    let mut engine = selected::<false, false>(SIZED);
    engine.open("/").unwrap();
    let mut scene = exact_scene::Snapshot::default();
    scene.apply(&show(&mut engine)).unwrap();
    let sized = node(&mut engine, "sized");
    assert_eq!(
        engine.post_session_activity(SessionActivity::Suspended),
        Verdict::Accepted
    );
    for width in 200..216 {
        assert_eq!(
            engine.post_viewport(Viewport {
                width: width as f32,
                ..DEFAULT_VIEWPORT
            }),
            Verdict::Queued
        );
    }
    assert_eq!(
        engine.post_viewport(Viewport {
            width: 500.,
            ..DEFAULT_VIEWPORT
        }),
        Verdict::QueueFull
    );
    assert_eq!(engine.run(), Verdict::Suspended);
    assert_eq!(
        engine.post_session_activity(SessionActivity::Running),
        Verdict::Accepted
    );
    for width in 200..216 {
        assert_eq!(engine.run(), Verdict::Accepted);
        scene.apply(&show(&mut engine)).unwrap();
        assert_eq!(scene.item(sized).unwrap().node.width, width as f32);
    }
    assert_eq!(engine.run(), Verdict::Idle);
}

#[test]
fn viewport_commit_replaces_the_wake_posted_after_resume() {
    const SOURCE: &str = r#"
type Window = {
  width: number,
}
component App:
  resource viewport = exactViewport() as shape Window
  state fires = 0
  action tick:
    fires = fires + 1
  task due when viewport.width >= 200 key=viewport.width:
    after(5, tick)
  view:
    text `${viewport.width}|${fires}` testId="outcome"
"#;
    let mut engine = selected::<true, true>(SOURCE);
    engine.open("/").unwrap();
    show(&mut engine);
    let old = engine.armed_deadline().unwrap();
    verdict(
        "suspend",
        engine.post_session_activity(SessionActivity::Suspended),
        Verdict::Accepted,
    );
    verdict(
        "post viewport",
        engine.post_viewport(Viewport {
            width: 240.,
            ..DEFAULT_VIEWPORT
        }),
        Verdict::Queued,
    );
    verdict(
        "offer old arm",
        engine.post_deadline(old, old.time.at_ms),
        Verdict::Suspended,
    );
    verdict(
        "resume",
        engine.post_session_activity(SessionActivity::Running),
        Verdict::Accepted,
    );
    verdict(
        "retry old arm",
        engine.post_deadline(old, old.time.at_ms),
        Verdict::Queued,
    );
    verdict("commit viewport resource", engine.run(), Verdict::Accepted);
    let replacement = engine
        .armed_deadline()
        .expect("the viewport commit publishes an arm");
    assert_ne!(old.owner, replacement.owner);
    let before = engine.turns(0);
    verdict("dispatch old arm", engine.run(), Verdict::OwnerGone);
    assert_eq!(engine.turns(0), before);
    verdict(
        "post replacement",
        engine.post_deadline(replacement, replacement.time.at_ms),
        Verdict::Queued,
    );
    verdict("dispatch replacement", engine.run(), Verdict::Accepted);
    verdict("drain", engine.run(), Verdict::Idle);
    let result = node(&mut engine, "outcome");
    assert_eq!(
        engine.sync(Question::Text { node: result }),
        Ok(Answered::Texts(vec!["240|1".into()]))
    );
    assert_eq!(engine.turns(before.len() as u64).into_iter().filter(|turn| {
        matches!(&turn.cause, Cause::ClockFired(firing) if firing.arm == replacement && firing.step.is_some_and(|step| step.scheduled_ms.is_some()))
    }).count(), 1);
    show(&mut engine);
}

#[test]
fn a_duplicate_queued_wake_is_consumed_at_dispatch() {
    fn queued_twice(engine: &mut impl Deadlines) -> Verdict {
        engine.open("/").unwrap();
        show(engine);
        let arm = engine.armed_deadline().unwrap();
        let before = engine.turns(0).len() as u64;
        verdict(
            "first post",
            engine.post_deadline(arm, arm.time.at_ms),
            Verdict::Queued,
        );
        verdict(
            "second post",
            engine.post_deadline(arm, arm.time.at_ms),
            Verdict::Queued,
        );
        verdict("first run", engine.run(), Verdict::Accepted);
        let fired = engine.turns(before);
        assert_eq!(fired.len(), 1);
        assert!(matches!(&fired[0].cause, Cause::ClockFired(firing) if firing.arm == arm));
        let repeated = engine.run();
        assert_eq!(engine.turns(before), fired);
        verdict("drain", engine.run(), Verdict::Idle);
        repeated
    }

    let mut selected = selected::<true, true>(TIMER);
    verdict(
        "selected duplicate",
        queued_twice(&mut selected),
        Verdict::Consumed,
    );
    let mut without_translation = harness::captured::<true, true>(TIMER, 7);
    verdict(
        "seed without lifecycle translation",
        queued_twice(&mut without_translation),
        Verdict::OwnerGone,
    );
}

#[test]
fn taking_a_committed_snapshot_defers_already_released_work() {
    let mut engine = selected::<false, false>(HTTP);
    engine.open("/").unwrap();
    show(&mut engine);
    assert_eq!(engine.take_work().len(), 1);
    let change = node(&mut engine, "change");
    assert_eq!(engine.post(Event::Press { node: change }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    assert_eq!(
        engine.post_session_activity(SessionActivity::Suspended),
        Verdict::Accepted
    );

    let turns = engine.turns(0);
    let records = engine.session_records().to_vec();
    let revision = show(&mut engine);
    assert_eq!(revision.header.revision, 2);
    assert_eq!(engine.turns(0), turns);
    assert_eq!(engine.session_records(), records);
    assert!(engine.take_work().is_empty());
    assert!(engine.take_revision().unwrap().is_none());

    assert_eq!(
        engine.post_session_activity(SessionActivity::Running),
        Verdict::Accepted
    );
    assert_eq!(engine.run(), Verdict::Idle);
    let work = engine
        .take_work()
        .pop()
        .expect("the committed request is released after resume");
    assert!(work.url.ends_with("/2"), "{}", work.url);
    assert!(engine.take_work().is_empty());
}

#[cfg(exact_native)]
#[test]
fn an_acknowledgement_while_suspended_returns_its_dialog_command_once() {
    let product = |surface: &str| {
        let source = format!(
            r#"component App:
  state version = 0
  action show:
    showModal("modal")
  action advance:
    version = version + 1
  view:
    column:
      button press=show testId="show":
        text "Show"
      button press=advance testId="advance":
        text `${{version}}`
      dialog id="modal" testId="modal":
        text "Modal"
      {surface}
"#,
        );
        let mut core = harness::interim(&source, 7);
        assert!(core.select_dialog_commands().unwrap());
        core
    };
    let ack = |h: exact_scene::Header| Acknowledgement::new(h.session, h.revision, h.generation);
    let mut ordinary = Lifecycle::select(product("text \"ordinary\""));
    check_suspended_command(
        &mut ordinary,
        |engine| ack(engine.take_revision().unwrap().unwrap().header),
        DialogCommands::acknowledge_dialogs,
        |_| {},
    );
    let mut image = ImageScene::new(7)
        .unwrap()
        .with_lifecycle(product("image \"picture.png\" width=20 height=20"), None)
        .unwrap();
    check_suspended_command(
        &mut image,
        |engine| {
            let h = engine.take_publication().unwrap().unwrap().header;
            Acknowledgement::new(h.session, h.revision, h.generation)
        },
        DialogCommands::acknowledge_dialogs,
        |_| {},
    );
    #[cfg(exact_canvas_draw)]
    {
        let mut canvas = Lifecycle::select(
            exact_core_engine::CoreDrawing::new(
                product("canvas surface=rectangle(2) width=20 height=10"),
                DrawSession::new(7).advance(),
                &["rectangle"],
                2.,
            )
            .unwrap(),
        );
        check_suspended_command(
            &mut canvas,
            |engine| {
                engine
                    .take_canvas_revision()
                    .unwrap()
                    .unwrap()
                    .acknowledgement
            },
            |engine, receipt| engine.acknowledge_canvas_dialogs(&receipt),
            |engine| {
                let draw = engine.take_draws().unwrap().pop().unwrap();
                assert_eq!(
                    engine.deliver(
                        &draw.capability,
                        Reply::Drawn(Ok(DrawList {
                            lists: vec![],
                            wants_frame: false
                        }))
                    ),
                    Verdict::Accepted,
                );
            },
        );
    }
}

#[cfg(exact_native)]
fn check_suspended_command<E: SessionLifecycle, R: Clone>(
    engine: &mut E,
    mut take: impl FnMut(&mut E) -> R,
    acknowledge: impl Fn(&mut E, R) -> Result<Vec<DialogCommand>, Verdict>,
    ready: impl FnOnce(&mut E),
) {
    engine.open("/").unwrap();
    ready(engine);
    let first = take(engine);
    assert_eq!(acknowledge(engine, first), Ok(vec![]));
    let show = node(engine, "show");
    let modal = node(engine, "modal");
    assert_eq!(engine.post(Event::Press { node: show }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    assert_eq!(
        engine.post_session_activity(SessionActivity::Suspended),
        Verdict::Accepted
    );
    let turns = engine.turns(0);
    let second = take(engine);
    assert_eq!(
        acknowledge(engine, second.clone()),
        Ok(vec![DialogCommand {
            target: modal,
            popover: None,
            action: DialogAction::ShowModal
        }])
    );
    assert_eq!(engine.turns(0), turns);
    assert_eq!(
        engine.post_session_activity(SessionActivity::Running),
        Verdict::Accepted
    );
    let repeat = acknowledge(engine, second);
    assert!(
        repeat == Ok(vec![]) || repeat == Err(Verdict::OutOfOrder),
        "{repeat:?}"
    );
    assert_eq!(engine.run(), Verdict::Idle);
    assert_eq!(engine.turns(0), turns);

    let advance = node(engine, "advance");
    assert_eq!(engine.post(Event::Press { node: advance }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    let later = take(engine);
    assert_eq!(acknowledge(engine, later), Ok(vec![]));
}
