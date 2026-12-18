//! The binary: its exit status agrees with the envelope's verdict for every
//! verb, `--json` prints one envelope on stdout, and a refusal for a
//! terminal goes to stderr (LLP 1172.010 E6).

use std::process::Command;

#[test]
#[cfg(all(debug_assertions, unix))]
fn the_process_cli_does_not_link_module_startup() {
    let mut nm = if cfg!(target_os = "macos") {
        let mut command = Command::new("xcrun");
        command.arg("llvm-nm");
        command
    } else {
        Command::new("nm")
    };
    let symbols = nm
        .args(["--demangle", "--defined-only", env!("CARGO_BIN_EXE_exact")])
        .output()
        .unwrap();
    assert!(symbols.status.success(), "{:?}", symbols.stderr);
    let symbols = String::from_utf8_lossy(&symbols.stdout);
    assert!(
        symbols.contains("exact_session::startup::start_process"),
        "the binary's process startup should be visible in the symbol table"
    );
    let linked: Vec<_> = symbols
        .lines()
        .filter(|symbol| is_module_startup(symbol))
        .collect();
    assert!(linked.is_empty(), "module startup symbols: {linked:?}");
}

#[cfg(all(debug_assertions, unix))]
fn is_module_startup(symbol: &str) -> bool {
    symbol.contains("exact_session::carried::start_module")
        || symbol.contains("exact_session::origin::start_module")
}

#[test]
#[cfg(all(debug_assertions, unix))]
fn the_link_check_detects_both_module_starters_and_their_closures() {
    for starter in [
        "exact_session::carried::start_module",
        "exact_session::origin::start_module",
    ] {
        assert!(is_module_startup(starter));
        assert!(is_module_startup(&format!("{starter}::{{closure}}")));
        assert!(is_module_startup(&format!("{starter}::<Fixture>")));
    }
    assert!(!is_module_startup("exact_session::origin::start"));
}

fn exact(args: &[&str]) -> (i32, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_exact"))
        .args(args)
        .current_dir(env!("CARGO_TARGET_TMPDIR"))
        .output()
        .unwrap();
    let text = |b: Vec<u8>| String::from_utf8(b).unwrap();
    (
        out.status.code().expect("exited, not killed"),
        text(out.stdout),
        text(out.stderr),
    )
}

#[test]
fn exit_status_agrees_with_the_verdict_for_every_verb() {
    let cases: &[(&[&str], i32, &str)] = &[
        (&["help"], 0, "pass"),
        (&["version"], 0, "pass"),
        (&["ops", "fix"], 0, "pass"),
        (&["explain", "cli.internal"], 0, "pass"),
        (&["fix", "no-such-records.json"], 2, "usage"),
        (&["explain", "nothing.here"], 2, "usage"),
        (&["version", "web"], 2, "usage"),
        (&["help", "deploy"], 2, "usage"),
        (&["ops", "--nope"], 2, "usage"),
        (&[], 2, "usage"),
        (&["fix", "--help"], 0, "pass"),
        (&["version", "ios", "--help"], 2, "usage"),
        (&["version", "extra", "--help"], 2, "usage"),
        (&["--help", "--bogus"], 2, "usage"),
        (&["-h", "extra"], 2, "usage"),
    ];
    for &(args, code, verdict) in cases {
        let mut with_json = args.to_vec();
        with_json.push("--json");
        let (status, stdout, _) = exact(&with_json);
        let envelope: serde_json::Value = serde_json::from_str(&stdout).unwrap();
        assert_eq!(
            (status, envelope["verdict"].as_str().unwrap()),
            (code, verdict),
            "exact {args:?}"
        );
        assert_eq!(envelope["exit_code"], code);
    }
}

#[test]
fn a_terminal_gets_results_on_stdout_and_refusals_on_stderr() {
    let (status, stdout, stderr) = exact(&["version"]);
    assert_eq!(status, 0);
    assert!(
        stdout.starts_with("exact 0.") && stderr.is_empty(),
        "{stdout}"
    );

    let (status, stdout, stderr) = exact(&["verison"]);
    assert_eq!(status, 2);
    assert!(stdout.is_empty());
    assert!(
        stderr.contains("error[cli.unknown-verb]") && stderr.contains("usage (exit 2)"),
        "{stderr}"
    );
}

#[test]
#[cfg(unix)]
fn an_argument_that_is_not_unicode_is_refused_in_an_envelope() {
    use std::os::unix::ffi::OsStrExt;
    let out = Command::new(env!("CARGO_BIN_EXE_exact"))
        .arg("explain")
        .arg(std::ffi::OsStr::from_bytes(b"cli.\xffid"))
        .arg("--json")
        .current_dir(env!("CARGO_TARGET_TMPDIR"))
        .output()
        .unwrap();
    let stdout = String::from_utf8(out.stdout).unwrap();
    let envelope: serde_json::Value = serde_json::from_str(&stdout)
        .unwrap_or_else(|e| panic!("{e}: {stdout}{}", String::from_utf8_lossy(&out.stderr)));
    assert_eq!(out.status.code(), Some(2));
    assert_eq!(envelope["findings"][0]["id"], "cli.argument-encoding");
    assert_eq!(envelope["receipt"]["argv"][2], "cli.\u{fffd}id");
}

