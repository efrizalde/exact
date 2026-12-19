//! The operation table's own checks: its budgets (P17), its generated
//! reference page (P15), and every verb's passing envelope against the
//! schema generated from its row.

#[path = "table/android.rs"]
mod android;
#[path = "table/authored.rs"]
mod authored;
#[path = "table/ios.rs"]
mod ios;
#[path = "table/macos.rs"]
mod macos;
#[path = "support/mobile.rs"]
mod mobile;
#[path = "table/reference.rs"]
mod reference;
mod support;
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[path = "table/updates.rs"]
mod updates;
#[path = "table/vectors.rs"]
mod vectors;

use exact_cli::table::{BUDGET, OPERATIONS};
use exact_op::{Envelope, Verdict};
use sha2::{Digest, Sha256};
use support::{validate, Scratch, GOVERNED_DOC};

type Files<'a> = &'a [(&'a str, &'a [u8])];

fn run(line: &str, files: &[(&str, &[u8])]) -> (Envelope, Scratch) {
    let scratch = Scratch::new(files);
    let args: Vec<String> = line.split_whitespace().skip(1).map(String::from).collect();
    (exact_cli::run(&args, &scratch.0), scratch)
}

#[test]
fn android_check_accepts_image_error_handlers() {
    let source = br#"component App:
  state status = "pending"
  action failed(message: string):
    status = message
  view:
    column:
      image "https://example.com/photo.png" width=48 height=48 aria-label="Photo" error=failed
      text status
"#;
    let (out, _) = run("exact check android", &[("app.contract", source)]);
    assert_eq!(out.exit_code, 0, "{:?}", out.findings);
}

#[test]
fn migration_checklist_inspects_the_named_project_without_writing() {
    let old = b"shape Entry\n  id: string\n\ncomponent App\n  view\n    text \"Hello\"\n";
    let copy = b"type Entry = { id: string }\ncomponent App:\n  state entry = Entry(id=\"a\")\n  derive next = Entry(entry, id=\"b\")\n  view:\n    text next.id\n";
    let manifest = br#"{
        "app": {"id": "example.diary", "name": "Diary"},
        "intents": {"tools": {"log": {
            "title": "Log",
            "apple": {"systemImage": "pencil", "openOnFailure": true, "tool": "log"},
            "parameters": {"meal": {"title": "Meal", "prompt": "Which meal?"}}
        }}}
    }"#;
    let digest = format!("{:x}", Sha256::digest(manifest));
    let (out, dir) = run(
        "exact migrate port --from-exact2",
        &[
            ("port/app.json", manifest),
            ("port/.shells/app-source.sha256", digest.as_bytes()),
            (
                "port/.shells/app.json",
                br#"{"app":{"id":"example.diary","name":"Diary"}}"#,
            ),
            ("port/views/welcome.contract", old),
            ("port/copy.contract", copy),
            ("port/broken.contract", b"component :\n"),
            (
                "port/current.contract",
                b"component App:\n  view:\n    text \"Hi\"\n",
            ),
            ("port/node_modules/old.contract", old),
            ("outside.contract", old),
        ],
    );
    let steps = out.result["checklist"].as_array().unwrap();
    let steps = steps
        .iter()
        .map(|s| s.as_str().unwrap())
        .collect::<Vec<_>>()
        .join("\n");
    let manifest_steps: Vec<_> = steps
        .lines()
        .filter(|s| s.starts_with("app.json"))
        .collect();
    assert_eq!(manifest_steps.len(), 4, "{steps}");
    assert!(
        manifest_steps.iter().all(|step| !step.contains("Replace")),
        "{steps}"
    );
    for pointer in [
        "apple/openOnFailure",
        "apple/systemImage",
        "apple/tool",
        "parameters/meal/prompt",
    ] {
        assert!(
            manifest_steps
                .iter()
                .any(|s| s.starts_with(&format!("app.json#/intents/tools/log/{pointer}: "))),
            "{steps}"
        );
    }
    assert_eq!(
        std::fs::read(dir.0.join("port/app.json")).unwrap(),
        manifest
    );
    assert!(steps.contains("views/welcome.contract: ready"), "{steps}");
    assert!(steps.contains("broken.contract:1:"), "{steps}");
    assert!(steps.contains("copy.contract: ready"), "{steps}");
    assert_eq!(
        std::fs::read(dir.0.join("port/copy.contract")).unwrap(),
        copy
    );
    for absent in ["current.contract", "outside.contract", "node_modules"] {
        assert!(!steps.contains(absent), "{steps}");
    }
    assert_eq!(
        std::fs::read(dir.0.join("port/views/welcome.contract")).unwrap(),
        old
    );
}

#[test]
fn macos_check_uses_appkit_for_pointer_handlers_and_text_fields() {
    let app = br#"component App:
  state x = 0
  action track(e: PointerEvent):
    x = e.clientX
  view:
    column pointerdown=track:
      input aria-label="Query" caret-color="AccentColor" outline="none"
"#;
    let files: Files = &[("app.contract", app)];
    let (mac, _) = run("exact check macos", files);
    assert_eq!(mac.verdict, Verdict::Pass, "{:?}", mac.findings);
    for cmd in ["exact check android", "exact check ios"] {
        let (other, _) = run(cmd, files);
        for (key, line) in [("handlers.event.pointerdown", 6), ("style.caret_color", 7)] {
            assert_eq!(
                finding_sites(&other, key),
                [("app.contract", line)],
                "{cmd}"
            );
        }
    }
}

fn finding<'a>(out: &'a Envelope, key: &str) -> Option<&'a exact_diag::Diagnostic> {
    out.findings
        .iter()
        .find(|f| f.actual.as_deref() == Some(key))
}

fn finding_sites<'a>(out: &'a Envelope, key: &str) -> Vec<(&'a str, usize)> {
    let finding = finding(out, key).unwrap_or_else(|| panic!("missing {key}: {:?}", out.findings));
    finding
        .range
        .iter()
        .chain(finding.related.iter().map(|loc| &loc.range))
        .map(|r| (r.file.as_str(), r.line))
        .collect::<Vec<_>>()
}

#[test]
fn named_source_checks_locate_the_unsupported_sqlite_grant() {
    let contract = b"component App:\n  resource answer = probe() as shape string else empty()\n  view:\n    text answer\n";
    let entry = br#"import type { Storage } from './app.contract';
export const grants = "sqlite.open app:/data/probe.db";
export function probe() { return "ready"; }"#;
    let files: Files = &[("app.contract", contract), ("app.ts", entry)];
    for command in [
        "exact check ios",
        "exact check android",
        "exact check --strict",
    ] {
        let (out, _) = run(command, files);
        assert_eq!(out.exit_code, 1, "{command}: {:?}", out.findings);
        assert_eq!(finding_sites(&out, "contract-ts-grants"), [("app.ts", 2)]);
        let error = finding(&out, "contract-ts-grants").unwrap();
        assert!(error.message.contains("sqlite.open"));
    }
    let static_view = b"component App:\n  view:\n    text \"Ready\"\n";
    let plain: Files = &[("app.contract", static_view), files[1]];
    assert_eq!(run("exact check ios", plain).0.exit_code, 0);
}

