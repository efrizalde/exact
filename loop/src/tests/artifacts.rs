use crate::{hourly, tests::Repo};

pub(super) fn fixture() -> Repo {
    let repo = Repo::new();
    repo.write("Cargo.toml", "[workspace]\nmembers = ['leaf']\nresolver = '2'\n");
    repo.command(&["cargo", "generate-lockfile", "--offline"]);
    repo
}

#[test]
fn undeclared_builds_run_with_private_ownership_and_keep_their_verdict() {
    for (command, passed) in [
        ("cargo build --offline -p leaf", true),
        ("cargo build --offline -p leaf && cargo build --offline -p leaf", true),
        ("cargo build --offline -p absent", false),
    ] {
        let repo = fixture();
        repo.write_units(&format!("---\ncheck = {command:?}\ngate = false\npaths = ['leaf']\n"));
        repo.command(&["cargo", "fmt", "--all"]);
        repo.commit();
        let (record, _) = hourly::hourly_fixture(repo.directory.path(), repo.cache.path()).unwrap();
        let row = record.commands.iter().find(|c| c.command == command).unwrap();
        assert_eq!(
            row.status,
            if passed { "passed" } else { "failed" },
            "fallback must retain the command's verdict: {row:?}"
        );
        assert_eq!(row.execution, "undeclared");
        #[cfg(debug_assertions)]
        assert!(row.dispatch_work.undeclared_builds > 0);
    }
}

