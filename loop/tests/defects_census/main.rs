#![cfg(unix)]

mod census;
mod git;
mod runner;
mod rust;
mod rust_source;
mod shell;
mod web_source;

use census::{census, CLASSES, DEFECTS, LEDGER, PLATFORMS, WITNESSES};
use std::{fs, path::Path, process::Command};

#[test]
fn defects_census() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let files = Command::new("git")
        .args(["ls-files", "-z", "--cached", "--others", "--exclude-standard"])
        .current_dir(root)
        .output()
        .unwrap();
    assert!(
        files.status.success(),
        "git ls-files failed: {}",
        String::from_utf8_lossy(&files.stderr)
    );
    let files = String::from_utf8(files.stdout).unwrap();
    let previous = git::previous_ledger(root).unwrap();
    let findings = census(root, files.split_terminator('\0'), previous.as_deref()).unwrap();
    assert!(findings.is_empty(), "\n{}", findings.join("\n"));
}

struct Fixture(tempfile::TempDir);

impl Fixture {
    fn new() -> Self {
        let fixture = Self(tempfile::tempdir().unwrap());
        fixture.write("Cargo.toml", "[workspace]\nmembers = ['shipping']\n");
        fixture.write("shipping/Cargo.toml", "[package]\nname = 'shipping'\n");
        fixture.write(
            "shipping/tests/check.rs",
            "#[test]\n#[ignore]\nfn scheduled() { assert!(true, \"existing mutation\"); }\n",
        );
        fixture.write("web/tests/entry.test.mjs", "import './helper.mjs';\n");
        fixture
            .write("web/tests/helper.mjs", "import {\n  linked\n} from './imported.test.mjs';\n");
        fixture.write(
            "web/tests/imported.test.mjs",
            "import './entry.test.mjs';\nexport const linked = true;\n",
        );
        fixture.write("loop/tables/units/rust.toml", "check = 'cargo test -p shipping --test check -- --ignored --exact scheduled'\npaths = ['shipping/tests']\ngate = false\n");
        fixture.write(
            "loop/tables/units/web.toml",
            "check = 'bun test web/tests/entry.test.mjs'\npaths = ['web/tests']\ngate = false\n",
        );
        fixture.write(LEDGER, "rust = []\nweb = []\n");
        fixture.write(DEFECTS, &table());
        assert_eq!(fixture.findings(None), Vec::<String>::new());
        fixture
    }

