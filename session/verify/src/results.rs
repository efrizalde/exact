//! Exercise the one-shot door with late, duplicate, and newer-first HTTP replies (LLP 1172.000 E19).
use crate::api::{Claim, Evidence, Fact, Walked};
use crate::world::{Released, World};
use crate::{facts, replay, walk, Options, Seed};
use exact_engine_api::{Engine, Event, FailureKind, Reply, Verdict, Work};
use exact_plan::{Plan, TypeKind, TypesId};
use exact_session::api::{Answer, Op};
use exact_session::test_driver::TestApp;
use exact_session::{Carries, Provenance, Resolved};
use serde_json::Value;
use std::collections::BTreeMap;
use std::panic::{catch_unwind, AssertUnwindSafe};
#[cfg(test)]
use std::path::Path;

#[derive(Default)]
pub struct Checks {
    late: u64,
    duplicates: u64,
    pairs: u64,
    retired: u64,
    gaps: Option<String>,
    violation: Option<String>,
    root: BTreeMap<(u64, String), (String, String)>,
    restart: Option<Restart>,
    pub(crate) app: crate::call_ordering::Checks,
    #[cfg(test)]
    forks: u64,
    #[cfg(test)]
    arrivals: u64,
}

struct Restart {
    older: String,
    newer: String,
    ticket: u64,
    target: String,
}

pub(crate) enum Fault {
    Gap(String),
    Landed(String),
}

impl From<String> for Fault {
    fn from(value: String) -> Self {
        Self::Gap(value)
    }
}

pub(crate) fn retired_verdict(verdict: Verdict) -> bool {
    matches!(
        verdict,
        Verdict::Cancelled
            | Verdict::Consumed
            | Verdict::UnknownCapability
            | Verdict::WrongSession
            | Verdict::StaleGeneration
    )
}

impl Checks {
    pub fn check<E, M>(
        &mut self,
        seen: &walk::Seen,
        work: &Released<E::Capability>,
        make: &M,
        world: &mut World,
        ctx: &walk::Context<'_>,
        options: &Options,
    ) where
        E: Engine + Carries + Resolved + Provenance + walk::Inspect,
        M: Fn() -> Result<E, String>,
    {
        self.app.check(seen, &work.calls, make, world, ctx, options);
        for &ticket in &work.latest {
            let Some(newer) = work.get(ticket) else {
                continue;
            };
            if seen.path.len() == 1 && self.restart.is_none() && work.pending.contains_key(&ticket)
            {
                let root = self
                    .root
                    .entry((ticket, newer.target.clone()))
                    .or_insert_with(|| (seen.observed.url.clone(), newer.url.clone()));
                if root.0 != seen.observed.url && root.1 != newer.url {
                    self.restart = Some(Restart {
                        older: root.0.clone(),
                        newer: seen.observed.url.clone(),
                        ticket,
                        target: newer.target.clone(),
                    });
                }
            }
            let name =
                format!("single result for ticket {ticket} after {}", facts::joined(&seen.path));
            let mut run = || -> Result<(), Fault> {
                let mut engine = make()?;
                #[cfg(test)]
                {
                    self.forks += 1;
                }
                let mut released = walk::drive(&mut engine, world, &seen.path)??;
                if seen.path.len() <= options.depth as usize {
                    let tick = Event::Clock { by_ms: Some(0.) };
                    if walk::post(&mut engine, tick) == Verdict::Accepted {
                        self.late += 1;
                    }
                    world.settle(&mut engine, &mut released)?;
                }
                let older = work.earlier.get(&ticket).copied();
                self.arrive(
                    &mut engine,
                    world,
                    &mut released,
                    ticket,
                    (None, packet(ctx.plan, newer, false)),
                    ctx,
                )?;
                let redirect = if options.seed == Some(Seed::ResultRedirectsDuplicate) {
                    released.pending.keys().next().copied()
                } else {
                    None
                };
                self.duplicates += 1;
                self.arrive(
                    &mut engine,
                    world,
                    &mut released,
                    ticket,
                    (redirect, packet(ctx.plan, newer, false)),
                    ctx,
                )?;
                #[cfg(test)]
                if options.seed == Some(Seed::ResultExtraArrival) {
                    self.arrive(
                        &mut engine,
                        world,
                        &mut released,
                        ticket,
                        (None, packet(ctx.plan, newer, false)),
                        ctx,
                    )?;
                }
                if let Some(older) = older {
                    if let Some(request) = work.get(older) {
                        self.pairs += 1;
                        self.arrive(
                            &mut engine,
                            world,
                            &mut released,
                            older,
                            (None, packet(ctx.plan, request, true)),
                            ctx,
                        )?;
                    }
                }
                Ok(())
            };
            let result = if let Some(why) = ctx.journal.panicked(&name) {
                Err(Fault::Gap(format!("the engine panicked ({why})")))
            } else {
                ctx.journal.fork(&name);
                let result = catch_unwind(AssertUnwindSafe(&mut run));
                ctx.journal.done();
                result.unwrap_or_else(|_| Err(Fault::Gap("the engine panicked".into())))
            };
            match result {
                Err(Fault::Gap(why)) if self.gaps.is_none() => {
                    self.gaps = Some(format!("{name}: {why}"))
                }
                Err(Fault::Landed(why)) if self.violation.is_none() => {
                    self.violation = Some(format!("{name}: {why}"))
                }
                _ => {}
            }
        }
    }

