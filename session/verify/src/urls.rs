//! The URL portion of the walk's state key (LLP 1172 P10).
use crate::{key, replay, walk, Seed};
use exact_core_route::Routes;
use exact_engine_api::Engine;
use exact_plan::Plan;
use exact_plan_observe as persist;
use exact_route::{Entry, Router};
use exact_session::api::{Answer, Op};
use exact_session::test_driver::TestApp;
use exact_session::{Carries, Provenance, Resolved};
use exact_session_verify_api::{Claim, Counterexample, Evidence, Fact, Walked};
use std::panic::{catch_unwind, AssertUnwindSafe};
#[cfg(test)]
use std::path::Path;

pub struct Projection<'a> {
    plan: &'a Plan,
    routing: Option<(exact_plan::SlotsId, Routes)>,
}

#[derive(Debug)]
struct Visit<'a> {
    index: usize,
    name: &'a str,
    path: Vec<(&'a str, &'a str)>,
}

struct Location<'a> {
    url: &'a str,
    tab: &'a str,
    tab_index: usize,
    parents: Vec<Option<Visit<'a>>>,
    leaf: Visit<'a>,
    query: Vec<(&'a str, String)>,
}

impl<'a> Projection<'a> {
    pub fn new(plan: &'a Plan) -> Result<Self, String> {
        let routing = match plan.router {
            Some(slot) => {
                let routes =
                    Routes::new(plan).map_err(|e| format!("cannot read the plan router: {e}"))?;
                Some((slot, routes))
            }
            None => None,
        };
        Ok(Self { plan, routing })
    }

    fn read(
        &self,
        state: impl FnOnce(&str) -> Result<String, String>,
    ) -> Result<Option<Router>, String> {
        let Some((slot_id, routes)) = &self.routing else {
            return Ok(None);
        };
        let slot = self.plan.slot(*slot_id);
        let text = state(self.plan.str(slot.name))?;
        let value = persist::decode_observed(self.plan, slot.ty, &text, |_| {})
            .ok_or("the engine's committed router has no readable value")?;
        routes.router(&value).map(Some).ok_or("the engine's committed router is refused".into())
    }

    fn location<'s>(&'s self, url: &'s str, router: &'s Router) -> Result<Location<'s>, String> {
        let plan = self.plan;
        let (tab_index, tab) = router
            .tabs
            .iter()
            .enumerate()
            .find(|(_, t)| t.name == router.tab)
            .ok_or("the router has no selected tab")?;
        let (top, below) = tab.stack.split_last().ok_or("the router has no top visit")?;
        let row = self.row(&top.name).ok_or("the top visit has no route declaration")?;
        let visit = |index, entry: &'s Entry, pattern: &'s str| {
            let path = pattern
                .split('/')
                .filter_map(|part| part.strip_prefix(':'))
                .map(|name| (name, entry.params.get(name).map_or("", String::as_str)))
                .collect();
            Visit { index, name: &entry.name, path }
        };
        let leaf = visit(below.len(), top, plan.str(row.pattern));
        let query = plan
            .query_params
            .iter()
            .map(|q| {
                let name = plan.str(q.name);
                (name, exact_route::search_param(top, name))
            })
            .collect();
        let mut parents = vec![];
        let mut below = below;
        let mut parent = row.parent;
        while let Some(id) = parent {
            let row = &plan.routes[id.0 as usize];
            let name = plan.str(row.name);
            let found = below.iter().rposition(|entry| entry.name == name);
            parents.push(found.map(|index| visit(index, &below[index], plan.str(row.pattern))));
            if let Some(index) = found {
                below = &below[..index];
            }
            parent = row.parent;
        }
        Ok(Location { url, tab: &tab.name, tab_index, parents, leaf, query })
    }

    fn row(&self, name: &str) -> Option<&exact_plan::RoutesRow> {
        self.plan.routes.iter().find(|r| self.plan.str(r.name) == name)
    }
}

impl Location<'_> {
    fn key(&self) -> String {
        let mut text = String::new();
        let parents = self.parents.iter().rev().map(Option::as_ref);
        for visit in parents.chain([Some(&self.leaf)]) {
            match visit {
                Some(visit) => text += &format!(" {:?} {:?}", visit.name, visit.path),
                None => text += " absent",
            }
        }
        format!("{:?} {:?}{text} {:?}", self.url, self.tab, self.query)
    }

    fn assertion(&self, cold: &Self, slot: &str) -> Option<Assertion> {
        let assertion = |path, value: &str| Some(Assertion { path, value: value.into() });
        if self.tab != cold.tab {
            return assertion(format!("{slot}.tab"), cold.tab);
        }
        let field = |index, name| format!("{slot}.tabs.{}.stack.{index}.{name}", self.tab_index);
        if self.leaf.name != cold.leaf.name {
            return assertion(field(self.leaf.index, "name"), cold.leaf.name);
        }
        for (live, cold) in self.parents.iter().zip(&cold.parents) {
            if let (None, Some(cold)) = (live, cold) {
                return assertion(field(self.leaf.index, "name"), cold.name);
            }
        }
        for (live, cold) in self
            .parents
            .iter()
            .zip(&cold.parents)
            .filter_map(|(live, cold)| Some((live.as_ref()?, cold.as_ref()?)))
            .chain([(&self.leaf, &cold.leaf)])
        {
            for ((name, value), (_, expected)) in live.path.iter().zip(&cold.path) {
                if value != expected {
                    return assertion(field(live.index, &format!("params.{name}")), expected);
                }
            }
        }
        if self.url != cold.url || self.query != cold.query {
            return assertion(field(self.leaf.index, "url"), cold.url);
        }
        None
    }
}

