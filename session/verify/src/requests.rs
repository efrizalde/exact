//! In the failure world, one live HTTP release receives a failure at the end of its turn.
use crate::api::{Claim, Evidence, Fact};
use crate::failure_replay::Candidate;
use crate::world::{Released, World};
use crate::{facts, walk, Seed};
use exact_engine_api::{CallFailureKind, Cause, Engine, FailureKind, Ticket, Turn, Verdict, Work};
use exact_session::test_driver::{Failure, TestApp};
use exact_session::{Carries, Provenance, Resolved};
use std::panic::{catch_unwind, AssertUnwindSafe};

pub use crate::failure_view::{failure_read, Target};

const FAILURES: [FailureKind; 5] = [
    FailureKind::Network,
    FailureKind::Timeout,
    FailureKind::Refused,
    FailureKind::Status,
    FailureKind::Decode,
];

pub(crate) fn refused_after_delivery(turn: &Turn, ticket: Ticket) -> bool {
    turn.verdict != Verdict::Accepted
        && !(matches!(turn.cause, Cause::Deliver(delivered) if delivered == ticket)
            && turn.verdict.delivered())
}

/// A refused turn other than a reply the door spent. A spent reply settled its request as
/// failed, which is part of a session's history whichever request a witness is about.
pub(crate) fn refused_unspent(turn: &Turn) -> bool {
    turn.verdict != Verdict::Accepted
        && !(matches!(turn.cause, Cause::Deliver(_)) && turn.verdict.delivered())
}

#[derive(Default)]
pub struct Checks {
    requests: u64,
    outcomes: u64,
    cancelled: u64,
    candidates: Vec<Candidate>,
    seed: Option<Seed>,
    gap: Option<String>,
    app: crate::call_failures::Checks,
    #[cfg(test)]
    forks: u64,
    #[cfg(test)]
    replayed_inputs: u64,
    #[cfg(test)]
    extra_witness: bool,
}

impl Checks {
    pub fn check<E, M>(
        &mut self,
        seen: &walk::Seen,
        released: &Released<E::Capability>,
        make: &M,
        world: &mut World,
        ctx: &walk::Context<'_>,
        seed: Option<Seed>,
    ) where
        E: Engine + Carries + Resolved + Provenance + walk::Inspect,
        M: Fn() -> Result<E, String>,
    {
        #[cfg(test)]
        {
            self.extra_witness = seed == Some(Seed::RequestExtraWitness);
        }
        self.seed = seed;
        self.app.check(seen, &released.calls, make, world, ctx, seed);
        for ticket in &released.latest {
            let Some(request) = released.pending.get(ticket) else {
                self.cancelled += 1;
                continue;
            };
            self.requests += 1;
            let Some(target) = Target::of(ctx.plan, &request.target) else {
                self.gap.get_or_insert_with(|| {
                    format!("release for {} has no declared failure target", request.target)
                });
                continue;
            };
            let failures = FAILURES.into_iter();
            #[cfg(test)]
            let failures = failures
                .chain((seed == Some(Seed::RequestExtraFailure)).then_some(FailureKind::Network));
            for kind in failures {
                let name = format!(
                    "HTTP {kind:?} for ticket {ticket} after {}",
                    facts::joined(&seen.path)
                );
                let mut run = || -> Result<Option<(Target, u64)>, String> {
                    let mut fork = make()?;
                    #[cfg(test)]
                    {
                        self.forks += 1;
                        self.replayed_inputs += seen.path.len() as u64;
                    }
                    let mut replayed = walk::drive(&mut fork, world, &seen.path)??;
                    let work =
                        replayed.pending.remove(ticket).ok_or("the HTTP release did not replay")?;
                    if !same_work(request, &work) {
                        return Err("the replay released a different request".into());
                    }
                    let target = target.at_release(&fork, &work.target);
                    let before = fork.turns(0).len() as u64;
                    let verdict =
                        fork.deliver(&work.capability, Failure::Fetch(kind).reply(&work.url));
                    replayed.latest.clear();
                    world.settle(&mut fork, &mut replayed)?;
                    if !verdict.delivered()
                        || fork.turns(before).iter().any(|t| refused_after_delivery(t, *ticket))
                    {
                        return Err(format!(
                            "failure delivery or a consequent turn was refused ({verdict:?})"
                        ));
                    }
                    self.outcomes += 1;
                    if seed == Some(Seed::RequestSkipsPresentation)
                        || fork.failure_read(target, ctx.schema)?
                    {
                        return Ok(None);
                    }
                    let key = walk::observe(&mut fork, replayed.key(), ctx)?.key;
                    Ok(Some((target, key)))
                };
                let settled = if let Some(why) = ctx.journal.panicked(&name) {
                    Err(format!("the engine panicked ({why})"))
                } else {
                    ctx.journal.fork(&name);
                    let result = catch_unwind(AssertUnwindSafe(&mut run));
                    ctx.journal.done();
                    result.unwrap_or_else(|_| Err("the engine panicked".into()))
                };
                match settled {
                    Ok(Some((failed, key))) => {
                        let Work {
                            capability,
                            target,
                            method,
                            url,
                            headers,
                            body,
                            forced,
                            cacheable,
                        } = request.clone();
                        let work = Work {
                            capability: E::info(&capability),
                            target,
                            method,
                            url,
                            headers,
                            body,
                            forced,
                            cacheable,
                        };
                        self.candidates.push(Candidate {
                            target: failed,
                            path: seen.path.clone(),
                            base: seen.observed.key,
                            key,
                            kind: Failure::Fetch(kind),
                            work,
                        });
                    }
                    Err(why) if self.gap.is_none() => self.gap = Some(format!("{name}: {why}")),
                    _ => {}
                }
            }
        }
    }