#[test]
fn exact_check_json_piped_into_exact_fix_stdin_repairs_in_one_shot() {
    use std::io::Write;
    use std::process::Stdio;

    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("exact_check_fix_pipe_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    std::fs::write(
        dir.join("parts.contract"),
        "component Badge(label: string):\n  view:\n    text(label)\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("app.contract"),
        "component App:\n  state n: number = 0\n  action inc:\n    n = n + 1\n  view:\n    row(alignItems=\"center\"):\n      hstack:\n        Badge(label=\"ok\")\n      button(\"Go\", onClick=inc)\n",
    )
    .unwrap();

    // First check: exits 1 (`findings`, never 4 `cli.internal`), emits exact_diag::Fix edits.
    let check1 = Command::new(env!("CARGO_BIN_EXE_exact"))
        .args(["check", "app.contract", "--json"])
        .current_dir(&dir)
        .output()
        .unwrap();
    assert_eq!(
        check1.status.code(),
        Some(1),
        "expected exit 1 (findings), stderr: {}",
        String::from_utf8_lossy(&check1.stderr)
    );
    let env1: serde_json::Value = serde_json::from_slice(&check1.stdout).unwrap();
    assert_eq!(env1["verdict"], "findings");
    assert!(
        env1["findings"]
            .as_array()
            .unwrap()
            .iter()
            .all(|f| f["id"] != "cli.internal"),
        "exact check must never emit cli.internal: {env1}"
    );

    // Pipe check JSON straight into `exact fix - --json`.
    let mut fix_child = Command::new(env!("CARGO_BIN_EXE_exact"))
        .args(["fix", "-", "--json"])
        .current_dir(&dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    fix_child
        .stdin
        .as_mut()
        .unwrap()
        .write_all(&check1.stdout)
        .unwrap();
    let fix_out = fix_child.wait_with_output().unwrap();
    assert_eq!(
        fix_out.status.code(),
        Some(0),
        "exact fix - must succeed, stdout={}, stderr={}",
        String::from_utf8_lossy(&fix_out.stdout),
        String::from_utf8_lossy(&fix_out.stderr)
    );

    // Re-check after one-shot pipe: exits 0 (pass)!
    let check2 = Command::new(env!("CARGO_BIN_EXE_exact"))
        .args(["check", "app.contract", "--json"])
        .current_dir(&dir)
        .output()
        .unwrap();
    assert_eq!(
        check2.status.code(),
        Some(0),
        "re-check after `exact check --json | exact fix -` must exit 0, stdout={}",
        String::from_utf8_lossy(&check2.stdout)
    );

    // Structured `?` hole parity in `exact check --json`: emits typed `result.holes` and
    // populates `expected` / `actual: "?"` on the `exact_diag::Diagnostic`.
    std::fs::write(
        dir.join("hole.contract"),
        "component App:\n  state msg: string = \"hi\"\n  view:\n    text(?)\n",
    )
    .unwrap();
    let check_hole = Command::new(env!("CARGO_BIN_EXE_exact"))
        .args(["check", "hole.contract", "--json"])
        .current_dir(&dir)
        .output()
        .unwrap();
    assert_eq!(check_hole.status.code(), Some(1));
    let hole_env: serde_json::Value = serde_json::from_slice(&check_hole.stdout).unwrap();
    let holes = hole_env["result"]["holes"]
        .as_array()
        .expect("exact check --json must emit result.holes array");
    assert_eq!(holes.len(), 1, "{hole_env}");
    assert_eq!(holes[0]["expected"], "string", "{hole_env}");
    assert_eq!(
        holes[0]["candidates"],
        serde_json::json!(["msg"]),
        "{hole_env}"
    );
    assert_eq!(hole_env["findings"][0]["expected"], "string", "{hole_env}");
    assert_eq!(hole_env["findings"][0]["actual"], "?", "{hole_env}");

    let _ = std::fs::remove_dir_all(&dir);
}

/// Each check reads the editor buffer even when the saved entry would pass.
#[test]
fn check_admits_the_editor_buffer_for_the_selected_host_or_preview() {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("exact_check_buffer_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let saved = "component App:\n  view:\n    text \"Hello\"";
    std::fs::write(dir.join("app.contract"), saved).unwrap();
    let edit = dir.join("edit");
    // UIKit accepts blur. Contrast still exercises refusal of an unsupported value.
    std::fs::write(&edit, format!("{saved} filter=\"contrast(1.5)\"\n")).unwrap();
    for host in ["ios", "android", "macos", "--strict"] {
        let out = Command::new(env!("CARGO_BIN_EXE_exact"))
            .args(["check", host, "--stdin", "--json"])
            .current_dir(&dir)
            .stdin(std::fs::File::open(&edit).unwrap())
            .output()
            .unwrap();
        let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(out.status.code(), Some(1), "{report}");
        let capability = if host == "ios" {
            "value.style.filter"
        } else {
            "style.filter"
        };
        assert_eq!(report["findings"][0]["actual"], capability);
        assert_eq!(report["findings"][0]["range"]["line"], 3);
    }
    // Check the opposite direction too. A valid buffer replaces an inadmissible saved file.
    std::fs::copy(&edit, dir.join("app.contract")).unwrap();
    std::fs::write(&edit, saved).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_exact"))
        .args(["check", "--strict", "--stdin", "--json"])
        .current_dir(&dir)
        .stdin(std::fs::File::open(&edit).unwrap())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn android_check_uses_the_packagers_collection_port() {
    let dir = tempfile::tempdir().unwrap();
    let entry = dir.path().join("app.contract");
    let collection = include_str!("../../contract/corpus/origin-collection.contract");
    std::fs::write(dir.path().join("notes.contract"), collection).unwrap();
    let check = |target: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_exact"))
            .args(["check", "--json"])
            .args(target)
            .current_dir(dir.path())
            .output()
            .unwrap();
        serde_json::from_slice::<serde_json::Value>(&out.stdout).unwrap()
    };
    std::fs::write(&entry, "component App:\n  view:\n    text \"Ready\"\n").unwrap();
    assert_eq!(check(&["android"])["verdict"], "pass");
    std::fs::write(
        &entry,
        "use Notes from \"./notes.contract\"\ncomponent App:\n  view:\n    Notes()\n",
    )
    .unwrap();
    assert_eq!(check(&[])["verdict"], "pass");
    let report = check(&["android"]);
    assert_eq!(report["verdict"], "findings", "{report}");
    let finding = &report["findings"][0];
    assert_eq!(finding["actual"], "[lower-collection-port]");
    let range = &finding["range"];
    assert_eq!(range["file"], "notes.contract");
    assert_eq!(
        &collection
            [range["start"].as_u64().unwrap() as usize..range["end"].as_u64().unwrap() as usize],
        "collection"
    );
}

#[test]
fn strict_check_reports_preview_refusals_at_each_use() {
    let dir = tempfile::tempdir().unwrap();
    let entry = dir.path().join("app.contract");
    let source = "component App:\n  view:\n    column:\n      text \"One\" -exact-layout-transition=\"500ms ease-in-out\"\n      text \"Two\" -exact-layout-transition=\"200ms ease\"\n";
    std::fs::write(entry, source).unwrap();
    let run = |flags: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_exact"))
            .args(["check", "--json"])
            .args(flags)
            .current_dir(dir.path())
            .output()
            .unwrap();
        serde_json::from_slice::<serde_json::Value>(&out.stdout).unwrap()
    };
    assert_eq!(run(&[])["verdict"], "pass");
    let report = run(&["--strict"]);
    assert_eq!(report["verdict"], "findings", "{report}");
    let finding = &report["findings"][0];
    assert_eq!(finding["actual"], "style.layout_transition");
    assert_eq!(finding["range"]["line"], 4);
    assert_eq!(finding["related"][0]["range"]["line"], 5);

    // Startup reports the refused capability in the session diagnostic.
    let open = Command::new(env!("CARGO_BIN_EXE_exact"))
        .args(["open", "/", "--json"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    let startup: serde_json::Value = serde_json::from_slice(&open.stdout).unwrap();
    assert!(!open.status.success(), "{startup}");
    if !cfg!(unix) {
        assert_eq!(startup["findings"][0]["id"], "cli.host-unsupported");
        return;
    }
    let message = startup["findings"][0]["message"].as_str().unwrap();
    assert!(
        message.contains(finding["actual"].as_str().unwrap()),
        "{message}"
    );
    assert!(
        message.contains("\"style.layout_transition\": 2"),
        "{message}"
    );
}

#[test]
fn tool_table_refusals_locate_the_tool_names_even_when_they_share_an_action() {
    let dir = tempfile::tempdir().unwrap();
    let source = r#"component App:
  state servings = 0
  tool servingsRead reads "Read the serving count." = readCount
    returns servings
  tool dailyTotal reads "Read the daily total." = readCount
    returns servings
  action readCount:
    servings = servings
  view:
    text servings.toString()
"#;
    std::fs::write(dir.path().join("meals.contract"), source).unwrap();
    for host in ["--strict", "android", "ios", "macos"] {
        let out = Command::new(env!("CARGO_BIN_EXE_exact"))
            .current_dir(dir.path())
            .args(["check", host, "meals.contract", "--json"])
            .output()
            .unwrap();
        let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(out.status.code(), Some(1), "{report}");
        let finding = &report["findings"][0];
        assert_eq!(finding["actual"], "table.tools");
        assert_eq!(finding["related"].as_array().unwrap().len(), 1, "{finding}");
        for (range, name, line) in [
            (&finding["range"], "servingsRead", 3),
            (&finding["related"][0]["range"], "dailyTotal", 5),
        ] {
            assert_eq!(range["file"], "meals.contract");
            assert_eq!(range["line"], line);
            let at = range["start"].as_u64().unwrap() as usize;
            let end = range["end"].as_u64().unwrap() as usize;
            assert_eq!(&source[at..end], name);
        }
    }
}

#[test]
fn offline_images_report_each_mounted_source_once() {
    let dir = tempfile::tempdir().unwrap();
    let source = r#"component App:
  state count = 0
  state last = ""
  state url = "https://unserved.invalid/icon.jpg"
  state shown = true
  state fallback = false
  action fail(message: string):
    count = count + 1
    last = message
  action useFallback(message: string):
    fallback = true
  action replace:
    url = "http://unserved.invalid/next.jpg"
  action toggle:
    shown = !shown
  view:
    column:
      if shown:
        image url width=20 height=20 error=fail
      image "https://unserved.invalid/icon.jpg" width=20 height=20 error=fail
      if last == "":
        image "https://unserved.invalid/retired.jpg" error=fail
      else:
        image "https://unserved.invalid/backup.jpg" error=useFallback
      image "symbol:star" width=20 height=20 error=fail
      image "assets/icon.png" width=20 height=20 error=fail
      button "Replace" press=replace testId="replace"
      button "Toggle" press=toggle testId="toggle"
"#;
    std::fs::write(dir.path().join("app.contract"), source).unwrap();
    let cases = [false, true].map(|offline| {
        let (first, next, remounted, message) = if offline {
            (2, 3, 4, "error")
        } else {
            (0, 0, 0, "")
        };
        let test = format!(
            r#"test "unavailable image":
  clock settle
  expect state count == {first}
  expect state last == "{message}"
  expect state fallback == {offline}
  tap "replace"
  expect state count == {next}
  tap "replace"
  tap "toggle"
  expect state count == {next}
  tap "toggle"
  expect state count == {remounted}
  expect no requests
  expect no failures
"#
        );
        std::fs::write(dir.path().join("app.test.contract"), test).unwrap();
        let outputs = ["test", "verify"].map(|verb| {
            let mut cmd = Command::new(env!("CARGO_BIN_EXE_exact"));
            cmd.env_remove("EXACT_TEST_OFFLINE_IMAGES");
            if offline {
                cmd.env("EXACT_TEST_OFFLINE_IMAGES", "1");
            }
            cmd.current_dir(dir.path())
                .args([verb, "--json"])
                .output()
                .unwrap()
        });
        (offline, outputs)
    });
    let closed = Command::new(env!("CARGO_BIN_EXE_exact"))
        .current_dir(dir.path())
        .arg("close")
        .output()
        .unwrap();
    for (offline, outputs) in cases {
        let [tested, verified] = outputs.map(|out| {
            let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
            assert!(out.status.success(), "offline={offline}: {report}");
            report
        });
        let test = &tested["result"]["tests"][0];
        let claim = &verified["result"]["properties"][0];
        assert_eq!(test["carrier_asks"], 0);
        assert_eq!(claim["fact"], "unavailable image");
        assert_eq!(claim["verdict"], "held");
        assert_eq!(claim["evidence"]["walk"]["fixed"], test["inputs"]);
    }
    assert!(closed.status.success());
}

#[test]
#[cfg(unix)]
fn hostless_tests_check_record_order_in_the_declared_rust_module() {
    use std::fs;

    let dir = tempfile::tempdir().unwrap();
    let app = dir.path();
    let duo = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../apps/duo-lab");
    fs::create_dir_all(app.join("rust/src")).unwrap();
    for file in [
        "app.json",
        "rust/Cargo.toml",
        "rust/src/lib.rs",
        "rust/answers.json",
    ] {
        fs::copy(duo.join(file), app.join(file)).unwrap();
    }
    let source = r#"type Item = { id: number, title: string, summary: string, body: string[] }
type ImageRow = { id: number, asset: string, caption: string }
type Block = { id: number, text: string }
type Document = { blocks: Block[] }
type FeedRow = { id: number, who: string, body: string }
type KeyboardRow = { id: number }
component App:
  resource items = items() as shape Item[]
  resource rows = imageRows() as shape ImageRow[]
  resource doc = document() as shape Document
  resource feed = feed() as shape FeedRow[]
  resource keys = keyboardRows() as shape KeyboardRow[]
  view:
    text items.length.toString() testId="count"
"#;
    fs::write(
        app.join("app.test.contract"),
        r#"test "Read the Rust records":
  before data
  expect text "count" == "0"
  clock data
  expect text "count" == "24"
  expect state items.0.title == "The division region"
  expect state doc.blocks.0.id == 0
  expect no failures
test "Fail one query":
  fail call "items" as unavailable times 1
  clock settle
  expect text "count" == "0"
  expect no failures
"#,
    )
    .unwrap();
    let run = |source: &str| {
        fs::write(app.join("app.contract"), source).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_exact"))
            .current_dir(app)
            .args(["test", "--json"])
            .output()
            .unwrap();
        let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(output.status.code().unwrap(), report["exit_code"]);
        report
    };
    let report = run(source);
    assert_eq!(report["exit_code"], 0, "{}", report["findings"]);
    assert_eq!(report["result"]["tests"][0]["carrier_asks"], 5);
    assert_eq!(report["result"]["tests"][1]["carrier_asks"], 4);
    let refuse = |source, reason: &str| {
        let report = run(source);
        assert_eq!(report["exit_code"], 1);
        assert!(
            report["findings"][0]["message"]
                .as_str()
                .unwrap()
                .contains(reason),
            "{report}"
        );
    };
    let swapped = source.replace(
        "title: string, summary: string",
        "summary: string, title: string",
    );
    refuse(&swapped, "field order");
    fs::write(app.join("rust/src/lib.rs"), "").unwrap();
    refuse(source, "Rust inputs changed");
}

#[test]
fn a_disabled_press_cue_needs_no_presenter() {
    let dir = tempfile::tempdir().unwrap();
    let source = r#"component App:
  state on = false
  state query = "typed"
  action toggle:
    on = !on
    query = ""
  view:
    column:
      button "Toggle" press=toggle testId="toggle" -exact-press-haptic=(GUARD ? "none" : "none")
      text (on ? "On" : "Off") testId="status" -exact-press-haptic="impact-light"
"#;
    let entry = dir.path().join("app.contract");
    std::fs::write(
        dir.path().join("app.test.contract"),
        "test \"toggle\":\n  tap \"toggle\"\n  expect text \"status\" == \"On\"\n",
    )
    .unwrap();
    let run = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_exact"))
            .current_dir(dir.path())
            .args(args)
            .arg("--json")
            .output()
            .unwrap();
        let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        (out.status.code().unwrap(), report)
    };
    for guard in ["on", "query.isEmpty()"] {
        let input = source.replace("GUARD", guard);
        std::fs::write(&entry, &input).unwrap();
        for host in ["--strict", "android", "macos", "ios"] {
            let (code, report) = run(&["check", host]);
            assert_eq!(code, 0, "{guard}: {report}");
        }
        let (code, report) = run(&["test"]);
        assert_eq!(code, 0, "{report}");

        let active = input.replace(r#"? "none""#, r#"? "selection""#)
            + r#"      text "Open diary" href="/" -exact-press-haptic="selection"
"#;
        std::fs::write(&entry, active).unwrap();
        let (code, report) = run(&["check", "ios"]);
        assert_eq!(code, 0, "{report}");
        for host in ["--strict", "android", "macos"] {
            let (code, report) = run(&["check", host]);
            assert_eq!(code, 1, "{report}");
            let finding = &report["findings"][0];
            assert_eq!(finding["actual"], "value.style.press_haptic", "{report}");
            assert_eq!(finding["range"]["line"], 9);
            assert_eq!(finding["related"].as_array().unwrap().len(), 1);
            assert_eq!(finding["related"][0]["range"]["line"], 11);
        }
    }
}

#[test]
fn host_fact_refusals_locate_only_the_incompatible_resources() {
    let dir = tempfile::tempdir().unwrap();
    let source = r#"type Valid = { locale: string }
type Unsupported = { unavailableField: string }
component App:
  resource valid = exactTime() as shape Valid
  resource first = exactTime() as shape Unsupported
  resource second = exactTime() as shape Unsupported
  view:
    column:
      text valid.locale
      text first.unavailableField
      text second.unavailableField
"#;
    std::fs::write(dir.path().join("app.contract"), source).unwrap();
    for host in ["--strict", "ios"] {
        let out = Command::new(env!("CARGO_BIN_EXE_exact"))
            .args(["check", host, "--json"])
            .current_dir(dir.path())
            .output()
            .unwrap();
        let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(out.status.code(), Some(1), "{report}");
        let finding = &report["findings"][0];
        assert_eq!(finding["actual"], "resources.host-fact-fields");
        assert_eq!(finding["range"]["line"], 5);
        assert_eq!(finding["related"].as_array().unwrap().len(), 1);
        assert_eq!(finding["related"][0]["range"]["line"], 6);
    }
}

#[test]
fn web_check_uses_the_selected_entry_and_unsaved_source() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    let saved = "component App:\n  view:\n    text \"Hello\"\n";
    let refused = "component App:\n  view:\n    input type=\"file\" aria-label=\"Attach\"\n";
    std::fs::write(
        dir.join("app.json"),
        r#"{"name":"Editor","app":{"id":"org.example.editor","name":"Editor"}}"#,
    )
    .unwrap();
    std::fs::write(dir.join("app.contract"), saved).unwrap();
    std::fs::write(dir.join("editor.contract"), refused).unwrap();
    let run = |args: &[&str], stdin: &str| {
        let output = Command::new(env!("CARGO_BIN_EXE_exact"))
            .args(["check", "web", "--json"])
            .args(args)
            .current_dir(dir)
            .stdin(std::fs::File::open(dir.join(stdin)).unwrap())
            .output()
            .unwrap();
        let envelope: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        (output.status.success(), envelope)
    };
    assert!(run(&[], "app.contract").0);
    let (ok, from_disk) = run(&["editor.contract"], "app.contract");
    assert!(!ok, "{from_disk}");
    assert!(
        from_disk["findings"].to_string().contains("picker"),
        "{from_disk}"
    );
    assert_eq!(from_disk["findings"][0]["range"]["file"], "editor.contract");
    let (ok, unsaved) = run(
        &["--stdin", "--stdin-as", "new.contract"],
        "editor.contract",
    );
    assert!(!ok, "{unsaved}");
    assert!(
        unsaved["findings"].to_string().contains("picker"),
        "{unsaved}"
    );
    assert!(
        run(
            &["--stdin", "--stdin-as", "editor.contract"],
            "app.contract"
        )
        .0
    );
    assert_eq!(unsaved["findings"][0]["range"]["file"], "new.contract");
    let child = dir.join("sections");
    std::fs::create_dir(&child).unwrap();
    std::fs::write(
        child.join("attachment.contract"),
        refused.replace("App:", "Attachment:"),
    )
    .unwrap();
    std::fs::write(dir.join("composed.contract"), "use Attachment from \"./sections/attachment.contract\"\ncomponent App:\n  view:\n    Attachment()\n").unwrap();
    let (ok, imported) = run(&["composed.contract"], "app.contract");
    assert!(!ok, "{imported}");
    let range = &imported["findings"][0]["range"];
    assert_eq!(
        std::path::Path::new(range["file"].as_str().unwrap()),
        std::path::Path::new("sections/attachment.contract")
    );
    assert_eq!(range["line"], 3);
    assert!(!dir.join("new.contract").exists());
    assert_eq!(
        std::fs::read_to_string(dir.join("editor.contract")).unwrap(),
        refused
    );
}

#[test]
fn android_setup_and_build_use_the_selected_sdk_platform() {
    let scratch = tempfile::tempdir().unwrap();
    let sdk = scratch.path().join("sdk");
    std::fs::create_dir(&sdk).unwrap();
    let command = |args: &[&str]| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_exact"));
        command
            .current_dir(scratch.path())
            .env("ANDROID_HOME", &sdk)
            .args(args);
        command
    };
    let run = |args: &[&str]| {
        let output = command(args).arg("--json").output().unwrap();
        (
            output.status.code().unwrap(),
            serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap(),
        )
    };
    let (status, setup) = run(&["setup", "--check"]);
    assert_eq!(status, 0);
    assert_eq!(setup["result"]["targets"]["android"]["ready"], false);
    let terminal = || {
        let output = command(&["setup", "--check"]).output().unwrap();
        assert!(output.status.success());
        String::from_utf8(output.stdout).unwrap()
    };
    let missing = terminal();
    for (name, status) in setup["result"]["targets"].as_object().unwrap() {
        let detail = if let Some(remedy) = status["remedy"].as_str() {
            format!("{name} unavailable — {remedy}")
        } else {
            format!("{name} ready ({})", status["mode"].as_str().unwrap())
        };
        assert!(
            missing.lines().any(|line| line.trim() == detail),
            "{detail} missing from {missing}"
        );
    }
    let (status, build) = run(&["build", "android", "--release"]);
    assert_eq!(status, 3);
    assert_eq!(build["findings"][0]["actual"], "setup.missing-android-sdk");
    assert_eq!(
        build["findings"][0]["fixes"][0]["action"]["argv"],
        serde_json::json!(["exact", "setup", "--check", "--json"])
    );

    std::fs::write(
        scratch.path().join("app.contract"),
        "component App:\n  view:\n    text \"Hi\"\n",
    )
    .unwrap();
    std::fs::write(
        scratch.path().join("app.json"),
        r#"{"name":"Test","app":{"id":"com.exact.test","name":"Test"}}"#,
    )
    .unwrap();
    let platform = sdk.join("platforms/android-36");
    std::fs::create_dir_all(&platform).unwrap();
    std::fs::write(platform.join("android.jar"), []).unwrap();
    assert_eq!(
        run(&["setup", "--check"]).1["result"]["targets"]["android"]["ready"],
        true
    );
    assert!(terminal()
        .lines()
        .any(|line| line.trim() == "android ready (local-android-sdk)"));
    let (status, build) = run(&["build", "android", "--plan"]);
    assert_eq!(status, 0);
    assert_eq!(build["result"]["build_mode"], "local-android-sdk");
}

#[test]
fn ported_styles_and_actions_use_the_selected_host_and_grants() {
    let dir = tempfile::tempdir().unwrap();
    let source = r#"component App:
  state on = true
  action go:
    copyText("x")
    setRootFontSize("135%")
  view:
    column padding-left=(on ? "var(--exact-safe-area-inset-left)" : "0px"):
      text "Test" contextmenu=go
      text "Select" user-select="none"
      text "Turn" rotate="45deg"
      text "Hidden" visibility="hidden"
      text "Blur" filter="blur(2px)"
      text "Outline" outline-style="none"
      text "Small" font-size="0.66rem"
      text "Body" font-size="min(-exact-body, 19px)"
      text "Press" -exact-press-haptic="impact-light"
      text "Layout" -exact-layout-transition="500ms ease-in-out"
"#;
    std::fs::write(dir.path().join("app.contract"), source).unwrap();
    let check = |host: &str, grant: bool, refusal: Option<(&str, &str)>| {
        let grants = if grant {
            vec!["clipboard.write"]
        } else {
            vec![]
        };
        let manifest = serde_json::json!({
            "app": {"id":"org.example.port", "name":"Port"}, "grants": grants
        });
        std::fs::write(dir.path().join("app.json"), manifest.to_string()).unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_exact"))
            .args(["check", host, "--strict", "--json"])
            .current_dir(dir.path())
            .output()
            .unwrap();
        let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(
            out.status.code(),
            Some(i32::from(refusal.is_some())),
            "{report}"
        );
        if let Some((key, token)) = refusal {
            let findings = report["findings"].as_array().unwrap();
            assert_eq!(findings.len(), 1, "{report}");
            assert_eq!(findings[0]["actual"], key, "{report}");
            let range = &findings[0]["range"];
            assert_eq!(range["file"], "app.contract");
            let start = source.find(token).unwrap();
            assert_eq!(range["start"], start);
            assert_eq!(range["end"], start + token.len());
        }
    };
    check("ios", false, Some(("command.copyText", "copyText")));
    check("ios", true, None);
    for host in ["android", "macos"] {
        check(host, true, Some(("style.filter", "filter")));
    }
}

#[test]
fn push_only_succeeds_for_an_explicit_local_check() {
    let dir = tempfile::tempdir().unwrap();
    let run = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_exact"))
            .current_dir(dir.path())
            .args(["push", "--json"])
            .args(args)
            .output()
            .unwrap();
        let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(
            out.status.success(),
            report["verdict"] == "pass",
            "{report}"
        );
        report
    };
    let manifest =
        r#"{"collections":{},"byte_store":{"min_reader_version":1,"written_version":1}}"#;
    std::fs::write(dir.path().join("current.json"), manifest).unwrap();
    std::fs::write(dir.path().join("broken.json"), "{").unwrap();
    let malformed = run(&[
        "--check",
        "--recovery",
        "current.json",
        "--candidate",
        "broken.json",
    ]);
    assert_eq!(malformed["verdict"], "usage", "{malformed}");
    assert_eq!(malformed["findings"][0]["id"], "cli.argument-malformed");
    let pair = ["--candidate", "current.json", "--recovery", "current.json"];
    for args in [&[][..], &pair[..]] {
        let report = run(args);
        assert_eq!(report["verdict"], "environment", "{report}");
        assert_eq!(report["findings"][0]["id"], "push.unavailable");
    }
    for flag in ["--candidate", "--recovery"] {
        let report = run(&["--check", flag, "current.json"]);
        assert_eq!(report["findings"][0]["id"], "cli.missing-argument");
    }
    let checked = run(&["--check"]);
    assert_eq!(checked["verdict"], "pass", "{checked}");
    assert_eq!(checked["result"]["verdict"], "admitted-no-evolution-check");
    assert_eq!(checked["result"]["published"], false);
    let checked = run(&[
        "--check",
        "--candidate",
        "current.json",
        "--recovery",
        "current.json",
    ]);
    assert_eq!(checked["verdict"], "pass", "{checked}");
    assert_eq!(checked["result"]["verdict"], "rollback-safe");
    assert_eq!(checked["result"]["published"], false);
}