    fn arrive<E>(
        &mut self,
        engine: &mut E,
        world: &mut World,
        work: &mut Released<E::Capability>,
        ticket: u64,
        (redirect, packet): (Option<u64>, Reply),
        ctx: &walk::Context<'_>,
    ) -> Result<(), Fault>
    where
        E: Engine + Carries + Provenance + Resolved + walk::Inspect,
    {
        let live = work.pending.contains_key(&ticket);
        let retired = work.retired.contains_key(&ticket);
        let request = work
            .get(redirect.unwrap_or(ticket))
            .ok_or_else(|| Fault::Gap(format!("ticket {ticket} was not replayed")))?;
        let capability = request.capability.clone();
        let before = (!live).then(|| walk::observe(engine, work.key(), ctx)).transpose()?;
        let before_turns = engine.turns(0).len() as u64;
        #[cfg(test)]
        {
            self.arrivals += 1;
        }
        let verdict = engine.deliver(&capability, packet);
        if live && verdict.delivered() {
            let completed = work
                .pending
                .remove(&ticket)
                .ok_or_else(|| Fault::Gap(format!("ticket {ticket} disappeared")))?;
            work.retired.insert(ticket, completed);
        }
        world.settle(engine, work)?;
        if let Some(before) = before {
            self.retired += 1;
            let after = walk::observe(engine, work.key(), ctx)?;
            let effects = engine
                .turns(before_turns)
                .into_iter()
                .any(|t| !t.writes.is_empty() || !t.released.is_empty() || !t.cancelled.is_empty());
            if verdict.delivered() || effects || after.key != before.key {
                let kind = if redirect.is_some() { "duplicate" } else { "retired" };
                return Err(Fault::Landed(format!(
                    "{kind} reply changed the state for ticket {ticket} ({verdict:?})"
                )));
            }
            if !retired || !retired_verdict(verdict) {
                return Err(Fault::Gap(format!("ticket {ticket} settled with {verdict:?}")));
            }
        } else if !verdict.delivered() {
            return Err(Fault::Gap(format!(
                "the first delivery of ticket {ticket} was {verdict:?}"
            )));
        }
        Ok(())
    }

    pub fn claim(
        &self,
        walked: &Walked,
        app: TestApp<'_>,
        ctx: &walk::Context<'_>,
        calls: bool,
    ) -> Claim {
        let mut walked = walked.clone();
        walked.fixed.retain(|x| !x.starts_with("HTTP answers"));
        walked.fixed.push("one preceding same-target request (otherwise the preceding release), one zero-time later turn if depth permits, and one pair of distinct root requests across a restore; synthetic shape samples, or a refusal for other source forms; all other replies withheld".into());
        walked
            .varied
            .push("late, duplicate, and newer-first delivery through the one-shot door".into());
        let mut detail = format!("{} late schedules, {} duplicate deliveries, {} newer-first pairs and {} retired-capability deliveries", self.late, self.duplicates, self.pairs, self.retired);
        if calls {
            walked.varied.push("app-call replies late, twice, and newer-first through the one-shot door; one retired capability across an engine restore".into());
            walked.fixed.push("app calls use the kept carrier reply; pair each release with its preceding same-target call or a preceding call in its release batch; withhold other calls from the selected batch onward; the restore pair shares a session identity and uses two different root arguments".into());
            detail += &format!("; {}", self.app.coverage());
        }
        if let Some(why) = &self.violation {
            return Claim::unknown(Fact::SingleResults, "a Contract completion step that selects a held capability and can deliver it twice or after supersession".into(), format!("{why}; {detail}"));
        }
        if let Some(restart) = &self.restart {
            match restart.replay(app, ctx) {
                Ok(Some(why)) => return Claim::unknown(
                    Fact::SingleResults,
                    "a Contract completion step that can carry an old capability across a session restore and deliver its captured answer".into(),
                    format!("{why}; {detail}"),
                ),
                Err(why) => return Claim::unknown(
                    Fact::SingleResults, format!("a replayable restore delivery ({why})"), detail,
                ),
                Ok(None) => {
                    detail.push_str("; one restore replay refused the old release as StaleGeneration");
                    walked.fixed.push("The restore delivery uses the session's Answer operation. A Contract completion step for a held capability is still missing.".into());
                }
            }
        }
        if let Some(why) = &self.gaps {
            return Claim::unknown(
                Fact::SingleResults,
                format!("an admitted completion fixture ({why})"),
                detail,
            );
        }
        if let Some(why) = &self.app.violation {
            return Claim::unknown(
                Fact::SingleResults,
                "a Contract completion step that can hold and redeliver an app call by its captured capability".into(),
                format!("{why}; {detail}"),
            );
        }
        if let Some(why) = &self.app.restore {
            return Claim::unknown(
                Fact::SingleResults,
                "a Contract completion step that carries a captured app-call capability and reply across engine restore".into(),
                format!("{why}; {detail}"),
            );
        }
        if let Some(why) = &self.app.gap {
            return Claim::unknown(
                Fact::SingleResults,
                format!("an admitted app-call completion schedule ({why})"),
                detail,
            );
        }
        Claim::held(Fact::SingleResults, Evidence::of(walked), detail, vec![])
    }
}