#[test]
fn artifacts_keep_filters_cwd_environment_bins_and_no_shared_cargo() {
    let repo = fixture();
    repo.write("leaf/src/main.rs", "fn main() { println!(\"artifact-bin\"); }\n");
    repo.write("leaf/tests/environment.rs", r#"
#[test]
fn environment() {
    assert_eq!(std::env::current_dir().unwrap(), std::path::Path::new(env!("CARGO_MANIFEST_DIR")));
    assert_eq!(std::env::var("CARGO_MANIFEST_DIR").unwrap(), env!("CARGO_MANIFEST_DIR"));
    assert_eq!(std::env::var("CARGO_PKG_NAME").unwrap(), "leaf");
    assert_eq!(std::env::var("SLICE_VALUE").unwrap(), "two words");
    let own = std::env::current_exe().unwrap().canonicalize().unwrap();
    let leaf = std::path::Path::new(env!("CARGO_BIN_EXE_leaf")).canonicalize().unwrap();
    let profile = leaf.parent().unwrap();
    assert!(own.starts_with(profile), "test {own:?} is outside the Cargo profile {profile:?}");
    let bin = std::process::Command::new(leaf).output().unwrap();
    assert_eq!(bin.stdout, b"artifact-bin\n");
    assert!(std::process::Command::new("cargo").args(["build", "--offline", "-p", "leaf"]).status().unwrap().success());
}
#[test]
fn omitted_by_filter() { panic!("filter lost"); }
"#);
    repo.write_units(r#"
---
check = "SLICE_VALUE='two words' cargo test --offline -p leaf --test environment environment -- --exact"
gate = false
paths = ["leaf"]
"#);
    repo.command(&["cargo", "fmt", "--all"]);
    repo.commit();
    let (record, _) = hourly::hourly_fixture(repo.directory.path(), repo.cache.path()).unwrap();
    let row = record.commands.iter().find(|c| c.command.starts_with("SLICE_VALUE")).unwrap();
    assert_eq!(row.status, "passed", "{row:?}");

    assert_eq!(row.execution, "undeclared");
    #[cfg(debug_assertions)]
    {
        assert_eq!(row.dispatch_work.undeclared_builds, 1);
        assert_eq!(row.dispatch_work.shared_builds, 0);
    }
}

#[test]
fn declared_relinker_excludes_its_readers_and_missing_ownership_falls_back() {
    let repo = fixture();
    repo.write(
        "leaf/src/main.rs",
        r#"fn main() {
    let _open = std::fs::File::open(std::env::current_exe().unwrap()).unwrap();
    std::fs::create_dir("target/artifact-held").unwrap();
    std::fs::write("target/reader-ran", "read").unwrap();
    std::fs::remove_dir("target/artifact-held").unwrap();
}
"#,
    );
    repo.write_units(r#"
---
check = "cargo run --offline -p leaf --bin leaf"
exclusive = ["build-directory"]
gate = false
paths = ["leaf"]
---
check = "mkdir target/artifact-held && cargo build --offline -p leaf --bin leaf && rmdir target/artifact-held && touch target/writer-ran"
gate = false
paths = ["leaf"]
builds = "This fixture relinks a shared artifact."
exclusive = ["build-directory"]
"#,
    );
    repo.command(&["cargo", "fmt", "--all"]);
    repo.commit();
    let (record, _) = hourly::hourly_fixture(repo.directory.path(), repo.cache.path()).unwrap();
    assert!(record.passed, "{record:?}");
    let reader = record.commands.iter().find(|c| c.command.starts_with("cargo run")).unwrap();
    assert!(reader.shared_resources.iter().any(|r| r == "build-directory"));
    for marker in ["reader-ran", "writer-ran"] {
        assert!(repo.directory.path().join("target").join(marker).is_file());
    }
    let table = repo.units_text();
    {
        let seed = table.replace("exclusive = [\"build-directory\"]", "exclusive = []");
        repo.write_units(&seed);
        let units = crate::units::Units::load(repo.directory.path(), None).unwrap();
        assert!(
            units.units.iter().any(crate::hourly::artifacts::undeclared),
            "the static policy refuses missing ownership"
        );
        let (fallback, _) =
            hourly::hourly_fixture(repo.directory.path(), repo.cache.path()).unwrap();
        let writer = fallback
            .commands
            .iter()
            .find(|c| c.command.starts_with("mkdir target/artifact-held"))
            .unwrap();
        assert_eq!(writer.status, "passed", "{writer:?}");
        assert_eq!(writer.execution, "undeclared");
    }
}

#[cfg(debug_assertions)]
fn bounded(record: &hourly::Record) -> bool {
    let n = record.commands.len() as u64;
    record.dispatch_work.build_requests <= 2 * n
        && record.dispatch_work.source_inventories <= 4 * n
        && record.dispatch_work.scheduler_visits <= 4 * n * n * (record.workers as u64 + 1)
        && record.dispatch_work.artifact_write_overlaps == 0
        && record.commands.iter().all(|c| {
            c.execution == "declared-build"
                || c.execution == "undeclared"
                || c.dispatch_work.shared_builds == 0
        })
}

#[test]
fn dispatcher_law_counts_a_single_case() {
    dispatcher_law(false, false, 1);
}

#[test]
fn dispatcher_law_counts_commands_and_artifacts_at_eightfold_sizes() {
    for (tools, published) in [(false, false), (true, false), (false, true)] {
        for size in [8, 64] {
            dispatcher_law(tools, published, size);
        }
    }
}

fn dispatcher_law(tools: bool, published: bool, size: u64) {
    let repo = fixture();
    let mut table = String::new();
    let mut source = String::new();
    for i in 0..size {
        table.push_str(&format!("---\ncheck = 'cargo test --offline -p leaf --lib case_{i} -- --exact'\ngate = false\npaths = ['leaf']\n"));
        source.push_str(&format!("#[test] fn case_{i}() {{ assert_eq!(2 + 2, 4); }}\n"));
        repo.write(&format!("leaf/retained/{i}.txt"), "retained\n");
    }
    if tools {
        repo.write("leaf/src/main.rs", "fn main() {}\n");
        let manifest =
            std::fs::read_to_string(repo.directory.path().join("leaf/Cargo.toml")).unwrap();
        repo.write(
            "leaf/Cargo.toml",
            &format!("{manifest}\n[[bin]]\nname='leaf'\npath='src/main.rs'\ntest=false\n"),
        );
        table = table.replace("check = 'cargo test", "check = 'TOOL_REQUIRED=1 cargo test");
        table = table.replace("gate = false", "tool_build = 'cargo build --offline -p leaf --bin leaf'\nbuilds = 'The row builds its tool privately.'\ngate = false");
        source = source.replace(
            "assert_eq!(2 + 2, 4);",
            "assert_eq!(2 + 2, 4); if std::env::var(\"TOOL_REQUIRED\").is_ok() { assert!(std::env::var(\"EXACT_TEST_TOOLS\").is_ok()); }",
        );
    }
    if published {
        table = table.replace("gate = false", "gate = false\nprebuilt = ['cache:generated']");
        table.push_str("---\ncheck = 'cargo test --offline -p leaf --lib -- --ignored --exact publish'\ngate = false\npaths = ['leaf']\npublishes = 'cache:generated'\nexclusive = ['cache:generated']\n");
        source.push_str("#[test] #[ignore] fn publish() {}\n");
    }
    repo.write("leaf/src/lib.rs", &source);
    repo.write_units(&table);
    repo.command(&["cargo", "fmt", "--all"]);
    repo.commit();
    let record = run_artifact_fixture(&repo);
    #[cfg(debug_assertions)]
    println!(
        "dispatcher helpers={tools} published={published} N={} retained={size} {:?} wall={:.6}",
        record.commands.len(),
        record.dispatch_work,
        record.makespan_seconds
    );
    assert!(record.passed, "{record:?}");
    #[cfg(debug_assertions)]
    assert!(bounded(&record));
    #[cfg(debug_assertions)]
    assert_eq!(record.dispatch_work.artifact_runs, size + 2 + u64::from(published));
    for row in record.commands.iter().filter(|c| c.command.contains("case_")) {
        #[cfg(debug_assertions)]
        assert_eq!(row.test_cases, 1, "{row:?}");
        if published {
            assert_eq!(row.shared_resources, ["cache:generated"]);
        } else {
            assert!(row.shared_resources.is_empty(), "a private row admits no shared directory");
        }
    }
    let jobs: Vec<hourly::schedule::Job> = record
        .commands
        .iter()
        .map(|c| hourly::schedule::Job { command: c.command.clone(), ..Default::default() })
        .collect();
    let visits = |seed| {
        let mut count = 0;
        let mut pending: Vec<_> = (0..jobs.len()).collect();
        while let Some(i) = hourly::schedule::next_counted(&jobs, &pending, &[], seed, || {
            count += 1;
            true
        }) {
            pending.retain(|&j| j != i);
        }
        count
    };
    assert!(visits(false) <= 2 * (jobs.len() as u64).pow(2) * (record.workers as u64 + 1));
    let seed_start = std::time::Instant::now();
    let seeded = visits(true);
    println!("excess admission seed: {seeded} visits, {:?}", seed_start.elapsed());
    #[cfg(debug_assertions)]
    {
        let mut excess = record;
        excess.dispatch_work.scheduler_visits = seeded;
        assert!(!bounded(&excess), "excess admission scans seed");
        excess.dispatch_work.scheduler_visits = 0;
        excess.dispatch_work.artifact_write_overlaps = 1;
        assert!(!bounded(&excess), "relink a running reader seed");
    }
}

#[test]
fn processor_budgets_require_quiet_readings_on_the_calibrated_class() {
    let repo = fixture();
    repo.write_units(
        "---\ncheck = 'true'\ngate = true\npackage = 'leaf'\nmeasured_ms = 211\nbudget_ms = 500\n",
    );
    let units = crate::units::Units::load(repo.directory.path(), None).unwrap();
    let unit = units.units.iter().find(|u| u.package.as_deref() == Some("leaf")).unwrap();
    for (topology, quiet, judged, succeeds) in [
        ("8\n12", false, false, true),
        ("8\n12", true, true, true),
        ("6\n18", true, false, true),
        ("6\n12", true, false, true),
        ("19\n18", true, false, true),
        ("", true, false, true),
        ("6\n18", true, false, false),
    ] {
        let mut row = hourly::Command { command: "true".into(), ..Default::default() };
        let mut calls = 0;
        let interrupted = hourly::run_one(
            repo.directory.path(),
            &mut row,
            (&units, Some(unit)),
            hourly::Deadline::new(std::time::Instant::now(), std::time::Duration::from_secs(10)),
            quiet.then(|| hourly::ProcessorClass::from_counts(topology)),
            true,
            |_, _, _| {
                calls += 1;
                Ok(crate::process::Output {
                    success: succeeds,
                    timed_out: false,
                    code: Some(if succeeds { 0 } else { 7 }),
                    log: if succeeds { String::new() } else { "fixture failure".into() },
                    elapsed_ms: 1,
                    cpu_ms: 712,
                })
            },
        );
        assert!(!interrupted);
        assert_eq!(row.budget_judged, judged, "{topology:?}");
        assert_eq!(row.readings_ms, vec![712; if quiet { 3 } else { 1 }]);
        assert_eq!(calls, if quiet { 3 } else { 1 });
        assert_eq!(row.status, if judged || !succeeds { "failed" } else { "passed" });
        if judged {
            assert!(row.log_tail.unwrap().contains(
                "unit-budget-exceeded: smallest of three 712 ms; measured 211 ms; budget 500 ms"
            ));
        } else if !succeeds {
            assert_eq!(row.log_tail.as_deref(), Some("fixture failure"));
        }
    }
    let mut row = hourly::Command { command: "true".into(), ..Default::default() };
    hourly::run_one(
        repo.directory.path(),
        &mut row,
        (&units, Some(unit)),
        hourly::Deadline::new(std::time::Instant::now(), std::time::Duration::from_secs(10)),
        Some(hourly::ProcessorClass::detect(repo.directory.path())),
        true,
        crate::process::shell,
    );
    assert_eq!(row.status, "passed");
    assert_eq!(row.readings_ms.len(), 3);
    assert!(row.processor_seconds > 0.0);
}

#[test]
fn worker_and_test_thread_settings_reach_the_real_record() {
    if std::env::var_os("EXACT_LOOP_WORKER_SETTING_CHILD").is_some() {
        let repo = fixture();
        repo.write_units(
            "---\ncheck = 'true'\ngate = true\npackage = 'leaf'\nbudget_ms = 100\nquiet = true\n",
        );
        repo.command(&["cargo", "fmt", "--all"]);
        repo.commit();
        let (_, path) = hourly::hourly_fixture(repo.directory.path(), repo.cache.path()).unwrap();
        let record: hourly::Record = crate::read_json(&path).unwrap().unwrap();
        assert_eq!((record.workers, record.test_threads), (2, 1));
        assert_eq!(record.simulator_limit, 2);
        let quiet = record.commands.iter().find(|c| c.command == "true").unwrap();
        assert_eq!(quiet.status, "passed", "{quiet:?}");
        assert_eq!(quiet.readings_ms.len(), 3, "{quiet:?}");
        if cfg!(target_os = "linux") {
            assert_eq!(record.processor_class, hourly::ProcessorClass::Uncalibrated);
            assert!(!quiet.budget_judged, "Linux has no calibrated blocking budget");
        }
        return;
    }
    let output = crate::test_environment::command(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "hourly::artifact_tests::worker_and_test_thread_settings_reach_the_real_record",
        ])
        .env("EXACT_LOOP_WORKER_SETTING_CHILD", "1")
        .env("EXACT_HOURLY_WORKERS", "2")
        .env("EXACT_HOURLY_TEST_THREADS", "1")
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stdout));
    for value in ["0", "wrong"] {
        let output = crate::test_environment::command(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "hourly::artifact_tests::worker_and_test_thread_settings_reach_the_real_record",
            ])
            .env("EXACT_LOOP_WORKER_SETTING_CHILD", "1")
            .env("EXACT_HOURLY_WORKERS", value)
            .output()
            .unwrap();
        assert!(!output.status.success(), "invalid worker seed passed");
    }
}

