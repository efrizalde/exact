//! Retain the sent arguments, outstanding tickets and newest conclusion independently of the session.
//! Compute its text from scratch after each input, even when a refusal publishes nothing.
use super::*;
use exact_plan::{MutationMode, Value};
use std::collections::VecDeque;

#[path = "../../tests/support/action_queue.rs"]
mod fixture;
#[path = "actions/queues.rs"]
mod queues;

const SOURCE: &str = include_str!("../../../core-difftest/tests/fixtures/action.contract");

/// A refused press or an unopened reservation leaves even outstanding work unchanged.
fn action_image(host: &Host) -> Vec<String> {
    let state = image(host);
    #[cfg(debug_assertions)]
    let state = state
        .into_iter()
        .chain(host.engine.session.as_ref().and_then(|s| s.retained_work()))
        .collect();
    state
}

#[derive(Clone, Copy)]
enum Action {
    Ask,
    Bad,
    Clear,
    Reply(u8),
    Fail,
    Late,
}

fn compare(
    source: &str,
    seed: u64,
    len: usize,
    mode: MutationMode,
    follows: bool,
) -> Result<(), String> {
    let plan = fixture::compile(source);
    let mut host = Host::new(&plan);
    host.engine.open("/").map_err(|e| format!("{e:?}"))?;
    let mut rng = Rng(seed);
    let (mut count, mut prev, mut shown, mut failed) = (0, 0, -1, false);
    let mut live: Vec<(u64, Capability)> = vec![];
    let mut waiting = VecDeque::new();
    let mut concluded = 0;
    let mut late = None;
    let prefix = [
        Action::Ask,
        Action::Bad,
        Action::Ask,
        Action::Late,
        Action::Reply(7),
        Action::Ask,
        Action::Fail,
        Action::Clear,
    ];
    for i in 0..len {
        let action = prefix
            .get(i)
            .copied()
            .unwrap_or_else(|| match rng.below(8) {
                0 | 1 => Action::Ask,
                3 => Action::Bad,
                4 => Action::Clear,
                5 => Action::Fail,
                6 => Action::Late,
                _ => Action::Reply(rng.below(100) as u8),
            });
        let mut next = None;
        let mut cancel = None;
        let find = |host: &mut Host, name: &str| match host.engine.sync(Question::Find {
            test_id: name.into(),
        }) {
            Ok(Answered::Node(Some(id))) => id,
            other => panic!("{name}: {other:?}"),
        };
        match action {
            Action::Ask | Action::Bad | Action::Clear => {
                let (id, expected) = match action {
                    Action::Ask => ("ask", Verdict::Accepted),
                    Action::Clear => ("clear", Verdict::Accepted),
                    _ => ("bad", Verdict::CommitRefused),
                };
                let node = find(&mut host, id);
                let saved = matches!(action, Action::Bad).then(|| action_image(&host));
                let before = host.engine.log.turns.len();
                assert_eq!(host.engine.post(Event::Press { node }), Verdict::Queued);
                if host.engine.run() != expected {
                    return Err(format!("step {i} {id}: verdict"));
                }
                if let Some(saved) = saved {
                    if let Some(difference) = differ(&saved, &action_image(&host)) {
                        return Err(format!("step {i} {id}: refusal left {difference}"));
                    }
                    let cause = host.engine.action_refusal(before as u64);
                    if !cause.is_some_and(|cause| {
                        matches!(&cause.error,
                        exact_core_plan::ActionError::NonFiniteValue { name } if name == "count")
                            && cause
                                .action
                                .is_some_and(|id| plan.str(plan.action(id).name) == "bad")
                    }) {
                        return Err(format!("step {i} {id}: refusal reason"));
                    }
                } else {
                    if mode == MutationMode::Newest {
                        if let Some((_, old)) = live.pop() {
                            cancel = Some(CoreEngine::<true, true>::info(&old).ticket);
                            late = Some((old, Verdict::Cancelled));
                        }
                    }
                    if let Action::Ask = action {
                        let send = (
                            count as u64 + 1,
                            Value::list(vec![
                                Value::Number(f64::from(count)),
                                Value::Number(f64::from(prev)),
                            ]),
                        );
                        if mode == MutationMode::Queue && !live.is_empty() {
                            waiting.push_back(send);
                        } else {
                            next = Some(send);
                            failed = false;
                        }
                        prev = count;
                        count += 1;
                    } else {
                        shown = -1;
                        failed = false;
                    }
                }
            }
            Action::Reply(_) | Action::Fail => {
                if !live.is_empty() {
                    let position = rng.below(live.len());
                    let (seq, cap) = live.remove(position);
                    let current = mode != MutationMode::Parallel || seq >= concluded;
                    if current {
                        concluded = seq;
                    }
                    let reply = if let Action::Reply(n) = action {
                        if current {
                            shown = i32::from(n);
                            failed = false;
                        }
                        if follows {
                            prev = shown;
                        }
                        Reply::Called(Ok(Value::Number(f64::from(n)).to_bytes()))
                    } else {
                        if current {
                            failed = true;
                        }
                        Reply::Called(Err(CallFailure::new(
                            CallFailureKind::Unavailable,
                            "offline",
                        )))
                    };
                    if host.engine.deliver(&cap, reply) != Verdict::Accepted {
                        return Err(format!("step {i}: reply verdict"));
                    }
                    late = Some((cap, Verdict::Consumed));
                    next = waiting.pop_front();
                    if next.is_some() {
                        failed = false;
                    }
                }
            }
            Action::Late => {
                if let Some((cap, expected)) = &late {
                    if host
                        .engine
                        .deliver(cap, Reply::Called(Ok(Value::Number(99.).to_bytes())))
                        != *expected
                    {
                        return Err(format!("step {i}: spent ticket"));
                    }
                }
            }
        }
        let mut calls = host.engine.take_calls();
        if calls.len() != usize::from(next.is_some())
            || host.engine.take_cancelled() != cancel.into_iter().collect::<Vec<_>>()
        {
            return Err(format!("step {i}: released or cancelled work"));
        }
        if let Some((seq, args)) = next {
            let call = calls.pop().unwrap();
            if call.target != "answer" || call.source != "lookup" || call.args != args.to_bytes() {
                return Err(format!("step {i}: call arguments"));
            }
            live.push((seq, call.capability));
        }
        settle(&mut host)?;
        let expected = format!("{count} {prev} {shown} {} {failed}", !live.is_empty());
        let node = find(&mut host, "state");
        let observed = host.engine.sync(Question::Text { node });
        if observed != Ok(Answered::Texts(vec![expected.clone()])) {
            return Err(format!("step {i}: text {observed:?}, expected {expected}"));
        }
        let snapshot = SOURCE.replace(
            "`${count} ${previous} ${shown} ${pending(answer)} ${failed(answer)}`",
            &format!("\"{expected}\""),
        );
        let cold_plan = contract::compile(&snapshot).unwrap();
        let cold = crate::kept_tests::booted(&cold_plan);
        if let Some(delta) =
            first_difference(&normal(&host.scene.tables()), &normal(&cold.scene.tables()))
        {
            return Err(format!("step {i}: applied scene {delta}"));
        }
        let session = host.engine.session.as_ref().unwrap();
        let answer = if shown == -1 {
            Value::NONE
        } else {
            Value::some(Value::Number(f64::from(shown)))
        };
        let expected_slots = [
            ("count", Value::Number(f64::from(count))),
            ("previous", Value::Number(f64::from(prev))),
            ("answer", answer),
        ];
        for (name, value) in expected_slots {
            let at = plan
                .slots
                .iter()
                .position(|row| plan.str(row.name) == name)
                .unwrap();
            if session.slot(exact_plan::SlotsId(at as u32)) != Some(&value) {
                return Err(format!("step {i}: slot {name}"));
            }
        }
    }
    Ok(())
}