#[test]
fn web_check_uses_the_entire_unsaved_buffer_set() {
    use serde_json::{json, Value};
    use std::{fs, io::Write, process::Stdio};
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("app.json"),
        r#"{"app":{"id":"com.exact.reader","name":"Reader"}}"#,
    )
    .unwrap();
    let root = "use Reader from \"./reader.contract\"\ncomponent Workspace:\n  state opened = false\n  action select:\n    opened = true\n  action display:\n    showModal(\"reader\")\n  task reveal when opened:\n    after(1, display)\n  view:\n    column:\n      button \"Open\" press=select\n      Reader()\n";
    let child = "component Reader:\n  view:\n    dialog id=\"reader\":\n      text \"Hello\"\n";
    let guarded = "\ncomponent Reader:\n  view:\n    column:\n      if true:\n        dialog id=\"reader\":\n          text \"A page\"\n";
    fs::write(
        dir.path().join("app.contract"),
        "component App:\n  view:\n    text \"disk\"\n",
    )
    .unwrap();
    let buffers = json!({"buffers":[{"path":"app.contract","source":root},{"path":"reader.contract","source":guarded}]});
    let check = |input: Option<&Value>, args: &[&str]| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_exact"));
        cmd.current_dir(dir.path())
            .args(["check", "web", "app.contract", "--json"])
            .args(args);
        if input.is_some() {
            cmd.arg("--overlays-stdin");
        }
        let mut process = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        if let Some(input) = input {
            process
                .stdin
                .take()
                .unwrap()
                .write_all(input.to_string().as_bytes())
                .unwrap();
        }
        let out = process.wait_with_output().unwrap();
        serde_json::from_slice::<Value>(&out.stdout).unwrap()
    };
    let held = check(Some(&buffers), &[]);
    assert_eq!(held["exit_code"], 1, "{held}");
    assert!(!dir.path().join("reader.contract").exists());
    assert_eq!(held["findings"][0]["id"], "web.static-required");
    assert!(held["findings"][0]["message"]
        .as_str()
        .unwrap()
        .contains("target is conditional"));
    fs::write(dir.path().join("app.contract"), root).unwrap();
    fs::write(dir.path().join("reader.contract"), guarded).unwrap();
    let saved = check(None, &[]);
    for key in ["exit_code", "result", "findings", "next", "artifacts"] {
        assert_eq!(held[key], saved[key], "{key}");
    }
    let fixed = check(
        Some(&json!({"buffers":[{"path":"reader.contract","source":child}]})),
        &[],
    );
    assert_eq!(fixed["exit_code"], 0, "{fixed}");
    let duplicate = json!({"buffers":[{"path":"reader.contract","source":child},{"path":"./reader.contract","source":""}]});
    for invalid in [
        check(Some(&duplicate), &[]),
        check(Some(&buffers), &["--stdin"]),
        check(Some(&json!({"buffers":[{"source":child}]})), &[]),
    ] {
        assert_eq!(invalid["findings"][0]["id"], "cli.argument-malformed");
    }
}

