//! The completion door misused through every public entry that takes a capability,
//! and failures injected where settlement reserves or stages: each verdict says
//! whether the ticket was spent, and a refusal leaves every record as it was.
use super::*;
use exact_core::door::DoorVerdict;
use exact_core_data::{Capability, TicketState};

const SHAPES: &str = r#"type Answer = {
  count: number,
}

source read() -> Answer:
  url "https://door.example/answer"

source other() -> string:
  url "https://door.example/label"

source save(q: string) -> Answer:
  url "https://door.example/save"
  method "POST"
  body json
"#;

fn plan(label_first: bool) -> Plan {
    let resources = if label_first {
        "  resource label = other() as shape string\n  resource answer = read() as shape Answer\n"
    } else {
        "  resource answer = read() as shape Answer\n  resource label = other() as shape string\n"
    };
    let source = format!(
        r#"{SHAPES}
component App
  state q = "one"
{resources}  mutation saved as shape Answer refreshes answer
  action sendOne
    send saved = save(q)
  action refreshAnswer
    refresh answer
  action touch
    q = "two"
  view
    column
      text `${{answer.count}} ${{pending(answer)}} ${{failed(answer)}} ${{pending(saved)}} ${{failed(saved)}}`
      text label
"#
    );
    let compiled = contract::compile(&source).unwrap();
    Plan::decode(&compiled.encode()).unwrap()
}

fn boot(p: &Plan) -> Session {
    let mut links = crate::DYNAMIC;
    links.fetches = Some(exact_core_fetch::FAILURE_RECORDS);
    let mut s = boot_selected(p, 7, Constraints::new(20_480, 40_960), "/", 0., links).unwrap();
    if let Some(first) = s.take_revision() {
        s.acknowledge(first.epoch).unwrap();
    }
    s
}

/// Everything a host or a later turn can read, beside the tickets named.
fn observed(s: &Session, caps: &[Capability]) -> String {
    let values: Vec<_> = (0..s.plan.resources.len())
        .map(|i| s.resource_value(i).cloned())
        .collect();
    let reader = s.reader();
    let mut texts = Vec::new();
    let mut at = 0;
    while let Some(node) = reader.node_at(at) {
        texts.push(format!("{:?}", node.text));
        at += 1;
    }
    let tickets: Vec<_> = caps
        .iter()
        .map(|&cap| match s.work_state(cap) {
            TicketState::Live => "live",
            TicketState::Consumed => "consumed",
            TicketState::Cancelled => "cancelled",
            TicketState::Unknown => "unknown",
        })
        .collect();
    let slots: Vec<_> = (0..s.plan.slots.len())
        .map(|i| s.slot(SlotsId(i as u32)).cloned())
        .collect();
    format!(
        "{values:?} {texts:?} {tickets:?} {slots:?} journal={} outcomes={}",
        s.journal().len(),
        s.core.outcomes().len()
    )
}

