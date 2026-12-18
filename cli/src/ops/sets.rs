//! Local Exact Updates publication (LLP 1265.006 D4).
use super::*;

fn refused(message: impl Into<String>) -> Outcome {
    Outcome::refused(vec![Diagnostic::new(
        ids::PUSH_UPDATE_REFUSED,
        message.into(),
    )
    .lost("The release set could not be confirmed. After an interrupted switch, retry the approved publication.")
    .fix(Fix::command(
        "Inspect the release set inputs",
        Applicability::None,
        ["exact", "help", "push"],
    ))])
}

#[cfg(not(unix))]
pub(super) fn run(_: &Request) -> Outcome {
    refused("Local release sets require a Unix filesystem.")
}

#[cfg(unix)]
pub(super) fn run(request: &Request) -> Outcome {
    let (Some(set), Some(root)) = (request.path("set"), request.string("out")) else {
        return refused("Supply --set and --out for a local origin.");
    };
    if root.trim().is_empty()
        || request.flag("stage")
        || request.string("profile").is_some()
        || ["bootstrap", "candidate", "recovery"]
            .iter()
            .any(|name| request.path(name).is_some())
    {
        return refused("Use a release set alone with a nonempty --out directory.");
    }
    let expect = match (
        request.flag("check"),
        request.flag("publish"),
        request.string("expect"),
    ) {
        (true, false, None) => None,
        (false, true, Some(hash)) if exact_delivery::decode_hex(hash).is_some() => Some(hash),
        _ => return refused("Use --check or --publish with the --expect digest from --check."),
    };
    let result = exact_delivery::prepare::release_set(
        &set,
        &request.cwd.join(root),
        request.string("fleet-sha256"),
        expect,
    );
    let r = match result {
        Ok(r) => r,
        Err(e) => return refused(format!("Local release set: {e}")),
    };
    let state = if r.unchanged {
        "unchanged"
    } else if expect.is_some() {
        "published"
    } else {
        "checked"
    };
    Outcome {
        result: json!({
            "state":state,
            "changed":r.changed,
            "excluded":r.excluded,
            "fleet_sha256":r.fleet_sha256,
            "comparison":r.comparison,
            "bootstrap_provenance":"unverified",
            "plan_decoding":"pending"
        }),
        text: format!(
            "{state} local set of {} routes, {} excluded. Binary provenance unverified. \
             Plan decoding pending. Fleet {}. Comparison {}",
            r.changed, r.excluded, r.fleet_sha256, r.comparison
        ),
        ..Outcome::default()
    }
}