struct Assertion {
    path: String,
    value: String,
}

struct Difference {
    path: Vec<walk::Input>,
    key: u64,
    assertion: Option<Assertion>,
    detail: String,
}

#[derive(Default)]
pub struct Checks {
    first: Option<Difference>,
    gap: Option<String>,
    #[cfg(test)]
    opens: u64,
    #[cfg(test)]
    projections: u64,
}

impl Checks {
    pub fn check<E, M>(
        &mut self,
        engine: &E,
        seen: &walk::Seen,
        make: &M,
        world: &mut crate::world::World,
        context: &walk::Context<'_>,
        seed: Option<Seed>,
    ) where
        E: Engine + Carries + Resolved + Provenance + walk::Inspect,
        M: Fn() -> Result<E, String>,
    {
        let projection = context.urls;
        let url = &seen.observed.url;
        let cold_path = [walk::Input::Open(url.clone())];
        let fork = format!("URL cold open {url}");
        let mut check = || -> Result<Option<Difference>, String> {
            if let Some(why) = context.journal.panicked(&fork) {
                return Err(format!("cold open panicked: {why}"));
            }
            let mut open = || -> Result<E, String> {
                #[cfg(test)]
                {
                    self.opens += 1;
                }
                let mut cold = make()?;
                drop(walk::drive(&mut cold, world, &cold_path)??);
                Ok(cold)
            };
            context.journal.fork(&fork);
            let opened = catch_unwind(AssertUnwindSafe(|| {
                #[cfg(test)]
                if seed == Some(Seed::UrlExtraOpen) {
                    open()?;
                }
                open()
            }));
            context.journal.done();
            let cold = opened.map_err(|_| "cold open panicked")??;
            let read = |e: &E| {
                projection.read(|name| {
                    let values = e.state(&[name.into()])?;
                    values.into_iter().next().ok_or("the committed router was not returned".into())
                })
            };
            let (live_router, cold_router) = (read(engine), read(&cold));
            #[cfg(test)]
            if projection.routing.is_some() {
                self.projections += 2;
            }
            let (live_router, cold_router) = (live_router?, cold_router?);
            let cold_url = cold.url();
            let (Some(live_router), Some(cold_router)) = (live_router, cold_router) else {
                if url == &cold_url {
                    return Ok(None);
                }
                return Err(format!("undelared route reopened at {cold_url}"));
            };
            let live = projection.location(url, &live_router)?;
            let cold = projection.location(&cold_url, &cold_router)?;
            let live_key = live.key();
            let cold_key = cold.key();
            if seed == Some(Seed::UrlUsesLive)
                || key::digest(live_key.as_bytes()) == key::digest(cold_key.as_bytes())
            {
                return Ok(None);
            }
            let slot = projection.plan.router.ok_or("the plan has no router slot")?;
            let slot = projection.plan.str(projection.plan.slot(slot).name);
            Ok(Some(Difference {
                path: seen.path.clone(),
                key: seen.observed.key,
                assertion: live.assertion(&cold, slot),
                detail: format!(
                    "opening {url} cold changes the URL state from {live_key} to {cold_key}"
                ),
            }))
        };
        match check() {
            Ok(Some(difference)) if self.first.is_none() => self.first = Some(difference),
            Err(why) if self.gap.is_none() => self.gap = Some(format!("at {url}: {why}")),
            _ => {}
        }
    }

