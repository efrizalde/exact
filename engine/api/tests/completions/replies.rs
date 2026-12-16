use super::harness::*;
use exact_engine_api::*;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Seed {
    None,
    Session,
    Retired,
    Duplicate,
    State,
    Scene,
    Inline,
}
#[derive(Clone, Copy, Debug)]
enum Case {
    Session,
    Superseded,
    Retired,
    Duplicate,
}

fn check<E: Inspect>(
    make: impl Fn(u64) -> E,
    calls: impl Fn(&mut E) -> Vec<E::Capability>,
    reply: impl Fn(u8) -> Reply,
    case: Case,
    seed: Seed,
) -> Result<(), String> {
    let mut a = Drive::new(make(7));
    let first = calls(&mut a.e).remove(0);
    let mut other = Drive::new(make(8));
    let foreign = calls(&mut other.e).remove(0);
    // A colliding ticket must not provide authority across sessions.
    assert_eq!(E::info(&first).ticket, E::info(&foreign).ticket);
    assert_ne!(E::info(&first).session, E::info(&foreign).session);
    let mut replacement = None;
    let capability = match case {
        Case::Session => {
            if seed == Seed::Session {
                first.clone()
            } else {
                foreign
            }
        }
        Case::Superseded => {
            assert_eq!(press(&mut a.e, "change"), Verdict::Accepted);
            replacement = Some(calls(&mut a.e).remove(0));
            first.clone()
        }
        Case::Retired => {
            assert_eq!(press(&mut a.e, "hide"), Verdict::Accepted);
            first.clone()
        }
        Case::Duplicate => {
            assert_eq!(a.e.deliver(&first, reply(2)), Verdict::Accepted);
            a.capture();
            first.clone()
        }
    };
    let before = a.capture();
    let verdict = if seed == Seed::Retired {
        a.e.deliver(replacement.as_ref().unwrap(), reply(9))
    } else {
        a.e.deliver(&capability, reply(9))
    };
    if seed == Seed::State {
        assert_eq!(press(&mut a.e, "add"), Verdict::Accepted);
    }
    if seed == Seed::Scene {
        assert_eq!(
            a.e.resize(Viewport {
                width: 700.,
                height: 900.,
                font: 20.
            }),
            Verdict::Accepted
        );
    }
    let verdict = if seed == Seed::Duplicate {
        Verdict::Accepted
    } else {
        verdict
    };
    let after = a.capture();
    unchanged(&before, &after, verdict)?;
    assert_eq!(
        verdict,
        match case {
            Case::Session => Verdict::WrongSession,
            Case::Superseded | Case::Retired => Verdict::Cancelled,
            Case::Duplicate => Verdict::Consumed,
        }
    );
    // A door refusal does not spend a valid capability belonging to this session.
    if matches!(case, Case::Session) {
        assert_eq!(a.e.deliver(&first, reply(3)), Verdict::Accepted);
        assert!(a.capture().scene.header.revision > after.scene.header.revision);
    }
    a.usable();
    Ok(())
}
fn http<E: Engine>(e: &mut E) -> Vec<E::Capability> {
    e.take_work().into_iter().map(|w| w.capability).collect()
}
fn app_calls<E: Calls>(e: &mut E) -> Vec<E::Capability> {
    e.take_calls().into_iter().map(|w| w.capability).collect()
}
fn called(value: u8) -> Reply {
    Reply::Called(Ok(exact_plan::Value::record(vec![
        exact_plan::Value::Number(value as f64),
    ])
    .to_bytes()))
}

pub fn matrix() -> Vec<String> {
    let mut ran = vec![];
    for case in [
        Case::Session,
        Case::Superseded,
        Case::Retired,
        Case::Duplicate,
    ] {
        check(|s| interim(SOURCE, s), http, response, case, Seed::None).unwrap();
        check(|s| calling(SOURCE, s), app_calls, called, case, Seed::None).unwrap();
        ran.push(format!("reply {case:?}: interim HTTP, interim app call"));
    }
    ran
}
#[test]
pub(super) fn reply_identity_matrix() {
    for line in matrix() {
        println!("{line}");
    }
}