#[test]
fn macos_check_locates_refresh_and_active_motion_alongside_engine_refusals() {
    let panel = br#"keyframes show:
  from opacity=0
  to opacity=1

component Panel:
  state busy = false
  action load:
    busy = true
  view:
    column:
      scroll(
        height=120,
        refresh=load,
      ):
        text "First"
      scroll(
        height=120,
        refreshing=busy,
      ):
        text "Second"
      button -exact-press-opacity=0.7:
        text "Press"
      button -exact-press-opacity=1:
        text "Inert"
      box animation="show 200ms linear forwards":
        text "Fade"
      box animation="none":
        text "Still"
      button "Notes" user-select="text"
      box animation=(busy ? "show 200ms linear" : "shrink 250ms linear"):
        text "Enter"
      box -exact-exit-animation="shrink 200ms linear forwards":
        text "Exit"

keyframes shrink:
  to scale=0.5
"#;
    let entry = b"use Panel from \"./Panel.contract\"\ncomponent App:\n  view:\n    Panel()\n";
    let (out, _) = run(
        "exact check macos",
        &[("app.contract", entry), ("Panel.contract", panel)],
    );
    let uses = |key| finding_sites(&out, key);
    assert_eq!(
        uses("host.macos.pull-to-refresh"),
        [("Panel.contract", 13), ("Panel.contract", 18)]
    );
    assert_eq!(uses("host.macos.press-feedback"), [("Panel.contract", 21)]);
    assert_eq!(
        uses("host.macos.keyframe-animations"),
        [("Panel.contract", 30), ("Panel.contract", 32)]
    );
    assert_eq!(uses("value.style.user_select"), [("Panel.contract", 29)]);
    assert_eq!(out.result["errors"], 4, "{:?}", out.findings);
    if cfg!(target_os = "macos") {
        let (build, scratch) = run(
            "exact build macos --release --unsigned",
            &[("app.contract", entry), ("Panel.contract", panel)],
        );
        assert_eq!(build.verdict, Verdict::Findings, "{:?}", build.findings);
        for key in [
            "host.macos.pull-to-refresh",
            "host.macos.press-feedback",
            "host.macos.keyframe-animations",
        ] {
            let check_finding = out
                .findings
                .iter()
                .find(|f| f.actual.as_deref() == Some(key))
                .unwrap();
            let build_finding = build
                .findings
                .iter()
                .find(|f| f.actual.as_deref() == Some(key))
                .unwrap();
            assert_eq!(build_finding.range, check_finding.range);
            assert_eq!(build_finding.related, check_finding.related);
        }
        assert!(!scratch.0.join(".exact/build/macos").exists());
    }
}

#[test]
fn ios_check_locates_each_unpresented_control_alongside_engine_refusals() {
    let app = br#"component App:
  view:
    column:
      input type="datetime-local" aria-label="Start"
      input type="file" aria-label="Attachment"
      input type="datetime-local" aria-label="End"
      button "Notes" user-select="text"
"#;
    let (out, _) = run("exact check ios", &[("app.contract", app)]);
    let uses = |key| finding_sites(&out, key);
    assert_eq!(
        uses("host.ios.unpresented-control.datetime-local"),
        [("app.contract", 4), ("app.contract", 6)]
    );
    assert!(finding(&out, "host.ios.unpresented-control.file").is_none());
    assert_eq!(uses("value.style.user_select"), [("app.contract", 7)]);
    assert_eq!(out.result["errors"], 2, "{:?}", out.findings);
}

#[test]
fn ios_check_locates_repeated_roles_and_a_popover_alongside_engine_refusals() {
    let app = br#"component App:
  view:
    main:
      row(role="article"):
        text("First")
      row(role="article"):
        text("Second")
      column(id="help", popover="auto"):
        text("Help")
      button("Notes", user-select="text")
"#;
    let (out, _) = run("exact check ios", &[("app.contract", app)]);
    let lines = |key: &str| {
        let found = out
            .findings
            .iter()
            .filter(|f| f.actual.as_deref() == Some(key))
            .collect::<Vec<_>>();
        assert_eq!(found.len(), 1, "{key}: {:?}", out.findings);
        found[0]
            .range
            .iter()
            .chain(found[0].related.iter().map(|loc| &loc.range))
            .map(|r| r.line)
            .collect::<Vec<_>>()
    };
    assert_eq!(lines("host.ios.unpresented-role.article"), [4, 6]);
    assert_eq!(lines("host.ios.unpresented-popover"), [8]);
    assert_eq!(lines("value.style.user_select"), [10]);
}

#[test]
fn ios_text_and_input_wrap_anywhere() {
    let app = br#"component App:
  view:
    column:
      input aria-label="Name" value="" overflow-wrap="anywhere"
      text "Unbreakable" overflow-wrap="anywhere"
"#;
    assert_eq!(
        run("exact check ios", &[("app.contract", app)]).0.verdict,
        Verdict::Pass
    );
}

#[test]
fn ios_and_web_share_platform_and_compositor_styles() {
    let app = br#"type Page = { platform: string }
component App:
  resource page = exactPage() as shape Page
  state factor = 1
  action enlarge:
    factor = 1.25
  view:
    column scale=factor corner-shape="squircle" border-radius=16 touch-action="pan-y" transition="scale 200ms ease":
      button page.platform press=enlarge
"#;
    for cmd in ["exact check ios", "exact check web"] {
        let answer = run(
            cmd,
            &[
                ("app.contract", app),
                (
                    "app.json",
                    br#"{"name":"Cards","app":{"id":"dev.exact.cards","name":"Cards"}}"#,
                ),
            ],
        )
        .0;
        assert_eq!(answer.verdict, Verdict::Pass, "{:?}", answer.findings);
    }
}

#[test]
fn verbs_and_help_bytes_are_within_their_budget() {
    let verbs = OPERATIONS.len();
    let bytes = exact_cli::help::total_bytes();
    println!(
        "verbs: {verbs} of {}; help bytes: {bytes} of {}",
        BUDGET.verbs, BUDGET.help_bytes
    );
    assert!(
        verbs <= BUDGET.verbs,
        "{verbs} verbs exceed the budget of {} in cli/tables/operations.toml",
        BUDGET.verbs
    );
    assert!(
        bytes <= BUDGET.help_bytes,
        "help is {bytes} bytes, over the budget of {} in cli/tables/operations.toml; shorten it, or raise \
         the budget there with the reason",
        BUDGET.help_bytes
    );
}