    pub fn claim(
        &self,
        walked: &Walked,
        replay: crate::facts::Replay<'_>,
        app: TestApp<'_>,
        plan: &Plan,
    ) -> Claim {
        let mut walked = walked.clone();
        walked.varied.push("a cold open at every reached state's URL".into());
        walked.fixed.push("URL projection: selected tab, destination, declared parent path parameters and declared query values; visit history, local state, requests, scene and node identities are omitted".into());
        let states = walked.states;
        let evidence = Evidence::of(walked);
        let Some(first) = &self.first else {
            if states == 0 {
                return Claim::unknown(
                    Fact::Urls,
                    "a URL the walk can open from launch".into(),
                    "no reached states".into(),
                );
            }
            if let Some(why) = &self.gap {
                return Claim::unknown(
                    Fact::Urls,
                    format!("a readable cold URL round trip ({why})"),
                    format!("cold opened the URLs of {states} reached states"),
                );
            }
            return Claim::held(
                Fact::Urls,
                evidence,
                format!("all {states} reached states agree with a cold open on declared URL state"),
                vec![],
            );
        };
        let attempted = || {
            let again = replay(&first.path, false)?;
            let assertion =
                first.assertion.as_ref().ok_or("the difference has no Contract assertion")?;
            let counterexample =
                Counterexample { inputs: first.path.iter().map(walk::Input::to_string).collect() };
            let reached = counterexample.replayed(
                first.key,
                again.key,
                again.checkpoint,
                again.inputs.clone(),
            )?;
            let source = test_contract(&again.inputs, assertion)?;
            let run = replay_test(app, plan, &source, assertion)?;
            Ok::<_, String>(reached.with_test_contract(source, &run.0, &run.1)?)
        };
        match attempted() {
            Ok(counterexample) => {
                Claim::refuted(Fact::Urls, evidence, counterexample, first.detail.clone(), vec![])
            }
            Err(why) => Claim::unknown(
                Fact::Urls,
                format!("a URL counterexample that replays as a Contract test ({why})"),
                first.detail.clone(),
            ),
        }
    }
}

fn test_contract(inputs: &[String], assertion: &Assertion) -> Result<String, String> {
    let mut source = String::from("test \"the URL restores its declared location\"\n");
    let mut steps = replay::test_steps(inputs)?;
    steps.insert(1, "before data".into());
    for step in steps {
        source += &format!("  {step}\n");
    }
    source +=
        &format!("  expect state {} == {}\n", assertion.path, replay::quote(&assertion.value));
    Ok(source)
}

fn replay_test(
    app: TestApp<'_>,
    plan: &Plan,
    source: &str,
    assertion: &Assertion,
) -> Result<(Vec<String>, String), String> {
    use contract_syntax::{Expr, StateComparison, Step};
    let tests = contract::tests(source).map_err(|why| format!("generated Contract test: {why}"))?;
    let [test] = &tests[..] else { return Err("generated one Contract test".into()) };
    let Some((
        Step::ExpectState {
            name,
            comparison: StateComparison::Equal,
            value: Expr::Str(expected, _),
            ..
        },
        steps,
    )) = test.steps.split_last()
    else {
        return Err("the generated test has no state assertion".into());
    };
    if name != &assertion.path || expected != &assertion.value {
        return Err("the generated test changed its assertion".into());
    }
    let mode = exact_session::test_driver::CompileMode::Verification;
    replay::with_session(app, (None, mode), |client| {
        let call = |op| client.call(op).map_err(|r| r.message);
        for step in steps {
            replay::test_step(client, step)?;
        }
        let (root, _) = name.split_once('.').ok_or("the state assertion needs a field")?;
        let slot = plan.router.ok_or("the plan has no router slot")?;
        let state = exact_session_host::StateRead {
            paths: vec![root.into()],
            schema: persist::state_schema(plan)?,
        };
        let Answer::State(state) = call(Op::State(state))? else {
            return Err("the session did not return its committed router".into());
        };
        let state = state?;
        let [value] = &state[..] else {
            return Err("the session did not return one router".into());
        };
        let ty = plan.slot(slot).ty;
        let mut value = persist::decode_observed(plan, ty, value, |_| {})
            .ok_or("cannot read the committed router")?;
        let mut ty = ty;
        for part in name.split('.').skip(1) {
            let row = plan.type_(ty);
            match &value {
                exact_plan::Value::Record(fields) => {
                    let (index, field) = row
                        .fields
                        .iter()
                        .map(|id| plan.field(id))
                        .enumerate()
                        .find(|(_, f)| plan.str(f.name) == part)
                        .ok_or("unknown router field")?;
                    value = fields.get(index).cloned().ok_or("absent router field")?;
                    ty = field.ty;
                }
                exact_plan::Value::List(items) => {
                    let index = part.parse::<usize>().map_err(|_| "invalid router list index")?;
                    value = items.get(index).cloned().ok_or("absent router list index")?;
                    ty = row.elem.ok_or("the router list has no element type")?;
                }
                _ => return Err("the router path descends through a scalar".into()),
            }
        }
        let actual = value.as_str().ok_or("the Contract test did not read a string")?;
        if actual == expected {
            return Err("the Contract test's state assertion held".into());
        }
        let Answer::Record(record) = call(Op::Record(exact_session::api::Range::Since(None)))?
        else {
            return Err("the Contract test had no session record".into());
        };
        let inputs = record
            .into_iter()
            .filter(|r| !matches!(r.input, exact_session::api::Input::Deliver { .. }))
            .map(|r| r.input.to_string())
            .collect();
        Ok(((inputs, client.checkpoint()), false))
    })
}

#[cfg(test)]
#[path = "urls_tests.rs"]
mod tests;
