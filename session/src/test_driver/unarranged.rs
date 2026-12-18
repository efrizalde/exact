//! Observed send refusals and unexpected failures have independent readers.
use super::call;
use crate::api::{Answer, Commit, Op, Range, TestFailure};
use crate::client::Client;
use crate::test_faults::{Faults, Hit};
use exact_engine_api::Reply;

#[derive(Default)]
pub(super) struct Unarranged {
    checkpoint: Option<String>,
    last_refusal: Option<u64>,
    first_hit: usize,
    arrived: Vec<String>,
    pub(super) refused: std::collections::BTreeSet<String>,
}

impl Unarranged {
    /// Turn and ticket numbers start over. Unreported failures belong to the whole test.
    pub(super) fn reload(&mut self, first_hit: usize) {
        self.checkpoint = None;
        self.last_refusal = None;
        self.first_hit = first_hit;
    }

    pub(super) fn observe(&mut self, client: &Client, faults: &Faults) -> Result<(), String> {
        let Answer::TestFailures(failed) = call(client, Op::TestFailures)? else {
            return Err("the session did not return its failures".into());
        };
        for failure in failed? {
            if !arranged(&faults.lock().hits[self.first_hit..], &failure) {
                let kind = if failure.send { "send" } else { "resource" };
                let (target, message) = (&failure.target, &failure.message);
                self.arrived
                    .push(format!("{kind} {target} failed: {message}"));
            }
            // A supplied error is expected, but still proves the send failed.
            if failure.send {
                self.refused.insert(failure.target);
            }
        }

        let since = Range::Since(self.checkpoint.clone());
        let Answer::Record(record) = call(client, Op::Record(since))? else {
            return Err("the session did not return the test record".into());
        };
        for turn in record {
            self.checkpoint = Some(turn.checkpoint);
            let refusal = matches!(
                turn.commit,
                Commit::Refused { .. } | Commit::ReplyRefused { .. }
            );
            // Refused inputs can share a checkpoint, so the range can repeat a turn.
            if refusal && self.last_refusal.is_none_or(|seen| turn.turn > seen) {
                self.last_refusal = Some(turn.turn);
                let (index, input, commit) = (turn.turn, &turn.input, &turn.commit);
                self.arrived
                    .push(format!("turn {index} (`{input}`): {commit}"));
            }
        }
        Ok(())
    }

    pub(super) fn report(&mut self, assertions: &mut Vec<String>) {
        for failure in self.arrived.drain(..) {
            assertions.push(format!("expected no failures, but {failure}"));
        }
    }
}

/// A successful response that the app could not decode still counts as an app failure.
fn arranged(hits: &[Hit], failure: &TestFailure) -> bool {
    let own = hits
        .iter()
        .find(|hit| hit.work.capability.ticket == failure.ticket);
    match own.map(|hit| &hit.reply) {
        Some(Reply::Failed { .. } | Reply::Called(Err(_))) => true,
        Some(Reply::Response { status, .. }) => !(200..300).contains(status),
        _ => false,
    }
}