#[test]
fn doctest_failures_and_declared_clippy_flags_are_not_lost() {
    let repo = fixture();
    repo.write(
        "leaf/src/lib.rs",
        "/// ```\n/// assert_eq!(leaf::value(), 2);\n/// ```\npub fn value() -> u8 { 1 }\n",
    );
    repo.write_units("---\ncheck = 'cargo test --offline -p leaf'\ngate = false\npaths = ['leaf']\n---\ncheck = 'cargo test --offline -p leaf --doc -- --skip value'\ngate = false\npaths = ['leaf']\n---\ncheck = 'CARGO_BUILD_WARNINGS=allow cargo clippy --offline -p leaf -- -D unused-variables'\ngate = false\npaths = ['leaf']\n",
    );
    repo.command(&["cargo", "fmt", "--all"]);
    repo.commit();
    let (record, _) = hourly::hourly_fixture(repo.directory.path(), repo.cache.path()).unwrap();
    let row = record.commands.iter().find(|c| c.command == "cargo test --offline -p leaf").unwrap();
    let skipped_doc = record.commands.iter().find(|c| c.command.contains("--doc --")).unwrap();
    assert_eq!(skipped_doc.status, "passed", "doctest harness arguments: {skipped_doc:?}");
    assert_eq!(row.status, "failed", "{row:?}");
    assert!(row.log_tail.as_deref().unwrap().contains("doctest"));
    repo.write("leaf/src/lib.rs", "pub fn value() -> u8 { let unused = 1; 1 }\n");
    repo.command(&["cargo", "fmt", "--all"]);
    repo.commit();
    let (record, _) = hourly::hourly_fixture(repo.directory.path(), repo.cache.path()).unwrap();
    let clippy = record
        .commands
        .iter()
        .find(|c| c.command == hourly::WORKSPACE[1])
        .expect("workspace Clippy row");
    assert_eq!(clippy.status, "passed", "ordinary workspace lint warning: {clippy:?}");
    let declared =
        record.commands.iter().find(|c| c.command.contains("-D unused-variables")).unwrap();
    assert_eq!(declared.status, "failed", "declared lint flag: {declared:?}");
    assert!(
        declared.log_tail.as_deref().is_some_and(|log| log.contains("unused variable")),
        "{declared:?}"
    );

    repo.write(
        "leaf/src/lib.rs",
        "pub fn wait(waiting: bool) { while waiting { std::hint::spin_loop(); } }\n",
    );
    repo.command(&["cargo", "fmt", "--all"]);
    repo.commit();
    let (record, _) = hourly::hourly_fixture(repo.directory.path(), repo.cache.path()).unwrap();
    let clippy = record.commands.iter().find(|c| c.command == hourly::WORKSPACE[1]).unwrap();
    assert_eq!(clippy.status, "failed", "deny-level workspace lint: {clippy:?}");
    assert!(
        clippy.log_tail.as_deref().is_some_and(|log| log.contains("while_immutable_condition")),
        "{clippy:?}"
    );
}

