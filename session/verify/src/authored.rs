//! Run directed examples through the same isolated sessions as `exact test`.
use crate::api::{Claim, Evidence, Merge, Outcome, Replayed, Walked};
use crate::child::Journal;
use contract_syntax::TestDecl;
use exact_session::api::{Handler, Input};
use exact_session::test_driver::{self, CompileMode, TestApp};
use std::path::Path;
use std::time::Instant;

pub fn read(app: &Path) -> Result<Vec<TestDecl>, String> {
    let text = match std::fs::read_to_string(app.join("app.test.contract")) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(format!("app.test.contract: {e}")),
    };
    test_driver::parse(app, &text, CompileMode::Verification)
        .map_err(|e| format!("app.test.contract: {e}"))
}

pub fn check(
    test: &TestDecl,
    app: TestApp<'_>,
    supplied_answers: bool,
    journal: &Journal,
) -> Claim<String> {
    let checked = || -> Result<(Outcome, String), String> {
        if supplied_answers {
            return Err("the walk's supplied app answers cannot start a fresh test session".into());
        }
        let requests = test_driver::checks_requests(&test.steps);
        let run = || {
            let (result, _) = app.authored(test)?;
            let checkpoint = result.checkpoint.ok_or("the test has no checkpoint")?;
            let turns = result.turns;
            if !result.failures.is_empty() {
                return Err(result.failures.join("; "));
            }
            // A tap with no handler can otherwise satisfy a negative request assertion.
            if requests {
                for turn in &turns {
                    if matches!(
                        turn.input,
                        Input::Press { .. }
                            | Input::Type { .. }
                            | Input::Paste { .. }
                            | Input::Enter { .. }
                    ) && !matches!(turn.handler, Handler::Action { .. })
                    {
                        return Err(format!("{} did not run its input handler", turn.input));
                    }
                }
            }
            let Some(Input::Open { url }) = turns.first().map(|turn| &turn.input) else {
                return Err("the test did not record its launch".into());
            };
            let root = url.clone();
            let inputs: Vec<_> = turns.into_iter().map(|turn| turn.input.to_string()).collect();
            Ok((root, inputs, (result.assertions, result.request_mismatches), checkpoint))
        };

        let start = Instant::now();
        let (root, inputs, observation, _) = run()?;
        let depth = (inputs.len() - 1) as u32;
        let states = u64::from(depth) + 1;
        let evidence = Evidence::Tested(Walked {
            roots: vec![root],
            depth,
            budget: states,
            states,
            deepest: depth,
            events: depth.into(),
            cut: 0,
            merge: Merge::Path,
            exact_degraded: vec![],
            varied: vec![],
            fixed: inputs.clone(),
            elapsed_ms: start.elapsed().as_millis() as u64,
        });
        if observation.0.is_empty() {
            return Ok((Outcome::Held { evidence }, "the authored test passed".into()));
        }
        let (_, again, repeated, checkpoint) = run()?;
        let counterexample =
            Replayed::observed((&inputs, &observation), (again, repeated), checkpoint)?;
        Ok((Outcome::False { evidence, counterexample }, observation.0.join("; ")))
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
        (Outcome::Unknown { obligation }, "authored test unconfirmed".into())
    });
    Claim::authored(test.name.clone(), outcome, detail)
}

#[cfg(test)]
#[path = "authored_tests.rs"]
mod tests;