#[test]
fn the_reopen_schema_admits_scoped_text_verification() {
    let (ops, _) = run("exact ops reopen", &[]);
    let schema = &ops.result["operations"][0]["output_schema"];
    for verified in [false, true] {
        let result = serde_json::json!({
            "checkpoint": "1.0000000000000001", "url": "/", "text_verified": verified
        });
        let mut errors = vec![];
        support::check(
            schema,
            &schema["properties"]["result"],
            &result,
            "$.result",
            &mut errors,
        );
        assert!(errors.is_empty(), "{errors:?}");
    }
}

#[cfg(unix)]
#[test]
fn the_test_operation_describes_a_mixed_suite() {
    let app = b"component App:\n  view:\n    text \"Hello\" testId=\"greeting\"\n";
    let suite = br#"test "present"
  expect text "greeting" == "Hello"
test "mismatch"
  expect text "greeting" == "Goodbye"
test "on device" on ios
  expect text "greeting" == "Hello"
"#;
    let (out, _) = run(
        "exact test --json",
        &[("app.contract", app), ("app.test.contract", suite)],
    );
    assert_eq!(out.exit_code, 1, "{:?}", out.findings);
    let tests = out.result["tests"].as_array().unwrap();
    assert_eq!(tests.len(), 3);
    assert!(tests[0]["checkpoint"].is_string());
    assert_eq!(tests[0]["failures"], serde_json::json!([]));
    assert!(tests[1]["failures"][0].is_string());
    assert_eq!(tests[2]["unknown"], "requires a host from ios");
    assert_eq!(tests[2]["inputs"], serde_json::json!([]));
    assert!(tests[2]["checkpoint"].is_null());

    let (ops, _) = run("exact ops test --json", &[]);
    let op = &ops.result["operations"][0];
    let errors = validate(&op["output_schema"], &serde_json::to_value(&out).unwrap());
    assert!(errors.is_empty(), "{errors:?}");
    let refusals = op["refusals"].as_array().unwrap();
    for id in ["verify.false", "verify.incomplete"] {
        assert!(out.findings.iter().any(|f| f.id == id), "missing {id}");
        assert!(refusals.iter().any(|r| r == id), "undeclared {id}");
    }
}

const RECORDS_WITH_AN_EDIT: &str = r#"{
  "findings": [{
    "id": "example.rename", "class": "finding", "severity": "error", "message": "m",
    "range": null, "lost": null, "expected": null, "actual": null, "related": [], "host_fact": null,
    "fixes": [{ "title": "Make it green", "applicability": "machine-applicable", "action": { "kind": "edit",
      "files": [{ "file": "notes.txt", "revision": "REV", "replacements": [{ "start": 9, "end": 13, "text": "green" }] }] } }],
    "doc": "d", "consequences": []
  }, {
    "id": "example.step", "class": "finding", "severity": "warning", "message": "m",
    "range": null, "lost": null, "expected": null, "actual": null, "related": [], "host_fact": null,
    "fixes": [{ "title": "Look", "applicability": "none", "action": { "kind": "command", "argv": ["exact", "help"] } }],
    "doc": "d", "consequences": []
  }],
  "receipt": { "argv": ["exact", "check"] }
}"#;

fn records(content: &str) -> String {
    RECORDS_WITH_AN_EDIT.replace("REV", &exact_diag::revision(content.as_bytes()))
}

#[test]
fn every_verb_passes_with_an_envelope_its_schema_accepts() {
    let fix_records = records("colour = blue\n");
    let fix_files: &[(&str, &[u8])] = &[
        ("notes.txt", b"colour = blue\n"),
        ("records.json", fix_records.as_bytes()),
    ];
    let governed: &[(&str, &[u8])] = &[
        ("llp/1177-exact3.rfc.md", GOVERNED_DOC.as_bytes()),
        ("src/lib.rs", b"//! The library (LLP 1177 \xc2\xa72).\n"),
    ];
    let signed = mobile::Pair::valid();
    let updates = signed.inputs();
    let cases: &[(&str, Files)] = &[
        ("exact help", &[]),
        ("exact help fix", &[]),
        ("exact fix --help", &[]),
        ("exact --help", &[]),
        ("exact version", &[]),
        ("exact ops", &[]),
        ("exact ops explain", &[]),
        ("exact explain", &[]),
        ("exact explain fix.stale-revision", &[]),
        ("exact fix records.json --dry-run", fix_files),
        ("exact fix records.json", fix_files),
        ("exact governs src", governed),
        (
            "exact fmt app.contract --check",
            &[("app.contract", b"component Example\n  view\n    text \"hi\"\n")],
        ),
        (
            "exact check app.contract",
            &[("app.contract", b"component Example\n  view\n    text \"hi\"\n")],
        ),
        ("exact check --grammar-textmate", &[]),
        ("exact check --grammar-treesitter", &[]),
        ("exact module new barcode", &[("app.json", b"{}")]),
        ("exact setup --check", &[]),
        (
            "exact build web --release --profile direct",
            &[
                (
                    "app.contract",
                    b"component Example:\n  view:\n    text \"Hello\"\n",
                ),
                (
                    "app.json",
                    b"{\"name\":\"Example\",\"app\":{\"id\":\"com.exact.example\",\"name\":\"Example\"}}\n",
                ),
            ],
        ),
        (
            "exact release android",
            &[("app.contract", b"component Example\n  view\n    text \"hi\"\n")],
        ),
        ("exact push --check --profile app-store", &[]),
        (mobile::CHECK, &updates),
        (
            "exact symbolicate fault.json --symbols symbols.json",
            &[
                (
                    "fault.json",
                    br#"{"identity":{"release_id":"r1","binary_digest":"b1","bundle_digest":"u1","platform":"ios","target_arch":"aarch64-apple-ios"},"timestamp_ms":1,"fault":{"kind":"contract-plan-site","site_id":1,"refusal_code":"E"}}"#,
                ),
                (
                    "symbols.json",
                    br#"{"bundle_digest":"u1","binary_digest":"b1","plan_sites":{"1":{"file":"app.contract","line":1,"column":1,"symbol":null}},"ibex_offsets":{},"rust_files":{},"game_sites":{}}"#,
                ),
            ],
        ),
        ("exact migrate --from-exact2", &[]),
        ("exact migrate --stability-inventory", &[]),
        ("exact feedback status", &[]),
        (
            "exact test",
            &[
                (
                    "app.contract",
                    b"component Example
  view
    text \"Hello\" testId=\"greeting\"
",
                ),
                (
                    "app.test.contract",
                    b"test \"greeting\"
  expect tree has \"greeting\"
",
                ),
            ],
        ),
        (
            "exact dev --once",
            &[
                (
                    "app.contract",
                    b"component Example
  view
    text \"Hello\" testId=\"greeting\"
",
                ),
                (
                    "app.json",
                    b"{\"name\":\"Example\",\"app\":{\"id\":\"com.exact.example\",\"name\":\"Example\"}}\n",
                ),
            ],
        ),
    ];
    let mut covered = std::collections::BTreeSet::new();
    let mut failures = Vec::new();
    for (line, files) in cases {
        let (envelope, _scratch) = run(line, files);
        let verb = envelope.verb.clone().unwrap();
        covered.insert(verb.clone());
        if cfg!(not(unix)) && verb == "test" {
            assert_eq!(envelope.verdict, Verdict::Usage);
            assert_eq!(envelope.exit_code, Verdict::Usage.exit_code());
            assert_eq!(envelope.findings[0].id, "cli.host-unsupported");
        } else if envelope.verdict != Verdict::Pass || envelope.exit_code != 0 {
            failures.push(format!(
                "`{line}`: {:?}\n{:#?}",
                envelope.verdict, envelope.findings
            ));
        }
        let schema = exact_cli::schema::output(exact_cli::operation(&verb).unwrap());
        let json = serde_json::to_value(&envelope).unwrap();
        for e in validate(&schema, &json) {
            failures.push(format!("`{line}`: {e}"));
        }
        let input = exact_cli::schema::input(exact_cli::operation(&verb).unwrap());
        for e in validate(&input, &envelope.receipt.input) {
            failures.push(format!("`{line}` input: {e}"));
        }
    }
    // A verb that reaches a session runs through the built binary, against a running
    // session, in session/tests/notes_cli.rs, with its envelope checked by these schemas.
    let session =
        |op: &exact_cli::spec::OpSpec| op.refusals.iter().any(|id| id.name.starts_with("session."));
    // The update envelope comes from the built command and a signed origin
    // in toolchain/tests/publish_test.py.
    for op in OPERATIONS
        .iter()
        .filter(|op| !session(op) && op.verb != "update")
    {
        if !covered.contains(op.verb) {
            failures.push(format!("no case runs `{}`", op.verb));
        }
    }
    assert!(failures.is_empty(), "\n{}", failures.join("\n"));
}