#[test]
fn blocking_doctest_rows_keep_their_passing_evidence() {
    let repo = fixture();
    let documented = |name: &str| {
        format!("/// ```\n/// assert_eq!(leaf::{name}(), 1);\n/// ```\npub fn {name}() -> u8 {{\n    1\n}}\n")
    };
    repo.write("leaf/src/lib.rs", &documented("selected"));
    repo.write_units("---\ncheck = 'cargo test --offline -p leaf --doc selected'\ngate = true\nbudget_ms = 1000\npackage = 'leaf'\n");
    repo.commit();
    let row = || {
        let (record, _) = hourly::hourly_fixture(repo.directory.path(), repo.cache.path()).unwrap();
        record.commands.into_iter().find(|c| c.command.ends_with("--doc selected")).unwrap()
    };
    let passed = row();
    assert_eq!(
        (passed.status.as_str(), passed.execution.as_str()),
        ("passed", "artifacts"),
        "{passed:?}"
    );
    #[cfg(debug_assertions)]
    assert_eq!(passed.test_cases, 1, "{passed:?}");
    repo.write("leaf/src/lib.rs", &documented("renamed"));
    repo.commit();
    let refused = row();
    assert_eq!(refused.status, "failed", "{refused:?}");
    assert!(refused.log_tail.as_deref().is_some_and(|log| log.contains("test-filter-empty")));
}

