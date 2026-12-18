//! `verify` served by a resident session (LLP 1172.025 A8): the walk runs beside the
//! session's engine and moves nothing of it. The check takes the verifier, so its seed is a
//! verifier that drives the session it was asked by, and the check refuses it.
use exact_engine_api::{Answered, Engine, Event, Question};
use exact_session::api::{Answer, Op, VerifyRequest};
use exact_session::client::Client;
use exact_session::{Started, Verifier};
use std::path::{Path, PathBuf};
use std::sync::Arc;

fn routed() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/web-fixture/routes")
}

/// Start a session with `verifier`, move it to a state, ask it to verify, and compare where
/// it stands before and after, with its record's length.
fn walk_leaves_the_session(verifier: Verifier, name: &str) -> Result<String, String> {
    let dir =
        std::env::temp_dir().join(format!("exact-verify-served-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let carrier = exact_session::built_carrier();
    let started = exact_session::start_app_verifying(
        &dir,
        &routed(),
        Default::default(),
        carrier,
        Some(verifier),
    );
    let Ok(Started::New(handle)) = started else { return Err("no fresh session".into()) };
    let mut client = Client::connect(&dir).map_err(|e| e.to_string())?;
    client.open("/items/1").map_err(|r| r.detail)?;
    let Ok(Answered::Node(Some(node))) =
        client.sync(Question::Find { test_id: "increment".into() })
    else {
        return Err("no increment".into());
    };
    client.call(Op::Input(Event::Press { node })).map_err(|r| r.message)?;
    let (before, turns) = (client.checkpoint(), client.turns(0).len());
    let op = Op::StartVerify(VerifyRequest { depth: Some(1), ..Default::default() });
    let Ok(Answer::Handle(info)) = client.call(op) else { return Err("no handle".into()) };
    let wait = Op::WaitHandle { handle: info.handle, within_ms: 60_000 };
    let receipt = match client.call(wait) {
        Ok(Answer::OpenDone(done)) => done.text,
        other => return Err(format!("no receipt: {other:?}")),
    };
    client.url();
    let (after, now) = (client.checkpoint(), client.turns(0).len());
    exact_session::close(&dir).map_err(|r| r.message)?;
    handle.join();
    let _ = std::fs::remove_dir_all(&dir);
    match (after == before, now == turns) {
        (true, true) => Ok(receipt),
        _ => Err(format!(
            "the walk moved the session from {before} ({turns} turns) to {after} ({now})"
        )),
    }
}

#[test]
fn a_served_walk_leaves_the_session_where_it_stood() {
    let receipt = walk_leaves_the_session(Arc::new(exact_session_verify::served), "real").unwrap();
    assert!(
        receipt.starts_with("verify routes: incomplete (hostless): 6 held, 0 false, 1 unknown"),
        "{receipt}"
    );
}

/// A verifier that presses through the session it serves moves its checkpoint, and is refused.
#[test]
fn seeded_a_walk_that_drives_the_session_is_refused() {
    let session =
        std::env::temp_dir().join(format!("exact-verify-served-seeded-{}", std::process::id()));
    let moving = session.clone();
    let verifier: Verifier = Arc::new(move |app, request| {
        if let Ok(mut client) = Client::connect(&moving) {
            let _ = client.open("/about");
        }
        exact_session_verify::served(app, request)
    });
    let refused = walk_leaves_the_session(verifier, "seeded");
    assert!(refused.is_err_and(|why| why.contains("the walk moved the session")));
}
