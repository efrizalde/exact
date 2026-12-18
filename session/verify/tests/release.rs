//! A release session, where a panic ends the process, survives a panic in its walk: the walk
//! runs in a child `exact --session`, so the panic is a false claim naming its inputs, and the
//! session answers the next request. Seeded (LLP 1177.010 W1) with the engine whose panic is
//! restored, through `EXACT_VERIFY_SEED`. The dispatcher supplies the release binary.
//! A standalone run may name it with `EXACT_SESSION_BINARY`.
#[path = "../../../tools/browser/cargo.rs"]
mod tools;
use exact_session::api::{Answer, Op, VerifyRequest};
use exact_session::client::Client;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

fn tree() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn release_session() -> PathBuf {
    if let Some(binary) = std::env::var_os("EXACT_SESSION_BINARY")
        .filter(|_| std::env::var_os("EXACT_TEST_TOOLS").is_none())
    {
        return binary.into();
    }
    tools::tool(&tree(), "exact", &["--release", "-p", "exact-cli", "--bin", "exact"])
}

#[test]
#[ignore = "hourly: builds the release exact executable"]
fn hourly_a_release_session_names_a_panic_in_its_walk_and_answers_on() {
    let built = release_session();
    let renamed = built.parent().unwrap().join(format!("walk-check-{}", std::process::id()));
    std::fs::copy(built, &renamed).unwrap();
    let binary = &renamed;
    let app = tree().join("apps/web-fixture/routes");
    let dir = std::env::temp_dir().join(format!("exact-release-walk-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut session = Command::new(binary)
        .arg("--session")
        .args([app.as_os_str(), dir.as_os_str()])
        .env(exact_session_verify::SEED, "restores-panic")
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut ready = String::new();
    BufReader::new(session.stdout.take().unwrap()).read_line(&mut ready).unwrap();
    assert_eq!(ready.trim(), "ready");
    let client = Client::connect(&dir).unwrap();
    let op = Op::StartVerify(VerifyRequest { depth: Some(2), ..Default::default() });
    let Ok(Answer::Handle(handle)) = client.call(op) else { panic!("no handle") };
    let wait = Op::WaitHandle { handle: handle.handle, within_ms: 600_000 };
    let Ok(Answer::OpenDone(verdict)) = client.call(wait) else { panic!("no receipt") };
    let claims = verdict.result["claims"].as_array().cloned().unwrap_or_default();
    let claim = claims.iter().find(|c| c["fact"] == "no-runtime-error").expect("the claim");
    assert_eq!(claim["verdict"], "false", "{}", verdict.text);
    let inputs = &claim["counterexample"]["inputs"];
    assert_eq!(inputs, &serde_json::json!(["open /items/1", "press node 26"]), "{}", verdict.text);
    let first = "the engine panicked on 5 input sequences, first on `open /items/1; press node 26`: router URL is refused";
    assert!(verdict.text.contains(first), "{}", verdict.text);
    let answered = client.call(Op::Url);
    assert!(matches!(answered, Ok(Answer::Url(_))), "the session did not answer on: {answered:?}");
    exact_session::close(&dir).unwrap();
    session.wait().unwrap();
    std::fs::remove_file(renamed).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn declared_release_tool_outranks_the_session_override() {
    let built = std::env::current_exe().unwrap();
    if std::env::var_os("EXACT_TEST_TOOL_PROBE").is_some() {
        assert_eq!(release_session(), built);
        return;
    }
    let old = if cfg!(windows) { std::env::var_os("ComSpec").unwrap() } else { "/bin/sh".into() };
    assert!(Path::new(&old).is_file());
    let run = |map: serde_json::Value| {
        Command::new(&built)
            .args(["--exact", "declared_release_tool_outranks_the_session_override"])
            .env("EXACT_TEST_TOOL_PROBE", "1")
            .env("EXACT_SESSION_BINARY", &old)
            .env("EXACT_TEST_TOOLS", map.to_string())
            .output()
            .unwrap()
    };
    let supplied = run(serde_json::json!({"CARGO_BIN_EXE_exact": &built}));
    let missing = run(serde_json::json!({}));
    let supplied_log = String::from_utf8_lossy(&supplied.stdout);
    let missing_log = String::from_utf8_lossy(&missing.stdout);
    assert!(
        supplied.status.success()
            && supplied_log.contains("1 passed")
            && !missing.status.success()
            && missing_log.contains("tool exact is not declared"),
        "supplied map:\n{supplied_log}\nmissing entry:\n{missing_log}"
    );
}
