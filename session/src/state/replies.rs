//! Authorize, deliver and report a reply from its own turn.
use super::*;
use crate::test_faults::{Faults, Hit, Release, Table};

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

    pub fn enable_test_work(&mut self, table: &Table) {
        self.deferred = table.before_data.then(Vec::new);
        self.pending_failures = table.watch_failures.then(|| Ok(Vec::new()));
        self.test_work = Some(std::mem::take(&mut self.work));
    }

    /// Observe each release once, independently of when its reply lands.
    pub fn serve_fetches(&mut self, faults: &Faults) -> bool {
        let mut served = false;
        for work in std::mem::take(self.test_work.as_mut().expect("test session")) {
            let mut table = faults.lock();
            let ticket = work.capability.ticket;
            if self.test_live(ticket) {
                served |= table.deliver(Release::Fetch(&work), |reply| {
                    self.test_delivery(ticket, reply)
                });
            } else {
                table.cancelled(&work);
            }
            self.work.push(work);
        }
        served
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

    pub fn release_data(&mut self, until: &Until, faults: &Faults) {
        match until {
            Until::TestData => {}
            Until::TestState { .. } if self.deferred.is_some() && self.holds(until).is_err() => {}
            _ => return,
        }
        for (capability, reply) in self.deferred.take().unwrap_or_default() {
            let ticket = capability.ticket;
            if self.books.is_call(&ticket) {
                self.called(capability.generation, ticket, reply);
            } else if self.test_live(ticket) {
                let mut table = faults.lock();
                match self.inject(capability, reply.clone()) {
                    Ok(work) => table.hits.push(Hit { work, reply }),
                    Err(why) => table.errors.push(why),
                }
            }
        }
    }

    pub fn test_delivery(&mut self, ticket: Ticket, reply: Reply) -> Result<Option<Seen>, String> {
        let capability = self.books.held[&ticket].1.capability.clone();
        // Explicit faults apply at release, even when the test holds ordinary replies.
        if let (Some(pending), Reply::Response { .. }) = (&mut self.deferred, &reply) {
            pending.push((capability, reply));
            return Ok(None);
        }
        self.inject(capability, reply).map(Some)
    }

    fn inject(&mut self, capability: CapabilityInfo, reply: Reply) -> Result<Seen, String> {
        let ticket = capability.ticket;
        let verdict = self.answer(capability, reply);
        if verdict.delivered() {
            Ok(self.books.held[&ticket].1.clone())
        } else {
            Err(format!("the door refused the test reply: {verdict:?}"))
        }
    }
}
