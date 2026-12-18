//! Directed request assertions share the Contract test parser and the session's release queue.
use crate::api::{Claim, Evidence, Merge, Outcome, Replayed, Walked};
use crate::child::Journal;
use crate::replay::{fresh, Dir};
use crate::{Built, Options};
use contract_syntax::{Step, TapForm, TestDecl};
use exact_core_engine::{Compiled, CoreEngine};
use exact_engine_api::{Answered, Event, Question, Verdict};
use exact_session::api::{Answer, Handler, Input, Op, Range};
use exact_session::client::Client;
use exact_session::request_json::{self as json, Body};
use exact_session::{Hosts, Started};
use std::path::Path;
use std::time::Instant;

pub fn read(app: &Path) -> Result<Vec<TestDecl>, String> {
    let file = app.join("app.test.contract");
    let text = match std::fs::read_to_string(file) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(format!("app.test.contract: {e}")),
    };
    let tests = contract::tests(&text).map_err(|e| format!("app.test.contract: {e}"))?;
    fn asserts(steps: &[Step]) -> bool {
        steps.iter().any(|s| match s {
            Step::ExpectNoRequests { .. } | Step::ExpectRequest { .. } => true,
            Step::Perf { steps, .. } => asserts(steps),
            _ => false,
        })
    }
    Ok(tests
        .into_iter()
        .filter(|t| asserts(&t.steps) || exact_session::test_driver::host_requirement(t).is_some())
        .collect())
}

type Request = (String, String, Vec<u8>);

struct Expected<'a> {
    method: &'a str,
    url: &'a str,
    body: Option<&'a str>,
    value: Option<Body>,
}

impl Expected<'_> {
    fn matches(&self, issued: &[Request]) -> Result<bool, String> {
        json::matches_request(self.method, self.url, self.value.as_ref(), issued)
    }
}

struct Schedule<'a> {
    url: &'a str,
    inputs: Vec<Input>,
    request: Option<Expected<'a>>,
}

impl<'a> Schedule<'a> {
    fn from(test: &'a TestDecl) -> Result<Self, String> {
        let Some((last, prefix)) = test.steps.split_last() else {
            return Err("the test has no request assertion".into());
        };
        let request = match last {
            Step::ExpectNoRequests { .. } => None,
            Step::ExpectRequest { method, url, body, .. } => Some(Expected {
                method,
                url,
                body: body.as_deref(),
                value: json::parse_expected(body.as_deref())?,
            }),
            _ => return Err("place the request assertion immediately after the last tap".into()),
        };
        let (mut url, mut before_data, mut inputs) = (None, false, vec![]);
        for step in prefix {
            match step {
                Step::At { location, .. } if inputs.is_empty() && url.is_none() => {
                    url = Some(location.as_str());
                }
                Step::BeforeData { .. } if inputs.is_empty() && !before_data => before_data = true,
                Step::Tap { form: TapForm::Press, target, modifiers, .. }
                    if modifiers.is_empty() =>
                {
                    inputs.push(Input::Press { target: target.clone() });
                }
                Step::Type { target, text, append: false, .. } => {
                    inputs.push(Input::Type { target: target.clone(), text: text.clone() });
                }
                _ => {
                    return Err(format!(
                        "the hostless request check cannot execute {} in this schedule",
                        step.kind()
                    ))
                }
            }
        }
        if !before_data || !matches!(inputs.last(), Some(Input::Press { .. })) {
            return Err(
                "the request check needs `before data` and a tap immediately before its assertion"
                    .into(),
            );
        }
        Ok(Self { url: url.unwrap_or("/"), inputs, request })
    }
}

struct Observation {
    inputs: Vec<String>,
    issued: Vec<Request>,
    checkpoint: String,
}

fn drive(client: &Client, schedule: &Schedule) -> Result<Observation, String> {
    let call = |op| client.call(op).map_err(|r| r.message);
    match call(Op::Open(schedule.url.into()))? {
        Answer::Opened(Ok(_)) => {}
        other => return Err(format!("open {}: {other:?}", schedule.url)),
    }
    let find = |id: &str| {
        let question = Question::Find { test_id: id.into() };
        match call(Op::Sync(question))? {
            Answer::Answered(Answered::Node(Some(node))) => Ok(node),
            _ => Err(format!("no control with test ID {id:?} at this step")),
        }
    };
    for input in &schedule.inputs {
        // Drain the preceding input's releases, including any subsequently cancelled.
        if !matches!(call(Op::TakeWork)?, Answer::Work(_)) {
            return Err("the session did not return its released work".into());
        }
        let event = match input {
            Input::Press { target } => Event::Press { node: find(target)? },
            Input::Type { target, text } => Event::Text { node: find(target)?, text: text.clone() },
            _ => return Err(format!("unsupported request check input: {input}")),
        };
        match call(Op::Input(event))? {
            Answer::Verdict(Verdict::Accepted) => {}
            other => return Err(format!("{input}: {other:?}")),
        }
    }
    let Answer::Work(work) = call(Op::TakeWork)? else {
        return Err("the session did not return its released work".into());
    };
    let issued = work.into_iter().map(|w| (w.method, w.url, w.body)).collect();
    let Answer::Record(turns) = call(Op::Record(Range::Since(None)))? else {
        return Err("the session did not return the inputs it recorded".into());
    };
    let Some((open, rest)) = turns.split_first() else {
        return Err("the session recorded no inputs".into());
    };
    if !matches!(&open.input, Input::Open { url } if url == schedule.url)
        || !rest.iter().map(|t| &t.input).eq(&schedule.inputs)
        || !rest.iter().all(|t| matches!(t.handler, Handler::Action { .. }))
    {
        return Err("the recorded turns did not run each named control's input handler".into());
    }
    let inputs = turns.iter().map(|t| t.input.to_string()).collect();
    Ok(Observation { inputs, issued, checkpoint: client.checkpoint() })
}