#[test]
fn seeded_reply_admission_and_state_or_scene_writes_are_refused() {
    for (case, seed) in [
        (Case::Session, Seed::Session),
        (Case::Superseded, Seed::Retired),
        (Case::Duplicate, Seed::Duplicate),
        (Case::Session, Seed::State),
        (Case::Session, Seed::Scene),
    ] {
        assert!(
            check(|s| interim(SOURCE, s), http, response, case, seed).is_err(),
            "interim {case:?}/{seed:?}"
        );
        assert!(
            check(|s| calling(SOURCE, s), app_calls, called, case, seed).is_err(),
            "call {case:?}/{seed:?}"
        );
    }
}

fn issuing<E: Inspect>(
    e: E,
    calls: impl Fn(&mut E) -> Vec<E::Capability>,
    reply: impl Fn(u8) -> Reply,
    seed: Seed,
) -> Result<(), String> {
    let mut d = Drive::new(e);
    let work = calls(&mut d.e);
    assert_eq!(work.len(), 1);
    if seed == Seed::Inline {
        d.e.deliver(&work[0], reply(9));
    }
    let turns = d.e.turns(0);
    if turns.len() != 1 || turns.iter().any(|t| matches!(t.cause, Cause::Deliver(_))) {
        return Err("a reply ran before the issuing call returned to the carrier".into());
    }
    let before = d.capture();
    assert_eq!(d.e.deliver(&work[0], reply(9)), Verdict::Accepted);
    assert!(d.capture().scene.header.revision > before.scene.header.revision);
    Ok(())
}
#[test]
pub(super) fn issuing_exposes_work_and_never_runs_a_reply_inline() {
    issuing(interim(SOURCE, 7), http, response, Seed::None).unwrap();
    issuing(calling(SOURCE, 7), app_calls, called, Seed::None).unwrap();
    assert!(issuing(interim(SOURCE, 7), http, response, Seed::Inline).is_err());
    assert!(issuing(calling(SOURCE, 7), app_calls, called, Seed::Inline).is_err());
}

#[test]
fn completion_failed_replies_use_the_same_admission_policy() {
    let failed = |n| Reply::Failed {
        kind: FailureKind::Network,
        message: format!("transport {n}"),
    };
    let failed_call = |n| {
        Reply::Called(Err(CallFailure::new(
            CallFailureKind::Unavailable,
            format!("call {n}"),
        )))
    };
    for case in [
        Case::Session,
        Case::Superseded,
        Case::Retired,
        Case::Duplicate,
    ] {
        check(|s| interim(SOURCE, s), http, failed, case, Seed::None).unwrap();
        check(
            |s| calling(SOURCE, s),
            app_calls,
            failed_call,
            case,
            Seed::None,
        )
        .unwrap();
    }
}

#[cfg(exact_canvas_draw)]
pub fn draws_cannot_answer_http() {
    fn check<E: Inspect>(engine: E, verdict: Verdict) {
        let mut drive = Drive::new(engine);
        let capability = http(&mut drive.e).pop().unwrap();
        let reply = Reply::Drawn(Ok(DrawList {
            lists: vec![],
            wants_frame: false,
        }));
        assert_eq!(drive.e.deliver(&capability, reply), verdict);
        drive.usable();
    }
    check(interim(SOURCE, 7), Verdict::ReplyRefused);
}

