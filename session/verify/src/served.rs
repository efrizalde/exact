//! `verify` as the resident session serves it (LLP 1172.025 A8): the walk on the session
//! process's own compiler and engine, from launch, over the app's source as it is when asked.
//! It is given the app's directory and the bound, nothing of the session's state, so it
//! cannot move the session's checkpoint. Each false claim is a `verify.false` finding.
use crate::{verify, Options, Refusal, BUDGET, DEPTH};
use exact_diag::{ids, Applicability, Diagnostic, Fix, Id};
use exact_session::api::OpenVerdict;
use serde_json::Value;
use std::path::Path;

fn explained(id: Id, message: impl Into<String>) -> Diagnostic {
    let title = format!("Read the rule for {}", id.name);
    let fix = Fix::command(title, Applicability::None, ["exact", "explain", id.name]);
    Diagnostic::new(id, message).fix(fix)
}

/// The [`exact_session::Verifier`] `exact-session` links.
/// Where a panic ends the process (a release build), the walk runs in a child
/// `exact-session`, so that a panic in it is a false claim and this session answers on.
pub fn served(
    app: &Path,
    depth: Option<u32>,
    states: Option<u64>,
    merge: Option<String>,
) -> OpenVerdict {
    serve(app, depth, states, merge, None)
}

pub fn with_builder(build: exact_session::cli::AppBuilder) -> exact_session::Verifier {
    std::sync::Arc::new(move |app, depth, states, merge| {
        serve(app, depth, states, merge, Some(build))
    })
}

fn serve(
    app: &Path,
    depth: Option<u32>,
    states: Option<u64>,
    merge: Option<String>,
    build: Option<exact_session::cli::AppBuilder>,
) -> OpenVerdict {
    if cfg!(panic = "abort") && std::env::var_os(crate::child::JOURNAL).is_none() {
        return match crate::child::served(app, depth, states, merge) {
            Ok(verdict) => verdict,
            Err(why) => receipt(Err(Refusal::Failed(why))),
        };
    }
    let merge = match merge.as_deref() {
        None | Some("key") => crate::api::Merge::Key,
        Some("exact-state") => crate::api::Merge::ExactState,
        Some("path") => crate::api::Merge::Path,
        Some(other) => {
            return receipt(Err(Refusal::Failed(format!(
                "unknown --merge mode `{other}`; use key, exact-state, or path"
            ))));
        }
    };
    let strict_lowering = std::env::var("EXACT_VERIFY_STRICT_LOWERING")
        .is_ok_and(|v| matches!(v.as_str(), "1" | "true"));
    let options = Options {
        depth: depth.unwrap_or(DEPTH),
        budget: states.unwrap_or(BUDGET),
        merge,
        strict_lowering,
        build,
        seed: seeded(),
        ..Options::default()
    };
    receipt(verify(app, &options, exact_session::built_carrier(), None))
}

/// A named fault for the checks that must refuse it (LLP 1177.010 W1).
pub const SEED: &str = "EXACT_VERIFY_SEED";

fn seeded() -> Option<crate::Seed> {
    let named = std::env::var(SEED).ok()?;
    match named.as_str() {
        "restores-panic" => Some(crate::Seed::RestoresPanic),
        "request-skips-presentation" if cfg!(debug_assertions) => {
            Some(crate::Seed::RequestSkipsPresentation)
        }
        "call-skips-later-cancelled" if cfg!(debug_assertions) => {
            Some(crate::Seed::CallSkipsLaterCancelled)
        }
        "request-stops-at-first-failure" if cfg!(debug_assertions) => {
            Some(crate::Seed::RequestStopsAtFirstFailure)
        }
        "request-wrong-failure-word" if cfg!(debug_assertions) => {
            Some(crate::Seed::RequestWrongFailureWord)
        }
        "result-redirects-duplicate" if cfg!(debug_assertions) => {
            Some(crate::Seed::ResultRedirectsDuplicate)
        }
        "termination-omits-render" if cfg!(debug_assertions) => {
            Some(crate::Seed::TerminationOmitsRender)
        }
        "termination-drops-warning" if cfg!(debug_assertions) => {
            Some(crate::Seed::TerminationDropsWarning)
        }
        "scene-skips-unread" if cfg!(debug_assertions) => Some(crate::Seed::SceneSkipsUnread),
        "timer-skips-deadline" if cfg!(debug_assertions) => Some(crate::Seed::TimerSkipsDeadline),
        "url-uses-live" if cfg!(debug_assertions) => Some(crate::Seed::UrlUsesLive),
        _ => None,
    }
}

/// The verdict a handle keeps for a receipt, or for why there is none.
pub fn receipt(made: Result<crate::api::Receipt, Refusal>) -> OpenVerdict {
    let refused = |finding: Diagnostic| OpenVerdict {
        result: Value::Null,
        text: String::new(),
        findings: vec![finding.lost("Nothing ran.")],
    };
    let receipt = match made {
        Ok(receipt) => receipt,
        Err(Refusal::NoApp(why)) => return refused(explained(ids::SESSION_NO_APP, why)),
        Err(Refusal::Unanswered(source)) => {
            let finding = explained(ids::VERIFY_INCOMPLETE, format!(
                "The hostless walk has no provider for `{source}`. Exercise this call in a build for its target platform."
            ));
            return OpenVerdict {
                result: Value::Null,
                text: String::new(),
                findings: vec![finding
                    .lost("The walk stopped before it could produce a verification receipt.")],
            };
        }
        Err(Refusal::Failed(why)) => {
            let argv = ["exact", "version", "--json"];
            let fix = Fix::command("Report this defect", Applicability::None, argv);
            let failed = Diagnostic::new(ids::CLI_INTERNAL, format!("verify failed: {why}"));
            return refused(failed.fix(fix));
        }
    };
    let result = serde_json::to_value(&receipt).unwrap_or(Value::Null);
    let all_claims = |key| result[key].as_array().into_iter().flatten();
    let mut findings: Vec<Diagnostic> = ["claims", "properties"]
        .into_iter()
        .flat_map(all_claims)
        .filter(|c| c["verdict"] == "false")
        .map(|claim| {
            let (fact, detail) = (claim["fact"].as_str(), claim["detail"].as_str());
            let (fact, detail) = (fact.unwrap_or_default(), detail.unwrap_or_default());
            let c = &claim["counterexample"];
            let inputs: Vec<&str> =
                (c["inputs"].as_array().into_iter().flatten()).filter_map(Value::as_str).collect();
            let checkpoint = c["checkpoint"].as_str().unwrap_or_default();
            let at = format!("{} -> checkpoint {checkpoint}", inputs.join("; "));
            explained(ids::VERIFY_FALSE, format!("{fact} does not hold: {detail}"))
                .lost("The app is not verified, hostless.")
                .actual(at)
        })
        .collect();
    if !receipt.exit_ok() && receipt.coverage() == crate::api::CoverageOutcome::Incomplete {
        let open: Vec<String> = ["claims", "properties"]
            .into_iter()
            .flat_map(all_claims)
            .filter(|c| c["verdict"] == "unknown")
            .map(|claim| {
                let fact = claim["fact"].as_str().unwrap_or_default();
                let ob = claim["obligation"].as_str().unwrap_or("open obligation");
                format!("{fact}: {ob}")
            })
            .collect();
        findings.push(
            explained(
                ids::VERIFY_INCOMPLETE,
                format!("verification coverage is incomplete ({} unknown)", open.len()),
            )
            .lost("The app is not verified until all open obligations are decided.")
            .actual(open.join("; ")),
        );
    }
    OpenVerdict { text: receipt.to_string(), result, findings }
}
