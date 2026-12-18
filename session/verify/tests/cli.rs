//! `exact verify` through the built binaries, one process each, as a person runs it: the
//! command asks the app's session, which walks the app; its envelope answers to the row's
//! schema, a false claim is a `verify.false` finding with the commands that replay it, the
//! app's files are left as they were, and the session's checkpoint does not move. Each app is
//! a copy, so that the session each test starts is its own.
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Command;

#[path = "../../../cli/tests/support/mod.rs"]
mod schema;

fn exact() -> PathBuf {
    if let Some(binary) = std::env::var_os("EXACT_VERIFY_TEST_BINARY") {
        return binary.into();
    }
    if std::env::var_os("EXACT_SESSION_TEST_PREBUILT").is_none() {
        let built = Command::new(env!("CARGO"))
            .args(["build", "--quiet", "-p", "exact-cli", "--bins"])
            .status()
            .expect("cargo runs");
        assert!(built.success(), "`cargo build -p exact-cli --bins` failed");
    }
    let deps = std::env::current_exe().unwrap();
    let dir = deps.parent().unwrap();
    let profile =
        if dir.ends_with("out") && dir.ancestors().nth(3).is_some_and(|p| p.ends_with("build")) {
            dir.ancestors().nth(4).unwrap()
        } else {
            dir.parent().unwrap()
        };
    profile.join("exact")
}

fn run(dir: &Path, words: &[&str]) -> Value {
    run_seeded(dir, words, None)
}

fn run_seeded(dir: &Path, words: &[&str], seed: Option<&str>) -> Value {
    let (envelope, _) = checked(dir, words, seed);
    if words[0] == "verify" && !words.contains(&"--handle") {
        if let Some(handle) = envelope["result"]["handle"]["handle"].as_str() {
            return run(dir, &["wait", handle, "--within", "60000"]);
        }
    }
    envelope
}

fn checked(dir: &Path, words: &[&str], seed: Option<&str>) -> (Value, Value) {
    let mut command = Command::new(exact());
    if let Some(seed) = seed {
        command.env(exact_session_verify::SEED, seed);
    }
    let out = command.args(words).arg("--json").current_dir(dir).output().unwrap();
    let envelope: Value = serde_json::from_slice(&out.stdout).expect("an envelope");
    assert_eq!(out.status.code(), envelope["exit_code"].as_i64().map(|c| c as i32));
    let mut ops = run_any(dir, &["ops", words[0]]);
    let schema = ops["result"]["operations"][0]["output_schema"].take();
    let broken = schema::validate(&schema, &envelope);
    assert!(broken.is_empty(), "{broken:?}\n{envelope:#}");
    (envelope, schema)
}

fn listed(dir: &Path) -> Vec<PathBuf> {
    let mut all: Vec<PathBuf> =
        std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).collect();
    all.retain(|p| !p.ends_with(".exact"));
    all.sort();
    all
}

/// A copy of the app at `from` (relative to this crate), removed with its session's state.
struct Copy(PathBuf);

impl Copy {
    fn of(from: &str, name: &str) -> Copy {
        Self::in_dir(from, name, &std::env::temp_dir())
    }