#[cfg(exact_canvas_draw)]
pub fn draw_identity_matrix() {
    use exact_core_engine::CoreDrawing;
    const SOURCE: &str = include_str!("drawing.contract");
    let make = |session| {
        let core = interim(SOURCE, session);
        let mut e = CoreDrawing::new(
            core,
            DrawSession::new(session).advance(),
            &["rectangle"],
            2.,
        )
        .unwrap();
        e.open("/").unwrap();
        e
    };
    let reply = || {
        Reply::Drawn(Ok(DrawList {
            lists: vec![],
            wants_frame: false,
        }))
    };
    let mut e = make(7);
    let a = e.take_draws().unwrap().remove(0);
    let foreign = make(8).take_draws().unwrap().remove(0);
    assert_eq!(a.identity.version, foreign.identity.version);
    assert_eq!(
        e.deliver(&foreign.capability, reply()),
        Verdict::WrongSession
    );
    assert_eq!(press(&mut e, "bump"), Verdict::Accepted);
    assert_eq!(e.deliver(&a.capability, reply()), Verdict::StaleGeneration);
    let b = e.take_draws().unwrap().remove(0);
    assert_eq!(press(&mut e, "hide"), Verdict::Accepted);
    assert_eq!(e.deliver(&b.capability, reply()), Verdict::OwnerGone);
    assert!(e
        .take_canvas_revision()
        .unwrap()
        .unwrap()
        .drawings
        .is_empty());
}

#[derive(Clone, Copy, Debug)]
enum Alias {
    Reload,
    MutationRefetch,
    Restore,
}
impl Alias {
    fn name(self) -> &'static str {
        match self {
            Self::Reload => "generation-ticket-alias",
            Self::MutationRefetch => "mutation-refetch-generation-ticket-alias",
            Self::Restore => "restored-request-ticket-alias",
        }
    }
}

fn at_alias<E: Inspect>(
    make: &impl Fn(u64) -> E,
    take: &impl Fn(&mut E) -> Vec<E::Capability>,
    reply: &impl Fn(u8) -> Reply,
    alias: Alias,
) -> (Drive<E>, E::Capability) {
    let mut drive = Drive::new(make(7));
    let mut work = take(&mut drive.e).remove(0);
    match alias {
        Alias::Reload => {}
        Alias::MutationRefetch => {
            assert_eq!(drive.e.deliver(&work, reply(1)), Verdict::Accepted);
            assert_eq!(press(&mut drive.e, "save"), Verdict::Accepted);
            let mutation = take(&mut drive.e).remove(0);
            assert_eq!(drive.e.deliver(&mutation, reply(2)), Verdict::Accepted);
            work = take(&mut drive.e).remove(0);
        }
        Alias::Restore => {
            // The restored engine replays the checkpoint's accepted input.
            assert_eq!(press(&mut drive.e, "change"), Verdict::Accepted);
            work = take(&mut drive.e).remove(0);
        }
    }
    (drive, work)
}

fn aliases<E: Inspect>(
    carrier: &str,
    make: impl Fn(u64) -> E,
    take: impl Fn(&mut E) -> Vec<E::Capability>,
    reply: impl Fn(u8) -> Reply,
    failures: &mut Vec<String>,
) {
    for alias in [Alias::Reload, Alias::MutationRefetch, Alias::Restore] {
        let (old, retained) = at_alias(&make, &take, &reply, alias);
        drop(old);
        let (mut restored, current) = at_alias(&make, &take, &reply, alias);
        assert_eq!(E::info(&retained).ticket, E::info(&current).ticket);
        let before = restored.capture();
        let verdict = restored.e.deliver(&retained, reply(9));
        let after = restored.capture();
        println!("{carrier} {}: {verdict:?}", alias.name());
        if verdict != Verdict::StaleGeneration || unchanged(&before, &after, verdict).is_err() {
            failures.push(format!("{carrier} {}: {verdict:?}", alias.name()));
            continue;
        }
        assert_eq!(restored.e.deliver(&current, reply(3)), Verdict::Accepted);
    }
}

