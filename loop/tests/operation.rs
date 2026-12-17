mod support;

#[test]
fn operation_errors_start_with_their_kind() {
    for args in [
        vec!["gate", "--budget-ms", "0"],
        vec!["gate", "--unknown", "value"],
        vec!["check", "--root", "/nonexistent-exact-loop-fixture"],
    ] {
        let output =
            support::command(env!("CARGO_BIN_EXE_exact-loop")).args(args).output().unwrap();
        assert!(!output.status.success());
        let verdict: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        let reason = verdict["failures"][0]["reason"].as_str().unwrap();
        assert!(reason.starts_with("check-failed:"), "{reason}");
    }
}

fn repository() -> tempfile::TempDir {
    let root = tempfile::tempdir().unwrap();
    support::isolate_cargo(root.path());
    std::fs::write(root.path().join(".gitignore"), "target/\n").unwrap();
    let git = support::command_in("git", root.path()).args(["init", "-q"]).output().unwrap();
    assert!(git.status.success(), "{git:?}");
    root
}

#[test]
fn hourly_only_refusals_name_the_missing_value_and_unknown_unit() {
    let root = repository();
    let refusal = |args: &[&str]| {
        let output = support::command_in(env!("CARGO_BIN_EXE_exact-loop"), root.path())
            .arg("hourly")
            .args(args)
            .output()
            .unwrap();
        assert!(!output.status.success(), "{output:?}");
        let verdict: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        verdict["failures"][0]["reason"].as_str().unwrap().to_owned()
    };
    let unknown = refusal(&["--only", "missing-hourly-unit"]);
    assert!(unknown.contains("missing-hourly-unit: unknown unit"), "{unknown}");
    assert_eq!(refusal(&["--only"]), "check-failed: --only needs a value");
    assert_eq!(refusal(&["--only", ""]), "check-failed: --only needs a value");
}

#[test]
fn measure_writes_five_readings_and_only_budget_values_and_failed_checks_write_nothing() {
    let root = repository();
    let units = root.path().join("loop/tables/units");
    std::fs::create_dir_all(&units).unwrap();
    std::fs::write(root.path().join("input"), "fixture").unwrap();
    let path = units.join("measure-pass.toml");
    let text = "# preserve bytes\ncheck = 'true' # unchanged\ngate = true\npaths = ['input']\nmeasured_ms  =  17 # reading\nbudget_ms = 100 # headroom\n";
    std::fs::write(&path, text).unwrap();
    std::fs::write(units.join("measure-fail.toml"), text.replace("'true'", "'exit 7'")).unwrap();
    let run = |ids: &[&str], check: bool| {
        let mut command = support::command_in(env!("CARGO_BIN_EXE_exact-loop"), root.path());
        command.args(["gate", "measure"]).args(ids);
        if check {
            command.arg("--check");
        }
        command.output().unwrap()
    };
    let id = "measure-pass";
    let dry = run(&[id], true);
    assert!(dry.status.success(), "{}", String::from_utf8_lossy(&dry.stdout));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
    let result = run(&[id], false);
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stdout));
    let result: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    let row = &result["measurements"][0];
    let readings = row["readings_ms"].as_array().unwrap();
    assert_eq!(readings.len(), 5);
    let largest = readings.iter().map(|v| v.as_u64().unwrap()).max().unwrap();
    assert_eq!(row["measured_ms"], largest);
    assert_eq!(row["budget_ms"], (2 * largest).max(1).div_ceil(100) * 100);
    assert_eq!(row["unit"], id);
    let expected = text.replacen("  17 # reading", &format!("  {largest} # reading"), 1).replacen(
        "100 # headroom",
        &format!("{} # headroom", row["budget_ms"]),
        1,
    );
    let actual = std::fs::read_to_string(&path).unwrap();
    let declaration = actual.lines().collect::<Vec<_>>();
    assert_eq!(declaration[0], "# preserve bytes");
    assert_eq!(declaration[1], "check = 'true' # unchanged");
    assert_eq!(declaration[2], format!("measured_ms  =  {largest} # reading"));
    assert_eq!(declaration[3], format!("budget_ms = {} # headroom", row["budget_ms"]));
    assert!(declaration[4].starts_with("readings_ms = "), "{actual}");
    for input in
        expected.lines().filter(|line| line.starts_with("gate") || line.starts_with("paths"))
    {
        assert!(actual.contains(input), "{actual}");
    }
    let recorded: toml::Table = toml::from_str(&actual).unwrap();
    assert_eq!(
        serde_json::to_value(&recorded["readings_ms"]).unwrap().as_array().unwrap(),
        readings
    );
    let damaged = actual.replacen(
        &format!("  {largest} # reading"),
        &format!("  {} # reading", largest + 1),
        1,
    );
    std::fs::write(&path, damaged).unwrap();
    let refused = support::command_in(env!("CARGO_BIN_EXE_exact-loop"), root.path())
        .args(["gate", "selections"])
        .output()
        .unwrap();
    let error = String::from_utf8_lossy(&refused.stdout);
    assert!(
        !refused.status.success() && error.contains("measure-pass: readings_ms maximum"),
        "{error}"
    );
    std::fs::write(&path, &actual).unwrap();
    let failed = run(&["measure-fail"], false);
    assert!(!failed.status.success());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), actual);
    std::fs::write(
        &path,
        text.replace("measured_ms  =  17 # reading\n", "")
            .replace("budget_ms = 100 # headroom\n", ""),
    )
    .unwrap();
    assert!(
        run(&[id], false).status.success(),
        "new rows can be measured before they have budgets"
    );
}