#[test]
fn web_checks_the_saved_or_overlaid_contract_against_the_typescript_export() {
    use serde_json::{json, Value};
    use std::{fs, io::Write, process::Stdio};

    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("app");
    fs::create_dir(&app).unwrap();
    fs::write(
        app.join("app.json"),
        r#"{"name":"Notes","app":{"id":"org.example.notes","name":"Notes"}}"#,
    )
    .unwrap();
    let entry = app.join("app.contract");
    let bad = r#"component App:
  state name = "Ada"
  resource greeting = greet(name) as shape string else empty()
  view:
    text greeting
"#;
    let good = bad.replace("greet(name)", r#"greet(name, "!")"#);
    fs::write(app.join("app.ts"), "export function greet(name: string, suffix: string) { return name + suffix.toUpperCase() }\n").unwrap();
    let run = |build: bool, overlay: Option<&str>, no_tools: bool| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_exact"));
        cmd.current_dir(&app);
        if build {
            let out = if no_tools { "../unchecked" } else { "../site" };
            cmd.args(["--static-web", "build", ".", "--out", out, "--json"]);
        } else {
            cmd.args(["check", "web", "app.contract", "--json"]);
        }
        if no_tools {
            cmd.env("EXACT_TS_TOOLS_DIR", dir.path().join("absent"));
        }
        if overlay.is_some() {
            cmd.arg("--overlays-stdin");
        }
        let mut process = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        if let Some(source) = overlay {
            let buffers = json!({"buffers":[{"path":"app.contract","source":source}]});
            process
                .stdin
                .take()
                .unwrap()
                .write_all(buffers.to_string().as_bytes())
                .unwrap();
        }
        let out = process.wait_with_output().unwrap();
        let result: Value =
            serde_json::from_slice(&out.stdout).unwrap_or_else(|_| panic!("{out:?}"));
        assert_eq!(out.status.code().unwrap(), result["exit_code"], "{result}");
        result
    };
    fs::write(&entry, bad).unwrap();
    if exact_js_ts_build::Tools::resolve().is_ok() {
        for refusal in [run(false, None, false), run(true, None, false)] {
            assert_eq!(refusal["exit_code"], 1, "{refusal}");
            let error = &refusal["findings"][0];
            assert_eq!(error["id"], "contract-ts-typecheck", "{error}");
            assert!(
                error["message"].as_str().unwrap().contains("TS2322"),
                "{error}"
            );
            assert_eq!(error["range"]["file"], "app.ts");
            assert_eq!(error["range"]["line"], 1);
            assert_eq!(error["range"]["column"], 17);
        }
        assert!(!dir.path().join("site").exists());
        assert_eq!(run(false, Some(&good), false)["exit_code"], 0);
        assert_eq!(fs::read_to_string(&entry).unwrap(), bad);
        fs::write(&entry, &good).unwrap();
        assert_eq!(
            run(false, Some(bad), false)["findings"][0]["id"],
            "contract-ts-typecheck"
        );
        assert_eq!(run(false, None, false)["exit_code"], 0);
        assert_eq!(run(true, None, false)["exit_code"], 0);
    }
    fs::write(&entry, &good).unwrap();
    for warning in [run(false, None, true), run(true, None, true)] {
        assert_eq!(warning["exit_code"], 0, "{warning}");
        assert_eq!(
            warning["findings"][0]["id"], "web.ts-check-skipped",
            "{warning}"
        );
        assert_eq!(warning["findings"][0]["severity"], "warning");
    }
}