#[test]
fn preparations_stay_with_the_generated_input_they_check() {
    let repo = fixture();
    repo.write("leaf/build.rs", r#"
fn main() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../target/generated");
    println!("cargo:rerun-if-changed={}", path.display());
    let value = std::fs::read_to_string(path).unwrap();
    std::fs::write(std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join("value.rs"), format!("const VALUE: u8 = {};", value.trim())).unwrap();
}
"#);
    repo.write("leaf/src/lib.rs", "include!(concat!(env!(\"OUT_DIR\"), \"/value.rs\"));\n#[test] fn first() { assert_eq!(VALUE, 1); }\n#[test] fn second() { assert_eq!(VALUE, 2); }\n");
    let table = ["first", "second"].iter().enumerate().map(|(i, filter)| format!("---\ncheck = 'cargo test --offline -p leaf --lib {filter} -- --exact'\nprepare = 'mkdir -p target && echo {} > target/generated'\ngate = false\npackage = 'leaf'\nbuilds = 'The generator selects the compilation input for this row.'\nquiet = true\nexclusive = ['build-directory']\n", i + 1)).collect::<String>();
    repo.write_units(&table);
    repo.command(&["cargo", "fmt", "--all"]);
    repo.commit();
    let (record, _) = hourly::hourly_fixture(repo.directory.path(), repo.cache.path()).unwrap();
    let rows: Vec<_> =
        record.commands.iter().filter(|c| c.command.starts_with("prepare:")).collect();
    assert_eq!(rows.len(), 2, "{record:?}");
    for row in rows {
        assert_eq!(row.status, "passed", "{row:?}");
        #[cfg(debug_assertions)]
        assert_eq!(row.test_cases, 1);
    }
    repo.write_units(
        &table.lines().filter(|l| !l.starts_with("builds =")).collect::<Vec<_>>().join("\n"),
    );
    let (record, _) = hourly::hourly_fixture(repo.directory.path(), repo.cache.path()).unwrap();
    for row in record.commands.iter().filter(|c| c.command.starts_with("prepare:")) {
        assert_eq!(row.status, "passed", "undeclared preparation must run: {row:?}");
        assert_eq!(row.execution, "undeclared");
    }
}