#[test]
fn fix_writes_the_edit_and_lists_the_rest_as_next() {
    let content = records("colour = blue\n");
    let files: &[(&str, &[u8])] = &[
        ("notes.txt", b"colour = blue\n"),
        ("records.json", content.as_bytes()),
    ];

    let (dry, scratch) = run("exact fix records.json --dry-run", files);
    assert_eq!(
        std::fs::read_to_string(scratch.0.join("notes.txt")).unwrap(),
        "colour = blue\n"
    );
    assert!(dry.artifacts.is_empty());
    assert_eq!(dry.result["files"][0]["outcome"], "would-apply");
    assert_eq!(dry.verdict, Verdict::Pass);

    let (done, scratch) = run("exact fix records.json", files);
    assert_eq!(
        std::fs::read_to_string(scratch.0.join("notes.txt")).unwrap(),
        "colour = green\n"
    );
    assert_eq!(
        done.artifacts[0].revision,
        exact_diag::revision(b"colour = green\n")
    );
    assert_eq!(done.result["items"][0]["record"], "example.rename");
    assert_eq!(done.result["items"][0]["outcome"], "applied");
    assert_eq!(done.result["items"].as_array().unwrap().len(), 1);
    assert_eq!(done.next[0].argv, ["exact", "help"]);
    assert_eq!(done.verdict, Verdict::Pass);
    assert_eq!(
        std::fs::read_dir(&scratch.0).unwrap().count(),
        2,
        "no temporary file is left"
    );
}

#[test]
fn a_stale_envelope_suggests_the_command_that_produced_it() {
    let content = records("colour = red\n");
    let files: &[(&str, &[u8])] = &[
        ("notes.txt", b"colour = blue\n"),
        ("records.json", content.as_bytes()),
    ];
    let (envelope, scratch) = run("exact fix records.json", files);
    assert_eq!(
        std::fs::read_to_string(scratch.0.join("notes.txt")).unwrap(),
        "colour = blue\n"
    );
    assert_eq!(envelope.findings[0].id, "fix.stale-revision");
    let rerun = envelope.next.iter().find(|n| n.argv == ["exact", "check"]);
    assert_eq!(
        rerun.map(|n| n.applicability),
        Some(exact_diag::Applicability::PossiblyWrong)
    );
    assert_eq!(
        (envelope.verdict, envelope.exit_code),
        (Verdict::Findings, 1)
    );
}

/// The schema of `fix`'s output, and so the reference page, states the
/// result's model in the words `exact explain fix.io-failed` prints.
#[test]
fn fix_states_its_model_in_the_same_words_in_its_schema_and_its_rule() {
    let words = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    let schema = exact_cli::schema::output(exact_cli::operation("fix").unwrap());
    let said = schema["properties"]["result"]["anyOf"][1]["description"].as_str();
    let said = said.expect("the result schema has a description");
    let rule = exact_diag::catalog::find("fix.io-failed").unwrap().rule;
    assert_eq!(words(said), words(rule));
}

#[test]
fn dev_refuses_unsupported_registered_host_without_session_engine_wording() {
    let (envelope, _) = run("exact dev android", &[]);
    assert_eq!(envelope.verdict, Verdict::Usage);
    assert_eq!(envelope.findings[0].id, "cli.host-unsupported");
    let rendered = exact_cli::render::envelope(&envelope);
    assert!(
        !rendered.contains("session's engine"),
        "dev must not suggest using the session's engine:\n{rendered}"
    );
}

