use crate::{hourly, tests::Repo};
use hourly::artifact_tests::fixture;

#[test]
fn declared_rustflags_displace_inherited_encoded_flags() {
    let encoded = |text| {
        let cargo = super::parse(text).unwrap();
        let command = super::Plan::cargo(std::path::Path::new("."), None, &cargo.env);
        command
            .get_envs()
            .find(|(name, _)| *name == "CARGO_ENCODED_RUSTFLAGS")
            .map(|(_, value)| value.map(|v| v.to_owned()))
    };
    assert_eq!(encoded("cargo test"), None);
    assert_eq!(encoded("RUSTFLAGS='--cfg exact_native' cargo test"), Some(None));
    assert_eq!(
        encoded("RUSTFLAGS= CARGO_ENCODED_RUSTFLAGS=-O cargo test"),
        Some(Some("-O".into()))
    );
}

fn write_workspace(repo: &Repo, workspace: &str) {
    repo.write(
        &format!("{workspace}/Cargo.toml"),
        "[workspace]\nmembers = ['member']\nresolver = '2'\n",
    );
    repo.write(
        &format!("{workspace}/member/Cargo.toml"),
        "[package]\nname = 'member'\nversion = '0.1.0'\nedition = '2021'\n",
    );
    repo.write(
        &format!("{workspace}/member/src/lib.rs"),
        r#"
#[test]
fn first() { observe("first"); }
#[test]
fn second() { observe("second"); }

fn observe(name: &str) {
    let executable = std::env::current_exe().unwrap();
    let target = std::env::var_os("CARGO_TARGET_DIR").unwrap();
    assert!(executable.starts_with(&target), "{executable:?} outside {target:?}");
    let directory = std::path::Path::new(&target).file_name().unwrap().to_str().unwrap();
    assert_eq!(directory, std::env::var("EXPECTED_TARGET").unwrap());
    let marker = std::env::args().find(|arg| arg.starts_with("unused_")).unwrap();
    std::fs::write(std::path::Path::new(&target).join(marker), name).unwrap();
}
"#,
    );
    repo.command(&[
        "cargo",
        "generate-lockfile",
        "--offline",
        "--manifest-path",
        &format!("{workspace}/Cargo.toml"),
    ]);
}

#[test]
fn workspace_plans_build_once_and_run_from_workspace_targets() {
    let cases = [
        ("side/Cargo.toml -p member", "first"),
        ("side/Cargo.toml -p member", "second"),
        ("side/member/Cargo.toml", "first"),
        ("other/member/Cargo.toml", "first"),
    ];
    for size in [8, 64] {
        let repo = fixture();
        write_workspace(&repo, "side");
        write_workspace(&repo, "other");
        let table = (0..size)
            .map(|i| {
                let (manifest, filter) = cases[i % cases.len()];
                let split = if i % 2 == 1 { "=" } else { " " };
                let root = manifest.split('/').next().unwrap();
                let target = super::workspace_directory(std::path::Path::new(root));
                format!("---\ncheck = 'EXPECTED_TARGET={target} cargo test --offline --manifest-path{split}{manifest} --lib {filter} -- --exact --skip unused_{i}'\ngate = false\npaths = ['{root}']\n")
            })
            .collect::<String>();
        repo.write_units(&table);
        repo.command(&["cargo", "fmt", "--all"]);
        repo.commit();
        #[cfg(debug_assertions)]
        let start = std::time::Instant::now();
        let (record, _) = hourly::hourly_fixture(repo.directory.path(), repo.cache.path()).unwrap();
        let rows: Vec<_> = record
            .commands
            .iter()
            .filter(|row| row.command.starts_with("EXPECTED_TARGET"))
            .collect();
        assert_eq!(rows.len(), size);
        repo.write(crate::hourly::timings::FILE, "");
        let targets =
            hourly::planned_private_targets(repo.directory.path(), crate::units::Platform::Macos)
                .unwrap();
        let selected: Vec<_> = targets
            .values()
            .filter(|ids| rows.iter().any(|row| ids.contains(&row.units[0])))
            .collect();
        assert_eq!(selected.len(), 2, "one private target per workspace");
        for (i, row) in rows.iter().enumerate() {
            assert_eq!(row.status, "passed", "{row:?}");
            assert_eq!(row.execution, "artifacts", "{row:?}");
            assert!(!row.resources.iter().any(|resource| resource == "build-directory"), "{row:?}");
            assert!(
                !row.shared_resources.iter().any(|resource| resource == "build-directory"),
                "{row:?}"
            );
            #[cfg(debug_assertions)]
            assert_eq!(row.test_cases, 1, "{row:?}");
            let (target, _) = targets.iter().find(|(_, ids)| ids.contains(&row.units[0])).unwrap();
            let marker = repo
                .directory
                .path()
                .join("target/hourly")
                .join(target)
                .join(format!("unused_{i}"));
            assert_eq!(
                std::fs::read_to_string(marker).unwrap_or_default(),
                cases[i % cases.len()].1,
                "the requested filter must run for row {i}"
            );
        }
        #[cfg(debug_assertions)]
        {
            let builds = rows.iter().map(|row| row.dispatch_work.build_requests).sum::<u64>();
            println!(
                "WORKSPACE_PLANS rows={size} builds={builds} seconds={:.3}",
                start.elapsed().as_secs_f64()
            );
            assert_eq!(builds, 3, "one build per workspace and compilation request");
        }
    }
}