#[test]
fn artifacts_restore_toolchain_selection_without_parent_rustup() {
    if std::env::var_os("EXACT_LOOP_TOOLCHAIN_CHILD").is_some() {
        let repo = fixture();
        repo.write(
            "rust-toolchain.toml",
            &std::fs::read_to_string(
                std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../rust-toolchain.toml"),
            )
            .unwrap(),
        );
        repo.write("leaf/src/lib.rs", "#[test] fn selected_toolchain() { assert!(!std::env::var(\"RUSTUP_TOOLCHAIN\").unwrap().is_empty()); }\n");
        repo.write_units("---\ncheck = 'cargo test --offline -p leaf --lib selected_toolchain -- --exact'\ngate = false\npackage = 'leaf'\n");
        repo.command(&["cargo", "fmt", "--all"]);
        repo.commit();
        let (record, _) = hourly::hourly_fixture(repo.directory.path(), repo.cache.path()).unwrap();
        let row =
            record.commands.iter().find(|c| c.command.contains("selected_toolchain")).unwrap();
        assert_eq!(row.status, "passed", "{row:?}");
        return;
    }
    let output = crate::test_environment::command(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "hourly::artifact_tests::artifacts_restore_toolchain_selection_without_parent_rustup",
            "--nocapture",
        ])
        .env("EXACT_LOOP_TOOLCHAIN_CHILD", "1")
        .env_remove("RUSTUP_TOOLCHAIN")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn run_artifact_fixture(repo: &Repo) -> hourly::Record {
    hourly::hourly_run(
        repo.directory.path(),
        repo.cache.path(),
        2,
        1,
        |root, units, commands, start, class| {
            hourly::parallel(root, units, commands, start, 2, 1, class)
        },
    )
    .unwrap()
    .0
}