#[test]
pub(super) fn reply_boot_aliases_are_refused() {
    let mut failures = vec![];
    aliases(
        "interim HTTP",
        |s| interim(SOURCE, s),
        http,
        response,
        &mut failures,
    );
    aliases(
        "interim call",
        |s| calling(SOURCE, s),
        app_calls,
        called,
        &mut failures,
    );
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

fn aborted_issue<E: Inspect>(
    make: impl Fn(u64) -> E,
    take: impl Fn(&mut E) -> Vec<E::Capability>,
    reply: impl Fn(u8) -> Reply,
) {
    let next_lease = |abort| {
        let mut drive = Drive::new(make(7));
        let original = take(&mut drive.e).remove(0);
        if abort {
            let before = drive.capture();
            let verdict = press(&mut drive.e, "abort");
            assert_eq!(verdict, Verdict::CommitRefused);
            unchanged(&before, &drive.capture(), verdict).unwrap();
            assert!(take(&mut drive.e).is_empty());
            assert!(drive.e.take_cancelled().is_empty());
        }
        assert_eq!(drive.e.deliver(&original, reply(3)), Verdict::Accepted);
        assert_eq!(press(&mut drive.e, "change"), Verdict::Accepted);
        let next = take(&mut drive.e).remove(0);
        let owner = E::info(&next).owner;
        assert_eq!(drive.e.deliver(&next, reply(4)), Verdict::Accepted);
        owner
    };
    assert_eq!(
        next_lease(true),
        next_lease(false),
        "an aborted turn advanced the owner lease"
    );
}

#[test]
fn aborted_reply_issuance_preserves_the_owner_lease() {
    aborted_issue(|s| interim(SOURCE, s), http, response);
    aborted_issue(|s| calling(SOURCE, s), app_calls, called);
}

#[test]
fn a_replacement_before_its_first_ask_refuses_the_old_generation() {
    let mut old_interim = Drive::new(interim(SOURCE, 7));
    let mut old_calling = Drive::new(calling(SOURCE, 7));
    let verdicts = [
        interim(SOURCE, 7).deliver(&http(&mut old_interim.e).remove(0), response(9)),
        calling(SOURCE, 7).deliver(&app_calls(&mut old_calling.e).remove(0), called(9)),
    ];
    assert_eq!(verdicts, [Verdict::StaleGeneration; 2]);
}

#[test]
fn each_reply_identity_comparison_is_independent() {
    use exact_engine_api::reply_authority::ReplyEpoch;

    let mut epoch = ReplyEpoch::default();
    let (live, stamp) = epoch.issue_for_owner(7, 11, 1);
    let (_, foreign_stamp) = ReplyEpoch::default().issue_for_owner(7, live.ticket, live.owner);
    let admit = |info: &CapabilityInfo, stamp: &exact_engine_api::reply_authority::ReplyStamp| {
        epoch.admit(7, info, stamp, |ticket| {
            assert_eq!(ticket, live.ticket);
            Some((live.owner, Verdict::Queued))
        })
    };
    assert_eq!(admit(&live, &stamp), Verdict::Queued);
    assert_eq!(
        admit(
            &CapabilityInfo {
                session: 8,
                ..live.clone()
            },
            &stamp
        ),
        Verdict::WrongSession,
        "the session alone differs"
    );
    assert_eq!(
        admit(
            &CapabilityInfo {
                generation: live.generation ^ 1,
                ..live.clone()
            },
            &stamp
        ),
        Verdict::StaleGeneration,
        "the numeric generation alone differs"
    );
    assert_eq!(
        admit(&live, &foreign_stamp),
        Verdict::StaleGeneration,
        "the in-process stamp alone differs"
    );
    assert_eq!(
        admit(
            &CapabilityInfo {
                owner: live.owner + 1,
                ..live.clone()
            },
            &stamp
        ),
        Verdict::OwnerGone,
        "the owner alone differs on a live ticket"
    );
}

#[test]
fn app_calls_and_captured_inputs_share_the_same_turns() {
    use exact_core_engine::CoreEngine;
    use exact_plan::Value;
    use exact_scene::{Snapshot, Target};

    const SOURCE: &str = r#"type Answer = {
  value: number,
}
source read(id: number) -> Answer:
  url "https://call.example/{id}"
component App:
  state count = 0
  resource answer = read(1) as shape Answer else empty()
  action add:
    count = count + 1
  task tick mount:
    after(10, add)
  view:
    column:
      button "Add" press=add testId="add"
      text `${count}|${answer.value}`
"#;
    let mut plan = contract::compile(SOURCE).unwrap();
    plan.fetches.clear();

    fn opened(plan: &exact_plan::Plan, clock: bool, shown: bool, plain: bool) -> CoreEngine {
        let mut engine = new_core(plan.clone(), 7);
        if plain {
            engine.set_plain_clock();
        } else {
            engine.set_captured_mode(clock, shown);
        }
        engine.open("/").unwrap();
        engine
    }

    fn answer(engine: &mut CoreEngine) -> Turn {
        let [call] = engine.take_calls().try_into().expect("one app call");
        assert_eq!(call.source, "read");
        assert_eq!(
            Value::from_bytes(&call.args).unwrap(),
            Value::list(vec![Value::Number(1.)])
        );
        let index = engine.next_turn_index();
        let reply = called(42);
        assert_eq!(
            engine.deliver(&call.capability, reply.clone()),
            Verdict::Accepted
        );
        assert!(engine.take_calls().is_empty());
        let [turn] = engine.turns(index).try_into().expect("one answer turn");
        assert_eq!(turn.writes.len(), 1, "record the landed answer once");
        assert_eq!(turn.writes[0].slot, "answer");
        assert_eq!(turn.writes[0].value, "[42]");
        assert_eq!(engine.deliver(&call.capability, reply), Verdict::Consumed);
        turn
    }

    fn armed(engine: &mut impl Deadlines) -> Result<ArmedDeadline, &'static str> {
        engine
            .armed_deadline()
            .ok_or("an app source with a selected wake needs an arm")
    }

    let mut legacy = opened(&plan, false, false, true);
    let baseline = answer(&mut legacy);
    assert_eq!(
        armed(&mut legacy),
        Err("an app source with a selected wake needs an arm")
    );

    let mut clock = opened(&plan, true, false, false);
    let mut neither = opened(&plan, false, false, false);
    let mut shown = opened(&plan, false, true, false);
    let mut both = opened(&plan, true, true, false);
    assert_eq!(answer(&mut clock), baseline);
    assert_eq!(answer(&mut neither), baseline);
    assert_eq!(answer(&mut shown), baseline);
    assert_eq!(answer(&mut both), baseline);
    assert_eq!(neither.armed_deadline(), None);
    assert_eq!(shown.armed_deadline(), None);

    let next = armed(&mut clock).unwrap();
    assert_eq!(clock.post_deadline(next, next.time.at_ms), Verdict::Queued);
    assert_eq!(clock.run(), Verdict::Accepted);
    assert_eq!(clock.state(&["count".into()]).unwrap(), ["1"]);

    fn press(engine: &mut impl ShownInputs) {
        let revision = engine.take_revision().unwrap().unwrap();
        let h = revision.header;
        let mut snapshot = Snapshot::default();
        snapshot.apply(&revision).unwrap();
        assert_eq!(
            engine.acknowledge(Acknowledgement::new(h.session, h.revision, h.generation)),
            Verdict::Accepted
        );
        let Answered::Node(Some(node)) = engine
            .sync(Question::Find {
                test_id: "add".into(),
            })
            .unwrap()
        else {
            panic!("the press target is mounted");
        };
        let target = Target::new(
            h.revision,
            node,
            snapshot.item(node).unwrap().node.generation,
        );
        let identity = engine.shown_identity();
        assert_eq!(
            engine.post_shown(
                identity,
                target.revision,
                target.generation,
                Event::Press { node }
            ),
            Verdict::Queued
        );
        assert_eq!(engine.run(), Verdict::Accepted);
    }

    press(&mut shown);
    assert_eq!(shown.state(&["count".into()]).unwrap(), ["1"]);
    let before = armed(&mut both).unwrap();
    press(&mut both);
    assert_eq!(
        both.post_deadline(before, before.time.at_ms),
        Verdict::OwnerGone
    );
    let current = armed(&mut both).unwrap();
    assert_eq!(
        both.post_deadline(current, current.time.at_ms),
        Verdict::Queued
    );
    assert_eq!(both.run(), Verdict::Accepted);
    assert_eq!(both.state(&["count".into()]).unwrap(), ["2"]);
    assert!(matches!(
        both.turns(0).last().map(|t| &t.cause),
        Some(Cause::ClockFired(_))
    ));
}