#[test]
fn build_macos_dmg_and_sign_identity_refusal_matrix_and_plan_contract() {
    let app: &[(&str, &[u8])] = &[("app.contract", b"component App\n  view\n    text \"hi\"\n")];

    // `--dmg` on non-macos host is refused loudly.
    let (web_dmg, _) = run("exact build web --release --dmg", app);
    assert_eq!(web_dmg.verdict, Verdict::Usage);
    assert_eq!(web_dmg.findings[0].id, "cli.host-unsupported");

    // `--sign-identity` on non-macos host is refused loudly.
    let (ios_sign, _) = run("exact build ios --release --sign-identity DevID", app);
    assert_eq!(ios_sign.verdict, Verdict::Usage);
    assert_eq!(ios_sign.findings[0].id, "cli.host-unsupported");

    // `--dmg` without `--release` on macOS is refused loudly.
    let (dev_dmg, _) = run("exact build macos --dmg", app);
    assert_eq!(dev_dmg.verdict, Verdict::Usage);
    assert_eq!(dev_dmg.findings[0].id, "cli.argument-malformed");

    // `--sign-identity` without `--release` on macOS is refused loudly.
    let (dev_sign, _) = run("exact build macos --sign-identity DevID", app);
    assert_eq!(dev_sign.verdict, Verdict::Usage);
    assert_eq!(dev_sign.findings[0].id, "cli.argument-malformed");

    // `--sign-identity` combined with `--unsigned` is refused loudly.
    let (both, _) = run(
        "exact build macos --release --unsigned --sign-identity DevID",
        app,
    );
    assert_eq!(both.verdict, Verdict::Usage);
    assert_eq!(both.findings[0].id, "cli.argument-malformed");

    // `--plan` dry-run with `--dmg` passes with schema-valid null packaging fields and `distributable: false`.
    let (plan, _) = run("exact build macos --release --dmg --plan", app);
    assert_eq!(plan.verdict, Verdict::Pass, "{:#?}", plan.findings);
    if !cfg!(target_os = "macos") {
        assert_eq!(
            plan.result.get("build_mode"),
            Some(&serde_json::Value::Null)
        );
        let (build, _) = run("exact build macos --release --unsigned", app);
        assert_ne!(build.verdict, Verdict::Pass);
        assert!(build.findings[0].message.contains("Xcode"));
    }
    assert_eq!(plan.result["dmg"], serde_json::Value::Null);
    assert_eq!(plan.result["dsym_archive"], serde_json::Value::Null);
    assert_eq!(plan.result["symbol_archive"], serde_json::Value::Null);
    assert_eq!(plan.result["distributable"], serde_json::json!(false));

    // `exact dev macos --pick` is refused loudly.
    let (pick_mac, _) = run("exact dev macos --pick --once", app);
    assert_eq!(pick_mac.verdict, Verdict::Environment);
    assert_eq!(pick_mac.findings[0].id, "dev.refused");

    // `exact check <host>` reports plan-admission refusals with source ranges across ios/macos/android.
    let unsupported: &[(&str, &[u8])] = &[(
        "app.contract",
        b"component App:\n  view:\n    button \"Hello\" user-select=\"text\"\n",
    )];
    for cmd in [
        "exact check ios app.contract",
        "exact check macos app.contract",
        "exact check android app.contract",
    ] {
        let (checked, _) = run(cmd, unsupported);
        assert_eq!(checked.verdict, Verdict::Findings, "{cmd}: {checked:?}");
        let finding = checked
            .findings
            .iter()
            .find(|f| f.actual.as_deref() == Some("value.style.user_select"))
            .unwrap_or_else(|| {
                panic!(
                    "{cmd} missing value.style.user_select: {:?}",
                    checked.findings
                )
            });
        let range = finding
            .range
            .as_ref()
            .unwrap_or_else(|| panic!("{cmd} finding must carry a source range: {finding:?}"));
        assert_eq!(range.line, 3, "{cmd}: {range:?}");
    }
}

#[test]
fn build_macos_notarization_requires_an_explicit_direct_release_identity() {
    let app: &[(&str, &[u8])] = &[(
        "app.contract",
        b"component App:\n  view:\n    text \"hi\"\n",
    )];
    for bad in [
        "web --release --sign-identity Example",
        "macos --release",
        "macos --release --unsigned --sign-identity Example",
        "macos --release --profile app-store --sign-identity Example",
        "macos --sign-identity Example",
        "macos --release --sign-identity -",
    ] {
        let cmd = format!("exact build {bad} --plan --notary-profile Local");
        let (refusal, _) = run(&cmd, app);
        assert_eq!(refusal.verdict, Verdict::Usage, "{cmd}");
    }
    let (preview, _) = run(
        "exact build macos --release --sign-identity Example --notary-profile Local --dmg --plan",
        app,
    );
    assert_eq!(preview.verdict, Verdict::Pass, "{:?}", preview.findings);
    assert_eq!(preview.result["notarized"], false);
    assert_eq!(preview.result["distributable"], false);
}

#[test]
fn mac_host_packs_require_one_pinned_operation() {
    for bad in [
        "ios --release --export-host-pack",
        "macos --release --host-pack Pack --allow-unpinned-host-pack",
        "macos --release --host-pack Pack --export-host-pack",
    ] {
        let cmd = format!("exact build {bad} --plan");
        let (refusal, _) = run(&cmd, &[]);
        assert_eq!(refusal.verdict, Verdict::Usage, "{cmd}");
    }
    for flags in [
        "--host-pack Pack",
        "--export-host-pack",
        "--release --host-pack Pack",
        "--release --export-host-pack",
    ] {
        let cmd = format!("exact build macos --plan {flags}");
        let (preview, _) = run(&cmd, &[]);
        assert_eq!(
            preview.verdict,
            Verdict::Pass,
            "{cmd}: {:?}",
            preview.findings
        );
        assert!(preview.result["macos_host_pack"].is_null());
    }
}