#[test]
fn binary_and_integration_only_packages_keep_their_test_verdict() {
    let repo = fixture();
    std::fs::remove_file(repo.directory.path().join("leaf/src/lib.rs")).unwrap();
    repo.write("leaf/src/main.rs", "fn main() {}\n");
    repo.write("helper/Cargo.toml", "[package]\nname='helper'\nversion='0.1.0'\nedition='2021'\n");
    repo.write("helper/src/lib.rs", "pub fn helper() {}\n");
    repo.write("leaf/Cargo.toml", "[package]\nname='leaf'\nversion='0.1.0'\nedition='2021'\n[dependencies]\nhelper={path='../helper'}\n");
    repo.command(&["cargo", "generate-lockfile", "--offline"]);
    repo.write("leaf/tests/only.rs", "#[test] fn integration() { assert_eq!(2 + 2, 4); }\n");
    repo.write_units(
        "---\ncheck = 'cargo test --offline -p leaf'\ngate = false\npaths = ['leaf']\n",
    );
    repo.command(&["cargo", "fmt", "--all"]);
    repo.commit();
    let run = || {
        run_artifact_fixture(&repo)
            .commands
            .into_iter()
            .find(|c| c.command == "cargo test --offline -p leaf")
            .unwrap()
    };
    let row = run();
    assert_eq!(row.status, "passed", "{row:?}");
    assert_eq!(row.execution, "artifacts");
    #[cfg(debug_assertions)]
    assert_eq!(row.test_cases, 1);
    repo.write("leaf/tests/only.rs", "#[test] fn integration() { assert_eq!(2 + 2, 5); }\n");
    let seeded = run();
    assert_eq!(seeded.status, "failed");
    #[cfg(debug_assertions)]
    assert_eq!(seeded.test_cases, 1);
    assert!(seeded.log_tail.unwrap().contains("integration"));
}