pub fn durable_cannot_answer_one_shot() {
    let reply = || {
        Reply::Durable(DurableCompletion {
            operation: 1,
            attempt: 1,
            recovery: Recovery::Idempotent,
            outcome: Ok(vec![1]),
        })
    };
    fn check<E: Inspect>(
        engine: E,
        take: impl Fn(&mut E) -> Vec<E::Capability>,
        reply: Reply,
        verdict: Verdict,
    ) {
        let mut drive = Drive::new(engine);
        let capability = take(&mut drive.e).pop().unwrap();
        assert_eq!(E::info(&capability).class(), Class::Ui);
        assert_eq!(drive.e.deliver(&capability, reply), verdict);
        drive.usable();
    }
    check(interim(SOURCE, 7), http, reply(), Verdict::ReplyRefused);
    check(
        calling(SOURCE, 7),
        app_calls,
        reply(),
        Verdict::ReplyRefused,
    );
}

pub fn durable_identity_and_recovery_matrix() {
    use exact_engine_api::reply_authority::ReplyEpoch;

    for recovery in [Recovery::Idempotent, Recovery::Unknown] {
        let mut epoch = ReplyEpoch::default();
        let (live, stamp) = epoch.issue_durable(7, 21, 3, recovery);
        assert_eq!(live.kind, Kind::Durable(recovery));
        assert_eq!(live.class(), Class::Durable);
        let (_, foreign_stamp) =
            ReplyEpoch::default().issue_durable(7, live.ticket, live.owner, recovery);
        let admit = |info: &CapabilityInfo,
                     stamp: &exact_engine_api::reply_authority::ReplyStamp| {
            epoch.admit_durable(7, info, stamp, |ticket| {
                assert_eq!(ticket, live.ticket);
                Some((live.owner, Verdict::Queued))
            })
        };
        assert_eq!(admit(&live, &stamp), Verdict::Queued);
        assert_eq!(
            admit(
                &CapabilityInfo {
                    session: 8,
                    ..live.clone()
                },
                &stamp
            ),
            Verdict::WrongSession
        );
        assert_eq!(
            admit(
                &CapabilityInfo {
                    generation: live.generation ^ 1,
                    ..live.clone()
                },
                &stamp
            ),
            Verdict::StaleGeneration
        );
        assert_eq!(admit(&live, &foreign_stamp), Verdict::StaleGeneration);
        assert_eq!(
            admit(
                &CapabilityInfo {
                    owner: live.owner + 1,
                    ..live.clone()
                },
                &stamp
            ),
            Verdict::OwnerGone
        );
        assert_eq!(
            epoch.admit_durable(7, &live, &stamp, |_| Some((live.owner, Verdict::Consumed))),
            Verdict::Consumed
        );
        assert_eq!(
            epoch.admit_durable(7, &live, &stamp, |_| Some((live.owner, Verdict::Cancelled))),
            Verdict::Cancelled
        );
    }
}

#[test]
fn seeded_durable_class_confusion_is_refused() {
    use exact_engine_api::reply_authority::ReplyEpoch;

    let mut epoch = ReplyEpoch::default();
    let (oneshot, stamp) = epoch.issue_for_owner(7, 21, 3);
    let mut touched_table = false;
    assert_eq!(
        epoch.admit_durable(7, &oneshot, &stamp, |_| {
            touched_table = true;
            Some((oneshot.owner, Verdict::Queued))
        }),
        Verdict::CommitRefused,
        "a one-shot capability must never pass durable admission"
    );
    assert!(
        !touched_table,
        "class mismatch must fail before consulting the ticket table"
    );
    durable_cannot_answer_one_shot();
    durable_identity_and_recovery_matrix();
}
