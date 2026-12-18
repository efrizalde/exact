//! Admission of a failure witness through the authored test driver.
use crate::api::{Counterexample, Replayed};
use crate::{facts, replay, walk};
use exact_engine_api::{Call, CapabilityInfo, Work};
use exact_session::api::{Answer, Op, Range};
use exact_session::test_driver::{self, Failure, TestApp};

pub struct Candidate {
    pub target: crate::failure_view::Target,
    pub path: Vec<walk::Input>,
    pub base: u64,
    pub key: u64,
    pub kind: Failure,
    pub work: Work<CapabilityInfo>,
}

impl Candidate {
    pub fn call(call: &Call<CapabilityInfo>) -> Work<CapabilityInfo> {
        Work {
            capability: call.capability.clone(),
            target: call.target.clone(),
            method: "call".into(),
            url: call.source.clone(),
            headers: vec![],
            body: call.args.clone(),
            forced: false,
            cacheable: false,
        }
    }

    pub fn detail(&self) -> String {
        let kind = match self.kind {
            Failure::Fetch(kind) => format!("{kind:?}"),
            Failure::Call(kind) => format!("{kind:?}"),
        };
        let work = &self.work;
        format!("{} {} ({}) failed with {kind}", work.method, work.url, work.target)
    }

    pub fn reproduce(
        &self,
        replay: facts::Replay<'_>,
        app: TestApp<'_>,
        ctx: &walk::Context<'_>,
        written: Failure,
    ) -> Result<Replayed, String> {
        self.reproduce_observed(replay, app, ctx, written, |_| Ok(()))
    }

    pub(crate) fn reproduce_observed(
        &self,
        replay: facts::Replay<'_>,
        app: TestApp<'_>,
        ctx: &walk::Context<'_>,
        written: Failure,
        read: impl FnOnce(&exact_session::client::Client) -> Result<(), String>,
    ) -> Result<Replayed, String> {
        let witness =
            crate::failure_view::witness(ctx.plan, self.target).ok_or(match self.target {
                crate::failure_view::Target::Tail(_) => {
                    "declare a named failure view under the target's `failedMore` guard"
                }
                _ => "declare a named failure view under the target's `failed` guard",
            })?;
        let base = replay(&self.path, false)?;
        if self.base != base.key {
            return Err("the session reached a different state before delivery".into());
        }
        let mut steps = replay::test_steps(&base.inputs)?;
        let trigger = steps.pop().ok_or("the release has no triggering input")?;
        // After an explicit launch, end the launch lines before arming for the first input.
        if steps.len() == 1 {
            steps.push("clock settle".into());
        }
        steps.insert(0, "before data".into());
        let injection = written.step(self.work.url.clone());
        steps.push(injection.failure_line().expect("the failure has a test word"));
        steps.push(trigger);
        steps.push(format!("expect tree has {}", replay::quote(&witness)));
        let source =
            format!("test \"the failed request is presented\"\n  {}\n", steps.join("\n  "));
        let mode = test_driver::CompileMode::Verification;
        let tests = test_driver::parse(app.path, &source, mode)?;
        let [test] = tests.as_slice() else { return Err("expected one failure test".into()) };
        app.run(test, mode, |client, result| {
            if !result.failures.is_empty() {
                return Err(format!(
                    "failure injection did not run: {}",
                    result.failures.join("; ")
                ));
            }
            let [hit] = result.hits.as_slice() else {
                return Err(format!("expected one injected failure, got {}", result.hits.len()));
            };
            if hit.reply != self.kind.reply(&self.work.url) {
                return Err(format!("the test delivered the wrong failure: {:?}", hit.reply));
            }
            if hit.work.capability.ticket != self.work.capability.ticket
                || !crate::requests::same_work(&hit.work, &self.work)
            {
                return Err("the fixture failed a different release".into());
            }
            let missing = format!("expected tree to have {witness:?}");
            if result.assertions != [missing] {
                return Err("the expected failure witness was present or did not replay".into());
            }
            let Answer::Turns(turns) = client.call(Op::Turns(0)).map_err(|r| r.message)? else {
                return Err("the session did not return its turns".into());
            };
            if turns.iter().any(crate::requests::refused_unspent) {
                return Err("the failure test had a refused turn".into());
            }
            read(client)?;
            let observed = replay::observe(client, ctx.router)?;
            let checkpoint = client.checkpoint();
            let Answer::Record(record) =
                client.call(Op::Record(Range::Since(None))).map_err(|refused| refused.message)?
            else {
                return Err("no session record".into());
            };
            let inputs: Vec<String> = record.into_iter().map(|r| r.input.to_string()).collect();
            Counterexample { inputs: inputs.clone() }
                .replayed(self.key, observed.key, checkpoint.clone(), inputs.clone())?
                .with_test_contract(source, &inputs, &checkpoint)
        })
        // A check's own session: what its end said that fails nothing is not its finding.
        .map(|(value, _)| value)
    }
}
