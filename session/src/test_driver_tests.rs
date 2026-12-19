use super::*;
use crate::api::Range;
use crate::test_faults::Release;
use exact_engine_api::{FailureKind, Reply};
use std::path::PathBuf;

struct Dir(PathBuf);

impl Dir {
    fn fresh() -> std::io::Result<Self> {
        tempfile::tempdir().map(|d| Self(d.keep()))
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[path = "test_driver_tests/clock_budget_tests.rs"]
mod clock_budget_tests;
#[path = "test_driver_tests/clock_real_tests.rs"]
mod clock_real_tests;
#[path = "test_driver_tests/clock_until_tests.rs"]
mod clock_until_tests;
#[path = "test_driver_tests/controls_tests.rs"]
mod controls_tests;
#[path = "test_driver_tests/expect_no_failures_tests.rs"]
mod expect_no_failures_tests;
#[path = "test_driver_tests/menu_tests.rs"]
mod menu_tests;
#[path = "test_driver_tests/source_error_code_tests.rs"]
mod source_error_code_tests;
#[path = "test_driver_tests/state_literal_tests.rs"]
mod state_literal_tests;
#[path = "test_driver_tests/tap_name_tests.rs"]
mod tap_name_tests;

#[path = "test_driver_tests/back_guard_tests.rs"]
mod back_guard_tests;
#[path = "test_driver_tests/reload_tests.rs"]
mod reload_tests;

#[path = "test_driver_tests/scrollend_tests.rs"]
mod scrollend_tests;

#[path = "test_driver_tests/authored_scroll_tests.rs"]
mod authored_scroll_tests;
#[path = "test_driver_tests/refusal_tests.rs"]
mod refusal_tests;
#[path = "test_driver_tests/select_text_tests.rs"]
mod select_text_tests;
#[path = "test_driver_tests/toggle_tap_tests.rs"]
mod toggle_tap_tests;

const APP: &str = r#"type Item = {
  title: string,
}

source load() -> Item:
  url "https://fixture.example/item"

component Request:
  resource item = load() as shape Item else empty(title="Loading")
  view:
    column:
      text item.title testId="status"
      if failed(item):
        text "Could not load the item" testId="failure"
"#;

#[test]
fn verification_replay_opens_the_origin_notes_collection() {
    let dir = Dir::fresh().unwrap();
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/origin-notes");
    let app = dir.0.join("app");
    crate::copy_app(&fixture, &app).unwrap();
    let replay = dir.0.join("replay");
    let started = start_replay(
        &replay,
        &app,
        crate::built_carrier(),
        CompileMode::Verification,
    )
    .unwrap();
    let Started::New(handle) = started else {
        panic!("verification must start a fresh session");
    };
    let client = Client::connect(&replay).unwrap();
    assert!(matches!(
        client.call(Op::Open("/".into())).unwrap(),
        Answer::Opened(Ok(_))
    ));
    assert!(find(&client, "add").unwrap().is_some());
    assert!(matches!(
        call(&client, Op::TestValue("draft".into())).unwrap(),
        Answer::TestValue(Err(_))
    ));
    assert!(matches!(
        call(&client, Op::TestDeadline).unwrap(),
        Answer::TestDeadline(Err(_))
    ));
    let check = Op::TestMatches {
        path: "draft".into(),
        comparison: crate::api::TestComparison::Equal(crate::api::TestValue::None),
    };
    assert!(matches!(
        call(&client, check).unwrap(),
        Answer::TestMatches(Err(_))
    ));
    let wait = Step::Clock {
        arg: "until state draft == null within 1".into(),
        span: Default::default(),
    };
    let error = run_step(&client, &wait).unwrap_err();
    assert!(
        error.contains("requires an authored test session"),
        "{error}"
    );
    assert!(matches!(
        call(&client, Op::TestFocus("add".into())).unwrap(),
        Answer::TestFocus(Err(_))
    ));
    assert!(matches!(
        call(&client, Op::DragOffer("add".into())).unwrap(),
        Answer::DragOffer(Err(_))
    ));
    let sources = crate::authored::Sources::read(&app).unwrap();
    let source_revision = sources.publication_contract_revision().unwrap();
    let refusal = client
        .call(Op::MountedAtRevision {
            place: exact_session_host::SourcePosition {
                file: "app.contract".into(),
                line: 18,
                col: Some(7),
            },
            source_revision,
        })
        .unwrap_err();
    assert_eq!(refusal.code, crate::api::Code::EditRefused);
    assert!(refusal
        .message
        .contains("differs from the mounted publication"));
    client.call(Op::Close).unwrap();
    handle.join();
    assert!(app.join(".exact/data").is_dir());
}

#[test]
fn standalone_tests_mount_static_native_styles() {
    let dir = Dir::fresh().unwrap();
    std::fs::write(
        dir.0.join("Badge.contract"),
        br##"component Badge:
  view:
    column rotate="45deg" background-image="linear-gradient(#112233, #445566)":
      text "Pending" testId="label"

test "read the badge":
  expect text "label" == "Pending"
"##,
    )
    .unwrap();
    let outcome = exact_test(&dir.0, "Badge.contract");
    assert_eq!(outcome.text, "1 tests, 0 failed", "{:?}", outcome.findings);
}

#[test]
fn text_assertions_keep_only_authored_spaces_between_runs() {
    let dir = Dir::fresh().unwrap();
    std::fs::write(
        dir.0.join("app.contract"),
        r#"component App:
  view:
    row testId="dose":
      text "Protein "
      text "42"
      text "g"
      text ""
"#,
    )
    .unwrap();
    let file = "app.test.contract";
    std::fs::write(
        dir.0.join(file),
        r#"test "label":
  at "/"
  expect text "dose" == "Protein 42g"
  expect text "dose" == "Protein  42 g "
"#,
    )
    .unwrap();
    let outcome = exact_test(&dir.0, file);
    assert_eq!(
        failures(&outcome)[0].1,
        [r#"expected text "dose" to be "Protein  42 g ", got Some("Protein 42g")"#]
    );
}

#[test]
fn collection_tests_mount_selectable_text() {
    let dir = Dir::fresh().unwrap();
    std::fs::write(
        dir.0.join("app.json"),
        r#"{"app":{"id":"dev.exact.notes","name":"Notes"}}"#,
    )
    .unwrap();
    std::fs::write(
        dir.0.join("app.contract"),
        r#"type Note = { id: string, title: string }
collection notes: Note key id origin:
  order (id)
component Notes:
  view:
    column:
      text "Notes" user-select="text" testId="heading"
      list virtualized=true height=200 estimated-item-height=40:
        for n in notes:
          text n.title
"#,
    )
    .unwrap();
    std::fs::write(
        dir.0.join("app.test.contract"),
        r#"test "read the heading":
  expect text "heading" == "Notes"
"#,
    )
    .unwrap();
    let outcome = exact_test(&dir.0, "app.test.contract");
    assert_eq!(outcome.text, "1 tests, 0 failed", "{:?}", outcome.findings);
}

#[test]
fn shared_fetch_responses_reach_each_fresh_session() {
    let dir = Dir::fresh().unwrap();
    std::fs::write(dir.0.join("app.contract"), APP).unwrap();
    let source = r#"answer fetch "https://fixture.example/" with 500
answer fetch "https://fixture.example/item" method POST with 404
answer fetch "https://fixture.example/item" method GET with 200 {"title":"Saved meal"}
test "shared":
  before data
  expect text "status" == "Loading"
  expect fetch "https://fixture.example/" times == 1
  expect request GET "https://fixture.example/item"
  clock data
  expect state item.title == "Saved meal"
  expect no requests
  expect text "status" == "Saved meal"
test "override":
  answer fetch "https://fixture.example/item" method GET with 200 {"title":"Breakfast"}
  expect text "status" == "Breakfast"
test "fresh":
  expect text "status" == "Saved meal"
"#;
    let mode = CompileMode::Development;
    let tests = parse(&dir.0, source, mode).unwrap();
    assert_eq!(tests.len(), 3);
    for test in tests {
        run(&dir.0, crate::built_carrier(), &test, mode, |_, result| {
            assert!(
                result.failures.is_empty() && result.assertions.is_empty(),
                "{result:?}"
            );
            assert!(matches!(
                result.hits.as_slice(),
                [Hit {
                    reply: Reply::Response { status: 200, .. },
                    ..
                }]
            ));
            Ok(())
        })
        .unwrap();
    }
}

#[test]
fn data_wait_does_not_advance_the_virtual_clock() {
    let dir = Dir::fresh().unwrap();
    std::fs::write(
        dir.0.join("app.contract"),
        r#"component App:
  state phase = "ready"
  action finish:
    phase = "done"
  task later mount:
    after(100, finish)
  view:
    text phase testId="phase"
"#,
    )
    .unwrap();
    std::fs::write(
        dir.0.join("app.test.contract"),
        r#"test "wait without firing the timer":
  clock data
  clock +99
  expect text "phase" == "ready"
  clock +1
  expect text "phase" == "done"
"#,
    )
    .unwrap();
    let outcome = exact_test(&dir.0, "app.test.contract");
    assert!(outcome.findings.is_empty(), "{:?}", outcome.findings);
    assert_eq!(outcome.text, "1 tests, 0 failed");
}

#[test]
fn a_typed_reply_survives_a_real_session_journal_replay() {
    let dir = Dir::fresh().unwrap();
    std::fs::write(dir.0.join("app.contract"), APP).unwrap();
    let script = r#"test "typed reply"
  at "/"
  fail fetch "https://fixture.example/" as decode times 2
  expect tree has "failure"
"#;
    let tests = parse(&dir.0, script, CompileMode::Development).unwrap();
    run(
        &dir.0,
        crate::built_carrier(),
        &tests[0],
        CompileMode::Development,
        |client, run| {
            assert!(
                run.failures.is_empty() && run.assertions.is_empty(),
                "{run:?}"
            );
            assert!(matches!(
                run.hits.as_slice(),
                [Hit {
                    reply: Reply::Failed {
                        kind: FailureKind::Decode,
                        ..
                    },
                    ..
                }]
            ));
            let checkpoint = client.checkpoint();
            let record = || call(client, Op::Record(Range::Since(None))).unwrap();
            let Answer::Record(before) = record() else {
                panic!("no journal")
            };
            assert!(before
                .last()
                .unwrap()
                .input
                .to_string()
                .contains("failed Decode"));
            assert!(matches!(
                call(client, Op::Reopen(checkpoint.clone()))?,
                Answer::Url(_)
            ));
            assert_eq!(client.checkpoint(), checkpoint);
            let Answer::Record(after) = record() else {
                panic!("no journal")
            };
            let inputs = |entries: Vec<crate::api::Recorded>| {
                entries
                    .into_iter()
                    .map(|entry| entry.input.to_string())
                    .collect::<Vec<_>>()
            };
            assert_eq!(inputs(before), inputs(after));
            assert!(find(client, "failure")?.is_some());
            Ok(())
        },
    )
    .unwrap();
}

#[test]
fn an_unused_counted_failure_is_reported_and_a_fresh_test_has_no_arm() {
    let dir = Dir::fresh().unwrap();
    std::fs::write(dir.0.join("app.contract"), APP).unwrap();
    let script = r#"test "never released"
  fail fetch "https://elsewhere.example/" times 1
  expect tree missing "failure"

test "ordinary release"
  expect tree missing "failure"
"#;
    let tests = parse(&dir.0, script, CompileMode::Development).unwrap();
    let suite = crate::startup::SuitePlan::new(true, None);
    for (index, test) in tests.iter().enumerate() {
        run_case(
            (&dir.0, &dir.0),
            crate::built_carrier(),
            test,
            CompileMode::Development,
            Some(&suite),
            |_, run| {
                assert!(run.hits.is_empty() && run.assertions.is_empty(), "{run:?}");
                assert_eq!(run.failures.len(), usize::from(index == 0), "{run:?}");
                if index == 0 {
                    assert!(run.failures[0].contains("matched no release"), "{run:?}");
                }
                Ok(())
            },
        )
        .unwrap();
        // An edit between cases belongs to the next invocation, not this suite.
        std::fs::write(dir.0.join("app.contract"), "invalid").unwrap();
    }
    assert!(CompileMode::Development.engine(&dir.0).is_err());
}

#[test]
fn a_foreign_capability_leaves_the_session_and_the_armed_failure_unchanged() {
    use exact_engine_api::Engine;
    let dir = Dir::fresh().unwrap();
    std::fs::write(dir.0.join("app.contract"), APP).unwrap();
    let tests = parse(
        &dir.0,
        "test \"open\"\n  at \"/\"\n",
        CompileMode::Development,
    )
    .unwrap();
    run(
        &dir.0,
        crate::built_carrier(),
        &tests[0],
        CompileMode::Development,
        |client, result| {
            assert!(result.failures.is_empty());
            let [work] = client.take_work().try_into().unwrap();
            let before = client.checkpoint();
            let faults = Faults::default();
            let mut table = faults.lock();
            assert!(table.arm(&Failure::Fetch(FailureKind::Timeout).step(work.url.clone())));
            assert!(table.deliver(Release::Fetch(&work), |reply| {
                let mut foreign = work.capability.clone();
                foreign.session += 1;
                let verdict = call(
                    client,
                    Op::Answer {
                        capability: foreign,
                        reply,
                    },
                )?;
                assert!(matches!(verdict, Answer::Verdict(Verdict::WrongSession)));
                Err("wrong session".into())
            }));
            assert_eq!(client.checkpoint(), before);
            assert_eq!(table.unmet().len(), 1);
            assert!(table.hits.is_empty());
            Ok(())
        },
    )
    .unwrap();
}

#[test]
fn an_aborted_test_reports_its_unused_failure() {
    let dir = Dir::fresh().unwrap();
    std::fs::write(dir.0.join("app.contract"), APP).unwrap();
    let tests = parse(
        &dir.0,
        r#"test "abort"
  fail fetch "https://elsewhere.example/" as timeout times 1
  tap "missing"
  expect tree has "failure"
"#,
        CompileMode::Development,
    )
    .unwrap();
    run(
        &dir.0,
        crate::built_carrier(),
        &tests[0],
        CompileMode::Development,
        |client, result| {
            assert_eq!(result.failures.len(), 2, "{result:?}");
            assert!(
                result.failures[0].contains("matched no release"),
                "{result:?}"
            );
            assert!(
                result.failures[1].contains("no control \"missing\""),
                "{result:?}"
            );
            assert!(
                result.hits.is_empty() && result.assertions.is_empty(),
                "{result:?}"
            );
            let Answer::Record(turns) = call(client, Op::Record(Range::Since(None)))? else {
                return Err("the session did not return its test record".into());
            };
            assert_eq!(turns.len(), 1, "{turns:?}");
            Ok(())
        },
    )
    .unwrap();
}

#[test]
fn a_spent_reply_uses_up_the_fault_arm_when_its_commit_is_refused() {
    let dir = Dir::fresh().unwrap();
    let source = include_str!("../tests/refused-reply.contract");
    std::fs::write(dir.0.join("app.contract"), source).unwrap();
    let tests = parse(&dir.0, source, CompileMode::Development).unwrap();
    run(
        &dir.0,
        crate::built_carrier(),
        &tests[0],
        CompileMode::Development,
        |client, result| {
            assert!(result.failures.is_empty(), "{result:?}");
            assert_eq!(result.hits.len(), 1, "{result:?}");
            let Answer::Record(before) = call(client, Op::Record(Range::Since(None)))? else {
                return Err("the session did not return its test record".into());
            };
            let checkpoint = client.checkpoint();
            assert!(
                before
                    .last()
                    .unwrap()
                    .commit
                    .to_string()
                    .contains("NonFiniteValue"),
                "{before:?}"
            );
            call(client, Op::Reopen(checkpoint))?;
            let Answer::Record(after) = call(client, Op::Record(Range::Since(None)))? else {
                return Err("the session did not replay its test record".into());
            };
            assert_eq!(before.last().unwrap().commit, after.last().unwrap().commit);
            Ok(())
        },
    )
    .unwrap();
}

#[test]
fn the_failure_test_session_omits_callers_in_verification_mode() {
    let dir = Dir::fresh().unwrap();
    let app = format!(
        "{}\ncomponent Badge\n  props\n    id: string\n  view\n    text id testId=id\n",
        APP.replace(
            "      text item.title testId=\"status\"",
            "      Badge(id=\"a\")\n      Badge(id=\"b\")\n      text item.title testId=\"status\"",
        ),
    );
    std::fs::write(dir.0.join("app.contract"), app).unwrap();
    let source = r#"test "failed request"
  at "/"
  fail fetch "https://fixture.example/" as decode times 1
  expect tree has "failure"
"#;
    let mode = CompileMode::Verification;
    let tests = parse(&dir.0, source, mode).unwrap();
    let check = |mode, expected_callers| {
        run(
            &dir.0,
            crate::built_carrier(),
            &tests[0],
            mode,
            |client, result| {
                assert!(
                    result.failures.is_empty() && result.assertions.is_empty(),
                    "{result:?}"
                );
                assert_eq!(result.hits.len(), 1);
                let mut callers = 0;
                let mut sites = Vec::new();
                for id in ["a", "b"] {
                    let Answer::PublishedSite(Ok((_, site, _))) =
                        call(client, Op::PublishedSite(id.into()))?
                    else {
                        return Err("the badge has no declaration".into());
                    };
                    callers += usize::from(site.instance.is_some());
                    sites.push(site.source);
                }
                assert_eq!(sites[0], sites[1], "the badges share one declaration");
                assert_eq!(callers, expected_callers);
                Ok(())
            },
        )
        .unwrap();
    };
    check(CompileMode::Development, 2);
    check(mode, 0);
}

/// A component file run standalone (LLP 1191 S4b): `Card` owns a resource
/// and a mutation, has no outer `App`, and carries its own tests.
const CARD: &str = r#"type Item = {
  id: string,
  title: string,
}

source item(id: string) -> Item:
  url "https://cards.example/items/{id}"

source rename(id: string, title: string) -> Item:
  url "https://cards.example/items/{id}"
  method "PATCH"
  body json

component Card:
  state id = "a"
  resource shown = item(id) as shape Item else empty(id="", title="Loading")
  mutation saved as shape Item refreshes shown
  action save:
    send saved = rename(id, "Renamed")
  view:
    column:
      text shown.title testId="title"
      text `${failed(shown)}` testId="load-failed"
      text `${failed(saved)}` testId="save-failed"
      button press=save testId="save":
        text "Save"

test "the card shows its stand-in before its reply":
  at "/"
  before data
  expect text "title" == "Loading"

test "the card's own load and save each take their reply":
  fail fetch "https://cards.example/"
  at "/"
  expect text "load-failed" == "true"
  expect text "save-failed" == "false"
  tap "save"
  expect text "save-failed" == "true"
"#;

/// An app beside the component, whose own test would fail if it ran: the
/// component file, not the app, is what a standalone test mounts.
const BESIDE: &str = "component App\n  view\n    text \"app\" testId=\"title\"\n";

fn request(cwd: &Path, file: &str) -> exact_op::Request {
    exact_op::Request {
        verb: "test",
        host: None,
        target: Some(file.into()),
        flags: Default::default(),
        args: Default::default(),
        argv: vec![],
        cwd: cwd.into(),
    }
}

fn exact_test(cwd: &Path, file: &str) -> exact_op::Outcome {
    crate::cli::authored_test(&request(cwd, file))
}

fn card_app(card: &str) -> Dir {
    let dir = Dir::fresh().unwrap();
    std::fs::write(dir.0.join("app.contract"), BESIDE).unwrap();
    std::fs::create_dir(dir.0.join("components")).unwrap();
    std::fs::write(dir.0.join("components/Card.contract"), card).unwrap();
    dir
}

/// The failures of each test the outcome reports, by name.
fn failures(outcome: &exact_op::Outcome) -> Vec<(String, Vec<String>)> {
    let rows = outcome.result["tests"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    (rows.iter())
        .map(|row| {
            let failed = row["failures"].as_array().unwrap().iter();
            let failed = failed.map(|f| f.as_str().unwrap().to_owned());
            (row["name"].as_str().unwrap().to_owned(), failed.collect())
        })
        .collect()
}

#[test]
fn a_component_file_runs_its_own_tests_standalone() {
    let dir = card_app(CARD);
    let outcome = exact_test(&dir.0, "components/Card.contract");
    assert!(outcome.findings.is_empty(), "{:?}", outcome.findings);
    let ran = failures(&outcome);
    assert_eq!(ran.len(), 2, "{ran:?}");
    assert!(ran.iter().all(|(_, f)| f.is_empty()), "{ran:?}");
    assert_eq!(outcome.text, "2 tests, 0 failed");
    // The load, the save, and the reload a failed save reconciles: each
    // asked and each answered, on tickets in that order.
    let injected = outcome.result["tests"][1]["injected"].as_array().unwrap();
    let tickets: Vec<u64> = injected
        .iter()
        .map(|i| i["ticket"].as_u64().unwrap())
        .collect();
    assert_eq!(tickets, [1, 2, 3], "{injected:?}");
    // With no app beside it, the component still runs.
    std::fs::remove_file(dir.0.join("app.contract")).unwrap();
    let alone = exact_test(&dir.0, "components/Card.contract");
    assert_eq!(alone.text, "2 tests, 0 failed", "{:?}", alone.findings);
}

/// Seeds: a failing assertion fails with its counterexample, and a file
/// that cannot run (a root that takes props, no test, no such file) is
/// refused before any session starts, never passed.
#[test]
fn seeded_standalone_component_failures_and_refusals_are_reported() {
    let anchor = "expect text \"title\" == \"Loading\"";
    assert_eq!(CARD.matches(anchor).count(), 1, "the seed's anchor");
    let wrong = CARD.replace(anchor, "expect text \"title\" == \"Renamed\"");
    let outcome = exact_test(&card_app(&wrong).0, "components/Card.contract");
    let ran = failures(&outcome);
    let want = "expected text \"title\" to be \"Renamed\", got Some(\"Loading\")";
    assert_eq!(ran[0].1, [want], "{ran:?}");
    assert_eq!(outcome.text, "2 tests, 1 failed");
    assert!(outcome.findings[0].message.contains(want));

    let missing_id = CARD.replace(anchor, "expect text \"nonexistent\" == \"Loading\"");
    let missing_outcome = exact_test(&card_app(&missing_id).0, "components/Card.contract");
    let missing_ran = failures(&missing_outcome);
    assert_eq!(
        missing_ran[0].1,
        ["expected text \"nonexistent\" to be \"Loading\", but no node has testId \"nonexistent\""]
    );

    let props = "  state id = \"a\"\n";
    assert_eq!(CARD.matches(props).count(), 1, "the seed's anchor");
    let with_props = CARD.replace(props, "  props\n    id: string\n");
    let missing = CARD.split("\ntest ").next().unwrap().to_owned();
    let shape = "item(id) as shape Item else";
    assert_eq!(CARD.matches(shape).count(), 1, "the seed's anchor");
    let unknown = CARD.replace(shape, "item(id) as shape Missing else");
    let url = "source item(id: string) -> Item:\n  url \"https://cards.example/items/{id}\"\n";
    assert_eq!(CARD.matches(url).count(), 1, "the seed's anchor");
    let module = CARD.replace(url, "");
    for (card, file, says) in [
        (unknown.as_str(), "components/Card.contract", "`Missing`"),
        (
            module.as_str(),
            "components/Card.contract",
            "`Card` asks `item`, which only an app's data module answers",
        ),
        (
            with_props.as_str(),
            "components/Card.contract",
            "`Card` takes props (`id`)",
        ),
        (
            missing.as_str(),
            "components/Card.contract",
            "declare at least one test",
        ),
        (
            CARD,
            "components/Gone.contract",
            "components/Gone.contract: ",
        ),
    ] {
        let outcome = exact_test(&card_app(card).0, file);
        assert!(outcome.result.is_null(), "{file}: {:?}", outcome.result);
        let message = &outcome.findings[0].message;
        assert!(message.contains(says), "{says:?}: {message}");
    }
}

/// With no app around it, a named file that cannot run is refused for its
/// own cause, never as a directory with no app: a root that takes props, a
/// file that does not parse, and a missing file. The same component without
/// the defect runs there. Seed, run by hand: looking for the app before the
/// file is classified refuses each as `session.no-app`.
#[test]
fn seeded_standalone_refusals_outside_an_app_name_their_own_cause() {
    let props = "  state id = \"a\"\n";
    let with_props = CARD.replace(props, "  props:\n    id: string\n");
    let view = "  view:\n    column:\n";
    assert_eq!(CARD.matches(view).count(), 1, "the seed's anchor");
    let broken = CARD.replace(view, "  view:\n    column(\n");
    for (card, file, says) in [
        (
            with_props.as_str(),
            "components/Card.contract",
            "`Card` takes props (`id`)",
        ),
        (
            broken.as_str(),
            "components/Card.contract",
            "components/Card.contract: ",
        ),
        (
            CARD,
            "components/Gone.contract",
            "components/Gone.contract: ",
        ),
    ] {
        let dir = card_app(card);
        std::fs::remove_file(dir.0.join("app.contract")).unwrap();
        let outcome = exact_test(&dir.0, file);
        assert!(outcome.result.is_null(), "{file}: {:?}", outcome.result);
        let finding = &outcome.findings[0];
        assert_eq!(
            finding.id,
            exact_diag::ids::SESSION_REFUSED.name,
            "{says}: {finding:?}"
        );
        assert!(
            finding.message.contains(says),
            "{says:?}: {}",
            finding.message
        );
    }
    let dir = card_app(CARD);
    std::fs::remove_file(dir.0.join("app.contract")).unwrap();
    let ran = exact_test(&dir.0, "components/Card.contract");
    assert_eq!(ran.text, "2 tests, 0 failed", "{:?}", ran.findings);
    // `exact test` naming no file, with no app, is a directory with no app.
    let outcome = crate::cli::authored_test(&exact_op::Request {
        target: None,
        ..request(&dir.0, "")
    });
    assert_eq!(outcome.findings[0].id, exact_diag::ids::SESSION_NO_APP.name);
}

/// A component inside an app compiles within that app, alone as through
/// it: `use Item from "../shared/Types.contract"` resolves standalone.
#[test]
fn a_component_file_imports_from_its_app_when_run_standalone() {
    let shape = "type Item = {\n  id: string,\n  title: string,\n}\n\n";
    assert_eq!(CARD.matches(shape).count(), 1, "the shape moved");
    let card = CARD.replace(shape, "use Item from \"../shared/Types.contract\"\n\n");
    let dir = card_app(&card);
    std::fs::create_dir(dir.0.join("shared")).unwrap();
    std::fs::write(dir.0.join("shared/Types.contract"), shape).unwrap();
    let outcome = exact_test(&dir.0, "components/Card.contract");
    assert_eq!(outcome.text, "2 tests, 0 failed", "{:?}", outcome.findings);
    // From inside `components/`, the same file and the same app.
    let inside = exact_test(&dir.0.join("components"), "Card.contract");
    assert_eq!(inside.text, "2 tests, 0 failed", "{:?}", inside.findings);
    // With no app around it, its own directory bounds it, and the import
    // that leaves it is refused by name.
    std::fs::remove_file(dir.0.join("app.contract")).unwrap();
    let alone = exact_test(&dir.0, "components/Card.contract");
    assert!(alone.result.is_null(), "{:?}", alone.result);
    assert_eq!(alone.findings[0].id, exact_diag::ids::SESSION_REFUSED.name);
    let leaves = "`../shared/Types.contract` leaves the app directory";
    assert!(
        alone.findings[0].message.contains(leaves),
        "{:?}",
        alone.findings
    );
}

#[test]
fn hostless_test_runs_type_and_request_assertions_on_notes() {
    let notes = Path::new(env!("CARGO_MANIFEST_DIR")).join("../apps/notes");
    let outcome = exact_test(&notes, "app.test.contract");
    assert!(
        outcome.findings.is_empty(),
        "apps/notes tests must pass under exact test: {:?}",
        outcome.findings
    );
    assert_eq!(outcome.text, "4 tests, 0 failed");
}

#[test]
fn committed_state_assertions_read_the_live_plan() {
    let dir = Dir::fresh().unwrap();
    std::fs::write(
        dir.0.join("app.contract"),
        r#"type Row = { title: string, score: number? }

component App:
  state rows = [Row(title="Hill", score=some(-1.5)), Row(title="Bay", score=none)]
  state visits = 1
  state selected = false
  state blank: string[] = []
  derive cols = some(rows)
  action select:
    selected = true
    visits = visits + 1
  view:
    button "Select" press=select testId="select"
"#,
    )
    .unwrap();
    let script = r#"test "see committed state"
  expect state visits == 1
  expect state cols.0 .title in "Hill" "Peak"
  expect state rows.0 .score >= -1.5
  expect state cols.0 .score <= -1
  expect state cols.1 .score == none
  expect state blank == []
  tap "select"
  expect state selected == true
  expect state visits == 2
"#;
    let mode = CompileMode::Authored;
    let test = parse(&dir.0, script, mode).unwrap().remove(0);
    run(
        &dir.0,
        crate::built_carrier(),
        &test,
        mode,
        |client, observed| {
            assert!(
                observed.assertions.is_empty() && observed.failures.is_empty(),
                "{observed:?}"
            );
            let at = client.checkpoint();
            let answer = call(client, Op::TestValue("visits".into()))?;
            assert!(matches!(
                answer,
                Answer::TestValue(Ok(crate::api::TestValue::Number(2.0)))
            ));
            for path in [
                "rows.01",
                "rows.+0",
                "rows.1.",
                "rows.999999999999999999999999",
            ] {
                assert!(matches!(
                    call(client, Op::TestValue(path.into()))?,
                    Answer::TestValue(Err(_))
                ));
            }
            assert_eq!(client.checkpoint(), at);
            Ok(())
        },
    )
    .unwrap();

    for condition in [
        "visits == \"1\"",
        "rows.0 .score <= -2",
        "cols.1 .score == \"none\"",
        "visits >= 2",
        "visits <= 0",
        "selected == true",
        "rows == []",
        "cols.0 .title in \"Bay\" \"Peak\"",
        "cols.1 .score.extra == none",
        "rows.1 .missing == none",
        "rows.2 == none",
        "unknown == none",
    ] {
        let text = format!("test \"bad observation\"\n  expect state {condition}\n");
        let test = parse(&dir.0, &text, mode).unwrap().remove(0);
        run(
            &dir.0,
            crate::built_carrier(),
            &test,
            mode,
            |_, observed| {
                assert!(observed.failures.is_empty(), "{condition}: {observed:?}");
                assert_eq!(observed.assertions.len(), 1, "{condition}: {observed:?}");
                if condition == "visits == \"1\"" {
                    assert_eq!(
                        observed.assertions[0],
                        r#"state visits: expected == "1", got 1"#
                    );
                }
                assert!(
                    observed.assertions[0].contains(condition.split_whitespace().next().unwrap())
                );
                Ok(())
            },
        )
        .unwrap();
    }
}

#[test]
fn committed_state_assertions_count_a_list_by_its_length() {
    let dir = Dir::fresh().unwrap();
    std::fs::write(
        dir.0.join("app.contract"),
        r#"type Row = { title: string, tags: string[] }
type Shelf = { items: Row[], length: number }

component App:
  state rows = [Row(title="Hill", tags=["steep", "windy"]), Row(title="Bay", tags=["calm"])]
  state blank: string[] = []
  state shelf = Shelf(items=[Row(title="Cove", tags=["near"])], length=7)
  derive cols = some(rows)
  action push:
    rows = rows.concat([Row(title="Peak", tags=["far"])])
  action pop:
    rows = rows.filter(r => r.title != "Hill")
  view:
    column:
      button "Push" press=push testId="push"
      button "Pop" press=pop testId="pop"
"#,
    )
    .unwrap();
    // The last five lines are false or unreadable; every line before them holds.
    let script = r#"test "count committed lists"
  expect state rows.length == 2
  expect state rows.length in 2 3
  expect state cols.length >= 2
  expect state blank.length == 0
  expect state rows.0.tags.length == 2
  expect state shelf.items.length == 1
  expect state shelf.length == 7
  tap "push"
  expect state rows.length == 3
  expect state rows.2.tags.length == 1
  tap "pop"
  expect state rows.length <= 2
  expect state rows.0.title == "Bay"
  expect state rows.length == 3
  expect state rows.length == "2"
  expect state blank.length == []
  expect state rows.length.extra == 2
  expect state rows.foo == 2
"#;
    let mode = CompileMode::Authored;
    let test = parse(&dir.0, script, mode).unwrap().remove(0);
    run(
        &dir.0,
        crate::built_carrier(),
        &test,
        mode,
        |_, observed| {
            assert!(observed.failures.is_empty(), "{observed:?}");
            assert_eq!(
                observed.assertions,
                [
                    "state rows.length: expected == 3, got 2",
                    r#"state rows.length: expected == "2", got 2"#,
                    "state blank.length: expected == [], got 0",
                    r#"state rows.length.extra: cannot read "extra" through a list's length"#,
                    r#"state rows.foo: invalid list index "foo": use a position or `length`"#,
                ]
            );
            Ok(())
        },
    )
    .unwrap();
}

#[test]
fn committed_state_assertions_read_the_collection_engine() {
    let dir = Dir::fresh().unwrap();
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/origin-notes");
    let app = dir.0.join("app");
    crate::copy_app(&fixture, &app).unwrap();
    std::fs::write(
        app.join("app.test.contract"),
        r#"test "draft"
  type "draft" "Hill"
  clock until state draft == "Hill" within 1
  expect state draft == "Hill"
"#,
    )
    .unwrap();
    let outcome = exact_test(&app, "app.test.contract");
    assert!(outcome.findings.is_empty(), "{:?}", outcome.findings);
}

#[test]
fn layout_assertions_read_the_published_scene_after_a_resize() {
    let dir = Dir::fresh().unwrap();
    std::fs::write(
        dir.0.join("app.contract"),
        r#"component App:
  state bounds = ""
  action read:
    let card = frame("card")
    bounds = `${card.x},${card.y} ${card.width}x${card.height} in ${measure("page").width}`
  view:
    column id="page" testId="root":
      column margin-left=12 padding-top=4 testId="outer":
        column id="card" width=80 height=32 testId="meal":
          text "Meal" testId="title"
      button "Read" testId="read" press=read
      text bounds testId="bounds"
"#,
    )
    .unwrap();
    let script = r#"size 320x480
test "nested boxes and resize":
  tap "read"
  expect text "bounds" == "12,4 80x32 in 320"
  expect layout "root" width == 320
  expect layout "meal" width == 80
  expect layout "meal" x == 12
  expect layout "meal" centerY == layout "meal" y + 16
  expect layout "meal" left == layout "outer" left
  expect layout "meal" top == layout "outer" top + 4
  expect layout "meal" centerX == layout "outer" left + 40
  expect layout "meal" height >= 32.25 within 0.25
  expect layout "meal" height == 32.2 within 0.2
  resize 500x600
  tap "read"
  expect text "bounds" == "12,4 80x32 in 500"
  expect layout "root" right == 500
  expect layout "meal" bottom <= layout "outer" top + 36
test "wrong width":
  expect layout "meal" width == 81
test "missing node":
  expect layout "missing" width == 0
test "a small positive offset still matters":
  expect layout "meal" right == layout "meal" right + 0.0000000000000001
test "a container supplies no text baseline":
  expect layout "outer" baseline == 0
"#;
    let mode = CompileMode::Development;
    let tests = parse(&dir.0, script, mode).unwrap();
    for (test, expected) in tests.iter().zip([
        None,
        Some("80"),
        Some("missing"),
        Some("measured 0"),
        Some("baseline"),
    ]) {
        run(&dir.0, crate::built_carrier(), test, mode, |_, result| {
            assert!(result.failures.is_empty(), "{result:?}");
            if let Some(expected) = expected {
                assert_eq!(result.assertions.len(), 1, "{result:?}");
                assert!(result.assertions[0].contains(expected), "{result:?}");
            } else {
                assert!(result.assertions.is_empty(), "{result:?}");
            }
            Ok(())
        })
        .unwrap();
    }
}

/// LLP 1172.008.001 D2: `expect wakelock` reads the session's committed wake result.
#[test]
fn expect_wakelock_reads_the_committed_wake_result() {
    let dir = Dir::fresh().unwrap();
    std::fs::write(
        dir.0.join("app.contract"),
        r#"component Player:
  state playing = false
  state shown = true
  action play:
    playing = !playing
  action hide:
    shown = !shown
  view:
    column:
      button "Play" press=play testId="play"
      button "Hide" press=hide testId="hide"
      column display=(shown ? "flex" : "none"):
        column wakelock=(playing ? "screen" : "none"):
          text "video"

test "held while displayed":
  expect wakelock released
  tap "play"
  expect wakelock held
  tap "hide"
  expect wakelock released
  tap "hide"
  expect wakelock held
  tap "play"
  expect wakelock released
"#,
    )
    .unwrap();
    let outcome = exact_test(&dir.0, "app.contract");
    assert_eq!(outcome.text, "1 tests, 0 failed", "{:?}", outcome.findings);
    // The seeded expectation: the assertion fails when the result disagrees.
    std::fs::write(
        dir.0.join("app.test.contract"),
        "test \"wrong\":\n  expect wakelock held\n",
    )
    .unwrap();
    let outcome = exact_test(&dir.0, "app.test.contract");
    assert_eq!(outcome.text, "1 tests, 1 failed", "{:?}", outcome.findings);
    assert!(
        format!("{:?}", outcome.findings).contains("expected wakelock held"),
        "{:?}",
        outcome.findings
    );
}

#[test]
fn hostless_app_imports_use_fresh_modules_for_each_case() {
    let dir = Dir::fresh().unwrap();
    let write = |name: &str, text: &str| std::fs::write(dir.0.join(name), text).unwrap();
    write(
        "app.json",
        r#"{"app":{"id":"dev.exact.items","name":"Items"}}"#,
    );
    write(
        "app.contract",
        r#"type Item = {
  title: string,
}

component App:
  resource item = load() as shape Item else empty(title="Loading")
  view:
    text item.title testId="status"
"#,
    );
    let entry = "export { load } from './items';";
    write("app.ts", entry);
    let items = r#"let reads = 0;
export function load() { return {title: "Hill " + (++reads)}; }"#;
    write("items.ts", items);
    let source = r#"test "first"
  clock settle
  expect text "status" == "Hill 1"
test "second"
  clock settle
  expect text "status" == "Hill 1"
"#;
    write("app.test.contract", source);
    fn build(app: &Path, declarations: &str, sources: &[String]) -> Result<Vec<u8>, String> {
        assert!(declarations.contains("load"));
        assert_eq!(sources, ["load"]);
        let source =
            std::fs::read_to_string(app.join("items.ts")).map_err(|_| "missing items.ts")?;
        std::fs::remove_file(app.join("items.ts")).unwrap();
        Ok(exact_js_ibex_compile::compile_module("items.ts", &source)
            .unwrap()
            .bytes)
    }
    let build = crate::cli::AppBuilder {
        typescript: build,
        rust: |_, _| Ok(None),
    };
    let suite = crate::startup::SuitePlan::new(true, Some(build));
    let mode = CompileMode::Authored;
    let tests = parse(&dir.0, source, mode).unwrap();
    assert_eq!(tests.len(), 2);
    for (index, test) in tests.iter().enumerate() {
        run_case(
            (&dir.0, &dir.0),
            crate::built_carrier(),
            test,
            mode,
            Some(&suite),
            |_, result| {
                assert!(
                    result.failures.is_empty() && result.assertions.is_empty(),
                    "{result:?}"
                );
                assert_eq!(result.carrier_asks, 1);
                Ok(())
            },
        )
        .unwrap();
        if index == 0 {
            std::fs::remove_file(dir.0.join("app.ts")).unwrap();
        }
    }

    write("app.ts", entry);
    reload_tests::single_test_reload(&dir.0, items, build);
    let refused = crate::cli::test_with_builder(&request(&dir.0, "app.test.contract"), build);
    assert!(
        refused.findings[0].message.contains("missing items.ts"),
        "{refused:?}"
    );
}

#[test]
fn hostless_test_reads_and_types_date_and_time_inputs() {
    let dir = Dir::fresh().unwrap();
    std::fs::write(
        dir.0.join("app.json"),
        r#"{"app":{"id":"com.example.sample","name":"Sample"},"host":{"ios":{}}}"#,
    )
    .unwrap();
    std::fs::write(
        dir.0.join("app.contract"),
        r#"component App:
  state day = "2026-12-06"
  state liveDay = "2026-12-06"
  state log = ""
  state meal = "12:30"
  action pick(value: string):
    day = value
  action edit(value: string):
    liveDay = value
    log = "input " + value
  action commit(value: string):
    log = log + " change " + value
  action pickMeal(value: string):
    meal = value
  view:
    column:
      input type="date" value=day min="2026-01-01" max="2026-12-31" change=pick aria-label="Day" testId="day"
      input type="date" value=liveDay input=edit change=commit aria-label="Live day" testId="live-day"
      input type="date" value=day disabled=true change=pick aria-label="Disabled day" testId="disabled-day"
      input type="date" value=day readonly=true change=pick aria-label="Readonly day" testId="readonly-day"
      input type="time" value=meal change=pickMeal aria-label="Meal" testId="meal"
      text log testId="log"
"#,
    )
    .unwrap();
    std::fs::write(
        dir.0.join("app.test.contract"),
        r#"test "Read the date":
  expect state day == "2026-12-06"
  expect text "day" == "2026-12-06"
  expect text "meal" == "12:30"

test "Change the date":
  type "day" "2026-12-07"
  expect state day == "2026-12-07"
  expect text "day" == "2026-12-07"
  type "day" ""
  expect state day == ""
  expect text "day" == ""
  type "live-day" "2026-12-08"
  expect state liveDay == "2026-12-08"
  expect text "live-day" == "2026-12-08"
  expect text "log" == "input 2026-12-08 change 2026-12-08"
  type "meal" "08:45"
  expect state meal == "08:45"
  expect text "meal" == "08:45"
"#,
    )
    .unwrap();
    let outcome = exact_test(&dir.0, "app.test.contract");
    assert!(
        outcome.findings.is_empty(),
        "date and time hostless tests must pass: {:?}",
        outcome.findings
    );
    assert_eq!(outcome.text, "2 tests, 0 failed");

    // Invalid dates, out-of-range dates, disabled, and readonly date controls are refused.
    std::fs::write(
        dir.0.join("app.test.contract"),
        r#"test "invalid leap day":
  type "day" "2026-02-29"

test "past max":
  type "day" "2027-01-01"

test "disabled date":
  type "disabled-day" "2026-12-07"

test "readonly date":
  type "readonly-day" "2026-12-07"
"#,
    )
    .unwrap();
    let refused = exact_test(&dir.0, "app.test.contract");
    assert_eq!(refused.text, "4 tests, 4 failed", "{:?}", refused.findings);
    assert_eq!(refused.findings.len(), 4, "{:?}", refused.findings);
    for finding in &refused.findings {
        assert!(
            finding
                .message
                .contains("the Contract test's Type was refused"),
            "unexpected finding: {finding:?}"
        );
    }
}

#[test]
fn date_input_commit_survives_checkpoint_reopen_when_change_refuses() {
    let dir = Dir::fresh().unwrap();
    std::fs::write(
        dir.0.join("app.contract"),
        r#"component App:
  state day = "2026-12-06"
  state n = 1
  state log = ""
  action edit(v: string):
    day = v
    n = 0.5
  action commit(parts: string, v: string):
    log = parts + v
  view:
    input type="date" value=day input=edit change=commit(range(n).join(",")) aria-label="Day" testId="day"
"#,
    )
    .unwrap();
    let test = parse(
        &dir.0,
        "test \"boot\":\n  expect state day == \"2026-12-06\"\n",
        CompileMode::Authored,
    )
    .unwrap()
    .remove(0);
    run(
        &dir.0,
        crate::built_carrier(),
        &test,
        CompileMode::Authored,
        |client, result| {
            assert!(
                result.assertions.is_empty() && result.failures.is_empty(),
                "{result:?}"
            );
            let before = client.checkpoint();
            let node = find(client, "day")?.expect("date node");
            assert!(matches!(
                call(
                    client,
                    Op::Input(Event::Text {
                        node,
                        text: "2026-12-07".into()
                    })
                )?,
                Answer::Verdict(Verdict::Accepted)
            ));
            let after = client.checkpoint();
            assert_ne!(after, before, "committed input must advance the checkpoint");
            assert!(matches!(
                call(client, Op::Reopen(after.clone()))?,
                Answer::Url(_)
            ));
            assert_eq!(client.checkpoint(), after);
            assert!(matches!(
                call(client, Op::TestValue("day".into()))?,
                Answer::TestValue(Ok(crate::api::TestValue::Text(ref s))) if s == "2026-12-07"
            ));
            assert!(matches!(
                call(client, Op::TestValue("n".into()))?,
                Answer::TestValue(Ok(crate::api::TestValue::Number(v))) if (v - 0.5).abs() < 1e-9
            ));
            assert!(matches!(
                call(client, Op::TestValue("log".into()))?,
                Answer::TestValue(Ok(crate::api::TestValue::Text(ref s))) if s.is_empty()
            ));
            assert!(matches!(
                call(client, Op::Reopen(before.clone()))?,
                Answer::Url(_)
            ));
            assert!(matches!(
                call(client, Op::TestValue("day".into()))?,
                Answer::TestValue(Ok(crate::api::TestValue::Text(ref s))) if s == "2026-12-06"
            ));
            Ok(())
        },
    )
    .unwrap();
}

#[test]
fn authored_drag_reads_the_live_offer_without_lifting_the_link() {
    let app = r#"component App:
  state active = true
  state lifted = false
  action switchOff:
    active = false
  action lift:
    lifted = true
  view:
    column:
      link href="/one" testId="card" draggable=active dataTransfer=DataTransfer(text="Café", html="<b>Café</b>", pictures=["assets/a.jpg"], type="x-exact/place", data="É1") dragstart=lift:
        text "A different caption"
      link href="/two" testId="photos" draggable=true dataTransfer=DataTransfer(files=["assets/a.jpg", "assets/b b.png"], names=["A", "B"]):
        text "Photos"
      button "Hide" testId="off" press=switchOff
"#;
    let script = r#"test "live"
  clock settle
  expect drag "card" has "text/plain" == "Café"
  expect drag "card" has "text/html" == "<b>Café</b>"
  expect drag "card" has "x-exact/place" == "É1"
  expect drag "card" missing "image/jpeg"
  expect drag "photos" has "image/jpeg" name "A.jpg"
  expect drag "photos" has "image/png" name "B.png"
  expect drag "photos" missing "text/plain"
  expect state lifted == false
  tap "off"
  clock settle
  expect drag "card" none
"#;
    let dir = Dir::fresh().unwrap();
    std::fs::write(dir.0.join("app.contract"), app).unwrap();
    std::fs::create_dir(dir.0.join("assets")).unwrap();
    for file in ["a.jpg", "b b.png"] {
        std::fs::write(dir.0.join("assets").join(file), [1]).unwrap();
    }
    let run = |src: &str| {
        std::fs::write(dir.0.join("app.test.contract"), src).unwrap();
        exact_test(&dir.0, "app.test.contract")
    };
    let result = run(script);
    assert!(result.findings.is_empty(), "{:?}", result.findings);
    for (before, after) in [
        ("Café", "Cafe"),
        ("É1", "É2"),
        (r#"missing "image/jpeg""#, r#"has "image/jpeg""#),
        ("B.png", "A.jpg"),
        (r#""card" none"#, r#""gone" none"#),
        (r#""card" none"#, r#""photos" none"#),
    ] {
        let changed = script.replacen(before, after, 1);
        let failed = run(&changed);
        assert!(!failed.findings.is_empty(), "{after}");
    }
    std::fs::remove_file(dir.0.join("assets/b b.png")).unwrap();
    let bad = run(script);
    assert!(
        bad.findings
            .iter()
            .any(|f| f.message.contains("invalid bundled drag file")),
        "{:?}",
        bad.findings
    );
}