pub(super) fn campaign(base: u64, sequences: u64, len: usize) {
    let mut gaps = queues::campaign(base, sequences);
    for (mode, modifier, follows) in [
        (MutationMode::Newest, "", false),
        (MutationMode::Queue, " queue", false),
        (MutationMode::Parallel, " parallel", false),
        (MutationMode::Newest, "", true),
        (MutationMode::Queue, " queue", true),
        (MutationMode::Parallel, " parallel", true),
    ] {
        let mut source = SOURCE.replace("as shape number", &format!("as shape number{modifier}"));
        if follows {
            source = source
                .replace(
                    &format!("as shape number{modifier}"),
                    &format!("as shape number{modifier} then finish"),
                )
                .replace(
                    "  action ask",
                    "  action finish\n    previous = shown\n  action ask",
                );
        }
        for seed in base..base + sequences {
            if let Err(e) = compare(&source, seed, len, mode, follows) {
                gaps.push(format!(
                    "action seed {seed}, {modifier}, continuation {follows}: {e}"
                ));
            }
        }
    }
    assert!(gaps.is_empty(), "{}", gaps.join("\n"));
    println!(
        "FUZZ action sequences {} steps {}",
        sequences * 6,
        sequences as usize * 6 * len
    );
}

#[test]
fn seeded_action_turns_disagree_with_the_snapshot_oracle() {
    compare(SOURCE, 1, 16, MutationMode::Newest, false).unwrap();
    for (old, new, why) in [
        ("previous = was", "previous = was + 1", "text"),
        (
            "lookup(was, prior)",
            "lookup(was + 1, prior)",
            "call arguments",
        ),
        ("1 / divisor", "1", "verdict"),
        ("answer = none", "answer = some(10)", "text"),
    ] {
        assert!(SOURCE.contains(old));
        let error = compare(
            &SOURCE.replace(old, new),
            1,
            16,
            MutationMode::Newest,
            false,
        )
        .unwrap_err();
        assert!(error.contains(why), "{old}: {error}");
    }
    for (authored, model) in [
        (" parallel", MutationMode::Queue),
        ("", MutationMode::Parallel),
    ] {
        let source = SOURCE.replace("as shape number", &format!("as shape number{authored}"));
        let error = compare(&source, 1, 16, model, false).unwrap_err();
        assert!(error.contains("released or cancelled work"), "{error}");
    }
    let missing = compare(SOURCE, 1, 16, MutationMode::Newest, true).unwrap_err();
    assert!(missing.contains("text"), "{missing}");
}