#[test]
fn locale_admission_points_to_the_translation_calls_and_catalog_files() {
    let source = r#"use Caption from "./ui/caption.contract"
component App:
  view:
    column:
      text t("note")
      text "t is a translation function"
      Caption()
      Caption()
"#;
    let child = "component Caption:\n  view:\n    text t(\"save\")\n";
    let scratch = Scratch::new(&[
        ("app.contract", source.as_bytes()),
        ("ui/caption.contract", child.as_bytes()),
        ("strings/en.json", br#"{"note":"Note","save":"Save"}"#),
        (
            "strings/fr.json",
            br#"{"note":"Note","save":"Enregistrer"}"#,
        ),
    ]);
    let check = || exact_cli::run(&["check".into(), "--strict".into()], &scratch.0);
    let result = check();
    let sites = |key: &str| {
        let finding = result
            .findings
            .iter()
            .find(|d| d.actual.as_deref() == Some(key))
            .unwrap();
        finding
            .range
            .iter()
            .chain(finding.related.iter().map(|r| &r.range))
            .map(|r| (r.file.as_str(), r.line, r.column))
            .collect::<Vec<_>>()
    };
    for key in ["stdlib.t", "table.texts"] {
        assert_eq!(
            sites(key),
            [("app.contract", 5, 12), ("ui/caption.contract", 3, 10)],
            "{key}"
        );
    }
    for key in ["header.locale", "table.locales"] {
        assert_eq!(
            sites(key),
            [("strings/en.json", 1, 1), ("strings/fr.json", 1, 1)],
            "{key}"
        );
    }
    std::fs::write(
        scratch.0.join("app.contract"),
        "component App:\n  view:\n    text \"Hello\"\n",
    )
    .unwrap();
    let data_only = check();
    assert!(data_only
        .findings
        .iter()
        .any(|d| d.actual.as_deref() == Some("table.locales") && d.related.len() == 1));
    assert!(!data_only
        .findings
        .iter()
        .any(|d| matches!(d.actual.as_deref(), Some("stdlib.t" | "table.texts"))));
}

#[test]
fn list_admission_locates_only_refused_styles_and_lists() {
    let source = r#"component App:
  view:
    row:
      list listStyle="none" height=80:
        for i in range(2) key=i:
          view min-width=120 height=20
      list listStyle="none" height=80:
        for i in range(2) key=i:
          column height="50%":
            text "Refused" min-height="25%"
"#;
    for host in ["--strict", "ios", "macos", "android"] {
        let (out, _) = run(
            &format!("exact check {host}"),
            &[("app.contract", source.as_bytes())],
        );
        let locations = |key: &str| {
            let finding = out
                .findings
                .iter()
                .find(|d| d.actual.as_deref() == Some(key))
                .unwrap();
            let repair = finding.expected.as_deref().unwrap_or_default();
            assert!(!repair.is_empty(), "{host} {key}");
            finding
                .range
                .iter()
                .chain(finding.related.iter().map(|r| &r.range))
                .map(|range| (range.line, &source[range.start..range.end]))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            locations("list.row-percentage-height"),
            [(9, "height"), (10, "min-height")],
            "{host}"
        );
        assert_eq!(locations("list.eager-cross-size"), [(7, "list")], "{host}");
    }
}

#[test]
fn native_computed_style_refusals_skip_admitted_bindings() {
    let src = br##"component App:
  state active = false
  state custom = "visible"
  state colour = "#223344"
  view:
    column:
      view background-color=(active ? colour : "#112233")
      view overflow-x=(active ? "hidden" : custom)
      view overflow-y=(active ? "hidden" : custom)
"##;
    for host in ["ios", "macos", "android"] {
        let (out, _) = run(
            &format!("exact check {host} app.contract"),
            &[("app.contract", src)],
        );
        let d = out
            .findings
            .iter()
            .find(|d| d.actual.as_deref() == Some("style-binding.computed"))
            .unwrap();
        let names: Vec<_> = d
            .range
            .iter()
            .chain(d.related.iter().map(|r| &r.range))
            .map(|r| std::str::from_utf8(&src[r.start..r.end]).unwrap())
            .collect();
        assert_eq!(names, ["overflow-x", "overflow-y"], "{host}");
    }
}

#[test]
fn ios_check_locates_paint_without_a_product_reader() {
    let source = r##"component App:
  state ink = "#146428"
  state scheme = "light"
  action change(next: string):
    ink = next
    scheme = next
  view:
    main accent-color=ink color-scheme=scheme:
      input type="text" aria-label="Filter" value=ink input=change
      text "Status"
"##;
    let check = |text: &str| run("exact check ios", &[("app.contract", text.as_bytes())]).0;
    let repair = r#"color-scheme=(scheme == "dark" ? "dark" : "light")"#;
    for (accent, scheme) in [
        ("ink", "scheme"),
        (
            r##"(ink == "" ? "#146428" : ink)"##,
            r#"(scheme == "" ? "light" : scheme)"#,
        ),
    ] {
        let text = source.replace("accent-color=ink", &format!("accent-color={accent}"));
        let open = text.replace("color-scheme=scheme", &format!("color-scheme={scheme}"));
        let out = check(&open);
        let finding = out
            .findings
            .iter()
            .find(|f| f.actual.as_deref() == Some("style-binding.computed"))
            .expect("identify the open scheme");
        let range = finding.range.as_ref().unwrap();
        assert_eq!(&open[range.start..range.end], "color-scheme");
        assert!(finding.related.is_empty());
        assert!(finding.expected.as_deref().unwrap().contains(repair));
        assert_eq!(
            check(&text.replace("color-scheme=scheme", repair)).exit_code,
            0
        );
    }
    let finite = source.replace(
        "accent-color=ink color-scheme=scheme",
        r##"accent-color=(ink == "" ? "#146428" : "#ac3085")"##,
    );
    assert_eq!(check(&finite).exit_code, 0);
}

#[test]
fn native_command_refusals_locate_every_authored_call_once() {
    let entry = r#"use CopyButton from "./copy.contract"
component App:
  action unused:
    copyText("draft")
  action local:
    copyText("one")
    copyText("two")
  action run:
    local()
  view:
    column:
      button "Copy" press=run
      CopyButton()
      CopyButton()
"#;
    let child = r#"component CopyButton:
  action copy:
    copyText("child")
  view:
    button "Copy" press=copy
"#;
    let files = [
        ("app.contract", entry.as_bytes()),
        ("copy.contract", child.as_bytes()),
    ];
    let expected: Vec<_> = [("app.contract", entry), ("copy.contract", child)]
        .into_iter()
        .flat_map(|(file, src)| {
            src.match_indices("copyText")
                .map(move |(at, name)| (file, at, at + name.len()))
        })
        .collect();
    for host in ["--strict", "ios", "macos", "android"] {
        let (out, _scratch) = run(&format!("exact check {host} app.contract"), &files);
        let d = out
            .findings
            .iter()
            .find(|d| d.actual.as_deref() == Some("command.copyText"))
            .unwrap_or_else(|| panic!("{host}: {:?}", out.findings));
        let ranges: Vec<_> = d
            .range
            .iter()
            .chain(d.related.iter().map(|r| &r.range))
            .map(|r| (r.file.as_str(), r.start, r.end))
            .collect();
        // Preview checks every compiled action. Native grants follow callable entry points.
        let wanted = if host == "--strict" {
            &expected[..]
        } else {
            &expected[1..]
        };
        assert_eq!(ranges, wanted, "{host}");
        if matches!(host, "macos" | "android") {
            assert!(d.message.contains("clipboard.write"), "{}", d.message);
        }
    }
    let mut granted = files.to_vec();
    granted.push((
        "app.json",
        br#"{"app":{"id":"org.example.copy","name":"Copy"},"grants":["clipboard.write"]}"#,
    ));
    for host in ["macos", "ios", "android"] {
        let (out, _) = run(&format!("exact check {host} app.contract"), &granted);
        assert_eq!(out.exit_code, 0, "{host}: {:?}", out.findings);
    }
}

#[test]
fn native_checks_use_the_compiled_entries_own_app() {
    let entry = b"component Entry:\n  action copy:\n    copyText(\"Note\")\n  view:\n    button \"Copy\" press=copy\n";
    let home = b"component App:\n  view:\n    text \"Home\"\n";
    let granted =
        br#"{"app":{"id":"org.example.outer","name":"Outer"},"grants":["clipboard.write"]}"#;
    let plain = br#"{"app":{"id":"org.example.inner","name":"Inner"}}"#;
    let scratch = Scratch::new(&[
        ("app.contract", home),
        ("app.json", granted),
        ("screens/entry.contract", entry),
        ("screens/app.json", plain),
        ("inner/app.contract", home),
        ("inner/app.json", plain),
        ("inner/screens/entry.contract", entry),
        ("inner/screens/app.json", granted),
    ]);
    for host in ["ios", "macos", "android"] {
        for (path, allowed) in [
            ("screens/entry.contract", true),
            ("inner/screens/entry.contract", false),
        ] {
            let args = ["check", host, path].map(String::from);
            let result = exact_cli::run(&args, &scratch.0);
            if allowed {
                assert_eq!(result.exit_code, 0, "{host} {path}: {:?}", result.findings);
            } else {
                let grant = result
                    .findings
                    .iter()
                    .find(|d| d.message.contains("clipboard.write"))
                    .unwrap_or_else(|| panic!("{host} {path}: {:?}", result.findings));
                let range = grant.range.as_ref().unwrap();
                assert_eq!(range.file, path);
                assert_eq!(&entry[range.start..range.end], b"copyText");
            }
        }
    }
}

#[test]
fn ios_style_findings_locate_only_refused_declarations() {
    let app = br#"component App:
  view:
    column:
      text "Plain" user-select="none"
      text "Selectable" user-select="text"
      button "Act" user-select="none"
      button "Second" user-select="text"
"#;
    let (out, _) = run("exact check ios", &[("app.contract", app)]);
    let finding = out
        .findings
        .iter()
        .find(|f| f.actual.as_deref() == Some("value.style.user_select"))
        .unwrap_or_else(|| panic!("missing style refusal: {:?}", out.findings));
    let locations = finding
        .range
        .iter()
        .chain(finding.related.iter().map(|loc| &loc.range))
        .map(|r| (r.line, &app[r.start..r.end]))
        .collect::<Vec<_>>();
    assert_eq!(
        locations,
        [
            (6, b"user-select".as_slice()),
            (7, b"user-select".as_slice())
        ]
    );
}

#[test]
fn module_refusals_locate_only_the_calls_that_contribute_to_each_key() {
    let entry = r#"// A clipboard action for café notes.
use readText, writeText as copy, writeHtml, ClipboardText from "@exact/clipboard"
use status, Availability from "instrument"
use CopyButton from "./copy.contract"
component App:
  resource availability = status() as shape Availability
  mutation pasted as shape ClipboardText
  action paste:
    send pasted = readText()
  action save:
    copy(text="entry")
  view:
    column:
      button "Paste" press=paste
      button "Copy" press=save
      CopyButton()
      CopyButton()
"#;
    let child = r#"use readText, writeText from "@exact/clipboard"
component CopyButton:
  action save:
    writeText(text="child")
  view:
    button "Copy child" press=save
"#;
    let files = [
        ("app.contract", entry.as_bytes()),
        ("copy.contract", child.as_bytes()),
        ("package.json", br#"{"dependencies":{"instrument":"1.0.0"}}"#),
        ("node_modules/instrument/package.json", br#"{"name":"instrument","version":"1.0.0","exports":"./exact.json"}"#),
        ("node_modules/instrument/exact.json", br#"{"kind":"interface","name":"instrument","version":"1.0.0","shapes":{"Availability":{"label":"string"}},"names":[{"source":"status","answers":"Availability"}]}"#),
        ("app.json", br#"{"app":{"id":"org.example.notes","name":"Notes"},"packages":["@exact/clipboard","instrument"],"grants":["clipboard.write","clipboard.read"]}"#.as_slice()),
    ];
    let call = |file, source: &str, name: &str| {
        let start = source.find(&format!("{name}(")).unwrap();
        (file, start, start + name.len())
    };
    let read = call("app.contract", entry, "readText");
    let write = call("app.contract", entry, "copy");
    let child_write = call("copy.contract", child, "writeText");
    let at = entry.find("resource availability").unwrap();
    let resource = ("app.contract", at, at + "resource".len());
    let sends = [read, write, child_write];
    for host in ["--strict", "ios", "macos", "android"] {
        let (out, _) = run(&format!("exact check {host} app.contract"), &files);
        let refused = if host == "--strict" { sends.len() } else { 1 };
        for (key, expected) in [
            ("modules.send", &sends[..refused]),
            ("send.modules", &[read][..]),
            ("resource.modules", &[resource][..]),
            ("completion.modules", &[resource, read][..]),
        ] {
            let findings = if host == "ios" && key == "send.modules" {
                &finding(&out, "modules.send").unwrap().consequences
            } else {
                &out.findings
            };
            let d = findings
                .iter()
                .find(|d| d.actual.as_deref() == Some(key))
                .unwrap_or_else(|| panic!("{host} {key}: {:?}", out.findings));
            let ranges: Vec<_> = d
                .range
                .iter()
                .chain(d.related.iter().map(|r| &r.range))
                .map(|r| (r.file.as_str(), r.start, r.end))
                .collect();
            assert_eq!(ranges, expected, "{host} {key}");
        }
    }
}

#[test]
fn ios_distinguishes_a_photo_handle_from_a_release_only_gesture() {
    let photo = r#"component App
  state value = 0
  action receive(x: number, y: number, scale: number, vx: number, vy: number, vs: number)
    value = 1
  action geometry(bw: number, bh: number, pw: number, ph: number)
    value = 2
  view
    column overflow="hidden"
      column id="photo" width="100%" height="100%" box-sizing="border-box""#;
    let check = |suffix: &str| {
        let src = format!("{photo}{suffix}\n");
        let app = [("app.contract", src.as_bytes())];
        run("exact check ios app.contract", &app).0
    };
    let handle_src = "\n        column transformDragFor=\"photo\" transformrelease=receive transformgeometry=geometry";
    let handle = check(handle_src);
    assert_eq!(handle.verdict, Verdict::Pass);
    let bad = check(&handle_src.replace("photo", "missing"));
    assert_eq!(bad.verdict, Verdict::Findings);
    assert!(bad
        .findings
        .iter()
        .any(|d| d.message.contains("transformDragFor")));
    let gesture = r#"gesture="photo-transform()""#;
    let release = check(&format!(" {gesture} transformrelease=receive"));
    assert_eq!(release.verdict, Verdict::Pass);
}

#[test]
fn macos_check_accepts_vertical_padding_on_virtual_lists() {
    let source = r#"component App
  view
    main width="100%" height="100%" viewport-fit="cover"
      list virtualized=true listStyle="none" width="100%" height=200 estimated-item-height=40 padding-top="max(12px, env(safe-area-inset-top))" padding-bottom=16
        for i in range(80) key=i
          text `Row ${i}` height=40
"#;
    let check = |source: &str| {
        run(
            "exact check macos --strict",
            &[("app.contract", source.as_bytes())],
        )
        .0
    };
    let vertical = check(source);
    assert_eq!(vertical.verdict, Verdict::Pass, "{:?}", vertical.findings);
    let horizontal = check(&source.replace("padding-bottom=16", "padding-right=16"));
    assert_eq!(
        horizontal.verdict,
        Verdict::Findings,
        "{:?}",
        horizontal.findings
    );
    assert!(
        horizontal
            .findings
            .iter()
            .any(|f| f.message.contains("list.window-insets")),
        "{:?}",
        horizontal.findings
    );
}

#[test]
fn macos_check_recognizes_native_scroll_padding_and_margins() {
    let files: Files = &[(
        "app.contract",
        br#"component App:
  view:
    main width="100%" height="100%" viewport-fit="cover":
      scroll width="100%" height=220 scroll-padding-top=12 scroll-padding-bottom=16:
        view height=500
        text "End" scroll-margin-bottom=8
"#,
    )];
    let (check, _) = run("exact check macos --strict", files);
    assert_eq!(check.verdict, Verdict::Pass, "{:?}", check.findings);
}

#[cfg(target_os = "macos")]
#[test]
fn macos_checks_keyboard_overlay_support_for_the_window_host() {
    let files: Files = &[
        ("app.json", br#"{"app":{"name":"Input","id":"example.input"},"packages":["@exact/keyboard"],"host":{"ios":{}}}"#),
        ("app.contract", br#"use dismiss from "@exact/keyboard"

component App:
  action hide:
    dismiss()
  view:
    button "Hide" press=hide
"#),
    ];
    let (check, app) = run("exact check macos --strict", files);
    contract::compile_path_ported_for_target(&app.0.join("app.contract"), "ios").unwrap();
    let err = exact_macos::build::compile_app_plan(&app.0)
        .err()
        .expect("accepted an unsupported keyboard overlay on macOS");
    assert!(err.contains("contract-module-target-unsupported"), "{err}");
    assert!(
        err.contains("@exact/keyboard") && err.contains("macos"),
        "{err}"
    );
    assert_eq!(check.verdict, Verdict::Findings, "{:?}", check.findings);
    assert!(
        check
            .findings
            .iter()
            .any(|f| f.message.contains("@exact/keyboard") && f.message.contains("macos")),
        "{:?}",
        check.findings
    );

    let plain: Files = &[(
        "app.contract",
        br#"component App:
  state query = ""
  action edit(value: string):
    query = value
  view:
    input value=query input=edit aria-label="Search"
"#,
    )];
    let (check, app) = run("exact check macos", plain);
    assert_eq!(check.verdict, Verdict::Pass, "{:?}", check.findings);
    exact_macos::build::compile_app_plan(&app.0).unwrap();
}

#[test]
fn macos_reader_refuses_remote_frames_on_every_developer_host() {
    let files: Files = &[(
        "app.contract",
        b"component App:\n  view:\n    iframe \"https://example.invalid\" sandbox=\"\"\n",
    )];
    let (check, _) = run("exact check macos --strict", files);
    assert_eq!(check.verdict, Verdict::Findings);
    assert_eq!(check.findings[0].id, "check.finding");
    assert!(check.findings[0].message.contains("iframe"));
    #[cfg(target_os = "macos")]
    {
        let (build, _) = run("exact build macos --release --profile direct", files);
        assert_eq!(build.verdict, check.verdict);
        assert_eq!(build.findings[0].message, check.findings[0].message);
    }
}

#[cfg(target_os = "macos")]
#[test]
fn macos_source_refusals_are_findings() {
    let invalid: Files = &[(
        "app.contract",
        include_bytes!("../../diag/fixtures/check.finding/input/app.contract"),
    )];
    let (build, _) = run("exact build macos --release", invalid);
    assert_eq!(build.verdict, Verdict::Findings, "{build:?}");
    let finding = &build.findings[0];
    assert_eq!(finding.id, "check.finding");
    assert!(finding.message.contains("app.contract:6:18"));
    assert!(finding.message.contains("[lower-unknown-attr]"));
}

#[test]
fn ios_and_web_admit_one_height_drag_in_a_keyed_route_stack() {
    let app = [
        (
            "app.json",
            br#"{"name":"Sheets","app":{"id":"dev.exact.sheets","name":"Sheets"}}"#.as_slice(),
        ),
        (
            "app.contract",
            br#"routes nav:
  tab home "/" render=build:
    detail "/detail" render=build
  notfound render=build
component App:
  state sheetPx = 320
  action follow(url: string):
    nav = go(nav, url)
  action goBack:
    nav = back(nav)
  action openSheet:
    nav = push(nav, "/detail")
  action release(height: number, velocity: number):
    sheetPx = height < 300 ? 200 : 400
  view:
    column navigationKey=`${top(nav).id}` navigationBack="back" navigate=follow:
      button "Back" id="back" press=goBack
      button "Open" press=openSheet
      for tab in nav.tabs key=tab.name:
        for entry in tab.stack key=entry.id:
          column navigationKey=`${entry.id}`:
            if entry.name == "detail":
              column id="sheet" width=160 height=sheetPx:
                column heightDragFor="sheet" heightrelease=release height=40 width=160
"#
            .as_slice(),
        ),
    ];
    for command in [
        "exact check ios app.contract",
        "exact check web app.contract",
    ] {
        let (result, _) = run(command, &app);
        assert_eq!(
            result.verdict,
            Verdict::Pass,
            "{command}: {:?}",
            result.findings
        );
    }
}

#[test]
fn ios_drag_handle_refusals_locate_the_authored_properties() {
    let source = b"component App:\n  view:\n    column:\n      button transformDragFor=\"missing\":\n        text \"Photo\"\n      button heightDragFor=\"missing\":\n        text \"Sheet\"\n";
    let (check, _) = run(
        "exact check ios app.contract",
        &[
            ("app.contract", source),
            (
                "app.json",
                br#"{"name":"Handles","app":{"id":"dev.example.handles","name":"Handles"}}"#,
            ),
        ],
    );
    let reported: Vec<_> = check
        .findings
        .iter()
        .map(|finding| {
            let range = finding.range.as_ref().expect("refused handle has a range");
            assert_eq!(range.file, "app.contract");
            (
                range.line,
                &source[range.start as usize..range.end as usize],
            )
        })
        .collect();
    assert_eq!(
        reported,
        [
            (4, b"transformDragFor".as_slice()),
            (6, b"heightDragFor".as_slice())
        ]
    );
}