#[test]
fn check_json_has_no_selection_counters() {
    let root = repository();
    let output = support::command_in(env!("CARGO_BIN_EXE_exact-loop"), root.path())
        .args(["gate", "check"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stdout));
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(report["budgets"].is_object(), "{report}");
    assert!(report.get("selection_work").is_none(), "{report}");
}

#[test]
fn the_unavailable_integrate_operation_returns_usage() {
    let root = tempfile::tempdir().unwrap();
    let result = support::command_in(env!("CARGO_BIN_EXE_exact-loop"), root.path())
        .arg("integrate")
        .output()
        .unwrap();
    assert!(!result.status.success());
    let verdict: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    assert!(
        verdict["failures"][0]["reason"].as_str().unwrap().starts_with("check-failed: usage:"),
        "{verdict}"
    );
}

#[cfg(target_os = "linux")]
#[test]
fn hourly_with_no_linux_rows_exits_successfully_without_a_record() {
    let root = repository();
    let units = root.path().join("loop/tables/units");
    let cache = root.path().join("cache");
    std::fs::create_dir_all(&units).unwrap();
    std::fs::write(
        units.join("macos-only.toml"),
        "check = 'touch unwanted'\ngate = false\npaths = ['.']\nplatform = 'macos'\n",
    )
    .unwrap();
    let commit = |message: &str| {
        let git = |args: &[&str]| {
            let output = support::command_in("git", root.path()).args(args).output().unwrap();
            assert!(output.status.success(), "{output:?}");
        };
        git(&["add", "."]);
        git(&[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture.invalid",
            "commit",
            "-qm",
            message,
        ]);
    };
    commit("fixture");
    let output = support::command_in(env!("CARGO_BIN_EXE_exact-loop"), root.path())
        .args(["hourly", "--cache"])
        .arg(&cache)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"hourly: no commands are due on Linux\n");
    assert_eq!(output.stderr, b"hourly prune: skipped because no private targets are live\n");
    assert!(!cache.exists());
    assert!(!root.path().join("unwanted").exists());
    let tier = |value: &str| {
        support::command_in(env!("CARGO_BIN_EXE_exact-loop"), root.path())
            .args(["hourly", "--no-prune", "--tier", value, "--cache"])
            .arg(&cache)
            .output()
            .unwrap()
    };
    let daily = tier("daily");
    assert!(daily.status.success(), "{daily:?}");
    assert_eq!(daily.stdout, b"hourly: no daily commands are due here\n");
    // A runnable Linux row, so an unknown tier refused after dispatch would leave its marks.
    std::fs::write(
        units.join("linux-row.toml"),
        "check = 'mkdir -p target && touch target/ran-linux'\ngate = false\npaths = ['.']\nplatform = 'linux'\n",
    )
    .unwrap();
    std::fs::write(root.path().join(".gitignore"), "/target/\n/cache/\n").unwrap();
    std::fs::write(root.path().join("loop/tables/recorded.jsonl"), "").unwrap();
    commit("linux row");
    let weekly = tier("weekly");
    assert!(!weekly.status.success());
    let verdict: serde_json::Value = serde_json::from_slice(&weekly.stdout).unwrap();
    let reason = verdict["failures"][0]["reason"].as_str().unwrap();
    assert_eq!(reason, "check-failed: --tier takes hourly, daily or all, not \"weekly\"");
    assert!(!cache.exists() && !root.path().join("target/ran-linux").exists());
    let hourly = tier("hourly");
    assert!(hourly.status.success(), "{hourly:?}");
    assert!(cache.join("hourly").is_dir() && root.path().join("target/ran-linux").exists());
}