fn run(
    app: &Path,
    expected: &[u8],
    built: Built,
    schedule: &Schedule,
) -> Result<Observation, String> {
    let dir = Dir(fresh()?);
    let path = app.join("app.contract");
    let bytes = expected.to_vec();
    let make = move || match built {
        Built::Host(build) => build(&bytes, crate::SESSION),
        Built::Development => {
            let compiled = Compiled::for_verification(&path)?;
            if compiled.plan().encode() != bytes {
                return Err("the app changed during verification".into());
            }
            CoreEngine::compiled(&compiled, crate::SESSION)
        }
    };
    let Started::New(handle) = exact_session::start_for(Some(app), &dir.0, make, Hosts::default())?
    else {
        return Err("the replay directory already has a session".into());
    };
    let seen = Client::connect(&dir.0).map_err(|e| e.to_string()).and_then(|c| drive(&c, schedule));
    exact_session::close(&dir.0).map_err(|r| r.message)?;
    handle.join();
    seen
}

pub fn check(
    test: &TestDecl,
    app: &Path,
    compiled: &Compiled,
    options: &Options,
    calls: bool,
    journal: &Journal,
) -> Claim<String> {
    let checked = || -> Result<(Outcome, String), String> {
        if let Some(reason) = exact_session::test_driver::host_requirement(test) {
            return Err(reason);
        }
        if calls {
            return Err("this check needs a hostless test without external app calls".into());
        }
        let schedule = Schedule::from(test)?;
        let depth = schedule.inputs.len() as u32;
        let states = u64::from(depth) + 1;
        if depth > options.depth || states > options.budget {
            return Err(format!("the authored schedule needs depth {depth} and {states} states"));
        }
        let start = Instant::now();
        let bytes = compiled.plan().encode();
        let first = run(app, &bytes, options.built, &schedule)?;
        let evidence = Evidence::Tested(Walked {
            roots: vec![schedule.url.into()],
            depth,
            budget: states,
            states,
            deepest: depth,
            events: depth.into(),
            cut: 0,
            merge: Merge::Path,
            exact_degraded: vec![],
            varied: vec![],
            fixed: first.inputs.clone(),
            elapsed_ms: start.elapsed().as_millis() as u64,
        });
        let actual = if first.issued.is_empty() {
            "no HTTP requests".into()
        } else {
            first
                .issued
                .iter()
                .map(|(method, url, body)| {
                    format!("{method} {url} {}", String::from_utf8_lossy(body))
                        .trim_end()
                        .to_string()
                })
                .collect::<Vec<_>>()
                .join(", ")
        };
        let held = match &schedule.request {
            Some(r) => r.matches(&first.issued)?,
            None => first.issued.is_empty(),
        };
        if held {
            return Ok((Outcome::Held { evidence }, format!("the final tap released {actual}")));
        }
        let wanted = match schedule.request {
            Some(ref r) => match r.body {
                Some(b) => format!("exactly one {} {} {b}", r.method, r.url),
                None => format!("exactly one {} {}", r.method, r.url),
            },
            None => "no HTTP requests".into(),
        };
        let again = run(app, &bytes, options.built, &schedule)?;
        let counterexample = Replayed::observed(
            (&first.inputs, &first.issued),
            (again.inputs, again.issued),
            again.checkpoint,
        )?;
        Ok((
            Outcome::False { evidence, counterexample },
            format!("expected {wanted}, the final tap released {actual}"),
        ))
    };
    let fork = format!("app.test.contract line {}", test.span.line);
    let checked = match journal.panicked(&fork) {
        Some(message) => Err(format!("the session ended while checking this test: {message}")),
        None => {
            journal.fork(&fork);
            let result = checked();
            journal.done();
            result
        }
    };
    let (outcome, detail) = checked.unwrap_or_else(|obligation| {
        (Outcome::Unknown { obligation }, "request assertion unconfirmed".into())
    });
    Claim::authored(test.name.clone(), outcome, detail)
}

#[cfg(test)]
#[path = "authored_tests.rs"]
mod tests;