#[test]
fn workspace_plans_refuse_nonliteral_untracked_and_opaque_commands() {
    let repo = fixture();
    write_workspace(&repo, "side");
    let absolute = repo.directory.path().join("side/Cargo.toml");
    let outside = tempfile::tempdir().unwrap();
    let relative_outside =
        format!("../{}/Cargo.toml", outside.path().file_name().unwrap().to_string_lossy());
    std::fs::write(outside.path().join("Cargo.toml"), "[workspace]\n").unwrap();
    std::os::unix::fs::symlink(outside.path(), repo.directory.path().join("linked")).unwrap();
    let control = "cargo test --offline --manifest-path side/Cargo.toml -p member --lib";
    let mut cases = vec![(control.into(), false)];
    for path in [
        absolute.to_str().unwrap(),
        &relative_outside,
        "untracked/Cargo.toml",
        "missing/Cargo.toml",
        "linked/Cargo.toml",
        "$MANIFEST",
        "Cargo.toml",
        "leaf/Cargo.toml",
    ] {
        cases.push((control.replace("side/Cargo.toml", path), true));
    }
    for suffix in [
        "--config profile.release.lto=true",
        "--config=profile.release.lto=true",
        "--target-dir target/seed",
        "--target-dir=target/seed",
        "--help",
        "-h",
        "--list",
        "-- --help",
        "-- --list",
        "&& true",
        "|| true",
        "; true",
        "| cat",
        "&",
        "> output",
        "< input",
        "\ntrue",
        "`true`",
        "(true)",
        "# comment",
    ] {
        cases.push((format!("{control} {suffix}"), true));
    }
    let table = cases
        .iter()
        .map(|(command, _)| format!("---\ncheck = {command:?}\ngate = false\npaths = ['side']\n"))
        .collect::<String>();
    repo.write_units(&table);
    repo.commit();
    write_workspace(&repo, "untracked");
    let units = crate::units::Units::load(repo.directory.path(), None).unwrap();
    let mismatches: Vec<_> = cases
        .iter()
        .zip(&units.units)
        .filter(|((command, refused), row)| {
            assert_eq!(&row.check, command);
            crate::hourly::artifacts::undeclared(row) != *refused
        })
        .map(|((command, _), _)| command)
        .collect();
    assert!(mismatches.is_empty(), "workspace admission differed for {mismatches:?}");
}

#[test]
fn workspace_plans_admit_only_plain_tests() {
    let repo = fixture();
    write_workspace(&repo, "side");
    repo.write("side/member/src/main.rs", "fn main() {}");
    let commands = [
        ("test", "--lib", false),
        ("run", "--bin member", true),
        ("build", "--bin member", true),
        ("rustc", "--lib", true),
        ("test", "--doc", true),
        ("test", "--features example", true),
        ("test", "--features=example", true),
        ("test", "-F example", true),
        ("test", "-Fexample", true),
        ("test", "--no-default-features", true),
        ("test", "--all-features", true),
    ];
    let table = commands
        .iter()
        .map(|(verb, args, _)| format!("---\ncheck = 'cargo {verb} --offline --manifest-path side/Cargo.toml -p member {args}'\ngate = false\npaths = ['side']\n"))
        .collect::<String>();
    repo.write_units(&table);
    repo.commit();
    let units = crate::units::Units::load(repo.directory.path(), None).unwrap();
    let rejected: Vec<_> = units
        .units
        .iter()
        .zip(commands)
        .filter_map(|(unit, (_, _, opaque))| {
            (super::undeclared(unit) != opaque || super::check_key(unit).is_none() != opaque)
                .then_some(&unit.check)
        })
        .collect();
    assert!(rejected.is_empty(), "wrong admission for {rejected:?}");
}

#[test]
fn workspace_plans_refuse_preparation_in_a_different_workspace() {
    let repo = fixture();
    write_workspace(&repo, "side");
    write_workspace(&repo, "other");
    repo.write_units(
        r#"
---
build_prepare = 'cargo build --offline -p leaf'
check = 'cargo test --offline --manifest-path side/Cargo.toml -p member --lib first'
builds = 'fixture helper'
gate = false
paths = ['side']
---
prepare = 'cargo build --offline --manifest-path other/Cargo.toml -p member'
check = 'cargo test --offline --manifest-path side/Cargo.toml -p member --lib second'
gate = false
paths = ['side']
---
build_prepare = 'cargo build --offline --manifest-path side/Cargo.toml -p member'
check = 'cargo test --offline -p leaf --lib valid'
builds = 'fixture helper'
gate = false
paths = ['leaf']
"#,
    );
    repo.commit();
    let units = crate::units::Units::load(repo.directory.path(), None).unwrap();
    let admitted: Vec<_> = units
        .units
        .iter()
        .take(3)
        .filter(|unit| super::check_key(unit).is_some() || !super::undeclared(unit))
        .map(|unit| &unit.check)
        .collect();
    assert!(admitted.is_empty(), "mismatched preparation was admitted for {admitted:?}");
}