    fn in_dir(from: &str, name: &str, dir: &Path) -> Copy {
        let to = dir.join(format!("exact-verify-cli-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&to);
        exact_session::copy_app(&Path::new(env!("CARGO_MANIFEST_DIR")).join(from), &to).unwrap();
        Copy(to)
    }
}

impl Drop for Copy {
    fn drop(&mut self) {
        let _ = Command::new(exact()).arg("close").current_dir(&self.0).output();
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn hello_passes_with_its_receipt() {
    let hello = Copy::of("../../apps/hello", "hello");
    let before = listed(&hello.0);
    let envelope = run(&hello.0, &["verify"]);
    assert_eq!(
        (envelope["verdict"].as_str(), envelope["exit_code"].as_i64()),
        (Some("pass"), Some(0))
    );
    assert_eq!(envelope["result"]["verdict"], "verified (hostless): 7 held, 0 false, 0 unknown");
    assert_eq!(listed(&hello.0), before);
}

/// The routed fixture's press that pushes a URL the location table refuses is a refused turn:
/// its receipt says no input panicked, and the session the walk ran in stands where it was.
#[test]
fn the_routed_fixture_has_its_receipt_and_its_session_does_not_move() {
    let app = Copy::of("../../apps/web-fixture/routes", "routed");
    let opened = run_any(&app.0, &["open", "/items/1"]);
    let before = opened["result"]["checkpoint"].clone();
    let envelope = run(&app.0, &["verify", "--depth", "2"]);
    assert_eq!(envelope["result"]["claims"][0]["verdict"], "held", "{envelope:#}");
    let after = run_any(&app.0, &["checkpoint"]);
    assert_eq!((after["result"]["checkpoint"].clone(), before.is_string()), (before, true));
}

/// A walk asked for its handle answers at once; `exact wait` takes its receipt.
#[test]
fn a_handle_answers_at_once_and_wait_takes_the_receipt() {
    let app = Copy::of("../../apps/hello", "handle");
    let envelope = run(&app.0, &["verify", "--handle"]);
    let handle = envelope["result"]["handle"]["handle"].as_str().unwrap();
    let (mut waited, schema) = checked(&app.0, &["wait", handle, "--within", "60000"], None);
    assert_eq!(waited["exit_code"], 0);
    assert_eq!(waited["result"]["verdict"], "verified (hostless): 7 held, 0 false, 0 unknown");

    waited["result"]["claims"][0]["verdict"] = "pending".into();
    assert!(!schema::validate(&schema, &waited).is_empty(), "accepted an invalid claim");
    waited["result"] = envelope["result"].clone();
    assert!(!schema::validate(&schema, &waited).is_empty(), "accepted an unfinished handle");
}

fn run_any(dir: &Path, words: &[&str]) -> Value {
    let out = Command::new(exact()).args(words).arg("--json").current_dir(dir).output().unwrap();
    serde_json::from_slice(&out.stdout).expect("an envelope")
}

#[test]
fn a_false_claim_is_a_finding_with_the_commands_that_replay_it() {
    let app = Copy::of("tests/apps/unnamed", "unnamed");
    let envelope = run(&app.0, &["verify", "--depth", "1"]);
    assert_eq!(
        (envelope["verdict"].as_str(), envelope["exit_code"].as_i64()),
        (Some("findings"), Some(1))
    );
    assert_eq!(envelope["findings"][0]["id"], "verify.false");
    let next: Vec<String> = (envelope["next"].as_array().unwrap().iter())
        .map(|n| {
            n["argv"]
                .as_array()
                .unwrap()
                .iter()
                .map(|a| a.as_str().unwrap())
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect();
    assert_eq!(next, ["exact open /", "exact press clear", "exact explain verify.false"]);
}

#[test]
fn no_app_is_refused_by_name() {
    let envelope = run(&std::env::temp_dir(), &["verify"]);
    assert_eq!(envelope["findings"][0]["id"], "session.no-app");
}

const SAVE_GUARD: &str = "isOpen && (hasDraft || loaded)";

fn set_save_guard(app: &Path, guard: &str) {
    let path = app.join("app.contract");
    let source = std::fs::read_to_string(&path).unwrap();
    assert_eq!(source.matches(SAVE_GUARD).count(), 1, "expected one Notes save guard");
    std::fs::write(path, source.replace(SAVE_GUARD, guard)).unwrap();
}

#[test]
fn seeded_fetch_counts_survive_batch_checks_edits_and_reload() {
    let app = Copy::of("../../apps/notes", "fetch-counts");
    std::fs::write(
        app.0.join("app.test.contract"),
        r#"test "the batch and the count are independent":
  at "/notes/1"
  before data
  expect fetch "https://notes.example/notes" times == 2
  expect fetch "https://notes.example/notes/1" method PATCH times == 0
  type "title" "Revised"
  tap "save"
  expect fetch "https://notes.example/notes/1" method PATCH times == 1
  expect request PATCH "https://notes.example/notes/1" {"id":"1","title":"Revised"}
  expect fetch "https://notes.example/notes/1" times == 2
  expect no requests
test "count releases across fixture changes":
  at "/notes/1"
  answer fetch "https://notes.example/notes" with 200 []
  fail fetch "https://notes.example/notes/1" times 1
  expect fetch "https://notes.example/notes" method GET times == 2
  pass fetch "https://notes.example/notes"
  reload
  back
  expect fetch "https://notes.example/notes" method GET times == 4
  expect fetch "https://notes.example/notes/1" times == 2
test "a later edit cannot hide a save":
  at "/notes/1"
  before data
  type "title" "Revised"
  tap "save"
  type "title" "Another edit"
  expect no requests
  expect fetch "https://notes.example/notes/1" method PATCH times == 0
"#,
    )
    .unwrap();
    let tested = run_any(&app.0, &["test"]);
    let rows = tested["result"]["tests"].as_array().unwrap_or_else(|| panic!("{tested}"));
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0]["failures"], serde_json::json!([]));
    assert_eq!(rows[1]["failures"], serde_json::json!([]));
    assert_eq!(rows[1]["injected"].as_array().unwrap().len(), 2);
    let mismatch = r#"fetch "https://notes.example/notes/1" method PATCH expected 0, got 1"#;
    assert_eq!(rows[2]["failures"], serde_json::json!([mismatch]));
    let verified = run(&app.0, &["verify"]);
    let props = &verified["result"]["properties"];
    assert_eq!(props[0]["verdict"], "held", "{props}");
    assert_eq!(props[1]["verdict"], "held", "{props}");
    assert_eq!(props[2]["verdict"], "false", "{props}");
    assert_eq!(props[2]["detail"], mismatch);
    assert_eq!(props[2]["counterexample"]["inputs"], rows[2]["inputs"]);
}

#[test]
fn seeded_fetch_headers_follow_the_last_matching_release() {
    let app = Copy::of("tests/apps/unnamed", "fetch-headers");
    std::fs::write(
        app.0.join("app.contract"),
        r#"type Receipt = { saved: bool }
source save(value: string) -> Receipt:
  url "https://example.org/items"
  method "POST"
  header "Authorization" "Bearer synthetic-test-value"
  body json
source load() -> Receipt:
  url "https://example.org/other"

component App:
  resource other = load() as shape Receipt else empty()
  mutation saved as shape Receipt
  action store:
    send saved = save("Tea")
  view:
    button "Save" press=store testId="save"
"#,
    )
    .unwrap();
    std::fs::write(
        app.0.join("app.test.contract"),
        r#"test "Save":
  answer fetch "https://example.org/items" with 200 {"saved": true}
  tap "save"
  expect fetch "https://example.org/items" has header "Content-Type"
  expect request POST "https://example.org/items" {"value":"Tea"}
  expect fetch "https://example.org/items" has header "aUtHoRiZaTiOn"
  expect fetch "https://example.org/items" times == 1
test "a response header cannot satisfy a request check":
  answer fetch "https://example.org/items" with 200 header "X-Missing" "yes" {"saved": true}
  tap "save"
  expect fetch "https://example.org/items" has header "X-Missing"
test "only the POST carries the header":
  before data
  tap "save"
  expect fetch "https://example.org/other" has header "Authorization"
test "reload releases a new GET":
  before data
  tap "save"
  expect fetch "https://example.org/" has header "content-TYPE"
  reload
  expect fetch "https://example.org/" method POST has header "Authorization"
  expect fetch "https://example.org/" has header "Content-Type"
test "no POST in this test":
  before data
  expect fetch "https://example.org/" method POST has header "Authorization"
"#,
    )
    .unwrap();
    let tested = run_any(&app.0, &["test"]);
    let verified = run(&app.0, &["verify", "--depth", "0"]);
    for output in [&tested, &verified] {
        assert!(!output.to_string().contains("synthetic-test-value"));
    }
    let rows = tested["result"]["tests"].as_array().unwrap_or_else(|| panic!("{tested}"));
    let props = verified["result"]["properties"].as_array().unwrap_or_else(|| panic!("{verified}"));
    assert_eq!((rows.len(), props.len()), (5, 5));
    assert_eq!(rows[0]["failures"], serde_json::json!([]));
    assert_eq!(props[0]["verdict"], "held", "{props:?}");
    for (i, reason) in [
        (1, r#"last fetch "https://example.org/items" missing header "X-Missing""#),
        (2, r#"last fetch "https://example.org/other" missing header "Authorization""#),
        (3, r#"last fetch "https://example.org/" missing header "Content-Type""#),
        (4, r#"no matching fetch "https://example.org/" method POST"#),
    ] {
        assert_eq!(rows[i]["failures"], serde_json::json!([reason]));
        assert_eq!(props[i]["verdict"], "false");
        assert_eq!(props[i]["detail"], reason);
    }
}

/// An unconditional save releases a PATCH even though the field still looks empty.
#[test]
fn seeded_notes_save_reports_the_wire_body_and_replays_the_two_inputs() {
    let copy = Copy::of("../../apps/notes", "save");
    let shallow = run(&copy.0, &["verify", "--depth", "0"]);
    let authored = shallow["result"]["properties"].as_array().unwrap();
    assert_eq!(authored.len(), 4);
    assert!(authored.iter().all(|p| p["verdict"] == "held"), "{shallow}");

    let test = copy.0.join("app.test.contract");
    let source = std::fs::read_to_string(&test).unwrap();
    std::fs::write(&test, source.replace("tap \"save\"", "tap \"title\"")).unwrap();
    let missed = run(&copy.0, &["verify"]);
    assert_eq!(missed["result"]["properties"][0]["verdict"], "unknown", "{missed}");
    std::fs::write(&test, source).unwrap();

    set_save_guard(&copy.0, "true");
    let envelope = run(&copy.0, &["verify"]);
    let property = &envelope["result"]["properties"][0];
    assert_eq!(envelope["exit_code"], 1, "{envelope}");
    assert_eq!(envelope["findings"][0]["id"], "verify.false");
    assert_eq!(property["verdict"], "false");
    assert_eq!(
        property["counterexample"]["inputs"],
        serde_json::json!(["open /notes/1", "press save"])
    );
    assert!(property["detail"]
        .as_str()
        .unwrap()
        .contains(r#"PATCH https://notes.example/notes/1 {"id":"1","title":""}"#));
    assert_eq!(envelope["next"][1]["argv"], serde_json::json!(["exact", "press", "save"]));
}

/// Rejecting empty titles loses an explicit clear while leaving an untouched note alone.
#[test]
fn seeded_lost_clear_replays_each_edit_and_reports_the_missing_patch() {
    let app = Copy::of("../../apps/notes", "lost-clear");
    let good = run(&app.0, &["verify"]);
    assert_eq!(
        good["result"]["verdict"], "incomplete (hostless): 10 held, 0 false, 1 unknown",
        "{good:#}"
    );
    assert_eq!(good["result"]["execution"], "zero-defects");
    assert_eq!(good["result"]["coverage"], "incomplete");
    assert_eq!(good["exit_code"], 1);
    assert_eq!(good["findings"][0]["id"], "verify.incomplete");

    let bounded = run(&app.0, &["verify", "--depth", "2"]);
    let bounded = &bounded["result"]["properties"];
    assert_eq!(bounded[1]["verdict"], "held");
    assert_eq!(bounded[2]["verdict"], "held");
    assert_eq!(bounded[2]["evidence"]["walk"]["depth"], 3);
    assert_eq!(
        bounded[3]["fact"],
        "Retrying a failed read preserves the draft and the other error"
    );
    assert_eq!(bounded[3]["verdict"], "held");

    set_save_guard(&app.0, &format!("{SAVE_GUARD} && title != \"\""));
    let envelope = run(&app.0, &["verify"]);
    let properties = envelope["result"]["properties"].as_array().unwrap();
    let verdicts: Vec<_> = properties.iter().map(|p| p["verdict"].as_str().unwrap()).collect();
    assert_eq!(verdicts, ["held", "held", "false", "held"], "{envelope:#}");
    assert_eq!(envelope["exit_code"], 1);
    assert_eq!(envelope["findings"][0]["id"], "verify.false");
    let failed = &properties[2];
    let detail = failed["detail"].as_str().unwrap();
    assert!(
        detail.contains(r#"PATCH https://notes.example/notes/1 {"id":"1","title":""}"#),
        "{detail}"
    );
    assert!(detail.contains("released no HTTP requests"), "{detail}");
    assert_eq!(
        failed["counterexample"]["inputs"],
        serde_json::json!([
            "open /notes/1",
            "type title \"New title\"",
            "type title \"\"",
            "press save"
        ])
    );
    let argv: Vec<_> = envelope["next"]
        .as_array()
        .unwrap()
        .iter()
        .map(|cmd| cmd["argv"].clone())
        .take(4)
        .collect();
    assert_eq!(
        serde_json::Value::Array(argv),
        serde_json::json!([
            ["exact", "open", "/notes/1"],
            ["exact", "type", "title", "--text=New title"],
            ["exact", "type", "title", "--text="],
            ["exact", "press", "save"]
        ])
    );
}

#[test]
fn seeded_enter_checks_the_request_from_submit_and_replays_a_mismatch() {
    let app = Copy::of("../../apps/notes", "enter");
    let source = app.0.join("app.contract");
    let notes = std::fs::read_to_string(&source).unwrap();
    std::fs::write(source, notes.replace("input=edit", "input=edit submit=save")).unwrap();
    std::fs::write(
        app.0.join("app.test.contract"),
        r#"test "send title":
  at "/notes/1"
  before data
  type "title" "Tea"
  type "title" key "Enter"
  expect request PATCH "https://notes.example/notes/1" {"id":"1","title":"Tea"}
test "unexpected send":
  at "/notes/1"
  before data
  type "title" "Tea"
  type "title" key "Enter"
  expect no requests
"#,
    )
    .unwrap();
    let receipt = run(&app.0, &["verify"]);
    let claims = &receipt["result"]["properties"];
    assert_eq!(claims[0]["verdict"], "held", "{claims}");
    assert_eq!(claims[1]["verdict"], "false", "{claims}");
    assert_eq!(
        claims[1]["counterexample"]["inputs"],
        serde_json::json!(["open /notes/1", "type title \"Tea\"", "enter title"])
    );
}

/// A suggested command must send the author's text even when the CLI declares it as an option.
#[test]
fn an_option_like_edit_replays_as_a_value() {
    let app = Copy::of("../../apps/notes", "option-text");
    std::fs::write(
        app.0.join("app.test.contract"),
        r#"test "observe the write"
  at "/notes/1"
  before data
  type "title" "--text"
  tap "save"
  expect no requests
"#,
    )
    .unwrap();
    let receipt = run(&app.0, &["verify"]);
    assert_eq!(receipt["result"]["properties"][0]["verdict"], "false");
    let commands = receipt["next"].as_array().unwrap();
    assert_eq!(commands[1]["argv"], serde_json::json!(["exact", "type", "title", "--text=--text"]));
    let mut last = Value::Null;
    for cmd in &commands[..3] {
        let args = cmd["argv"].as_array().unwrap().iter().skip(1).map(|v| v.as_str().unwrap());
        let out =
            Command::new(exact()).args(args).arg("--json").current_dir(&app.0).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stdout));
        last = serde_json::from_slice(&out.stdout).unwrap();
    }
    assert_eq!(last["result"]["released"][0]["body"], r#"{"id":"1","title":"--text"}"#);
}

fn fact<'a>(receipt: &'a Value, name: &str) -> &'a Value {
    receipt["result"]["claims"]
        .as_array()
        .unwrap_or_else(|| panic!("no claims: {receipt}"))
        .iter()
        .find(|claim| claim["fact"] == name)
        .unwrap_or_else(|| panic!("no {name} claim: {receipt}"))
}

#[test]
fn url_cold_open_keeps_the_declared_context_and_leaves_local_state_out() {
    let bad = Copy::of("tests/apps/url-context-lost", "lost-context");
    let good = Copy::of("tests/apps/url-round-trip", "round-trip");
    let failed = run(&bad.0, &["verify", "--depth", "1"]);
    let held = run(&good.0, &["verify", "--depth", "2"]);
    let failed = fact(&failed, "urls");
    let held = fact(&held, "urls");
    url_context_mismatch(failed).unwrap();
    assert_eq!(held["verdict"], "held", "{held}");
    assert_eq!(failed["counterexample"]["inputs"], serde_json::json!(["open /", "press show"]));
    assert!(failed["counterexample"]["test_contract"]
        .as_str()
        .unwrap()
        .contains("expect state nav.tab == \"shop\""));
    assert!(failed["detail"].as_str().unwrap().contains("/products/7"));
    assert_eq!(held["evidence"]["walk"]["depth"], 2);
    assert_eq!(held["evidence"]["kind"], "tested");
}

#[test]
fn seeded_url_comparing_the_live_state_to_itself_is_refused() {
    if !cfg!(debug_assertions) || std::env::var_os("EXACT_VERIFY_TEST_BINARY").is_some() {
        return;
    }
    let bad = Copy::of("tests/apps/url-context-lost", "lost-context-seeded");
    let failed = run_seeded(&bad.0, &["verify", "--depth", "1"], Some("url-uses-live"));
    let failed = fact(&failed, "urls");
    let why = url_context_mismatch(failed).unwrap_err();
    assert!(why.contains("held") && why.contains("declared URL state"), "{why}");
    println!("{why}");
}

fn url_context_mismatch(claim: &Value) -> Result<(), String> {
    if claim["verdict"] != "false" {
        return Err(format!("the lost context was not refuted: {claim}"));
    }
    Ok(())
}

#[test]
fn verify_checks_the_post_body_even_after_a_fixture_answers() {
    let app = Copy::of("tests/apps/unnamed", "answered-post");
    std::fs::write(
        app.0.join("app.contract"),
        r#"type Note = { title: string }
source save(title: string) -> Note:
  url "https://notes.example/notes"
  method "POST"
  body json

component App:
  mutation saved as shape Note
  action submit:
    send saved = save("Draft")
  view:
    main:
      button "Save" press=submit testId="save"
      if failed(saved):
        text "Save failed" testId="failure"
"#,
    )
    .unwrap();
    std::fs::write(
        app.0.join("app.test.contract"),
        r#"answer fetch "https://notes.example/notes" method POST with 200 {"title":"Saved"}
test "request body"
  before data
  tap "save"
  expect request POST "https://notes.example/notes" {"title":"Draft"}
test "response body"
  before data
  tap "save"
  expect request POST "https://notes.example/notes" {"title":"Saved"}
"#,
    )
    .unwrap();

    let receipt = run(&app.0, &["verify"]);
    let cases = &receipt["result"]["properties"];
    assert_eq!(cases[0]["verdict"], "held", "{cases}");
    assert_eq!(cases[1]["verdict"], "false", "{cases}");
    assert_eq!(receipt["exit_code"], 1);
    assert_eq!(receipt["findings"][0]["id"], "verify.false");
    let inputs = serde_json::json!(["open /", "press save", "deliver 1 response 200"]);
    assert_eq!(cases[0]["evidence"]["walk"]["fixed"], inputs);
    assert_eq!(cases[1]["counterexample"]["inputs"], inputs);
    let detail = cases[1]["detail"].as_str().unwrap();
    assert!(detail.contains(r#"released POST https://notes.example/notes {"title":"Draft"}"#));
}

#[test]
fn request_failures_are_delivered_and_the_declared_failed_state_is_shown() {
    let bad = Copy::of("tests/apps/request-hidden", "request-hidden");
    let good = Copy::of("tests/apps/request-shown", "request-shown");
    let bad_receipt = run(&bad.0, &["verify", "--depth", "0"]);
    let good_receipt = run(&good.0, &["verify", "--depth", "0"]);
    let failed = fact(&bad_receipt, "requests");
    let held = fact(&good_receipt, "requests");
    request_failure_refuted(failed).unwrap();
    assert_eq!(held["verdict"], "held", "{held}");
    let script = failed["counterexample"]["test_contract"].as_str().unwrap();
    assert!(script.contains("fail fetch \"https://fixture.example/item\" times 1"), "{script}");
    assert!(script.contains("expect tree has \"failure\""), "{script}");
    assert!(held["detail"].as_str().unwrap().contains("5 failure outcomes"), "{held}");
    assert_eq!(held["evidence"]["kind"], "tested", "{held}");
}

fn request_failure_refuted(claim: &Value) -> Result<(), String> {
    if claim["verdict"] != "false" {
        return Err(format!("the missing failure view was not refuted: {claim}"));
    }
    Ok(())
}

#[test]
fn seeded_request_without_a_presentation_check_is_refused() {
    if !cfg!(debug_assertions) || std::env::var_os("EXACT_VERIFY_TEST_BINARY").is_some() {
        return;
    }
    let app = Copy::of("tests/apps/request-hidden", "request-hidden-seeded");
    let receipt =
        run_seeded(&app.0, &["verify", "--depth", "0"], Some("request-skips-presentation"));
    let claim = fact(&receipt, "requests");
    let why = request_failure_refuted(claim).unwrap_err();
    assert!(why.contains("held") && why.contains("5 failure outcomes delivered"), "{why}");
    println!("{why}");
}

#[test]
fn one_time_results_are_probed_and_restore_refuses_a_stale_reply() {
    let good = Copy::of("tests/apps/results-once", "results-once");
    let restored = Copy::of("tests/apps/results-stale", "results-stale");
    let held = run(&good.0, &["verify", "--depth", "1"]);
    let stale = run(&restored.0, &["verify", "--depth", "1"]);
    let held = fact(&held, "single-results");
    let stale = fact(&stale, "single-results");
    results_held(held).unwrap();
    let detail = held["detail"].as_str().unwrap();
    assert!(
        detail.contains("late") && detail.contains("duplicate") && detail.contains("newer-first"),
        "{held}"
    );
    println!("{stale}");
    results_held(stale).unwrap();
    let detail = stale["detail"].as_str().unwrap();
    assert!(
        detail.contains("one restore replay refused the old release as StaleGeneration"),
        "{stale}"
    );
    assert!(stale["obligation"].is_null(), "{stale}");
    assert!(
        stale["evidence"]
            .to_string()
            .contains("A Contract completion step for a held capability is still missing"),
        "{stale}"
    );
}

#[test]
fn seeded_a_duplicate_delivered_to_another_live_capability_is_refused() {
    if !cfg!(debug_assertions) || std::env::var_os("EXACT_VERIFY_TEST_BINARY").is_some() {
        return;
    }
    let app = Copy::of("tests/apps/results-once", "results-redirected");
    let envelope =
        run_seeded(&app.0, &["verify", "--depth", "1"], Some("result-redirects-duplicate"));
    let claim = fact(&envelope, "single-results");
    let why = results_held(claim).unwrap_err();
    assert!(why.contains("duplicate reply changed the state") && why.contains("Accepted"), "{why}");
    println!("{why}");
}

fn results_held(claim: &Value) -> Result<(), String> {
    if claim["verdict"] != "held" {
        return Err(format!("one-time results were not held: {claim}"));
    }
    Ok(())
}

#[test]
fn termination_names_each_input_even_when_the_runtime_meter_trips() {
    let within = Copy::of("tests/apps/termination-within-bound", "within-bound");
    let over = Copy::of("tests/apps/termination-over-bound", "over-bound");
    let within_receipt = run(&within.0, &["verify", "--depth", "1"]);
    let over_receipt = run(&over.0, &["verify", "--depth", "1"]);
    let witness = fact(&over_receipt, "no-runtime-error")["detail"].as_str().unwrap();
    assert!(witness.contains("IterationLimit"), "{witness}");
    assert!(!fact(&within_receipt, "no-runtime-error")["detail"]
        .as_str()
        .unwrap()
        .contains("IterationLimit"));
    let opened = run_any(&over.0, &["open", "/"]);
    let refused = run_any(&over.0, &["press", "compute"]);
    let checkpoint = run_any(&over.0, &["checkpoint"]);
    assert_eq!(refused["findings"][0]["id"], "session.refused", "{refused}");
    assert_eq!(opened["result"]["checkpoint"], checkpoint["result"]["checkpoint"]);
    let held = fact(&within_receipt, "termination");
    assert_eq!(held["verdict"], "held", "{held}");
    assert_eq!(held["evidence"]["kind"], "checked", "{held}");
    let detail = held["detail"].as_str().unwrap();
    for phrase in [
        "actions 1/1",
        "1 render loop",
        "2 list iteration instructions",
        "declared list maxima",
        "65,536",
    ] {
        assert!(detail.contains(phrase), "{detail}");
    }
    termination_warnings(fact(&over_receipt, "termination")).unwrap();
}

#[test]
fn termination_points_to_timer_and_sequence_declarations() {
    let app = Copy::of("tests/apps/termination-over-bound", "termination-clock-locations");
    std::fs::write(
        app.0.join("app.contract"),
        r#"component App
  state items: number[] = [1]
  state ticks = 0
  action tick
    ticks = ticks + 1
  task poll when items.map(n => n).length > 0
    every(1000, tick)
  sequence tune when items.filter(n => n > 0).length > 0
    play([], bpm=120)
  view
    text ticks.toString()
"#,
    )
    .unwrap();
    let receipt = run(&app.0, &["verify", "--depth", "0"]);
    let claim = fact(&receipt, "termination");
    assert_eq!(claim["verdict"], "unknown", "{claim}");
    let obligation = claim["obligation"].as_str().unwrap();
    for (at, body) in
        [("app.contract:6:3:", "timer `poll`"), ("app.contract:8:3:", "sequence `tune`")]
    {
        assert!(
            obligation.lines().any(|line| {
                line.starts_with(at)
                    && line.contains(body)
                    && line.contains("Carried state `items`")
            }),
            "{obligation}"
        );
    }
}

fn termination_warnings(claim: &Value) -> Result<(), String> {
    let why = claim["obligation"].as_str().unwrap_or("");
    let detail = claim["detail"].as_str().unwrap_or("");
    if claim["verdict"] != "unknown" || !claim["evidence"].is_null() || !detail.contains("65,536") {
        return Err(format!("expected an unknown claim scoped to the list-step meter: {claim}"));
    }
    for (input, location, remedy) in [
        ("Carried state `size`", "app.contract:5:", "Cap a range count"),
        ("Carried state `items`", "app.contract:10:", "slice(0, 1)"),
    ] {
        if !why
            .lines()
            .any(|line| line.contains(input) && line.contains(location) && line.contains(remedy))
        {
            return Err(format!("missing the location and remedy for {input}: {claim}"));
        }
    }
    Ok(())
}

#[test]
fn seeded_term_obligation_that_omits_render_work_is_refused() {
    if !cfg!(debug_assertions) || std::env::var_os("EXACT_VERIFY_TEST_BINARY").is_some() {
        return;
    }
    let app = Copy::of("tests/apps/termination-within-bound", "termination-omits-render");
    let receipt = run_seeded(&app.0, &["verify", "--depth", "1"], Some("termination-omits-render"));
    let claim = fact(&receipt, "termination");
    assert_eq!(claim["verdict"], "unknown", "{claim}");
    let why = claim["obligation"].as_str().unwrap();
    assert!(why.contains("Incomplete analysis of render bindings (0 of "), "{why}");
    println!("{why}");
}

#[test]
fn seeded_term_obligation_that_drops_a_warning_is_refused() {
    if !cfg!(debug_assertions) || std::env::var_os("EXACT_VERIFY_TEST_BINARY").is_some() {
        return;
    }
    let app = Copy::of("tests/apps/termination-over-bound", "termination-drops-warning");
    let receipt =
        run_seeded(&app.0, &["verify", "--depth", "1"], Some("termination-drops-warning"));
    let why = termination_warnings(fact(&receipt, "termination")).unwrap_err();
    assert!(why.contains("missing the location and remedy for Carried state `size`"), "{why}");
    println!("{why}");
}

#[test]
fn termination_has_one_identical_claim_at_one_and_eight_states() {
    let app = Copy::of("tests/apps/url-round-trip", "termination-states");
    let mut prior = None;
    for states in ["1", "8"] {
        let start = std::time::Instant::now();
        let receipt = run(&app.0, &["verify", "--depth", "3", "--states", states]);
        let walked = fact(&receipt, "no-runtime-error")["evidence"]["walk"]["states"].as_u64();
        assert_eq!(walked, states.parse().ok());
        let claims: Vec<_> = receipt["result"]["claims"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|claim| claim["fact"] == "termination")
            .collect();
        let [termination] = &claims[..] else {
            panic!("expected one termination claim: {claims:?}")
        };
        assert_eq!(termination["evidence"]["kind"], "checked", "{termination}");
        if let Some(ref previous) = prior {
            assert_eq!(*termination, previous);
        }
        prior = Some((*termination).clone());
        println!(
            "{states} reached states, one constant termination claim in {:?}",
            start.elapsed()
        );
    }
}

#[test]
fn due_timers_can_reach_a_state_in_deadline_order() {
    let good = Copy::of("tests/apps/timers-named", "timers-named");
    let bad = Copy::of("tests/apps/timers-unnamed", "timers-unnamed");
    let good = run(&good.0, &["verify", "--depth", "2"]);
    let bad = run(&bad.0, &["verify", "--depth", "2"]);
    let named = fact(&good, "controls");
    let unnamed = fact(&bad, "controls");
    timer_counterexample(unnamed).unwrap();
    let replays: Vec<_> = bad["next"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|next| next["argv"][1] == "clock")
        .map(|next| next["argv"].clone())
        .collect();
    assert_eq!(replays, vec![serde_json::json!(["exact", "clock", "+10"]); 2]);
    assert_eq!(named["verdict"], "held", "{named}");
    assert_eq!(named["evidence"]["walk"]["states"], 3, "{named}");
}

fn timer_counterexample(claim: &Value) -> Result<(), String> {
    if claim["verdict"] != "false"
        || claim["counterexample"]["inputs"]
            != serde_json::json!(["open /", "clock +10", "clock +10"])
    {
        return Err(format!(
            "the settled out-of-order timer fixture did not replay its unnamed control: {claim}"
        ));
    }
    Ok(())
}

#[test]
fn seeded_skipping_the_due_timer_is_refused() {
    if !cfg!(debug_assertions) || std::env::var_os("EXACT_VERIFY_TEST_BINARY").is_some() {
        return;
    }
    let app = Copy::of("tests/apps/timers-unnamed", "timer-seeded");
    let receipt = run_seeded(&app.0, &["verify", "--depth", "2"], Some("timer-skips-deadline"));
    let why = timer_counterexample(fact(&receipt, "controls")).unwrap_err();
    assert!(why.contains("held") && why.contains("across 1 states"), "{why}");
    println!("{why}");
}

fn call_app(fixture: &str, name: &str) -> Copy {
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    let app = Copy::in_dir(&format!("tests/apps/{fixture}"), name, &here.join("../../target"));
    let data = here.join("tests/apps/call-data");
    std::os::unix::fs::symlink(data, app.0.join("data")).unwrap();
    app
}

fn failure_world(held: &Value, hidden: &Value) -> Result<(), String> {
    let script = hidden["counterexample"]["test_contract"].as_str().unwrap_or_default();
    if held["verdict"] == "held"
        && held["evidence"]["kind"] == "tested"
        && held["detail"].as_str().unwrap_or_default().contains("3 app-call failure outcomes")
        && hidden["verdict"] == "false"
        && hidden["detail"].as_str().unwrap_or_default().contains("no active failure presentation")
        && script.contains("fail call \"load\" as unknown-source times 1")
    {
        Ok(())
    } else {
        Err(format!("failure-world receipts: shown={held}; hidden={hidden}"))
    }
}

#[test]
#[ignore = "hourly: builds the fixture carriers"]
fn hourly_app_call_failures_read_the_settled_scene() {
    let good = call_app("call-shown", "call-failure-good");
    let bad = call_app("call-hidden", "call-failure-bad");
    let shown = run(&good.0, &["verify", "--depth", "0"]);
    let hidden = run(&bad.0, &["verify", "--depth", "0"]);
    let (shown, hidden) = (fact(&shown, "requests"), fact(&hidden, "requests"));
    println!("shown={shown}\nhidden={hidden}");
    failure_world(shown, hidden).unwrap();
}

#[test]
#[ignore = "hourly: builds the fixture carrier"]
fn hourly_seeded_app_call_without_a_presentation_check_is_refused() {
    if !cfg!(debug_assertions) || std::env::var_os("EXACT_VERIFY_TEST_BINARY").is_some() {
        return;
    }
    let bad = call_app("call-hidden", "call-failure-seeded");
    let normal = run(&bad.0, &["verify", "--depth", "0"]);
    run_any(&bad.0, &["close"]);
    let seeded =
        run_seeded(&bad.0, &["verify", "--depth", "0"], Some("request-skips-presentation"));
    let (normal, seeded) = (fact(&normal, "requests"), fact(&seeded, "requests"));
    let why = failure_world(seeded, seeded).unwrap_err();
    assert_eq!(normal["verdict"], "false", "{normal}");
    assert_eq!(seeded["verdict"], "held", "{why}");
    assert!(why.contains("3 app-call failure outcomes delivered"), "{why}");
    println!("{why}");
}

fn app_ordering(claim: &Value, coverage: &str) -> Result<(), String> {
    let detail = claim["detail"].as_str().unwrap_or_default();
    if claim["verdict"] == "held"
        && claim["evidence"]["kind"] == "tested"
        && detail.contains("app-call schedules")
        && detail.contains(coverage)
    {
        Ok(())
    } else {
        Err(format!("app-call ordering did not hold with {coverage}: {claim}"))
    }
}

fn assert_retired_call_refused(app: &Path) {
    use exact_core_engine::{Compiled, CoreEngine};
    use exact_engine_api::{Calls, Engine, Verdict};
    use exact_session_verify::{Answers, Process};

    let compiled = Compiled::new(&app.join("app.contract")).unwrap();
    let start = exact_session::built_carrier()(app).unwrap();
    let mut carrier = Process::start(start()).unwrap();
    let open = |url| {
        let mut engine = CoreEngine::compiled(&compiled, 1).unwrap();
        engine.open(url).unwrap();
        let [call]: [_; 1] = engine.take_calls().try_into().unwrap();
        (engine, call)
    };
    let (_older, retired) = open("/");
    let (mut restored, current) = open("/next");
    let old = <CoreEngine as Engine>::info(&retired.capability);
    let new = <CoreEngine as Engine>::info(&current.capability);
    assert_eq!((old.session, old.ticket), (new.session, new.ticket));
    assert_ne!(old.generation, new.generation);
    assert_ne!(retired.args, current.args);

    let before = restored.screen().unwrap();
    assert!(before.is_empty(), "{before:?}");
    let turn = restored.turns(0).len() as u64;
    let reply = carrier.answer(&retired.source, &retired.args);
    let mut admissions = 0;
    let verdict = restored.deliver_recorded(&retired.capability, reply, |_| admissions += 1);
    let after = restored.screen().unwrap();
    let new_turns = restored.turns(turn);
    println!(
        "retired app call: {verdict:?}, item {before:?} -> {after:?}, {} new turns",
        new_turns.len()
    );
    assert_eq!(verdict, Err(Verdict::StaleGeneration));
    assert_eq!(after, before);
    assert_eq!(admissions, 0);
    assert!(new_turns.is_empty(), "{new_turns:?}");

    let reply = carrier.answer(&current.source, &current.args);
    assert_eq!(restored.deliver(&current.capability, reply), Verdict::Accepted);
    assert_eq!(restored.screen().unwrap(), ["next"]);
    assert_eq!(restored.turns(turn).len(), 1);
}

#[test]
#[ignore = "hourly: builds the fixture carriers"]
fn hourly_app_call_ordering_uses_retired_capabilities() {
    let good = call_app("call-once", "call-once");
    let restored = call_app("call-stale", "call-stale");
    let held = run(&good.0, &["verify", "--depth", "1"]);
    let stale = run(&restored.0, &["verify", "--depth", "1"]);
    assert_retired_call_refused(&restored.0);
    app_ordering(fact(&held, "single-results"), "1 superseded").unwrap();
    app_ordering(fact(&stale, "single-results"), "1 restore pairs").unwrap();
    assert_eq!(run_any(&good.0, &["open", "/"])["exit_code"], 0);
    assert_eq!(run_any(&good.0, &["press", "replace"])["exit_code"], 0);
    let waited = run_any(&good.0, &["wait", "item", "--shows", "Replacement", "--within", "5000"]);
    assert_eq!(waited["exit_code"], 0, "{waited}");
    assert_eq!(
        run_any(&good.0, &["show", "item"])["result"]["texts"],
        serde_json::json!(["Replacement"])
    );
    let before = run_any(&good.0, &["checkpoint"]);
    let receipt = run(&good.0, &["verify", "--depth", "1"]);
    assert_eq!(fact(&receipt, "single-results")["verdict"], "held");
    let after = run_any(&good.0, &["checkpoint"]);
    assert_eq!(before["result"]["checkpoint"], after["result"]["checkpoint"]);
}

#[test]
#[ignore = "hourly: builds the fixture carrier"]
fn hourly_seeded_app_call_duplicate_sent_to_a_live_call_is_refused() {
    if !cfg!(debug_assertions) || std::env::var_os("EXACT_VERIFY_TEST_BINARY").is_some() {
        return;
    }
    let app = call_app("call-once", "call-ordering-seeded");
    let seeded =
        run_seeded(&app.0, &["verify", "--depth", "1"], Some("result-redirects-duplicate"));
    let seeded = fact(&seeded, "single-results");
    let why = app_ordering(seeded, "1 superseded").unwrap_err();
    assert!(why.contains("duplicate app-call reply changed the state"), "{why}");
    assert!(why.contains("(Accepted)"), "{why}");
    println!("{why}");
}

fn failure_witness(held: &Value, unresolved: &Value, reproduced: &Value) -> Result<(), String> {
    let obligation = unresolved["obligation"].as_str().unwrap_or_default();
    let witness = reproduced["counterexample"]["test_contract"].as_str().unwrap_or_default();
    if held["verdict"] == "held"
        && held["evidence"]["kind"] == "tested"
        && unresolved["verdict"] == "unknown"
        && obligation.contains("declare a named failure view")
        && reproduced["verdict"] == "false"
        && reproduced["evidence"]["kind"] == "tested"
        && reproduced["counterexample"]["checkpoint"].is_string()
        && witness.contains("before data")
        && witness
            .contains("fail fetch \"https://fixture.example/second\" times 1\n  tap \"start\"")
        && witness.contains("expect tree has \"second-failure\"")
    {
        Ok(())
    } else {
        Err(format!(
            "failure witnesses: held={held}; unresolved={unresolved}; reproduced={reproduced}"
        ))
    }
}

#[test]
fn failure_witness_tries_a_replay_even_after_an_outcome_with_no_named_view() {
    let good = Copy::of("tests/apps/request-shown", "witness-shown");
    let bad = Copy::of("tests/apps/request-outcomes", "witness-hidden");
    let held = run(&good.0, &["verify", "--depth", "0"]);
    let shallow = run(&bad.0, &["verify", "--depth", "0"]);
    let deeper = run(&bad.0, &["verify", "--depth", "1"]);
    let (held, shallow, deeper) =
        (fact(&held, "requests"), fact(&shallow, "requests"), fact(&deeper, "requests"));
    println!("held={held}\nunresolved={shallow}\nreproduced={deeper}");
    failure_witness(held, shallow, deeper).unwrap();
}

#[test]
fn seeded_an_unnamed_failure_cannot_mask_a_replayable_witness() {
    if !cfg!(debug_assertions) || std::env::var_os("EXACT_VERIFY_TEST_BINARY").is_some() {
        return;
    }
    let good = Copy::of("tests/apps/request-shown", "witness-held-seeded");
    let bad = Copy::of("tests/apps/request-outcomes", "witness-hidden-seeded");
    let held = run(&good.0, &["verify", "--depth", "0"]);
    let shallow =
        run_seeded(&bad.0, &["verify", "--depth", "0"], Some("request-stops-at-first-failure"));
    let deeper = run(&bad.0, &["verify", "--depth", "1"]);
    let (held, shallow, deeper) =
        (fact(&held, "requests"), fact(&shallow, "requests"), fact(&deeper, "requests"));
    let why = failure_witness(held, shallow, deeper).unwrap_err();
    assert_eq!(deeper["verdict"], "unknown", "{why}");
    assert!(deeper["counterexample"].is_null(), "{why}");
    assert!(deeper["detail"].as_str().unwrap().contains("10 failure outcomes delivered"), "{why}");
    println!("{why}");
}

fn all_live_releases_fail(claim: &Value) -> Result<(), String> {
    let detail = claim["detail"].as_str().unwrap_or_default();
    if claim["verdict"] == "held"
        && detail.contains("9 app-call failure outcomes delivered for 3 live app-call releases")
    {
        Ok(())
    } else {
        Err(format!("the earlier release was live when issued: {claim}"))
    }
}

#[test]
#[ignore = "hourly: builds the fixture carrier"]
fn hourly_app_call_failure_covers_a_release_that_a_later_reply_cancels() {
    let app = call_app("call-cancelled-later", "call-cancelled-later");
    let envelope = run(&app.0, &["verify", "--depth", "0"]);
    let claim = fact(&envelope, "requests");
    println!("{claim}");
    all_live_releases_fail(claim).unwrap();
    if cfg!(debug_assertions) && std::env::var_os("EXACT_VERIFY_TEST_BINARY").is_none() {
        run_any(&app.0, &["close"]);
        let seeded =
            run_seeded(&app.0, &["verify", "--depth", "0"], Some("call-skips-later-cancelled"));
        let why = all_live_releases_fail(fact(&seeded, "requests")).unwrap_err();
        assert!(
            why.contains("6 app-call failure outcomes delivered for 2 live app-call releases"),
            "{why}"
        );
        println!("{why}");
    }
}

#[test]
fn verify_reads_image_routes_and_names_unread_records_without_moving_the_session() {
    for (fixture, expected) in [("image-routes", "held"), ("unread-scene", "unknown")] {
        let app = Copy::of(&format!("tests/apps/{fixture}"), fixture);
        let opened = run_any(&app.0, &["open", "/"]);
        let before = opened["result"]["checkpoint"].as_str().expect("the app opened");
        let receipt = run(&app.0, &["verify", "--depth", "1"]);
        let claims = receipt["result"]["claims"].as_array().unwrap();
        let facts: Vec<_> = claims.iter().filter_map(|claim| claim["fact"].as_str()).collect();
        assert_eq!(
            facts,
            [
                "no-runtime-error",
                "termination",
                "urls",
                "reachability",
                "controls",
                "requests",
                "single-results"
            ],
            "{receipt}"
        );
        for fact in ["controls", "reachability", "requests"] {
            let claim = claims.iter().find(|c| c["fact"] == fact).unwrap();
            assert_eq!(claim["verdict"], expected, "{claim}");
            if expected == "unknown" {
                assert!(
                    claim["assumes"].as_array().unwrap().iter().any(|why| why
                        .as_str()
                        .is_some_and(|s| s.contains("unsupported colour for background-color"))),
                    "{claim}"
                );
            }
        }
        let after = run_any(&app.0, &["checkpoint"]);
        assert_eq!(after["result"]["checkpoint"], before);
    }
}

#[path = "support/typed_failures.rs"]
mod typed_failures;

#[test]
fn a_host_requirement_survives_without_a_request_assertion() {
    let app = Copy::of("../../apps/hello", "pointer-hosts");
    std::fs::write(
        app.0.join("app.test.contract"),
        r#"test "side strip" on ios, macos
  tap "title" at 3 5
test "decline"
  tap "title" drop text "text" refused
"#,
    )
    .unwrap();
    let receipt = run(&app.0, &["verify"]);
    assert_eq!(receipt["exit_code"], 1);
    assert_eq!(receipt["findings"][0]["id"], "verify.incomplete");
    let properties = receipt["result"]["properties"].as_array().unwrap();
    assert_eq!(properties.len(), 2);
    assert!(properties.iter().all(|p| p["verdict"] == "unknown"));
    assert_eq!(properties[0]["obligation"], "requires a host from ios, macos");
    assert_eq!(properties[1]["obligation"], "line 4 requires a host for a drop");
}

#[test]
fn before_data_keeps_a_typescript_call_pending_until_the_first_data_turn() {
    let app = Copy::of("tests/apps/call-shown", "typescript");
    std::fs::write(
        app.0.join("app.ts"),
        r#"export async function load() { return { title: "ok" }; }"#,
    )
    .unwrap();
    std::fs::write(
        app.0.join("app.test.contract"),
        r#"test "pending"
  before data
  clock until state item.title == "Loading" within 1000
  expect text "status" == "Loading"
test "settle"
  before data
  expect text "status" == "Loading"
  expect state item.title == "Loading"
  clock data
  expect text "status" == "ok"
  expect no requests
  expect no failures
test "default"
  expect text "status" == "ok"
"#,
    )
    .unwrap();
    let tested = run(&app.0, &["test"]);
    let verified = run(&app.0, &["verify"]);
    for report in [&tested, &verified] {
        assert_eq!(report["exit_code"], 0, "{}", report["findings"]);
    }
    let pending = serde_json::json!(["open /"]);
    let settled = serde_json::json!(["open /", "deliver 1 called"]);
    for (i, inputs) in [&pending, &settled, &settled].into_iter().enumerate() {
        assert_eq!(&tested["result"]["tests"][i]["inputs"], inputs);
        let claim = &verified["result"]["properties"][i];
        assert_eq!(claim["verdict"], "held", "{claim}");
        assert_eq!(&claim["evidence"]["walk"]["fixed"], inputs);
    }
}

#[test]
fn verify_keeps_the_edit_and_its_record_when_reloading_a_stored_draft() {
    let app = Copy::of("tests/apps/unnamed", "stored-draft");
    std::fs::write(
        app.0.join("app.contract"),
        r#"component App:
  state draft = "" persist
  action edit(value: string):
    draft = value
  view:
    input value=draft input=edit aria-label="Draft" testId="note"
"#,
    )
    .unwrap();
    std::fs::write(
        app.0.join("app.test.contract"),
        r#"test "edit a stored draft"
  stored draft "tea"
  type "note" paste "pot"
  expect no requests
  reload
  expect state draft == "teapot"
"#,
    )
    .unwrap();
    let receipt = run(&app.0, &["verify", "--depth", "0"]);
    let draft = &receipt["result"]["properties"][0];
    assert_eq!(draft["verdict"], "held", "{receipt}");
    assert_eq!(
        draft["evidence"]["walk"]["fixed"],
        serde_json::json!(["open /", r#"type note paste "pot""#, "open /"])
    );
}

#[test]
fn verify_observes_an_answered_get_and_replays_a_failed_expectation() {
    let app = Copy::of("tests/apps/unnamed", "answered-get");
    std::fs::write(
        app.0.join("app.contract"),
        r#"source loadItem() -> string:
  url "https://fixture.invalid/item"

component App:
  resource item = loadItem() as shape string else empty()
  view:
    text item testId="title"
"#,
    )
    .unwrap();
    let test = app.0.join("app.test.contract");
    let source = r#"test "fixture"
  answer fetch "https://fixture.invalid/item" with 200 "\"ok\""
  clock data
  expect request GET "https://fixture.invalid/item"
  expect no requests
  expect text "title" == "ok"
  expect no failures
"#;
    std::fs::write(&test, source).unwrap();
    let receipt = run(&app.0, &["verify"]);
    let fixture = &receipt["result"]["properties"][0];
    assert_eq!(fixture["verdict"], "held", "{receipt}");
    assert_eq!(fact(&receipt, "requests")["verdict"], "unknown");
    std::fs::write(test, source.replace("GET", "POST")).unwrap();
    let receipt = run(&app.0, &["verify"]);
    let failed = &receipt["result"]["properties"][0];
    assert_eq!(failed["verdict"], "false", "{receipt}");
    assert!(failed["detail"]
        .as_str()
        .unwrap()
        .contains("released GET https://fixture.invalid/item"));
    assert_eq!(
        failed["counterexample"]["inputs"],
        serde_json::json!(["open /", "deliver 1 response 200"])
    );
}

#[test]
fn verify_checks_the_transformed_reply_after_the_request_assertion() {
    let app = Copy::of("tests/apps/unnamed", "transform");
    std::fs::write(
        app.0.join("app.contract"),
        r#"type Item = {
  title: string,
}

source loadItem() -> Item:
  url "https://fixture.invalid/item"
  header "X-Client" "fixture"

component App:
  resource item = loadItem() as shape Item else empty(title="")
  resource label = formatTitle(item.title) as shape string else empty()
  view:
    text label testId="title"
"#,
    )
    .unwrap();
    std::fs::write(
        app.0.join("app.ts"),
        "export function formatTitle(title: string): string { return title.toUpperCase(); }",
    )
    .unwrap();
    let test = app.0.join("app.test.contract");
    let source = r#"test "fixture"
  answer fetch "https://fixture.invalid/item" with 200 {"title":"ok"}
  before data
  expect state item.title == ""
  expect text "title" == ""
  expect fetch "https://fixture.invalid/item" has header "x-client"
  clock data
  expect fetch "https://fixture.invalid/item" times == 1
  expect request GET "https://fixture.invalid/item"
  expect no requests
  expect text "title" == "OK"
  expect no failures
"#;
    std::fs::write(&test, source).unwrap();
    let receipt = run(&app.0, &["verify"]);
    assert_eq!(receipt["result"]["properties"][0]["verdict"], "held", "{receipt}");
    std::fs::write(test, source.replace("OK", "wrong")).unwrap();
    let receipt = run(&app.0, &["verify"]);
    let failed = &receipt["result"]["properties"][0];
    assert_eq!(failed["verdict"], "false", "{receipt}");
    assert!(failed["detail"].as_str().unwrap().contains(r#"got Some("OK")"#));
}
