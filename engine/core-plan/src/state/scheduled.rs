//! Current-time mutation continuations and waiting heads are selected by a send that needs them.
use super::data::Delivered;
use super::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::vocab::no_std_prelude::*;
use exact_core_data::{Capability, Due};

fn book<const DATA: bool, const SELECT: u32>(
    session: &mut Session<DATA, SELECT>,
) -> &mut dyn exact_core_data::Book {
    session
        .state
        .as_mut()
        .unwrap()
        .data
        .as_deref_mut()
        .expect("armed mutation")
}

#[inline(never)]
pub(super) fn step<const DATA: bool, const SELECT: u32>(
    session: &mut Session<DATA, SELECT>,
    at: f64,
    due: Due,
) -> Result<Vec<SlotsId>, ActionError> {
    match due {
        Due::Then(index) | Due::Completion(index, _) => {
            let id = due.action(&session.plan).expect("armed continuation");
            let now = session.now_ms;
            let data = book(session);
            let arg = match due {
                Due::Completion(..) => data.next_failure(index).cloned(),
                _ => None,
            };
            data.set_follow(index, false, now);
            let result = session.invoke(id, arg.as_slice(), Context::default(), |_, _| Ok(()));
            if matches!(
                result,
                Err(ActionError::Core(
                    CoreVerdict::ResourceExhausted | CoreVerdict::Door(_)
                ))
            ) {
                book(session).set_follow(index, true, at);
            } else if matches!(due, Due::Completion(..)) {
                let now = session.now_ms;
                book(session).finish_follow(index, now);
            }
            result
        }
        crate::Due::Queue(index) => session.settle(
            &Context::default(),
            |_, _| {
                Ok(ActionIntents {
                    head: Some(index),
                    ..Default::default()
                })
            },
            |_, _| Ok(()),
        ),
        crate::Due::Timer(index) => timers::step(session, index, false, at),
        crate::Due::Poll(_) => Ok(Vec::new()),
        crate::Due::LiveTime => session.tick_live_times(),
    }
}

#[inline(never)]
pub(super) fn deliver<const SELECT: u32>(
    session: &mut Session<true, SELECT>,
    cap: Capability,
    value: exact_core_data::Answer,
    now: Option<f64>,
) -> Result<Delivered, ActionError> {
    let old = session.work_target(cap).and_then(|target| {
        let crate::WorkTarget::Mutation { index, .. } = target else {
            return None;
        };
        let row = &session.plan.mutations[index];
        (row.then.is_some() || session.due().is_some())
            .then(|| (row.slot, session.slot(row.slot).cloned()))
    });
    let mut receipt = session.sampled(now, ActionError::MissingRouter, |s| {
        s.settle_reply(cap, value, |_, _| Ok(()))
    })?;
    let mut before: BTreeMap<_, _> = old.into_iter().collect();
    let writes = &mut receipt.writes;
    session.visit_due(session.now(), |session, _, due| {
        if !due.is_mutation() {
            return false;
        }
        let action = due.action(&session.plan);
        if let Some(id) = action {
            for i in session.plan.action(id).writes.iter() {
                let slot = session.plan.write(i).slot;
                before
                    .entry(slot)
                    .or_insert_with(|| session.slot(slot).cloned());
            }
        }
        match session.run_due() {
            Ok(more) if !more.is_empty() => {
                writes.extend(more);
                writes.sort_unstable();
                writes.dedup();
            }
            Ok(_) => (),
            Err(error) => {
                receipt.refused.get_or_insert((action, error));
                return false;
            }
        }
        true
    });
    writes.retain(|&id| {
        before
            .get(&id)
            .is_none_or(|old| session.slot(id) != old.as_ref())
    });
    Ok(receipt)
}