fn answer(s: &mut Session, cap: Capability, count: u32) -> Value {
    s.decode_http(cap, format!(r#"{{"count":{count}}}"#).as_bytes())
        .expect("a decoded answer")
}

fn door(verdict: DoorVerdict) -> ActionError {
    ActionError::Core(CoreVerdict::Door(verdict))
}

fn refused_unchanged(
    s: &mut Session,
    cap: Capability,
    value: Option<Value>,
    caps: &[Capability],
    expected: ActionError,
) {
    s.work_events();
    s.take_http();
    s.take_cancelled();
    let before = observed(s, caps);
    let outcome = s.settle_work(cap, value);
    assert_eq!(
        format!("{outcome:?}"),
        format!("{:?}", Err::<(), _>(expected))
    );
    assert!(s.take_http().is_empty() && s.take_cancelled().is_empty());
    let events = s.work_events();
    assert!(events.released.is_empty() && events.cancelled.is_empty());
    assert_eq!(observed(s, caps), before);
}

#[test]
fn every_capability_entry_refuses_misuse_and_leaves_every_record() {
    let (pa, pb) = (plan(false), plan(true));
    let mut a = boot(&pa);
    let mut b = boot(&pb);
    let work_a = a.take_http();
    let work_b = b.take_http();
    assert_eq!(work_a[0].work.target, "answer");
    assert_eq!(work_b[0].work.target, "label");
    let (answer_a, answer_b) = (work_a[0].capability, work_b[1].capability);
    let label_b = work_b[0].capability;
    assert_eq!(answer_a.ticket(), label_b.ticket());
    // Another session's ticket with this ticket's number: its target is this
    // session's, and a value of the other request's type is refused unspent.
    let value = answer(&mut a, answer_a, 1);
    let caps = [label_b, answer_b];
    let expected = if b.work_target(answer_a).is_some() {
        door(DoorVerdict::WrongClass)
    } else {
        door(DoorVerdict::InvalidIdentity)
    };
    refused_unchanged(&mut b, answer_a, Some(value.clone()), &caps, expected);
    assert!(matches!(b.work_state(label_b), TicketState::Live));
    // A value of the wrong type for this request's own target.
    refused_unchanged(
        &mut b,
        answer_b,
        Some(Value::str("not an answer")),
        &caps,
        door(DoorVerdict::WrongClass),
    );
    // Delivered once, then a second time.
    let value_b = answer(&mut b, answer_b, 2);
    b.settle_work(answer_b, Some(value_b.clone())).unwrap();
    assert!(matches!(b.work_state(answer_b), TicketState::Consumed));
    refused_unchanged(
        &mut b,
        answer_b,
        Some(value_b),
        &caps,
        door(DoorVerdict::InvalidIdentity),
    );
    // A retired ticket after its request was replaced.
    a.action(ActionsId(1), &[]).unwrap();
    assert!(matches!(a.work_state(answer_a), TicketState::Cancelled));
    let replacement = a.take_http();
    assert_eq!(replacement.len(), 1);
    refused_unchanged(
        &mut a,
        answer_a,
        Some(value),
        &[answer_a, replacement[0].capability],
        door(DoorVerdict::InvalidIdentity),
    );
    for entry in [
        a.is_http(answer_a),
        a.decode_http(answer_a, b"{\"count\":3}").is_some(),
        a.call_type(answer_a).is_some(),
        a.work_target(answer_a).is_some(),
    ] {
        assert!(!entry, "a retired capability reaches no entry");
    }
}

#[test]
fn an_exhausted_reservation_leaves_the_ticket_live_and_nothing_committed() {
    let p = plan(false);
    let mut s = boot(&p);
    let work = s.take_http();
    let cap = work[0].capability;
    let value = answer(&mut s, cap, 4);
    let before = observed(&s, &[cap]);
    let outcomes = s.core.outcomes().len();
    s.core.limits().outcome_records = outcomes;
    let refused = s.settle_work(cap, Some(value.clone()));
    assert!(
        matches!(
            refused,
            Err(ActionError::Core(CoreVerdict::ResourceExhausted))
        ),
        "{refused:?}"
    );
    assert!(matches!(s.work_state(cap), TicketState::Live));
    assert!(s.take_http().is_empty());
    assert_eq!(observed(&s, &[cap]), before);
    s.core.limits().outcome_records = usize::MAX;
    s.settle_work(cap, Some(value)).unwrap();
    assert_eq!(
        s.resource_value(0),
        Some(&Value::record(vec![Value::Number(4.)]))
    );
}

/// A send's reply whose settlement queues a refresh and lowers a writer count, refused
/// after all of it is staged: the ticket is spent as a refused commit's is, nothing the
/// reply proposed is committed, and its failure settles in the same delivery exactly as
/// a failed reply's does.
#[test]
fn a_failure_injected_after_staging_settles_as_a_failed_reply() {
    let p = plan(false);
    let mut subject = boot(&p);
    let mut control = boot(&p);
    for s in [&mut subject, &mut control] {
        let work = s.take_http();
        for issued in work {
            let value = if issued.work.target == "answer" {
                answer(s, issued.capability, 1)
            } else {
                Value::str("label")
            };
            s.settle_work(issued.capability, Some(value)).unwrap();
        }
        s.action(ActionsId(0), &[]).unwrap();
    }
    let send = subject.take_http().remove(0).capability;
    let control_send = control.take_http().remove(0).capability;
    let value = answer(&mut subject, send, 9);
    for s in [&mut subject, &mut control] {
        s.work_events();
        s.take_cancelled();
    }
    let refused = subject.settle_reply(send, Ok(value), |_, _| Err(CoreFault::InvalidPlan));
    assert!(
        matches!(
            &refused,
            Ok(data::Delivered {
                refused: Some((None, ActionError::Core(CoreVerdict::Refused(_)))),
                answer_committed: false,
                ..
            })
        ),
        "{refused:?}"
    );
    assert!(matches!(subject.work_state(send), TicketState::Consumed));
    control.settle_work(control_send, None).unwrap();
    let released = |s: &mut Session| {
        let events = s.work_events();
        let work: Vec<_> = s
            .take_http()
            .into_iter()
            .map(|w| (w.capability.ticket(), w.work.target, w.work.request.body))
            .collect();
        (work, events.released, events.cancelled, s.take_cancelled())
    };
    let (a, b) = (released(&mut subject), released(&mut control));
    assert_eq!(a.0.len(), 1, "the failure refreshes its target once");
    assert_eq!(a, b);
    let view = |s: &Session| {
        observed(s, &[])
            .split(" journal=")
            .next()
            .unwrap()
            .to_owned()
    };
    assert_eq!(view(&subject), view(&control));
    assert!(
        view(&subject).contains("false true"),
        "the send reports its failure"
    );
    let touch = ActionsId(2);
    subject.action(touch, &[]).unwrap();
    control.action(touch, &[]).unwrap();
    assert_eq!(released(&mut subject), released(&mut control));
}

#[test]
fn an_unopened_continuation_keeps_its_place_for_retry() {
    let p = contract::compile(
        "component App\n  state n = 0\n  mutation result as shape number queue then finish\n  action ask\n    send result = read()\n  action finish\n    n = n + 1\n  view\n    text n.toString()\n",
    ).unwrap();
    let mut s = boot(&p);
    s.action(ActionsId(0), &[]).unwrap();
    s.action(ActionsId(0), &[]).unwrap();
    let [first] = s.take_calls().try_into().ok().expect("one head");
    s.settle_answer(first.capability, Some(Value::Number(5.)))
        .unwrap();
    let due = s.due();
    assert_eq!(due, Some((0., crate::Due::Then(0))));
    s.core.limits().outcome_records = s.core.outcomes().len();
    assert!(matches!(
        s.run_due(),
        Err(ActionError::Core(CoreVerdict::ResourceExhausted))
    ));
    assert_eq!(s.due(), due);
    assert!(s.take_calls().is_empty());
    assert_eq!(s.queued(0), 1);
    s.core.limits().outcome_records = usize::MAX;
    s.run_due().unwrap();
    assert_eq!(s.slot(SlotsId(0)), Some(&Value::Number(1.)));
    assert_eq!(s.due(), Some((0., crate::Due::Queue(0))));
    s.run_due().unwrap();
    assert_eq!(s.take_calls().len(), 1);
    assert_eq!(s.due(), None);
}

/// Vary exactly which transaction can reserve its record. A spent reply cannot be
/// retried, while an unopened continuation and its waiting head still can.
#[test]
fn generated_reservation_cutoffs_leave_each_admitted_send_reachable() {
    let p = contract::compile(
        "component App\n  state n = 0\n  mutation result as shape number queue then finish\n  action ask\n    send result = read()\n  action finish\n    n = n + 1\n  view\n    text n.toString()\n",
    ).unwrap();
    for seed in 0..12 {
        let mut s = boot(&p);
        let count = 2 + seed % 4;
        for _ in 0..count {
            s.action(ActionsId(0), &[]).unwrap();
        }
        let first = s.take_calls().pop().unwrap().capability;
        let available = seed % 3;
        s.core.limits().outcome_records = s.core.outcomes().len() + available;
        let result = s.deliver_at(first, Some(Value::Number(5.)), Some(35.));
        if available == 0 {
            assert!(matches!(
                result,
                Err(ActionError::Core(CoreVerdict::ResourceExhausted))
            ));
            assert!(matches!(s.work_state(first), TicketState::Live));
            assert_eq!(s.now(), 0.);
        } else {
            let receipt = result.unwrap();
            assert!(matches!(
                receipt.refused,
                Some((_, ActionError::Core(CoreVerdict::ResourceExhausted)))
            ));
            assert_eq!(s.now(), 35.);
            assert!(matches!(s.work_state(first), TicketState::Consumed));
        }
        s.core.limits().outcome_records = usize::MAX;
        if available == 0 {
            s.deliver_at(first, Some(Value::Number(5.)), Some(35.))
                .unwrap();
        }
        for _ in 1..count {
            for _ in 0..2 {
                if s.due().is_some() {
                    s.run_due().unwrap();
                }
            }
            let [work] = s
                .take_calls()
                .try_into()
                .ok()
                .expect("exactly the next admitted send");
            s.deliver_at(work.capability, Some(Value::Number(5.)), None)
                .unwrap();
        }
        assert_eq!(s.slot(SlotsId(0)), Some(&Value::Number(count as f64)));
        assert_eq!(s.queued(0), 0);
        assert_eq!(s.due(), None);
    }
}

#[test]
fn arming_a_due_item_installs_without_allocating() {
    let plan = contract::compile(
        "component App\n  state n = 0\n  mutation result as shape number queue then done\n  action done\n    n = n + 1\n  action ask\n    send result = read()\n  view\n    button \"Ask\" press=ask\n",
    ).unwrap();
    let mut s = boot(&plan);
    let book = s.state.as_mut().unwrap().data.as_mut().unwrap();
    let allocated = super::work_tests::allocations(|| book.set_follow(0, true, 3.));
    assert_eq!(allocated, 0);
    assert_eq!(s.due(), Some((3., crate::Due::Then(0))));
}

#[test]
fn delivering_a_reply_does_not_run_future_work() {
    let p = contract::compile("component App\n  state n = 0\n  mutation a as shape number then done\n  mutation b as shape number\n  action ask\n    send b = other()\n  action done\n    n = n + 1\n  view\n    text n.toString()\n").unwrap();
    // Select the scheduler through an authored send to a row with a continuation.
    let mut links = crate::DYNAMIC;
    links.data = Some(crate::SOURCES);
    let mut s = boot_selected(&p, 7, Default::default(), "/", 0., links).unwrap();
    s.action(ActionsId(0), &[]).unwrap();
    let [work] = s.take_calls().try_into().ok().unwrap();
    s.state
        .as_mut()
        .unwrap()
        .data
        .as_mut()
        .unwrap()
        .set_follow(0, true, 20.);
    s.deliver_at(work.capability, Some(Value::Number(9.)), Some(10.))
        .unwrap();
    assert_eq!(s.due(), Some((20., crate::Due::Then(0))));
    assert_eq!(s.slot(SlotsId(0)), Some(&Value::Number(0.)));
}

fn recovery(mode: &str) -> Session {
    let source = format!(
        r#"component App:
  state log = ""
  action ask:
    send saved = store()
  action clear:
    saved = none
  action done:
    log = `${{log}}+`
  mutation saved as shape number {mode}
    on failed(e):
      log = `${{log}}${{e.message}}`
      saved = none
  view:
    text `${{log}} ${{failed(saved)}}`
"#
    );
    let p = contract::compile(&source).unwrap_or_else(|e| panic!("{e}"));
    boot(&Plan::decode(&p.encode()).unwrap())
}

fn ask(s: &mut Session) -> Capability {
    s.action(ActionsId(0), &[]).unwrap();
    s.take_calls().pop().unwrap().capability
}

fn failure(message: &str) -> exact_core_data::Answer {
    Err(exact_core_data::Failure::new("error", message, ""))
}

fn log(s: &Session, expected: &str) {
    assert_eq!(s.slot(SlotsId(0)), Some(&Value::str(expected)));
}

#[test]
fn accepted_failures_survive_immediate_retries() {
    for success in [true, false] {
        let mut s = recovery("then done");
        let first = ask(&mut s);
        s.deliver_answer_unlanded(first, failure("a"), None)
            .unwrap();
        let second = ask(&mut s);
        let reply = if success {
            Ok(Value::Number(2.))
        } else {
            failure("b")
        };
        s.deliver_answer_unlanded(second, reply, None).unwrap();
        s.run_due().unwrap();
        log(&s, "a");
        if success {
            assert_eq!(
                s.slot(s.plan.mutations[0].slot),
                Some(&Value::some(Value::Number(2.)))
            );
        } else {
            assert!(observed(&s, &[]).contains("a true"));
        }
        s.run_due().unwrap();
        log(&s, if success { "a+" } else { "ab" });
        assert!(observed(&s, &[]).contains(" false"));
        assert_eq!(s.due(), None);
    }
}

#[test]
fn accepted_failures_clear_only_their_own_send() {
    let mut s = recovery("then done");
    let first = ask(&mut s);
    s.deliver_answer_unlanded(first, failure("a"), None)
        .unwrap();
    let second = ask(&mut s);
    s.run_due().unwrap();
    log(&s, "a");
    assert!(matches!(s.work_state(second), TicketState::Live));
    s.settle_work(second, Some(Value::Number(5.))).unwrap();
    log(&s, "a+");
}

#[test]
fn accepted_failures_run_in_parallel_acceptance_order() {
    let mut s = recovery("parallel");
    let first = ask(&mut s);
    let second = ask(&mut s);
    for (cap, message) in [(second, "b"), (first, "a")] {
        s.deliver_answer_unlanded(cap, failure(message), None)
            .unwrap();
    }
    s.run_due().unwrap();
    log(&s, "b");
    s.run_due().unwrap();
    log(&s, "ba");
    assert!(s
        .deliver_answer_at(first, failure("duplicate"), None)
        .is_err());
    log(&s, "ba");
    assert_eq!(s.due(), None);
}

#[test]
fn accepted_failures_precede_the_next_queue_head() {
    let mut s = recovery("queue then done");
    let first = ask(&mut s);
    s.action(ActionsId(0), &[]).unwrap();
    assert!(s.take_calls().is_empty());
    s.deliver_answer_unlanded(first, failure("a"), None)
        .unwrap();
    s.core.limits().outcome_records = s.core.outcomes().len();
    assert!(matches!(
        s.run_due(),
        Err(ActionError::Core(CoreVerdict::ResourceExhausted))
    ));
    log(&s, "");
    s.core.limits().outcome_records = usize::MAX;
    s.run_due().unwrap();
    log(&s, "a");
    assert!(s.take_calls().is_empty());
    s.run_due().unwrap();
    let second = s.take_calls().pop().unwrap().capability;
    s.deliver_answer_at(second, failure("b"), None).unwrap();
    log(&s, "ab");
    assert_eq!(s.due(), None);
}

#[test]
fn accepted_failures_exclude_cancelled_and_superseded_sends() {
    let mut s = recovery("then done");
    let first = ask(&mut s);
    let second = ask(&mut s);
    s.action(ActionsId(1), &[]).unwrap();
    for cap in [first, second] {
        assert!(matches!(s.work_state(cap), TicketState::Cancelled));
        assert!(s.deliver_at(cap, None, None).is_err());
        assert!(s.deliver_at(cap, Some(Value::Number(1.)), None).is_err());
    }
    log(&s, "");
    assert_eq!(s.due(), None);
}

#[test]
fn accepted_failures_exclude_a_retired_owner() {
    let mut old = recovery("then done");
    let retired = ask(&mut old);
    let mut current = boot_selected(
        &old.plan,
        8,
        Constraints::new(20_480, 40_960),
        "/",
        0.,
        crate::DYNAMIC,
    )
    .unwrap();
    drop(old);
    let live = ask(&mut current);
    assert!(current
        .deliver_answer_at(retired, failure("old"), None)
        .is_err());
    assert!(current
        .deliver_at(retired, Some(Value::Number(1.)), None)
        .is_err());
    log(&current, "");
    assert_eq!(current.due(), None);
    current
        .deliver_answer_at(live, failure("current"), None)
        .unwrap();
    log(&current, "current");
}

#[test]
fn accepted_failures_keep_their_component_captures() {
    let p = contract::compile(
        r#"component App:
  view:
    column:
      Row(label="A")
      Row(label="B")
component Row:
  props:
    label: string
  state message = ""
  mutation saved as shape number
    on failed(e):
      message = label + e.message
  action save:
    send saved = store()
  view:
    button press=save testId=label:
      text message
"#,
    )
    .unwrap();
    let mut s = boot(&p);
    for name in ["B", "A"] {
        s.dispatch(s.target(name).unwrap(), EventKind::Press, None)
            .unwrap();
        let cap = s.take_calls().pop().unwrap().capability;
        s.deliver_answer_at(cap, failure(name), None).unwrap();
    }
    let view = observed(&s, &[]);
    assert!(view.contains("AA") && view.contains("BB"), "{view}");
}

#[test]
fn accepted_failures_of_synchronous_requests_wait_for_a_later_turn() {
    let p = contract::compile(
        r#"source store(q: string) -> number:
  url "https://door.example/save"
  header "X-Title" "{q}"

component App:
  state count = 0
  action ask:
    send saved = store("a\nb")
  mutation saved as shape number
    on failed(e):
      count = count + 1
  view:
    text count.toString()
"#,
    )
    .unwrap();
    let mut s = boot(&p);
    s.action(ActionsId(0), &[]).unwrap();
    assert!(s.take_http().is_empty());
    assert_eq!(s.slot(SlotsId(0)), Some(&Value::Number(0.)));
    s.run_due().unwrap();
    assert_eq!(s.slot(SlotsId(0)), Some(&Value::Number(1.)));
    assert_eq!(s.due(), None);
}

#[test]
fn installing_the_first_ticket_and_sample_allocates_nothing() {
    use exact_core_data::{Call, Question, Work, READS};
    let plan = contract::compile(
        "component App\n  resource a = read() as shape number\n  resource b = sample() as shape number\n  view\n    text a.toString()\n",
    ).unwrap();
    let mut book = READS(
        &plan,
        exact_core_eval::lower,
        None,
        vec![],
        &[],
        None,
        None,
        None,
    )
    .unwrap();
    let call = Question::Ask {
        args: Default::default(),
        work: Work::Call(Call {
            forced: false,
            target: "a".into(),
            source: "read".into(),
            args: Value::list(vec![]).to_bytes(),
        }),
    };
    let questions = [(0, call), (1, Question::Sample(Value::Number(1.)))].into();
    let prepared = exact_core::CoreSession::new(7)
        .turn(|turn| book.prepare(&plan, turn, questions, None, &|_| None))
        .unwrap();
    let count = super::work_tests::allocations(|| book.install(prepared, 0.));
    assert_eq!(book.take_calls().len(), 1);
    assert!(book.is_current(1));
    assert_eq!(count, 0);
}