fn packet<C>(plan: &Plan, work: &Work<C>, earlier: bool) -> Reply {
    let fallback = || Reply::Failed {
        kind: FailureKind::Refused,
        message: (if earlier { "Earlier reply" } else { "Later reply" }).into(),
    };
    let Some(resource) = plan.resources.iter().find(|r| plan.str(r.name) == work.target) else {
        return fallback();
    };
    let Some(fetch) = plan
        .fetches
        .iter()
        .find(|f| plan.str(plan.source(f.source).name) == plan.str(resource.source))
    else {
        return fallback();
    };
    if !plan.str(fetch.pointer).is_empty() || plan.str(fetch.body) == "graphql" {
        return fallback();
    }
    let Some(value) = sample(plan, plan.source(fetch.source).ty, earlier, &mut 128) else {
        return fallback();
    };
    Reply::Response {
        status: 200,
        headers: vec![],
        body: serde_json::to_vec(&value).expect("a JSON value encodes"),
    }
}

fn sample(plan: &Plan, ty: TypesId, earlier: bool, remaining: &mut usize) -> Option<Value> {
    *remaining = remaining.checked_sub(1)?;
    let row = plan.type_(ty);
    Some(match row.kind {
        TypeKind::Number => Value::from(if earlier { 1 } else { 2 }),
        TypeKind::Bool => Value::Bool(earlier),
        TypeKind::String if row.fields.iter().next().is_some() => {
            let field = row.fields.iter().next()?;
            Value::String(plan.str(plan.field(field).name).into())
        }
        TypeKind::String => {
            Value::String((if earlier { "Earlier reply" } else { "Later reply" }).into())
        }
        TypeKind::Unit | TypeKind::Option => Value::Null,
        TypeKind::List => Value::Array(vec![sample(plan, row.elem?, earlier, remaining)?]),
        TypeKind::Record => {
            let mut fields = serde_json::Map::new();
            for id in row.fields.iter() {
                let field = plan.field(id);
                fields.insert(
                    plan.str(field.name).into(),
                    sample(plan, field.ty, earlier, remaining)?,
                );
            }
            Value::Object(fields)
        }
    })
}

impl Restart {
    fn replay(&self, app: TestApp<'_>, ctx: &walk::Context<'_>) -> Result<Option<String>, String> {
        let mode = exact_session::test_driver::CompileMode::Verification;
        replay::with_session(app, (None, mode), |client| {
            let call = |op| client.call(op).map_err(|r| r.message);
            call(Op::Outstanding)?;
            let start = client.checkpoint();
            let open = |url: &str| -> Result<_, String> {
                if !matches!(call(Op::Open(url.into()))?, Answer::Opened(Ok(_))) {
                    return Err(format!("opening {url} was refused"));
                }
                let Answer::Work(work) = call(Op::TakeWork)? else {
                    return Err("the session did not return its work".into());
                };
                work.into_iter()
                    .find(|w| w.capability.ticket == self.ticket && w.target == self.target)
                    .ok_or_else(|| {
                        format!("opening {url} did not release the same ticket for {}", self.target)
                    })
            };
            let older = open(&self.older)?;
            call(Op::Reopen(start))?;
            let newer = open(&self.newer)?;
            if older.url == newer.url {
                return Err("the restore did not release distinct requests".into());
            }
            let screen = || match call(Op::Screen) {
                Ok(Answer::Screen(result)) => result,
                Ok(other) => Err(format!("the session returned {other:?} for its screen")),
                Err(why) => Err(why),
            };
            let before = screen();
            let reply = packet(ctx.plan, &older, true);
            let result = call(Op::Answer { capability: older.capability, reply })?;
            let after = screen();
            let changed = match (result, before, after) {
                (Answer::Verdict(verdict), Ok(before), Ok(after)) if verdict.delivered() && before != after => Some(format!(
                    "a retired reply changed the visible state after restore from {} to {}: {:?} became {:?}",
                    self.older, self.newer, before, after,
                )),
                (Answer::Verdict(verdict), _, _) if verdict.delivered() => Some(format!("the session accepted a retired reply for {} after it restored and opened {}", self.target, self.newer)),
                (Answer::Verdict(Verdict::StaleGeneration), Ok(before), Ok(after)) if before == after => None,
                (result, _, _) => return Err(format!("the restore replay did not settle as an unchanged refusal: {result:?}")),
            };
            Ok((changed, false))
        })
    }
}

#[cfg(test)]
#[path = "results_tests.rs"]
mod tests;