#[test]
fn workspace_plans_load_standalone_declarations() {
    let repo = fixture();
    write_workspace(&repo, "side");
    repo.write_units("---\ncheck = 'cargo test --offline --manifest-path side/Cargo.toml --lib'\ngate = false\npaths = ['side']\n");
    std::fs::remove_dir_all(repo.directory.path().join(".git")).unwrap();
    let units = crate::units::Units::load(repo.directory.path(), None)
        .unwrap_or_else(|error| panic!("standalone declarations should load: {error}"));
    assert!(super::undeclared(&units.units[0]));
    assert!(super::check_key(&units.units[0]).is_none());
}

#[test]
fn workspace_plans_report_a_broken_tracked_manifest() {
    let repo = fixture();
    repo.write("side/Cargo.toml", "[workspace\n");
    repo.write_units("---\ncheck = 'cargo test --offline --manifest-path side/Cargo.toml --lib'\ngate = false\npaths = ['side']\n");
    repo.commit();
    let discovery_error = || {
        crate::units::Units::load(repo.directory.path(), None)
            .err()
            .expect("Cargo's refusal of the tracked manifest must fail unit discovery")
    };
    let error = discovery_error();
    assert!(error.contains("side/Cargo.toml") && error.contains("unclosed table"), "{error}");
    std::fs::remove_file(repo.directory.path().join("side/Cargo.toml")).unwrap();
    let error = discovery_error();
    assert!(error.contains("side/Cargo.toml") && error.contains("does not exist"), "{error}");
}

#[test]
fn workspace_shell_preparation_preserves_a_declared_cargo_target() {
    let repo = fixture();
    write_workspace(&repo, "side");
    repo.write(".gitignore", "target/\n/configured-output/\n");
    repo.write("side/.cargo/config.toml", "[build]\ntarget-dir = '../configured-output'\n");
    repo.write("side/member/src/main.rs", "fn main() { println!(\"configured\"); }");
    repo.write_units(
        r#"
---
prepare = 'cd side && cargo build --offline -p member --bin member'
check = 'test "$("./configured-output/debug/member")" = configured'
builds = 'fixture build'
exclusive = ['build-directory']
gate = false
paths = ['side']
"#,
    );
    repo.command(&["cargo", "fmt", "--all"]);
    repo.commit();
    let (record, _) = hourly::hourly_fixture(repo.directory.path(), repo.cache.path()).unwrap();
    let row = record.commands.iter().find(|row| row.units.contains(&"row-000".into())).unwrap();
    assert_eq!(row.status, "passed", "the configured target must reach the check: {row:?}");
}

#[test]
fn workspace_plans_keep_one_target_across_shell_preparation_and_check() {
    let repo = fixture();
    write_workspace(&repo, "side");
    repo.write(".gitignore", "target/\n/configured-output/\n");
    repo.write(".cargo/config.toml", "[build]\ntarget-dir = 'configured-output'\n");
    repo.write("leaf/src/main.rs", "fn main() {\n    println!(\"root\");\n}\n");
    repo.write("side/member/src/main.rs", "fn main() { println!(\"prepared\"); }");
    repo.write_units(
        r#"
---
prepare = 'cargo build --offline -p leaf --bin leaf'
check = 'test "$("./configured-output/debug/leaf")" = root'
gate = false
paths = ["leaf"]
---
prepare = 'cargo build --offline --manifest-path side/Cargo.toml -p member --bin member'
check = 'test "$("$CARGO_TARGET_DIR/debug/member")" = prepared'
gate = true
measured_ms = 15000
budget_ms = 30000
paths = ["side"]
"#,
    );
    repo.command(&["cargo", "fmt", "--all"]);
    repo.commit();
    let (record, _) = hourly::hourly_fixture(repo.directory.path(), repo.cache.path()).unwrap();
    let rows: Vec<_> =
        record.commands.iter().filter(|row| row.command.starts_with("prepare:")).collect();
    let failures: Vec<_> = rows.iter().filter(|row| row.status != "passed").collect();
    assert!(failures.is_empty(), "prepare and check must share a Cargo target: {failures:?}");
    let alternate = rows.iter().find(|row| row.command.contains("side/Cargo.toml")).unwrap();
    assert!(
        alternate.resources.iter().any(|resource| resource == "build-directory"),
        "an opaque check must retain shared ownership: {alternate:?}"
    );
    repo.write(crate::hourly::timings::FILE, "");
    let (subset, _) = hourly::hourly_on(
        repo.directory.path(),
        repo.cache.path(),
        crate::units::Platform::Macos,
        hourly::Pruning::Skip,
        0,
        (hourly::Tier::Hourly, &["row-001".into()]),
        crate::hourly::timings::Timings::load,
    )
    .unwrap()
    .unwrap();
    assert_eq!(subset.commands.len(), 1);
    assert_eq!(subset.commands[0].status, "passed", "{subset:?}");
}