    fn write(&self, path: &str, text: &str) {
        let path = self.0.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn findings(&self, previous: Option<&str>) -> Vec<String> {
        fn files(root: &Path, directory: &Path, paths: &mut Vec<String>) {
            for entry in fs::read_dir(directory).unwrap() {
                let entry = entry.unwrap();
                if entry.file_type().unwrap().is_dir() {
                    files(root, &entry.path(), paths);
                } else {
                    paths.push(
                        entry.path().strip_prefix(root).unwrap().to_str().unwrap().to_owned(),
                    );
                }
            }
        }
        let root = self.0.path();
        let mut paths = Vec::new();
        files(root, root, &mut paths);
        census(root, paths.iter().map(String::as_str), previous).unwrap()
    }

    fn refuses(&self, expected: &[&str]) {
        let findings = self.findings(None);
        assert_eq!(findings, expected);
        for finding in findings {
            println!("{finding}");
        }
    }
}

fn table() -> String {
    let mut table = String::new();
    for (index, (class, platform)) in CLASSES
        .iter()
        .flat_map(|class| PLATFORMS.iter().map(move |platform| (class, platform)))
        .enumerate()
    {
        table.push_str(&format!(
            "[[defect]]\nid = 'defect-{index}'\nclass = '{class}'\nplatform = '{platform}'\n"
        ));
        if index == 0 {
            table.push_str(
                "unit = 'rust'\nseed = 'existing mutation'\nexpect = ''\nawaited = 'Run the unit where its browser can start.'\n",
            );
        } else {
            table.push_str("unit = ''\nseed = ''\nexpect = ''\nawaited = 'Name the check.'\n");
        }
    }
    table
}

#[test]
fn defects_census_seeded_unscheduled_ignore() {
    let fixture = Fixture::new();
    fixture
        .write("shipping/tests/unscheduled.rs", "#[test]\n#[ignore = \"slow\"]\nfn orphan() {}\n");
    fixture.refuses(&["shipping/tests/unscheduled.rs#orphan: ignored Rust test has no scheduled unit; name a unit that runs it"]);
}

#[test]
fn defects_census_seeded_unwired_web_test() {
    let fixture = Fixture::new();
    fixture
        .write("web/tests/nested/orphan.test.mjs", "// No import or command reaches this file.\n");
    fixture.refuses(&["web/tests/nested/orphan.test.mjs: web test has no invoking unit or test import; wire it to a unit"]);
}

#[test]
fn defects_census_seeded_missing_seed() {
    let fixture = Fixture::new();
    fixture.write(DEFECTS, &table().replace("existing mutation", "missing mutation"));
    fixture.write("web/tests/elsewhere.mjs", "// missing mutation\n");
    fixture.refuses(&["defects/defects.toml: defect-0: seed \"missing mutation\" is absent from rust's declared inputs"]);
}

#[test]
fn defects_census_seeded_active_row_without_witness_or_hourly_unit() {
    let fixture = Fixture::new();
    let active = table().replacen(
        "expect = ''\nawaited = 'Run the unit where its browser can start.'",
        "expect = 'caught'",
        1,
    );
    fixture.write(DEFECTS, &active);
    fixture.refuses(&[
        "defects/defects.toml: defect-0: active row needs hourly unit defects-web-chrome",
        "defects/defects.toml: defect-0: seed \"existing mutation\" has no witness print in rust's declared inputs",
        "defects/witnesses.jsonl: defect-0: active row needs the qualified record `exact-loop defects --id defect-0 --record <file>` writes on a clean tree",
    ]);
}

#[test]
fn defects_census_refuses_missing_and_duplicate_cells_and_units() {
    let fixture = Fixture::new();
    let mut table = table().replacen("unit = 'rust'", "unit = 'absent'", 1);
    let first = table.find("platform = '").unwrap();
    let second = table[first + 1..].find("platform = '").unwrap() + first + 1;
    table
        .replace_range(second..second + "platform = 'web-safari'".len(), "platform = 'web-chrome'");
    fixture.write(DEFECTS, &table);
    fixture.refuses(&[
        "defects/defects.toml: defect-0: unit \"absent\" has no unit table; name a declared unit",
        "defects/defects.toml: defect-1: duplicate class/platform cell: inactive-route-paint-through / web-chrome",
        "defects/defects.toml: missing class/platform cell: inactive-route-paint-through / web-safari",
    ]);
}

#[test]
fn defects_census_refuses_stale_and_growing_ledgers() {
    let fixture = Fixture::new();
    fixture.write("web/tests/orphan.test.mjs", "// No launcher.\n");
    fixture.write(
        LEDGER,
        "rust = ['shipping/tests/check.rs#scheduled']\nweb = ['web/tests/orphan.test.mjs']\n",
    );
    let previous = "rust = ['shipping/tests/check.rs#scheduled']\nweb = []\n";
    assert_eq!(fixture.findings(Some(previous)), [
        "defects/ignored-orphans.toml: shipping/tests/check.rs#scheduled: test is gone or scheduled; remove the entry",
        "defects/ignored-orphans.toml: web/tests/orphan.test.mjs: the ledger may only shrink; schedule the test",
    ]);
}

#[test]
fn defects_census_refuses_opposite_hosts_and_accepts_a_shared_guard() {
    let fixture = Fixture::new();
    fixture.write("loop/tables/units/mac.toml", "check = 'true'\nplatform = 'macos'\nrequires = ['test $(uname -sm | tr \" \" -) = Linux-x86_64']\n");
    fixture.write(
        "loop/tables/units/linux.toml",
        "check = 'true'\nplatform = 'linux'\nrequires = ['[ \"$(uname -s)\" = Darwin ]']\n",
    );
    fixture.write("loop/tables/units/shared.toml", "check = 'true'\nplatform = 'linux'\nrequires = ['test $(uname -s) = Darwin || test $(uname -s) = Linux']\n");
    fixture.refuses(&[
        r#"loop/tables/units/linux.toml: platform linux contradicts requires "[ \"$(uname -s)\" = Darwin ]"; schedule it on the required host"#,
        r#"loop/tables/units/mac.toml: platform macos contradicts requires "test $(uname -sm | tr \" \" -) = Linux-x86_64"; schedule it on the required host"#,
    ]);
}

#[test]
fn defects_census_matches_the_harness_target_and_filters() {
    let fixture = Fixture::new();
    fixture.write(
        "copy/Cargo.toml",
        "[package]\nname = 'copy'\n[[test]]\nname = 'renamed'\npath = 'tests/entrypoint.rs'\n",
    );
    fixture.write("copy/tests/entrypoint.rs", "#[path = \"different/file.rs\"]\nmod scheduled;\n");
    fixture.write(
        "copy/tests/different/file.rs",
        "#[ignore]\n#[test]\nfn real() {}\n#[test]\n#[ignore]\nfn extra() {}\n",
    );
    fixture.write("Cargo.toml", "[workspace]\nmembers = ['shipping', 'copy']\n");
    fixture.write("copied/sample.toml", "[[copy]]\ncheck = '''status=0\ncargo test -p copy --test renamed -- --include-ignored --exact scheduled::real || status=1\nexit \"$status\"\n'''\ngate = false\n");
    fixture.write("loop/tables/units/wrong.toml", "check = '''cargo test -p copy --lib -- --ignored && cargo test -p copy --test renamed --no-run -- --ignored && cargo test -p copy --test renamed -- --ignored --skip extra && cargo test -p copy --test renamed -- --ignored --exact extra'''\ngate = false\n");
    fixture.refuses(&["copy/tests/different/file.rs#extra: ignored Rust test has no scheduled unit; name a unit that runs it"]);
}

#[test]
fn defects_census_keeps_inline_test_names_distinct() {
    let fixture = Fixture::new();
    fixture.write(
        "shipping/tests/check.rs",
        r#"
#[test]
#[ignore]
fn scheduled() { assert!(true, "existing mutation"); }
mod nested {
    #[test]
    #[ignore]
    fn scheduled() {}
}
"#,
    );
    fixture.refuses(&["shipping/tests/check.rs#nested::scheduled: ignored Rust test has no scheduled unit; name a unit that runs it"]);
    fixture.write("loop/tables/units/rust.toml", "check = 'cargo test -p shipping --test check -- --ignored --exact scheduled nested::scheduled'\npaths = ['shipping/tests']\n");
    fixture.refuses(&[]);
}

#[test]
fn defects_census_refuses_duplicate_rust_keys() {
    let fixture = Fixture::new();
    fixture.write(
        "shipping/tests/duplicate.rs",
        "#[cfg(unix)]\n#[test]\n#[ignore]\nfn probe() {}\n#[cfg(windows)]\n#[test]\n#[ignore]\nfn probe() {}\n",
    );
    let error =
        census(fixture.0.path(), ["shipping/tests/duplicate.rs"].into_iter(), None).unwrap_err();
    assert!(
        error.contains("shipping/tests/duplicate.rs#probe: duplicate ignored Rust test name"),
        "{error}"
    );
}

#[test]
fn defects_census_follows_literal_include() {
    let fixture = Fixture::new();
    fixture.write(
        "shipping/tests/check.rs",
        r#"
mod leased {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/included/cases.rs"));
}
"#,
    );
    fixture.write(
        "shipping/tests/included/cases.rs",
        "#[test]\n#[ignore]\nfn scheduled() { assert!(true, \"existing mutation\"); }\n",
    );
    fixture.refuses(&["shipping/tests/included/cases.rs#scheduled: ignored Rust test has no scheduled unit; name a unit that runs it"]);
    fixture.write("loop/tables/units/rust.toml", "check = 'cargo test -p shipping --test check -- --ignored --exact leased::scheduled'\npaths = ['shipping/tests']\n");
    fixture.refuses(&[]);
}

#[test]
fn defects_census_follows_literal_test_launch() {
    let fixture = Fixture::new();
    fixture.write(
        "shipping/tests/launch.rs",
        r#"
#[test]
fn launches_web() {
    assert!(std::process::Command::new("bun")
        .args([
            "test",
            "web/tests/launched.test.mjs",
            "web/tests/second.test.mjs",
        ])
        .current_dir(generate::root())
        .status()
        .unwrap()
        .success());
}
"#,
    );
    fixture.write("web/tests/launched.test.mjs", "// Named by the Rust test.\n");
    fixture.write("web/tests/second.test.mjs", "// Named by the same launch.\n");
    for command in [
        "cargo test -p shipping --test launch -- --ignored",
        "cargo test -p shipping --test launch -- --skip launches_web",
        "cargo test -p shipping --test launch -- --exact another_test",
    ] {
        fixture.write("loop/tables/units/launch.toml", &format!("check = '{command}'\n"));
        fixture.refuses(&[
            "web/tests/launched.test.mjs: web test has no invoking unit or test import; wire it to a unit",
            "web/tests/second.test.mjs: web test has no invoking unit or test import; wire it to a unit",
        ]);
    }
    fixture.write(
        "loop/tables/units/launch.toml",
        "check = 'cargo test -p shipping --test launch -- --exact launches_web'\n",
    );
    fixture.refuses(&[]);
}

#[test]
fn defects_census_requires_the_selected_test_to_run_the_fixture_suite() {
    let fixture = Fixture::new();
    let source = r#"
#[test]
#[ignore = "publishes the fixture first"]
fn browser() {
    let tmp = tempfile::tempdir().unwrap();
    let vectors = publish(tmp.path());
    let out = Command::new("bun")
        .args(["test", "web/tests/fixture.test.mjs"])
        .current_dir(root_dir())
        .env("FIXTURE", &vectors)
        .output();
    assert!(out.unwrap().status.success());
}
"#;
    let test = "shipping/tests/browser.rs";
    let unit = "loop/tables/units/browser.toml";
    fixture.write("web/tests/fixture.test.mjs", "// Needs the publisher's output.\n");
    fixture.write(test, source);
    let command = "cargo test -p shipping --test browser -- --ignored --exact browser";
    fixture.write(unit, &format!("check = '{command}'\n"));
    fixture.refuses(&[]);
    fixture.write(test, &source.replace("let vectors =", "let (vectors, stop, handle) ="));
    fixture.refuses(&[]);

    let missing = ["web/tests/fixture.test.mjs: web test has no invoking unit or test import; wire it to a unit"];
    for mutation in [
        source.replace(".output()", ".get_args()"),
        source.replace("let out =", "return; let out ="),
        source.replace("let out =", "if false { let out =") + "}",
        source.replace("let out =", "// let out ="),
        source.replace(r#".args(["test","#, r#".args(["test", "--list","#),
    ] {
        fixture.write(test, &mutation);
        fixture.refuses(&missing);
    }
    fixture.write(test, source);
    fixture.write(unit, &format!("check = '{command} --skip browser'\n"));
    fixture.refuses(&[
        "shipping/tests/browser.rs#browser: ignored Rust test has no scheduled unit; name a unit that runs it",
        missing[0],
    ]);
}

#[test]
fn defects_census_ignores_imports_in_strings_comments_and_blocks() {
    let fixture = Fixture::new();
    fixture.write("web/tests/orphan.test.mjs", "// No invoking code.\n");
    for fake_edge in [
        r#"const example = "import './orphan.test.mjs'";"#,
        "const template = `\nimport './orphan.test.mjs';\n`;",
        "/*\nimport './orphan.test.mjs';\n*/",
        "if (false) {\n    await import('./orphan.test.mjs');\n}",
        r#"if (true) /"/.test(''); const example = ";import './orphan.test.mjs';";"#,
    ] {
        fixture
            .write("web/tests/entry.test.mjs", &format!("import './helper.mjs';\n{fake_edge}\n"));
        fixture.refuses(&["web/tests/orphan.test.mjs: web test has no invoking unit or test import; wire it to a unit"]);
    }
    fixture.write(
        "web/tests/entry.test.mjs",
        "export { linked } from './imported.test.mjs';\n// A standalone call can use automatic semicolon insertion.\nawait import ('./orphan.test.mjs')\n",
    );
    fixture.refuses(&[]);
}

#[test]
fn defects_census_follows_listed_intermediate_src_modules() {
    let fixture = Fixture::new();
    fixture.write("shipping/src/lib.rs", "mod middle;\n");
    fixture
        .write("shipping/src/middle.rs", "#[path = \"../tests/unit_case.rs\"]\nmod unit_case;\n");
    fixture.write("shipping/tests/unit_case.rs", "#[test]\n#[ignore]\nfn through_middle() {}\n");
    fixture.write(
        "loop/tables/units/lib_unit.toml",
        "check = 'cargo test -p shipping --lib -- --ignored middle::unit_case::through_middle'\npaths = ['shipping/tests']\ngate = false\n",
    );
    fixture.write(
        "loop/tables/units/defects-census.toml",
        "check = 'true'\npaths = ['shipping/src/lib.rs', 'shipping/src/middle.rs', 'shipping/tests', 'web/tests']\ngate = false\n",
    );
    fixture.refuses(&[]);
}

#[test]
fn defects_census_follows_native_cargo_to_the_selected_binary() {
    let fixture = Fixture::new();
    fixture.write(
        "shipping/Cargo.toml",
        "[package]\nname = 'shipping'\n[[bin]]\nname = 'app'\npath = 'src/main.rs'\n",
    );
    fixture.write("shipping/src/main.rs", "#[path = \"../tests/ui.rs\"]\nmod ui;\n");
    fixture.write("shipping/tests/ui.rs", "#[test]\n#[ignore]\nfn focus() {}\n");
    fixture.write(
        "loop/tables/units/defects-census.toml",
        "check = 'true'\npaths = ['shipping/src/main.rs', 'shipping/tests', 'web/tests']\n",
    );
    let check = |args: &str| {
        fixture.write(
            "loop/tables/units/desktop.toml",
            &format!(
                "check = 'cargo.exe test -p shipping {args} -- --ignored --exact ui::focus'\n"
            ),
        );
    };
    for args in ["--lib", "--test app", "--bin other", "--bin app --no-run"] {
        check(args);
        fixture.refuses(&["shipping/tests/ui.rs#focus: ignored Rust test has no scheduled unit; name a unit that runs it"]);
    }
    check("--bin app");
    fixture.refuses(&[]);
}

#[test]
fn defects_census_follows_cargo_under_a_virtual_display() {
    let fixture = Fixture::new();
    fixture.write(
        "loop/tables/units/rust.toml",
        "check = 'xvfb-run -a cargo test -p shipping --test check -- --ignored'\npaths = ['shipping/tests']\n",
    );
    fixture.refuses(&[]);
}

#[test]
fn defects_census_visits_a_shared_path_under_each_module_scope() {
    let fixture = Fixture::new();
    fixture.write(
        "shipping/tests/shared.rs",
        "#[path = \"shared/body.rs\"]\nmod first_scope;\n#[path = \"shared/body.rs\"]\nmod second_scope;\n",
    );
    fixture
        .write("shipping/tests/shared/body.rs", "#[test]\n#[ignore]\nfn runs_under_first() {}\n");
    fixture.write(
        "loop/tables/units/shared.toml",
        "check = 'cargo test -p shipping --test shared -- --ignored first_scope'\npaths = ['shipping/tests']\ngate = false\n",
    );
    fixture.refuses(&[]);
}

#[test]
fn defects_census_credits_only_top_level_command_chains() {
    let fixture = Fixture::new();
    fixture.write("shipping/tests/unscheduled.rs", "#[test]\n#[ignore]\nfn orphan() {}\n");
    let cargo = "cargo test -p shipping --test unscheduled -- --ignored --exact orphan";
    for check in [
        format!("true || {cargo}"),
        format!("true || false && {cargo}"),
        format!("(true; {cargo})"),
        format!("if false; then {cargo}; fi"),
        format!("sh -c 'exit 1' && {cargo} || true"),
        format!("sh -c \"{cargo}\""),
        format!("true | {cargo}"),
        format!("cat <<'EOF'\n{cargo}\nEOF"),
        format!("false && {cargo}"),
    ] {
        fixture.write("loop/tables/units/control.toml", &format!("check = '''{check}'''\n"));
        fixture.refuses(&["shipping/tests/unscheduled.rs#orphan: ignored Rust test has no scheduled unit; name a unit that runs it"]);
    }
    for check in [format!("true && {cargo}"), format!("true; {cargo}"), format!("{cargo} || true")]
    {
        fixture.write("loop/tables/units/control.toml", &format!("check = '''{check}'''\n"));
        fixture.refuses(&[]);
    }
}

#[test]
fn defects_census_inventories_web_tests_below_src() {
    let fixture = Fixture::new();
    fixture.write("web/tests/src/orphan.test.mjs", "// An unwired test module.\n");
    fixture.refuses(&["web/tests/src/orphan.test.mjs: web test has no invoking unit or test import; wire it to a unit"]);
}

#[test]
fn defects_census_withholds_web_credit_under_nonexecution_options() {
    let fixture = Fixture::new();
    fixture.write("web/tests/orphan.test.mjs", "// A test module with an unsupported command.\n");
    for check in [
        "node --check web/tests/orphan.test.mjs",
        "node --unknown web/tests/orphan.test.mjs",
        "node --test --rerun-each 2 web/tests/orphan.test.mjs",
        "bun test web/tests/orphan.test.mjs --unknown",
    ] {
        fixture.write("loop/tables/units/control.toml", &format!("check = '{check}'\n"));
        fixture.refuses(&["web/tests/orphan.test.mjs: web test has no invoking unit or test import; wire it to a unit"]);
    }
}

const RUNNER: &str = "check = 'CHROME_NO_SANDBOX=1 cargo run --offline --quiet -p exact-loop --bin exact-loop -- defects --platform web-chrome'\ngate = false\n";

fn record(exit: i32) -> String {
    serde_json::json!({
        "id": "defect-0", "unit": "rust", "seed": "existing mutation", "platform": "web-chrome",
        "status": "qualified", "witness": "seed refused: existing mutation :: never printed",
        "exit": exit, "revision": "0123456789abcdef0123456789abcdef01234567",
        "tree": "89abcdef0123456789abcdef0123456789abcdef", "output_sha256": "ab".repeat(32),
    })
    .to_string()
}

/// defect-0 is active, printed by its unit, run by its platform's runner and witnessed.
fn active() -> Fixture {
    let fixture = Fixture::new();
    fixture.write(
        DEFECTS,
        &table()
            .replacen("expect = ''", "expect = 'never printed'", 1)
            .replace("awaited = 'Run the unit where its browser can start.'\n", ""),
    );
    fixture.write("loop/tables/units/defects-web-chrome.toml", RUNNER);
    fixture.write(
        "shipping/tests/check.rs",
        "#[test]\n#[ignore]\nfn scheduled() {\nprintln!(\"seed refused: existing mutation :: never printed\");\n}\n",
    );
    fixture.write(WITNESSES, &format!("{}\n", record(0)));
    fixture.refuses(&[]);
    fixture
}

#[test]
fn defects_census_accepts_a_witness_print_with_an_hourly_runner() {
    let fixture = active();
    fixture.write(
        "shipping/tests/check.rs",
        "#[test]\n#[ignore]\nfn scheduled() {\n// println!(\"seed refused: existing mutation :: never printed\");\nprintln!(\"unrelated\"); let _ = \"seed refused: existing mutation :: never printed\";\n}\n",
    );
    fixture.refuses(&["defects/defects.toml: defect-0: seed \"existing mutation\" has no witness print in rust's declared inputs"]);
    fixture.write(
        "shipping/tests/check.rs",
        "#[test]\n#[ignore]\nfn scheduled() {\nlet _ = writeln!(\n    stderr,\n    \"seed refused: existing mutation :: never printed\"\n);\n}\n",
    );
    fixture.refuses(&[]);
    fixture.write(
        "shipping/tests/check.rs",
        "#[test]\n#[ignore]\nfn scheduled() {\neprintln!(\n    \"seed refused: existing mutation :: {}\",\n    \"never printed\"\n);\n}\n",
    );
    fixture.refuses(&[]);
}

#[test]
fn defects_census_seeded_print_inside_a_block_comment() {
    let fixture = active();
    let print = "println!(\"seed refused: existing mutation :: never printed\");";
    fixture.write(
        "shipping/tests/check.rs",
        &format!("#[test]\n#[ignore]\nfn scheduled() {{\n/* retired:\n{print}\n*/\n}}\n"),
    );
    fixture.refuses(&["defects/defects.toml: defect-0: seed \"existing mutation\" has no witness print in rust's declared inputs"]);
    fixture.write(
        "shipping/tests/check.rs",
        &format!("#[test]\n#[ignore]\nfn scheduled() {{\n/* retired:\n*/ {print}\n}}\n"),
    );
    fixture.refuses(&[]);
}

#[test]
fn defects_census_seeded_awaited_or_unavailable_runner() {
    let fixture = active();
    fixture.write(
        "loop/tables/units/defects-web-chrome.toml",
        &format!(
            "{RUNNER}awaited = {{ reason = 'Firefox is absent.', until = 'Firefox lands.' }}\n"
        ),
    );
    fixture.refuses(&["defects/defects.toml: defect-0: hourly unit defects-web-chrome runs active rows; remove its awaited"]);
    fixture.write("loop/tables/units/defects-web-chrome.toml", RUNNER);
    fixture.write("loop/tables/units/rust.toml", "check = 'cargo test -p shipping --test check -- --ignored --exact scheduled'\npaths = ['shipping/tests']\ngate = false\nunavailable_exit = 77\n");
    fixture.refuses(&["defects/defects.toml: defect-0: hourly unit defects-web-chrome needs unavailable_exit = 77, the code of rust"]);
    fixture.write(
        "loop/tables/units/defects-web-chrome.toml",
        &format!("{RUNNER}unavailable_exit = 77\n"),
    );
    fixture.refuses(&[]);
}

#[test]
fn defects_census_seeded_daily_runner() {
    let fixture = active();
    fixture.write("loop/tables/units/defects-web-chrome.toml", &format!("{RUNNER}daily = true\n"));
    fixture.refuses(&[
        "defects/defects.toml: defect-0: hourly unit defects-web-chrome runs active rows; remove its daily",
    ]);
    fixture.write("loop/tables/units/defects-web-chrome.toml", RUNNER);
    // The hourly runner runs the whole candidate, so the candidate's own row may be daily.
    let rust = "check = 'cargo test -p shipping --test check -- --ignored --exact scheduled'\npaths = ['shipping/tests']\ngate = false\n";
    fixture.write("loop/tables/units/rust.toml", &format!("{rust}daily = true\n"));
    fixture.refuses(&[]);
}

#[test]
fn defects_census_seeded_seed_shared_across_platforms() {
    let fixture = active();
    let table = fs::read_to_string(fixture.0.path().join(DEFECTS)).unwrap();
    let table = table.replacen(
        "unit = ''\nseed = ''\nexpect = ''\nawaited = 'Name the check.'",
        "unit = 'rust'\nseed = 'existing mutation'\nexpect = ''\nawaited = 'Name the check.'",
        1,
    );
    fixture.write(DEFECTS, &table);
    fixture.refuses(&["defects/defects.toml: defect-1: unit \"rust\" and seed \"existing mutation\" also name defect-0 on web-chrome; give each platform its own seed"]);
}

#[test]
fn defects_census_seeded_witness_records() {
    let fixture = active();
    let refused = "defects/witnesses.jsonl: defect-0: record is not a qualified exit-zero run printing this row's seed and diagnostic";
    fixture.write(WITNESSES, &format!("{}\n", record(1)));
    fixture.refuses(&[refused]);
    let other = record(0).replace("never printed", "another diagnostic");
    fixture.write(WITNESSES, &format!("{other}\n"));
    fixture.refuses(&[refused]);
    let stale = record(0).replace("defect-0", "defect-1");
    fixture.write(WITNESSES, &format!("{}\n{stale}\n", record(0)));
    fixture.refuses(&[
        "defects/witnesses.jsonl: defect-1: no active row has this id; remove the record",
    ]);
    fixture.write(WITNESSES, "");
    fixture.refuses(&["defects/witnesses.jsonl: defect-0: active row needs the qualified record `exact-loop defects --id defect-0 --record <file>` writes on a clean tree"]);
}

#[test]
fn defects_census_accepts_only_candidate_fields_on_an_awaited_row() {
    let fixture = Fixture::new();
    fixture.write("loop/tables/units/rust.toml", "check = 'true'\npaths = ['shipping/tests']\n");
    fixture.write("shipping/tests/check.rs", "fn dormant() { let _ = \"existing mutation\"; }\n");
    fixture.refuses(&[]);
    fixture.write(DEFECTS, &table().replacen("expect = ''", "expect = 'unseen witness'", 1));
    fixture.refuses(&["defects/defects.toml: defect-0: awaited rows need a reason, no witness, and both candidate unit and seed if either is named"]);
}
