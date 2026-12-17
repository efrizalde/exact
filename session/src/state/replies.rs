//! Authorize, deliver and report a reply from its own turn.
use super::*;

impl<E: Carries + crate::Resolved + crate::Provenance> State<E> {
    pub(super) fn answer_report(
        &mut self,
        capability: CapabilityInfo,
        reply: Reply,
    ) -> api::DeliveryReport {
        let turn = self.turns();
        let ticket = capability.ticket;
        let verdict = self.answer(capability, reply);
        let refusal = if matches!(verdict, Verdict::CommitRefused | Verdict::ReplyRefused) {
            self.engine
                .turns(turn)
                .into_iter()
                .find(|turn| turn.cause == Cause::Deliver(ticket))
                .and_then(|turn| self.engine.detail(turn.index))
                .and_then(|detail| detail.refusal)
        } else {
            None
        };
        api::DeliveryReport { verdict, refusal }
    }

    pub(super) fn answer(&mut self, capability: CapabilityInfo, reply: Reply) -> Verdict {
        match self.authorize(&capability) {
            Ok(held) => self.land(capability.ticket, held.clone(), reply),
            Err(verdict) => {
                if verdict == Verdict::OwnerGone && capability.owner == 0 {
                    self.offer_current(&capability);
                }
                verdict
            }
        }
    }

    pub(super) fn land(&mut self, ticket: Ticket, held: E::Capability, reply: Reply) -> Verdict {
        let mut saved = None;
        let landed = self
            .engine
            .deliver_recorded(&held, reply, |reply| saved = Some(reply.clone()));
        match landed {
            Err(refused) => {
                if self.engine.next_turn_index() > self.turns() {
                    self.absorb(None);
                }
                refused
            }
            Ok(verdict) => {
                self.books.outstanding.remove(&ticket);
                self.absorb(Some((
                    ticket,
                    saved.expect("admitted reply has no journal record"),
                )));
                self.record_test_failure(ticket, verdict);
                verdict
            }
        }
    }

    pub fn enable_test_work(&mut self, watch_failures: bool) {
        self.pending_failures = watch_failures.then(|| Ok(Vec::new()));
        self.test_work = Some(std::mem::take(&mut self.work));
    }

    pub fn take_test_work(&mut self) -> Vec<Seen> {
        std::mem::take(self.test_work.as_mut().expect("test session"))
    }

    pub fn release_test_work(&mut self, work: Seen) {
        self.work.push(work);
    }

    pub fn test_live(&self, ticket: Ticket) -> bool {
        self.books.outstanding.contains(&ticket)
    }

    /// A second delivery can clear this failure before the driver reads the next step.
    fn record_test_failure(&mut self, ticket: Ticket, verdict: Verdict) {
        let Some(Ok(events)) = &mut self.pending_failures else {
            return;
        };
        if !matches!(verdict, Verdict::Accepted | Verdict::ReplyRefused) {
            return;
        }
        match self.engine.test_failure(&self.books.held[&ticket].1) {
            Ok(Some(failure)) => events.push(failure),
            Ok(None) => {}
            Err(why) => self.pending_failures = Some(Err(why)),
        }
    }

    pub(super) fn test_failures(&mut self) -> Result<Vec<api::TestFailure>, String> {
        match &mut self.pending_failures {
            Some(Ok(events)) => Ok(std::mem::take(events)),
            Some(Err(why)) => Err(why.clone()),
            None => Err("reading failures requires an authored failure assertion".into()),
        }
    }

    pub fn test_delivery(&mut self, ticket: Ticket, reply: Reply) -> Result<Seen, String> {
        let work = self.books.held[&ticket].1.clone();
        let answer = self
            .handle(Op::Answer {
                capability: work.capability.clone(),
                reply,
            })
            .map_err(|refusal| refusal.message)?;
        match answer {
            Answer::Verdict(verdict) if verdict.delivered() => Ok(work),
            other => Err(format!("the door refused the test failure: {other:?}")),
        }
    }
}