#[test]
fn build_preparation_precedes_artifact_execution_and_keeps_failures() {
    let repo = fixture();
    repo.write("leaf/src/lib.rs", "#[test] fn prepared() { assert!(std::path::Path::new(\"../target/build-prepared\").exists()); }\n");
    let table = "---\ncheck = 'cargo test --offline -p leaf --lib prepared -- --exact'\nbuild_prepare = 'cargo build --offline -p leaf && touch target/build-prepared'\nbuilds = 'The warmup compiles the input before the test runs.'\nexclusive = ['build-directory']\ngate = false\npaths = ['leaf']\n";
    repo.write_units(table);
    repo.command(&["cargo", "fmt", "--all"]);
    repo.commit();
    let run = || hourly::hourly_fixture(repo.directory.path(), repo.cache.path()).unwrap().0;
    let clean = run();
    let row = clean.commands.iter().find(|c| c.command.contains("--lib prepared")).unwrap();
    assert_eq!(row.status, "passed", "{row:?}");
    assert_eq!(row.execution, "artifacts");
    #[cfg(debug_assertions)]
    assert_eq!(row.test_cases, 1);
    std::fs::remove_file(repo.directory.path().join("target/build-prepared")).unwrap();
    repo.write_units(&table.replace("build-directory", "fixture-catalogue"));
    let independent = run();
    let early = independent.commands.iter().find(|c| c.command.contains("--lib prepared")).unwrap();
    assert_eq!(early.status, "passed", "{early:?}");
    assert_eq!(early.execution, "artifacts");
    assert_eq!(
        early.build_preparation.as_deref(),
        Some("cargo build --offline -p leaf && touch target/build-prepared")
    );
    #[cfg(debug_assertions)]
    {
        assert_eq!(early.test_cases, 1);
        assert!(
            independent.dispatch_work.source_inventories <= 4 * independent.commands.len() as u64
        );
        assert!(independent.dispatch_work.build_requests <= 2 * independent.commands.len() as u64);
    }
    std::fs::remove_file(repo.directory.path().join("target/build-prepared")).unwrap();
    repo.write_units(
        &table.lines().filter(|l| !l.starts_with("build_prepare")).collect::<Vec<_>>().join("\n"),
    );
    let seed = run();
    assert_eq!(
        seed.commands.iter().find(|c| c.command.contains("--lib prepared")).unwrap().status,
        "failed",
        "missing prebuild seed"
    );
    let warmup = "cargo build --offline -p leaf && touch target/build-prepared";
    assert_eq!(table.matches(warmup).count(), 1);
    repo.write("target/prepare-log", &format!("error: preparation failed\n{}", "ø".repeat(9000)));
    repo.write_units(&table.replace(warmup, "cat target/prepare-log; exit 1"));
    let prepare_failure = run();
    repo.write("leaf/src/lib.rs", "compile_error!(\"artifact fixture fails\");\n");
    repo.write_units(&table.replace(warmup, "touch target/build-prepared"));
    let artifact_failure = run();
    assert!(repo.directory.path().join("target/build-prepared").is_file());

    let mut failures = Vec::new();
    for (record, prefix, diagnostic) in [
        (prepare_failure, "build-prepare: ", "error: preparation failed"),
        (artifact_failure, "artifact-build: ", "artifact fixture fails"),
    ] {
        let row = record.commands.iter().find(|c| c.command.contains("--lib prepared")).unwrap();
        assert_eq!(row.status, "failed");
        let log = row.log_tail.as_deref().unwrap();
        let count = log.chars().count();
        if !log.starts_with(prefix) || !log.contains(diagnostic) || count > 8000 {
            failures.push(format!("{prefix} {count} characters, head {log:.120}"));
        }
        if prefix == "build-prepare: " {
            assert_eq!(count, 8000);
        }
    }
    assert!(failures.is_empty(), "{failures:?}");
}

#[test]
fn dynamic_library_products_keep_shared_directory_ownership() {
    let repo = fixture();
    let manifest = "[package]\nname='leaf'\nversion='0.1.0'\nedition='2021'\n[lib]\ncrate-type=['rlib','dylib']\n";
    repo.write("leaf/Cargo.toml", manifest);
    repo.write("leaf/tests/library.rs", "#[test] fn library() { assert_eq!(leaf::value(), 1); }\n");
    repo.write_units("---\ncheck = 'cargo test --offline -p leaf --test library'\nexclusive = ['build-directory']\ngate = false\npaths = ['leaf']\n");
    repo.command(&["cargo", "fmt", "--all"]);
    repo.commit();
    let run = || {
        run_artifact_fixture(&repo)
            .commands
            .into_iter()
            .find(|c| c.command.ends_with("--test library"))
            .unwrap()
    };
    let row = run();
    assert_eq!(row.status, "passed", "{row:?}");
    assert_eq!(row.execution, "artifacts");
    #[cfg(debug_assertions)]
    assert_eq!(row.test_cases, 1);
    assert!(
        row.shared_resources.iter().any(|r| r == "build-directory"),
        "dynamic library path was not reserved: {row:?}"
    );
    repo.write("leaf/Cargo.toml", &manifest.replace("'rlib','dylib'", "'rlib'"));
    let row = run();
    assert_eq!(row.status, "passed", "{row:?}");
    #[cfg(debug_assertions)]
    assert_eq!(row.test_cases, 1);
    assert!(
        row.shared_resources.iter().any(|r| r == "build-directory"),
        "retained executable snapshots still reside in the shared directory"
    );
}