    pub fn claim(
        &self,
        walk: &walk::Walk,
        replay: facts::Replay<'_>,
        app: TestApp<'_>,
        ctx: &walk::Context<'_>,
        calls: bool,
    ) -> Claim {
        let mut walked = walk.walked.clone();
        walked.varied.push("each live HTTP capability receives one Network, Timeout, Refused, Status or Decode failure in a separate fork".into());
        walked.fixed.retain(|x| !x.starts_with("HTTP answers"));
        walked.fixed.push("one failure per path; every other HTTP reply is withheld; inspect the settled scene before more input; a release already cancelled at the turn boundary gets no failure".into());
        let mut coverage = format!("{} failure outcomes delivered for {} live HTTP releases; {} already cancelled at their release boundary", self.outcomes, self.requests, self.cancelled);
        if calls {
            walked.varied.push("each live app call receives one UnknownSource, BadArguments or Unavailable failure in a separate fork".into());
            walked.fixed.push("cached carrier answers before the chosen app-call release batch; all other app-call answers withheld from that batch onward".into());
            coverage += &format!("; {} app-call failure outcomes delivered for {} live app-call releases; {} already cancelled at their release boundary", self.app.outcomes, self.app.releases, self.app.cancelled);
        }
        let evidence = Evidence::of(walked);
        let mut obligations = vec![];
        if !walk.scene_limits.is_empty() {
            obligations.push("a scene that can offer inputs from every reached state".into());
        }
        let candidates = self.candidates.iter().chain(&self.app.candidates);
        #[cfg(test)]
        let candidates = candidates
            .flat_map(|failure| std::iter::repeat_n(failure, 1 + usize::from(self.extra_witness)));
        let limits: Vec<_> = self
            .gap
            .iter()
            .chain(&self.app.gap)
            .map(|why| format!("unread outcome in a failure probe: {why}"))
            .collect();
        let mut replay_gaps = std::collections::BTreeSet::new();
        for failure in candidates {
            let written = match (self.seed, failure.kind) {
                (Some(Seed::RequestWrongFailureWord), Failure::Fetch(FailureKind::Network)) => {
                    Failure::Fetch(FailureKind::Timeout)
                }
                (Some(Seed::RequestWrongFailureWord), Failure::Fetch(_)) => {
                    Failure::Fetch(FailureKind::Network)
                }
                (
                    Some(Seed::RequestWrongFailureWord),
                    Failure::Call(CallFailureKind::Unavailable),
                ) => Failure::Call(CallFailureKind::BadArguments),
                (Some(Seed::RequestWrongFailureWord), Failure::Call(_)) => {
                    Failure::Call(CallFailureKind::Unavailable)
                }
                _ => failure.kind,
            };
            let detail = format!(
                "{}; its settled scene had no active failure presentation; {coverage}",
                failure.detail()
            );
            match failure.reproduce(replay, app, ctx, written) {
                Ok(test) => return Claim::refuted(Fact::Requests, evidence, test, detail, limits),
                Err(why) => {
                    replay_gaps.insert(why);
                    if self.seed == Some(Seed::RequestStopsAtFirstFailure) {
                        break;
                    }
                }
            }
        }
        if !replay_gaps.is_empty() {
            let reasons = replay_gaps.into_iter().collect::<Vec<_>>().join("; ");
            obligations.push(format!("a replayable failure-presentation test ({reasons})"));
            coverage
                .push_str("; no active failure presentation for at least one delivered outcome");
        }
        for why in self.gap.iter().chain(&self.app.gap) {
            obligations
                .push(format!("a settled failure presentation the session can inspect ({why})"));
        }
        if !obligations.is_empty() {
            return Claim::unknown(Fact::Requests, obligations.join("; "), coverage)
                .assuming(&limits);
        }
        Claim::held(Fact::Requests, evidence, coverage, vec![])
    }
}

pub(crate) fn same_work<A, B>(a: &Work<A>, b: &Work<B>) -> bool {
    a.url == b.url
        && a.method == b.method
        && a.target == b.target
        && a.headers == b.headers
        && a.body == b.body
        && a.forced == b.forced
}

#[cfg(test)]
#[path = "requests_tests.rs"]
mod tests;
