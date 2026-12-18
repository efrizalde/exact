fn undeclared_rows(rows: &[super::Unit]) -> Vec<&str> {
    rows.iter()
        .filter(|u| crate::hourly::artifacts::undeclared(u))
        .map(|u| u.check.as_str())
        .collect()
}

fn independent_writers(rows: &[super::Unit]) -> Vec<&str> {
    rows.iter()
        .filter(|u| {
            crate::hourly::artifacts::shared_writer(u)
                && !u.exclusive.iter().any(|r| r == "build-directory")
        })
        .map(|u| u.check.as_str())
        .collect()
}

use crate::units::Units;
use std::fs;

mod budget_work {
    use super::*;
    use crate::work::SelectionCounts;
    use std::collections::BTreeSet;
    use std::path::Path;
    use std::time::Instant;

    fn within_law(units: &Units, counts: &SelectionCounts, scale: u64) -> Result<(), String> {
        let u = units.units.len() as u64;
        let declarations = units
            .units
            .iter()
            .flat_map(|row| row.paths.iter())
            .map(|path| path.split('/').count() as u64)
            .sum::<u64>();
        let package_paths =
            units.packages.values().map(|p| p.directory.split('/').count() as u64).sum::<u64>();
        let direct_edges =
            units.packages.values().map(|p| p.dependencies.len() as u64).sum::<u64>();
        let roots = units
            .units
            .iter()
            .filter(|u| u.gate() && u.block_on_dependency_change)
            .filter_map(|u| u.package.as_deref())
            .collect::<BTreeSet<_>>()
            .len() as u64;
        // Replicas have no cross-replica dependency edges.
        let dependency_bound = roots * (direct_edges / scale);
        let bound = 16 * (u + declarations + package_paths + dependency_bound);
        if counts.closures > roots
            || counts.dependency_edges > dependency_bound
            || counts.steps + counts.path_checks > bound
        {
            return Err(format!("discovery work exceeds {roots} closures, {dependency_bound} dependency edges or {bound} steps: {counts:?}"));
        }
        Ok(())
    }

    fn replicate(root: &Path, baseline: &Units, scale: u64) -> Units {
        let mut result = Units::load(root, None).unwrap();
        result.units.clear();
        result.packages.clear();
        result.inputs.clear();
        result.copy_rows.clear();
        for shard in 0..scale {
            let namespace = |name: &str| format!("batch/{shard}/{name}");
            let path = |name: &str| match name {
                "." => name.into(),
                "" => format!("batch/{shard}"),
                _ => namespace(name),
            };
            let command = |text: &str| format!("{text} # batch/{shard}");
            let copy = |file: &str| {
                format!(
                    "copied/{}-{shard}",
                    file.trim_end_matches(".toml").trim_start_matches("copied/")
                ) + ".toml"
            };
            for (name, package) in &baseline.packages {
                let mut package = package.clone();
                package.directory = path(&package.directory);
                package.dependencies = package.dependencies.iter().map(|p| namespace(p)).collect();
                package.closure = Default::default();
                result.packages.insert(namespace(name), package);
            }
            for (file, rows) in &baseline.copy_rows {
                let mut rows = rows.clone();
                for (_, row) in &mut rows {
                    for (key, convert) in [
                        ("package", &namespace as &dyn Fn(&str) -> String),
                        ("check", &command),
                        ("prepare", &command),
                    ] {
                        if let Some(value) = row.get_mut(key) {
                            *value = convert(value.as_str().unwrap()).into();
                        }
                    }
                }
                result.copy_rows.insert(copy(file), rows);
            }
            for unit in &baseline.units {
                let mut unit = unit.clone();
                if let Some(file) = unit.source.as_mut().filter(|_| unit.id.starts_with("copied/"))
                {
                    let renamed = copy(file);
                    unit.id = format!("{renamed}{}", &unit.id[file.len()..]);
                    *file = renamed;
                } else {
                    unit.id = namespace(&unit.id);
                    unit.source = unit.source.as_deref().map(&path);
                }
                unit.package = unit.package.as_deref().map(namespace);
                unit.check = command(&unit.check);
                unit.prepare = unit.prepare.as_deref().map(command);
                unit.paths = unit.paths.iter().map(|p| path(p)).collect();
                unit.measured_ms = Some(1);
                unit.budget_ms = Some(1);
                result.units.push(unit);
            }
            for (name, paths) in &baseline.inputs {
                result.inputs.insert(namespace(name), paths.iter().map(|p| path(p)).collect());
            }
        }
        result
    }

    #[test]
    fn shared_package_budget_work_is_bounded() {
        let repo = crate::tests::Repo::new();
        let root = repo.directory.path();
        let within = |size, counts: &SelectionCounts| {
            let bound = 30 * size + 100;
            let observed = counts.steps + counts.path_checks;
            assert_eq!(counts.closures, 0);
            (observed <= bound).then_some(observed).ok_or((observed, bound))
        };
        let mut previous = None;
        for size in [8, 64, 512] {
            let mut rows = String::new();
            for i in 0..size {
                let path = format!("outside/{i:04}");
                repo.write(&path, "external input");
                rows.push_str(&format!(
                    "---\ncheck = 'true # row {i}'\npackage = 'leaf'\ngate = true\npaths = [{path:?}]\nmeasured_ms = 1\nbudget_ms = 100\n"
                ));
            }
            repo.write_units(&rows);
            let units = Units::load(root, None).unwrap();
            let start = Instant::now();
            let (budget, errors) = units.budget_report();
            let counts = units.work.counts();
            println!(
                "shared package: rows={size} cases={} {counts:?} wall={:?}",
                budget.count,
                start.elapsed()
            );
            assert!(errors.is_empty(), "{errors:?}");
            assert_eq!(budget.count as u64, size + 3);
            assert_eq!(budget.median_ms, 1.0);
            let observed = within(size, &counts).expect("shared package exceeds the linear bound");
            if let Some((previous_size, last, last_increment)) = previous {
                let increment = observed - last;
                if let Some(last_increment) = last_increment {
                    assert!(increment <= 9 * last_increment);
                }
                previous = Some((size, observed, Some(increment)));
                assert_eq!(size, 8 * previous_size);
            } else {
                previous = Some((size, observed, None));
            }
            if size == 64 {
                let seed = Units::load(root, None).unwrap();
                let start = Instant::now();
                let (report, errors) = crate::units::legacy::Walk(&seed).report();
                assert!(errors.is_empty(), "{errors:?}");
                assert_eq!(
                    serde_json::to_value(report).unwrap(),
                    serde_json::to_value(budget).unwrap()
                );
                let refusal = within(size, &seed.work.counts()).unwrap_err();
                println!(
                    "shared package exhaustive seed refused {refusal:?} in {:?}",
                    start.elapsed()
                );
            }
        }
    }

    #[test]
    fn budget_discovery_work_is_bounded() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let baseline = Units::load(root, None).unwrap();
        let mut base_work = 0;
        let mut base_cases = 0;
        for scale in [1, 8, 64] {
            let generated;
            let units = if scale == 1 {
                &baseline
            } else {
                generated = replicate(root, &baseline, scale);
                &generated
            };
            let start = Instant::now();
            let (distribution, errors) = units.budget_report();
            let elapsed = start.elapsed();
            assert!(errors.is_empty(), "{errors:?}");
            assert_eq!(units.units.len() as u64, baseline.units.len() as u64 * scale);
            let counts = units.work.counts();
            println!(
                "{scale}x units={} cases={} {counts:?} wall={elapsed:?}",
                units.units.len(),
                distribution.count
            );
            within_law(units, &counts, scale).unwrap();
            let work = counts.steps + counts.path_checks + counts.dependency_edges;
            if scale == 1 {
                base_work = work;
                base_cases = distribution.count as u64;
            }
            assert!(distribution.count as u64 >= base_cases * scale);
            assert!(work <= 2 * scale * base_work, "{scale}x exceeded the linear count from 1x");
        }
        let seed = Units::load(root, None).unwrap();
        let start = Instant::now();
        let (distribution, errors) = crate::units::legacy::Walk(&seed).report();
        let counts = seed.work.counts();
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(
            serde_json::to_value(distribution).unwrap(),
            serde_json::to_value(baseline.budget_report().0).unwrap(),
        );
        let refusal = within_law(&seed, &counts, 1).unwrap_err();
        println!("per-path recomputation refused after {:?}: {refusal}", start.elapsed());
    }
}

fn blocking_checks(name: &str) -> Vec<String> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    super::toml_files(root, "loop/tables/units", &super::declaration_paths(root, None).unwrap().0)
        .unwrap()
        .into_iter()
        .filter_map(|file| {
            let text = super::read(root, &file).unwrap().unwrap();
            let unit: super::Unit = toml::from_str(&text).unwrap();
            (unit.package.as_deref() == Some(name) && unit.gate()).then_some(unit.check)
        })
        .collect()
}

#[test]
fn blocking_loop_row_keeps_its_correctness_suites() {
    let expected = [
        "cargo test -p exact-loop --lib -- --exact queue::tests::ownership_and_message_refusals_precede_discovery_and_select_no_units queue::tests::a_verified_tree_with_an_unignored_untracked_file_cannot_land queue::tests::lock_excludes_second_writer_and_releases_on_drop queue::tests::expired_lease_refuses_landing_and_cannot_be_stolen_while_live",
        "cargo test -p exact-loop --lib checks::tests::cap_privacy_external_list_and_vendor_exemption -- --exact",
        "cargo test -p exact-loop --lib queue::tests::regressions::a_record_directory_becoming_unwritable_respects_the_ref_boundary -- --exact",
        "cargo test -p exact-loop --lib -- --exact tests::receipts::disjoint_inputs_invalidate_only_their_reader receipt::tests::receipt_compatibility_is_guarded",
        "cargo test -p exact-loop --test operation",
        "cargo test -p exact-loop --test queue_receipts -- blocking_queue_",
    ];
    let mut expected = expected.map(String::from);
    expected.sort_unstable();
    let mut declared = blocking_checks("exact-loop");
    declared.sort_unstable();
    assert_eq!(declared, expected, "the blocking loop partition changed");
}

#[test]
fn blocking_apple_row_keeps_its_full_library() {
    assert!(
        blocking_checks("exact-apple-session")
            .iter()
            .any(|c| c == "cargo test -p exact-apple-session --lib"),
        "the median whole suite fits"
    );
}

#[test]
fn blocking_policy_refuses_each_invariant() {
    let repo = crate::tests::Repo::new();
    repo.write("game/fixture", "game input");
    repo.write(
        "game/Cargo.toml",
        "[package]\nname = 'game-fixture'\nversion = '0.1.0'\nedition = '2021'\n[workspace]\n",
    );
    repo.write("game/src/lib.rs", "");

    repo.write("gpu/fixture", "gpu input");
    repo.write("package.json", "{}\n");
    repo.write("loop/tables/seed-exemptions.toml", "");
    repo.write("host/web-js/unit.test.mjs", "");
    repo.write("host/web-js/helper.mjs", "");
    repo.write(
        "loop/tables/units/bun-file.toml",
        "check = 'bun test ./host/web-js/unit.test.mjs'\ngate = true\npaths = ['host']\nmeasured_ms = 1\nbudget_ms = 100\n",
    );
    let seeds = [
        ("bun-directory", "check = 'bun test ./host/web-js'", "./host/web-js is not a test file"),
        ("bun-absent", "check = 'bun test host/web-js/absent.test.mjs'", "not a test file"),
        ("bun-helper", "check = 'bun test ./host/web-js/helper.mjs'", "not a test file"),
        ("preload", "check = 'bun test --preload ./setup.mjs ./unit.test.mjs'", "--preload"),
        ("env-file", "check = 'bun test --env-file=.env ./unit.test.mjs'", "--env-file"),
        (
            "redirect",
            r#"check = '''printf 'build.rustflags=["-C","opt-level=3"]' > .cargo/config.toml'''"#,
            "literal",
        ),
        ("pipe", "check = 'cargo test -p leaf | bun test ./unit.test.mjs'", "literal"),
        ("substitution", "check = 'cargo test -p $(printf leaf)'", "literal"),
        ("empty-step", "check = 'cargo test -p leaf &&'", "literal"),
        ("package-scope", "check = 'cargo test -p leaf --release'", "--release"),
        ("cli-scope", "check = 'cargo test -p exact-cli --release'", "--release"),
        (
            "pipe-scope",
            "check = 'cargo test --manifest-path game/Cargo.toml | cargo test --release'",
            "literal",
        ),
        (
            "manifest-scope",
            "check = 'cargo test --manifest-path leaf/Cargo.toml --release'",
            "--release",
        ),
        (
            "manifest-traversal",
            "check = 'cargo test --manifest-path game/../leaf/Cargo.toml --release'",
            "--release",
        ),
        ("release", "check = 'cargo test --release'", "--release"),
        ("short-release", "check = 'cargo test -r -p leaf'", "-r"),
        ("combined-release", "check = 'cargo test -qr -p leaf'", "-qr"),
        ("rustflags", "check = 'RUSTFLAGS=flags cargo test'", "RUSTFLAGS"),
        ("env-program", "check = 'env cargo test -p leaf'", "cannot use env"),
        (
            "encoded",
            "check = 'CARGO_ENCODED_RUSTFLAGS=flags cargo test'",
            "CARGO_ENCODED_RUSTFLAGS",
        ),
        ("profile", "check = 'cargo test --profile host-dev'", "--profile"),
        ("profile-assign", "check = 'CARGO_PROFILE_DEV_OPT_LEVEL=3 cargo test'", "CARGO_PROFILE_"),
        ("profile-equals", "check = 'cargo test --profile=web'", "--profile"),
        ("config", "check = 'cargo test --config apple/tool/release.toml'", "--config"),
        ("source", "check = 'source flags.sh && cargo test'", "source"),
        ("dot", "check = '. flags.sh && cargo test'", "cannot use ."),
        ("script", "check = 'bun leaf/script.mjs'", "script"),
        (
            "wasm",
            "check = 'cargo test --lib'\nprepare = 'cargo build --target wasm32-unknown-unknown'",
            "prepare",
        ),
        ("measured", "check = 'cargo test --lib measured'\nmeasured_ms = 3501", "3501 ms"),
    ];
    for (name, body, _) in seeds {
        let measurement = if name == "measured" { "" } else { "measured_ms = 3500\n" };
        let paths = if name.contains("scope") || name == "manifest-traversal" {
            "['game', 'package.json']"
        } else {
            "['leaf']"
        };
        repo.write(
            &format!("loop/tables/units/{name}.toml"),
            &format!("{body}\n{measurement}budget_ms = 7100\ngate = true\npaths = {paths}\n"),
        );
    }
    let outside_sub = repo.cache.path().join("outside/sub");
    std::fs::create_dir_all(&outside_sub).unwrap();
    std::fs::create_dir_all(repo.cache.path().join("outside/game")).unwrap();
    std::fs::write(repo.cache.path().join("outside/game/Cargo.toml"), "").unwrap();
    std::fs::create_dir_all(repo.directory.path().join("toolchain")).unwrap();
    std::os::unix::fs::symlink(&outside_sub, repo.directory.path().join("alias")).unwrap();
    for (name, manifest, paths, gate) in [
        ("game", "game/Cargo.toml", "['game', 'gpu/fixture', 'package.json']", true),
        ("game-parent", "toolchain/../game/Cargo.toml", "['game']", true),
        ("game-symlink-parent", "alias/../game/Cargo.toml", "['game']", true),
        ("mixed", "game/Cargo.toml", "['game', 'leaf']", true),
        ("mixed-table", "game/Cargo.toml", "['game', 'loop/tables/seed-exemptions.toml']", true),
        ("hourly", "game/Cargo.toml", "['leaf']", false),
    ] {
        repo.write(
            &format!("loop/tables/units/{name}.toml"),
            &format!("check = 'cargo test --manifest-path {manifest} --release --test {name}'\ngate = {gate}\npaths = {paths}\nmeasured_ms = 1\nbudget_ms = 100\n"),
        );
    }
    repo.write(
        "loop/tables/units/debug.toml",
        "check = 'cargo test --profile dev --lib'\nprepare = 'test -f Cargo.toml'\ngate = true\npaths = ['leaf']\nmeasured_ms = 3500\nbudget_ms = 7000\n",
    );
    repo.write(
        "loop/tables/units/mixed-package.toml",
        "check = 'cargo test -p leaf --release'\ngate = true\npaths = ['game']\npackage = 'leaf'\nmeasured_ms = 1\nbudget_ms = 100\n",
    );
    repo.write(
        "copied/fixture.toml",
        "[[verification]]\ncheck = 'cargo test -p app -r'\ngate = true\npackage = 'app'\nmeasured_ms = 1\nbudget_ms = 100\n",
    );
    // Bun files outside the checkout, or outside the unit's inputs as written or as resolved.
    let outside = repo.cache.path().join("outside.test.mjs");
    std::fs::write(&outside, "").unwrap();
    repo.write("other/unit.test.mjs", "");
    let links = repo.directory.path().join("host/web-js");
    std::os::unix::fs::symlink(&outside, links.join("outside.test.mjs")).unwrap();
    std::os::unix::fs::symlink("../../other/unit.test.mjs", links.join("other.test.mjs")).unwrap();
    // The same links under game/ lose the game scope's exemption; a game file of its own keeps it.
    let game = repo.directory.path().join("game");
    std::os::unix::fs::symlink(&outside, game.join("outside.test.mjs")).unwrap();
    std::os::unix::fs::symlink("../other/unit.test.mjs", game.join("other.test.mjs")).unwrap();
    repo.write("game/unit.test.mjs", "");
    repo.write("game/suite/unit.test.mjs", "");
    for (name, path) in [("bun-game", "game/unit.test.mjs"), ("bun-game-directory", "game/suite")] {
        repo.write(
            &format!("loop/tables/units/{name}.toml"),
            &format!("check = 'bun test {path}'\ngate = true\npaths = ['game']\nmeasured_ms = 1\nbudget_ms = 100\n"),
        );
    }
    let sibling = repo.cache.path().file_name().unwrap().to_str().unwrap();
    let files = [
        ("bun-absolute", outside.to_str().unwrap().to_owned()),
        ("bun-parent", format!("../{sibling}/outside.test.mjs")),
        ("bun-traversal", "host/../host/web-js/unit.test.mjs".into()),
        ("bun-external-link", "host/web-js/outside.test.mjs".into()),
        ("bun-uncovered-link", "host/web-js/other.test.mjs".into()),
        ("bun-uncovered", "other/unit.test.mjs".into()),
        ("bun-game-external-link", "game/outside.test.mjs".into()),
        ("bun-game-uncovered-link", "game/other.test.mjs".into()),
    ];
    for (name, file) in &files {
        let paths = if name.starts_with("bun-game") { "game" } else { "host" };
        repo.write(
            &format!("loop/tables/units/{name}.toml"),
            &format!("check = 'bun test {file}'\ngate = true\npaths = ['{paths}']\nmeasured_ms = 1\nbudget_ms = 100\n"),
        );
    }
    let root = repo.directory.path();
    let refusal = Units::load_blocking(root, None).err().expect("invalid rows survived discovery");
    let refused: Vec<_> =
        refusal.lines().skip(1).filter_map(|line| line.split_once(": ")).collect();
    let expected = seeds.map(|(name, _, reason)| (name, reason));
    let expected = expected.into_iter().chain([
        ("game-symlink-parent", "--release"),
        ("mixed", "--release"),
        ("mixed-table", "--release"),
        ("mixed-package", "--release"),
        ("copied/fixture.toml#verification[0]", "-r"),
        ("default:spare", "scripts/gate measure default:spare --check"),
    ]);
    let expected = expected.chain(files.iter().map(|(name, _)| (*name, "is not a test file")));
    let missed: Vec<_> = expected
        .filter(|(name, reason)| {
            !refused.iter().any(|(id, rule)| id == name && rule.contains(reason))
        })
        .collect();
    let count = seeds.len() + 6 + files.len();
    assert_eq!((missed, refused.len()), (vec![], count), "refusals: {refused:?}");
}

#[test]
fn blocking_policy_refuses_before_scheduling_and_in_static_check() {
    let repo = crate::tests::Repo::new();
    repo.write(
        "loop/tables/units/release.toml",
        "check = 'cargo test -p leaf --release'\ngate = true\npackage = 'leaf'\nmeasured_ms = 1\nbudget_ms = 100\n",
    );
    let options = repo.options();
    let run = crate::gate::run_gate(
        &options,
        |_, _, _, _| panic!("the gate scheduled a command with invalid blocking rows"),
        Default::default(),
        crate::gate::Invocation::Qualification,
    );
    assert_eq!(run.verdict.cost.units_run, 0);
    let static_error = crate::checks::check(&crate::checks::CheckOptions {
        root: options.root,
        range: None,
        deny: options.deny,
    })
    .err()
    .expect("static check admitted an invalid blocking row");
    for reason in ["release: blocking Cargo does not admit --release", "default:app"] {
        assert!(run.verdict.failures.iter().any(|f| f.reason.contains(reason)), "{run:?}");
        assert!(static_error.contains(reason), "{static_error}");
    }
}

#[test]
fn named_blocking_filter_refuses_renamed_and_ignored_tests() {
    let repo = crate::tests::Repo::new();
    repo.write("leaf/tests/second.rs", "#[test] fn sibling() {}");
    for (name, gate) in [("leaf", true), ("app", false), ("spare", false)] {
        repo.write(
            &format!("loop/tables/units/{name}.toml"),
            &format!("check = 'cargo test -p {name} --lib --test second -- --exact valid sibling'\npackage = '{name}'\ngate = {gate}\nmeasured_ms = 100\nbudget_ms = 200\n"),
        );
    }
    let options = repo.options();
    let first = crate::gate(&options);
    assert!(first.passed, "{first:?}");
    assert_eq!(first.cost.units_run, 1, "{first:?}");
    let key = &first.passed_units[0].key.hash;
    let reused = crate::gate(&options);
    assert_eq!(reused.cost.units_reused, 1, "{reused:?}");
    std::fs::write(
        options.cache.join("receipts").join(format!("{key}.json")),
        serde_json::json!({"key": key, "completed_filter": true}).to_string(),
    )
    .unwrap();
    let checked = crate::gate(&options);
    assert!(checked.passed, "{checked:?}");
    assert_eq!(checked.cost.units_run, 1, "{checked:?}");
    for (seed, result) in [
        ("#[test] fn renamed() {}", "0 passed; 0 failed; 0 ignored"),
        ("#[test] #[ignore] fn valid() {}", "0 passed; 0 failed; 1 ignored"),
    ] {
        repo.write("leaf/src/lib.rs", seed);
        let verdict = crate::gate(&options);
        assert_eq!(verdict.cost.units_run, 1, "{verdict:?}");
        assert!(verdict.passed_units.is_empty(), "{verdict:?}");
        assert!(
            verdict.failures.iter().any(|failure| {
                failure.unit == "leaf"
                    && failure.reason.contains(result)
                    && failure.reason.contains("test-filter-empty")
            }),
            "{verdict:?}"
        );
    }
}

#[test]
fn named_harnesses_and_examples_are_admitted_and_read_from_cargo_headers() {
    let repo = crate::tests::Repo::new();
    repo.write("leaf/src/lib.rs", "#[test] fn selected() {}\n");
    repo.write("leaf/tests/second.rs", "#[test] fn other() {}\n");
    repo.write("leaf/examples/demo.rs", "fn main() {}\n#[test] fn selected() {}\n");
    let rows = [
        ("harnesses", "cargo test -p leaf --lib --tests selected", "leaf", true),
        ("example", "cargo test -p leaf --example demo selected", "leaf", true),
        ("app", "cargo test -p app", "app", false),
        ("spare", "cargo test -p spare", "spare", false),
    ];
    for (name, check, package, gate) in rows {
        repo.write(
            &format!("loop/tables/units/{name}.toml"),
            &format!("check = '{check}'\npackage = '{package}'\ngate = {gate}\nmeasured_ms = 100\nbudget_ms = 200\n"),
        );
    }
    let root = repo.directory.path();
    let units = Units::load_blocking(root, None).unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(units.units.iter().filter(|u| u.gate()).count(), 2);
    let options = repo.options();
    let first = crate::gate(&options);
    assert!(first.passed, "an implicit integration harness with no match was refused: {first:?}");
    assert_eq!(first.cost.units_run, 2, "{first:?}");
    for (seed, path, refused) in [
        ("#[test] fn renamed() {}\n", "leaf/src/lib.rs", "harnesses"),
        ("fn main() {}\n#[test] #[ignore] fn selected() {}\n", "leaf/examples/demo.rs", "example"),
    ] {
        let kept = std::fs::read_to_string(root.join(path)).unwrap();
        repo.write(path, seed);
        let verdict = crate::gate(&options);
        let failed: Vec<_> = verdict.failures.iter().map(|f| f.unit.as_str()).collect();
        assert_eq!(failed, [refused], "{verdict:?}");
        assert!(verdict.failures[0].reason.contains("test-filter-empty"), "{verdict:?}");
        repo.write(path, &kept);
    }
}

#[test]
fn blocking_evidence_requires_each_harness_and_exact_name() {
    let check = "cargo test -p leaf --test first --test second -- --exact first second";
    let success = "     Running tests/first.rs (out/deps/first-0a1b2c3d)\ntest first ... ok\ntest result: ok. 1 passed; 0 failed;\n     Running tests/second.rs (out/deps/second-0a1b2c3d)\ntest second ... ok\ntest result: ok. 1 passed; 0 failed;";
    for (log, passed) in [
        (success.into(), true),
        (success.replace("test first ... ok", "test first - should panic ... ok"), true),
        (success.replace("test second ... ok", "test renamed ... ok"), false),
        (success.replace("test result: ok. 1 passed; 0 failed;\n", ""), false),
        (
            success.replace(
                "test first ... ok\ntest result: ok. 1 passed",
                "test result: ok. 0 passed",
            ),
            false,
        ),
        ("running 0 tests".into(), false),
    ] {
        let mut output = crate::process::Output {
            success: true,
            log,
            code: Some(0),
            elapsed_ms: 0,
            cpu_ms: 0,
            timed_out: false,
        };
        crate::hourly::artifacts::refuse_empty_tests(check, &mut output, true, &Default::default());
        assert_eq!(output.success, passed, "{}", output.log);
        if !passed {
            assert!(output.log.contains("test-filter-empty"), "{}", output.log);
        }
    }
}

#[test]
fn blocking_evidence_accepts_game_store_filter_across_default_harnesses() {
    let check =
        "cargo test -j 4 --manifest-path game/Cargo.toml -p exact-game-store derive_metadata";
    let positive = "\nrunning 1 test\ntest derive_metadata_stays_stable ... ok\n\ntest result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out\n";
    let empty = "\nrunning 0 tests\n\ntest result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 1 filtered out\n";
    let log = format!("{}{positive}{}", empty.repeat(10), empty.repeat(10));
    assert_blocking_evidence(check, log.clone(), true);
    assert_blocking_evidence(
        check,
        log.replace("derive_metadata_stays_stable", "unrelated"),
        false,
    );
}

#[test]
fn blocking_evidence_accepts_game_core_registration_across_test_targets() {
    let check = "cargo test -j 4 --manifest-path game/Cargo.toml -p exact-game-core --tests -- every_test_file_is_registered --exact";
    assert_registration_evidence(check);
}

#[test]
fn blocking_evidence_accepts_game_scene_registration_across_test_targets() {
    let check = "cargo test -j 4 --manifest-path game/Cargo.toml -p exact-game-scene --tests -- every_test_file_is_registered --exact";
    assert_registration_evidence(check);
}

#[test]
fn blocking_evidence_keeps_joined_cargo_results_with_their_command() {
    let check = "cargo test -p leaf --tests -- --exact first && cargo test -p leaf --test second -- --exact second";
    let finished = "    Finished `test` profile target(s) in 0.01s\n";
    let empty = "test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 1 filtered out\n";
    let log = |first, second| {
        format!("{finished}{empty}test {first} ... ok\ntest result: ok. 1 passed; 0 failed;\n{finished}     Running tests/second.rs (out/deps/second-0a1b2c3d)\ntest {second} ... ok\ntest result: ok. 1 passed; 0 failed;")
    };
    assert_blocking_evidence(check, log("first", "second"), true);
    assert_blocking_evidence(check, log("second", "first"), false);
}

fn assert_registration_evidence(check: &str) {
    let empty = "\nrunning 0 tests\n\ntest result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 3 filtered out\n";
    let positive = "\nrunning 1 test\ntest every_test_file_is_registered ... ok\n\ntest result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 8 filtered out\n";
    let log = format!("{empty}{positive}{empty}");
    assert_blocking_evidence(check, log.clone(), true);
    assert_blocking_evidence(check, log.replace("every_test_file_is_registered", "renamed"), false);
    assert_blocking_evidence(
        check,
        format!("{log}{}", empty.replace("ok. 0 passed; 0 failed", "FAILED. 0 passed; 1 failed")),
        false,
    );
    assert_blocking_evidence(
        check,
        format!(
            "{log}{}",
            empty.replace("0 ignored", "1 ignored").replacen(
                "running 0 tests\n",
                "running 1 test\ntest every_test_file_is_registered ... ignored, reason\n",
                1
            )
        ),
        false,
    );
}

fn assert_blocking_evidence(check: &str, log: String, passed: bool) {
    let mut output =
        crate::process::Output { success: true, log, code: Some(0), ..Default::default() };
    crate::hourly::artifacts::refuse_empty_tests(check, &mut output, true, &Default::default());
    assert_eq!(output.success, passed, "{}\n{}", check, output.log);
    if !passed {
        assert!(output.log.contains("test-filter-empty"), "{}", output.log);
    }
}

#[test]
fn blocking_bun_requires_passes_for_plain_and_named_checks() {
    for check in
        ["bun test ./fixture.test.mjs", "bun test ./fixture.test.mjs --test-name-pattern fixture"]
    {
        let ran = "Ran 1 test across 1 file. [4.00ms]";
        for (passed, log) in [
            (true, format!(" 1 pass\n 0 fail\n{ran}")),
            (false, format!(" 0 pass\n 1 skip\n 0 fail\n{ran}")),
            (false, " 1 pass\n 0 fail".into()),
            (false, String::new()),
        ] {
            let mut output = crate::process::Output {
                success: true,
                log: log.into(),
                code: Some(0),
                elapsed_ms: 0,
                cpu_ms: 0,
                timed_out: false,
            };
            crate::hourly::artifacts::refuse_empty_tests(
                check,
                &mut output,
                true,
                &Default::default(),
            );
            assert_eq!(output.success, passed, "{}", output.log);
        }
    }
}

#[test]
fn restored_blocking_checks_select_their_inputs() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let units = Units::load_blocking(root, None).unwrap_or_else(|error| panic!("{error}"));
    for (path, id) in [
        ("loop/src/gate.rs", "governs-pieces"),
        ("kernel/style/src/lib.rs", "loop-blocking-table-checks"),
        ("loop/src/queue.rs", "loop-queue-record-boundary"),
        ("loop/src/queue.rs", "loop-queue-ownership-refusal"),
        ("owners.toml", "loop-revision-deny-list"),
        ("loop/src/lease.rs", "loop-queue-ownership-refusal"),
        ("loop/src/receipt.rs", "loop-smoke"),
        ("loop/src/hourly/artifacts/evidence.rs", "loop-smoke"),
        ("loop/src/process.rs", "loop-smoke"),
        ("semantics/gate/expectations.json", "semantic-recorded-gate"),
        ("semantics/difftest/tests/recorded_gate.rs", "semantic-recorded-gate"),
        ("tools/browser/cargo.rs", "semantic-recorded-gate"),
        ("kernel/style/src/lib.rs", "semantic-recorded-gate"),
        ("contract/cli/src/main.rs", "semantic-recorded-gate"),
        ("contract/lib/content.contract", "semantic-recorded-gate"),
        ("contract/corpus/branch.contract", "semantic-recorded-gate"),
        ("plan/src/lib.rs", "semantic-recorded-gate"),
        ("motion/src/lib.rs", "semantic-recorded-gate"),
    ] {
        let selection = units.select(&[path.into()].into(), |_| false, false, None);
        assert!(
            selection.widened.is_none(),
            "{path}: {selection:?}",
            selection = selection.widened
        );
        assert!(selection.gate.iter().any(|&i| units.units[i].id == id), "{path}: {id}");
    }
    for (id, test) in [
        (
            "loop-queue-ownership-refusal",
            "a_verified_tree_with_an_unignored_untracked_file_cannot_land",
        ),
        ("loop-queue-ownership-refusal", "lock_excludes_second_writer_and_releases_on_drop"),
        (
            "loop-queue-ownership-refusal",
            "expired_lease_refuses_landing_and_cannot_be_stolen_while_live",
        ),
        ("loop-smoke", "receipt::tests::receipt_compatibility_is_guarded"),
    ] {
        let unit = units.units.iter().find(|u| u.id == id).unwrap();
        assert!(unit.gate() && unit.measured_ms.is_some(), "{id} blocks with a reading");
        assert!(unit.check.split_whitespace().any(|w| w.ends_with(test)), "{id}: {test}");
    }
    assert_eq!(units.selection_margin_ms, 29500, "the margin keeps 500 ms of headroom");
}

#[test]
fn game_scope_failures_reach_discovery_and_only_a_missing_workspace_is_absent() {
    use super::game_scope::Scope;
    use std::time::Instant;
    let repo = crate::tests::Repo::new();
    let root = repo.directory.path();
    let wrapped = "cargo test --manifest-path game/Cargo.toml -p game-fixture";
    assert!(!Scope::new(root, None, None).unwrap().command(wrapped), "absent workspace admitted");
    repo.write("game/src/lib.rs", "");
    repo.write("game/Cargo.toml", "[package\n");
    let error = Scope::new(root, None, None).err().expect("a broken manifest left the scope empty");
    assert!(error.starts_with("game/Cargo.toml: cargo metadata"), "{error}");
    let refusal = Units::load_blocking(root, None).err().expect("discovery hid the failure");
    assert!(refusal.starts_with("game/Cargo.toml: cargo metadata"), "{refusal}");
    let manifest =
        "[package]\nname = 'game-fixture'\nversion = '0.1.0'\nedition = '2021'\n[workspace]\n";
    repo.write("game/Cargo.toml", manifest);
    let stopped = Scope::new(root, Some(Instant::now()), None).err().unwrap();
    assert!(stopped.starts_with("budget-exceeded:"), "a stop lost its kind: {stopped}");
    assert!(Scope::new(root, None, None).unwrap().command(&format!("sh -c '{wrapped}'")));
    fs::rename(root.join("game/Cargo.toml"), root.join("game/real.toml")).unwrap();
    std::os::unix::fs::symlink("real.toml", root.join("game/Cargo.toml")).unwrap();
    let linked = Scope::new(root, None, None).err().expect("a linked manifest was read as absent");
    assert!(linked.contains("symbolic link"), "{linked}");
}

impl Units {
    pub(crate) fn game_seed_targets(
        &self,
        manifest: &std::path::Path,
        args: &[&str],
    ) -> Option<Vec<&super::Target>> {
        use crate::hourly::artifacts::option_values;
        let workspace = self
            .scope
            .as_ref()?
            .workspaces
            .iter()
            .find(|w| w.manifest == manifest || w.members.contains_key(manifest))?;
        let packages = option_values(args, "--package", "-p");
        let excluded = option_values(args, "--exclude", "--exclude");
        let selected = workspace.targets.iter().filter(|(dir, _)| {
            let file = std::path::Path::new(dir).join("Cargo.toml");
            let name = workspace.members[&file].as_str();
            if args.contains(&"--workspace") {
                !excluded.contains(&name)
            } else if packages.is_empty() {
                file == manifest
            } else {
                packages.contains(&name)
            }
        });
        Some(selected.flat_map(|(_, targets)| targets).collect())
    }
}

#[test]
fn a_game_binary_at_a_custom_path_meets_its_selector_through_discovery() {
    use crate::hourly::artifacts::{refuse_empty_tests, Targets};
    let repo = crate::tests::Repo::new();
    let root = repo.directory.path();
    let bin = "[[bin]]\nname = 'publish'\npath = 'src/publish.rs'\n";
    let package = "[package]\nname = 'game-fixture'\nversion = '0.1.0'\nedition = '2021'\n";
    let leaf_manifest = fs::read_to_string(root.join("leaf/Cargo.toml")).unwrap();
    repo.write("leaf/Cargo.toml", &format!("{leaf_manifest}\n{bin}"));
    repo.write("leaf/src/publish.rs", "fn main() {}\n");
    repo.write("game/Cargo.toml", &format!("{package}[workspace]\n{bin}"));
    repo.write("game/src/lib.rs", "");
    repo.write("game/src/publish.rs", "fn main() {}\n");
    fs::create_dir(root.join("toolchain")).unwrap();
    let check = "cargo test --manifest-path game/Cargo.toml -p game-fixture --bin publish selected";
    let parent_game = check.replace("game/Cargo.toml", "toolchain/../game/Cargo.toml");
    repo.write_units(&format!(
        "---\ncheck = {parent_game:?}\ngate = true\npaths = ['game']\nbudget_ms = 200\n"
    ));
    repo.commit();
    let header = "     Running unittests src/publish.rs (out/deps/publish-0a1b2c3d)\n";
    let log = format!("{header}\nrunning 1 test\ntest selected ... ok\n\ntest result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s\n");
    let passes = |check: &str, targets: &Targets| {
        let mut output =
            crate::process::Output { success: true, log: log.clone(), ..Default::default() };
        refuse_empty_tests(check, &mut output, true, targets);
        output.success
    };
    let units = Units::load(root, None).unwrap();
    assert!(crate::tests::seeded::omissions(&units, "").unwrap().is_empty());
    assert!(passes(&parent_game, &units.targets), "a .. game manifest selected no workspace");
    assert!(passes(check, &units.targets), "the game binary was read as a library");
    let dotted = check.replace("game/Cargo.toml", "./game/Cargo.toml");
    assert!(passes(&dotted, &units.targets), "a ./ manifest selected no workspace");
    let root_parent =
        "cargo test --manifest-path toolchain/../Cargo.toml -p leaf --bin publish selected";
    assert!(passes(root_parent, &units.targets), "toolchain/../Cargo.toml misclassified root bin");
    assert!(
        !passes(&root_parent.replace("--bin publish", "--lib"), &units.targets),
        "toolchain/../Cargo.toml let the root binary stand for the library"
    );
    assert!(
        !passes(&root_parent.replace("toolchain/../Cargo.toml", "../Cargo.toml"), &units.targets),
        "a manifest escaping the checkout selected a workspace"
    );
    let library = check.replace("--bin publish", "--lib");
    assert!(!passes(&library, &units.targets), "the binary's run stood for the library");
    // The seed: the root workspace's targets alone guess a library from the source path.
    let packages = units.packages.values();
    let root_only = Targets::new(packages.map(|p| (p.directory.as_str(), &p.targets[..])));
    assert!(!passes(check, &root_only), "without the game workspace's targets it passed");
}

#[test]
fn game_and_gpu_rows_waiting_for_a_separate_gate() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let units = Units::load(root, None).unwrap();
    assert!(units.units.iter().any(|u| u.id == "governs-fast" && !u.gate()));

    for (id, reason) in super::blocking_policy::check(root, &units, None, true).unwrap() {
        println!("{id}: {reason}");
    }
}

#[test]
fn blocking_selection_margin_refuses_a_seeded_overlap_and_deduplicates_commands() {
    let repo = crate::tests::Repo::new();
    let table = "---\ncheck = 'true # own'\ngate = true\npackage = 'leaf'\nmeasured_ms = 16000\nbudget_ms = 32000\n---\ncheck = 'true # dependent'\ngate = true\npackage = 'app'\npaths = ['leaf']\nmeasured_ms = 9000\nbudget_ms = 18000\n";
    repo.write_units(table);
    let report = crate::measure::selections(repo.directory.path(), Some(24000)).unwrap();
    assert_eq!(report["passed"], false);
    let leaf =
        report["selections"].as_array().unwrap().iter().find(|r| r["path"] == "leaf").unwrap();
    assert_eq!(leaf["measured_ms"], 25000);
    assert_eq!(leaf["units"].as_array().unwrap().len(), 2);
    repo.write_units(
        &table.replace("gate = true\npackage = 'app'", "gate = false\npackage = 'app'"),
    );
    assert_eq!(
        crate::measure::selections(repo.directory.path(), Some(24000)).unwrap()["passed"],
        true
    );
    let shared = table
        .replace("true # dependent", "true # own")
        .replace("9000", "16000")
        .replace("18000", "32000");
    repo.write_units(&shared);
    let report = crate::measure::selections(repo.directory.path(), Some(24000)).unwrap();
    assert_eq!(report["passed"], true, "{report}");
}

#[test]
fn undeclared_hourly_seed_is_refused_before_execution() {
    let mut unit = super::Unit { check: "bun test fixture.test.mjs".into(), ..Default::default() };
    for gate in [false, true] {
        unit.gate = Some(gate);
        assert_eq!(undeclared_rows(std::slice::from_ref(&unit)), [unit.check.as_str()]);
    }
    unit.builds = Some("The fixture hook compiles its input.".into());
    unit.exclusive.push("build:fixture".into());
    assert!(!crate::hourly::artifacts::undeclared(&unit));
    unit.builds = None;
    unit.check = "cargo test --manifest-path fixture/Cargo.toml".into();
    assert!(crate::hourly::artifacts::undeclared(&unit));
    unit.check = "cargo test -p fixture --test acceptance".into();
    assert!(!crate::hourly::artifacts::undeclared(&unit));
}

#[test]
fn resource_schedule_replay_preserves_the_tier_and_its_bounds() {
    crate::hourly::schedule::checks::resource_replay_acceptance();
}

#[test]
fn generated_turn_inputs_select_the_short_campaign() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let units = Units::load(root, None).unwrap();
    let short = units.units.iter().position(|unit| unit.id == "core-engine-generated").unwrap();
    let hourly = units.units.iter().find(|unit| unit.id == "core-engine-generated-hourly").unwrap();
    let inputs = hourly.paths.iter().map(String::as_str).chain([
        "apps/hello/app.contract",
        "apps/notes/app.forma",
        "kernel/tables/schema.json",
        "gpu/metal/Cargo.toml",
        "tools/browser/cargo.rs",
        "js/ibex/Cargo.toml",
        "data/storage.d.ts",
    ]);
    // Workspace resolution opens the other local manifests even in a warm, package-only build.
    let manifests = units.packages.values().map(|p| format!("{}/Cargo.toml", p.directory));
    for input in inputs.map(str::to_string).chain(manifests) {
        let selected = units.select(&[input.clone()].into(), |_| false, false, None);
        assert!(
            selected.widened.is_none() && selected.hourly.iter().any(|(i, _)| *i == short),
            "{input} must select the short turn campaign"
        );
    }
}

#[test]
fn real_table_policy_uses_one_discovery() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut units = Units::load(root, None).unwrap();
    let (distribution, budget_errors) = units.budget_report();
    tool_paths::audit(root, &units);
    {
        // sqlite selects only its crate and hourly rows have inputs.
        assert!(units.units.iter().all(|u| u.package.is_some() || !u.paths.is_empty()));
        let unsafe_rows = independent_writers(&units.units);
        assert!(
            unsafe_rows.is_empty(),
            "opaque commands and every script they name require shared ownership: {unsafe_rows:?}"
        );
        for command in ["cargo test --manifest-path leaf/Cargo.toml --target-dir target/leaf && cargo test -p leaf", "sh fixture-driver.sh"] {
            let seed = super::Unit { check: command.into(), builds: Some("The fixture builds a product.".into()), exclusive: vec!["independent".into()], ..Default::default() };
            assert_eq!(independent_writers(&[seed]), [command], "independence seed must be refused by the same policy");
        }
        let undeclared = undeclared_rows(&units.units);
        assert!(undeclared.is_empty(), "hourly builds need declarations: {undeclared:?}");
        assert!(
            units.units.iter().all(|u| !u.gate() || !u.quiet || u.budget_ms.is_some()),
            "judged quiet rows carry their processor budget"
        );
        let mut resources = std::collections::BTreeMap::<&str, usize>::new();
        for u in &units.units {
            for resource in &u.exclusive {
                *resources.entry(resource).or_default() += 1;
            }
        }
        println!(
            "HOURLY_POLICY declared={} fallback={} resources={resources:?}",
            units.units.iter().filter(|u| u.builds.is_some()).count(),
            undeclared.len()
        );
    }
    {
        // real table budget distribution.
        for u in units.units.iter().filter(|u| u.gate() && u.source.is_some()) {
            let measured = u.measured_ms.expect("blocking rows carry measured processor time");
            assert_eq!(u.budget_ms, Some((measured * 2).div_ceil(100) * 100), "{}", u.id);
        }
        println!("DISTRIBUTION {}", serde_json::to_string(&distribution).unwrap());
        assert!(budget_errors.is_empty(), "{budget_errors:?}");
    }
    {
        let core = |id| units.units.iter().find(|u| u.id == id).unwrap();
        let full = core("core-hourly");
        assert!(!full.gate() && full.check == "cargo test -p exact-core");
        let subset = core("core");
        assert!(subset.gate() && subset.check.contains("--test txn_refusal"));
    }
    {
        // every cargo unit has a seed or a reason.
        let table =
            fs::read_to_string(root.join("loop/tables/seed-exemptions.toml")).unwrap_or_default();
        let missing = crate::tests::seeded::omissions(&units, &table).unwrap();
        assert!(missing.is_empty(), "unseedable units need a reason: {missing:?}");
    }
    {
        // Dependency changes select the semantic set for hourly qualification.
        let oracle = units
            .units
            .iter()
            .position(|u| u.check == "cargo run -p contract-difftest -- gate")
            .unwrap();
        assert!(units.units[oracle].block_on_dependency_change);
        assert!(!units.units[oracle].gate());
        let recorded = units
            .units
            .iter()
            .position(|u| u.check == "cargo test -p contract-difftest --test recorded_gate")
            .unwrap();
        assert!(units.units[recorded].gate());
        for path in ["kernel/style", "engine/core", "contract", "plan"] {
            let selected = units.select(&[path.into()].into(), |_| false, false, None);
            assert!(
                selected.widened.is_none()
                    && selected.hourly.iter().any(|(i, _)| *i == oracle)
                    && selected.gate.contains(&recorded),
                "{path} must select the semantic set"
            );
        }
    }
    {
        // executable doctests have their own declared rows.
        for package in ["exact-plan", "exact-markdown"] {
            let rows: Vec<_> =
                units.units.iter().filter(|u| u.package.as_deref() == Some(package)).collect();
            assert!(
                rows.iter().any(|u| u.check.split_whitespace().any(|w| w == "--doc")),
                "{package}: missing doctest row"
            );
            assert!(
                rows.iter()
                    .filter(|u| u.gate() && !u.check.contains("--doc"))
                    .all(|u| u.check.contains("--tests")),
                "{package}: implicit doctest compilation"
            );
        }
    }
    {
        // ordinary selections keep the declared headroom.
        assert_eq!(units.selection_margin_ms, 29500);
        assert!(budget_errors.is_empty(), "{budget_errors:?}");
    }
    {
        // owner coverage uses a declared compile time input.
        let source =
            fs::read_to_string(root.join("loop/src/queue/owner_coverage_tests.rs")).unwrap();
        assert!(source.contains("include_str!("), "the revision check must observe this input");
        assert!(units.inputs["exact-loop"].contains("owners.toml"));
        assert!(budget_errors.is_empty(), "control tables are priced by their selected rows");
        units.inputs.get_mut("exact-loop").unwrap().remove("owners.toml");
        for unit in &mut units.units {
            if unit.package.as_deref() == Some("exact-loop") {
                unit.paths.retain(|p| p != "owners.toml");
            }
        }
        let mut inputs = crate::tree::inventory(root, None).unwrap();
        inputs.retain(|file, _| file == "loop/src/queue/owner_coverage_tests.rs");
        let mut report = crate::checks::CheckReport::default();
        report.declare(&units, &inputs, None).unwrap();
        assert!(report.findings.iter().any(|f| f.category == "undeclared-input"
            && f.file == "loop/src/queue/owner_coverage_tests.rs"));
    }
}

#[path = "tool_paths_tests.rs"]
pub(crate) mod tool_paths;

#[path = "units/census_tests.rs"]
mod census_tests;

#[path = "units/trigger_paths_tests.rs"]
mod blocking_trigger_paths;

#[test]
fn budget_projection_preserves_every_path_and_its_selected_rows() {
    use std::collections::BTreeSet;

    fn agrees(units: &Units, rows: &[(Vec<usize>, String)], required: &BTreeSet<&str>) -> bool {
        let paths = rows.iter().map(|(_, path)| path.as_str()).collect();
        required.is_subset(&paths)
            && rows.iter().all(|(selected, path)| {
                selected == &units.select(&[path.clone()].into(), |_| false, false, None).gate
            })
    }
    fn path_selections(units: &Units) -> Vec<(Vec<usize>, String)> {
        let mut rows = Vec::new();
        units.budget_report_for(Some(&mut rows));
        rows.into_iter().map(|(name, _, rows)| (rows, name)).collect()
    }
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let units = Units::load(root, None).unwrap();
    let required = units
        .packages
        .values()
        .map(|package| package.directory.as_str())
        .chain(units.units.iter().flat_map(|unit| unit.paths.iter().map(String::as_str)))
        .filter(|path| {
            ![".", "owners.toml", "pieces.toml"].contains(path)
                && !super::control(path)
                && !crate::receipt::partial(path)
                && !units.undeclared(path, &|_| false)
        })
        .collect();
    let mut rows = path_selections(&units);
    rows.sort_by(|a, b| a.1.cmp(&b.1));
    assert_eq!(rows, super::legacy::Walk(&units).rows());
    assert!(agrees(&units, &rows, &required));
    for size in [8, 64] {
        let repo = crate::tests::Repo::new();
        let mut units = Units::load(repo.directory.path(), None).unwrap();
        let inputs: Vec<_> = (0..size).map(|i| format!("source/{i}")).collect();
        let first = units.units.len();
        units.units.extend(inputs.iter().map(|path| super::Unit {
            check: format!("true # {path}"),
            gate: Some(true),
            budget_ms: Some(1),
            paths: vec![path.clone()],
            ..Default::default()
        }));
        let required = inputs.iter().map(String::as_str).collect();
        let rows = path_selections(&units);
        assert!(agrees(&units, &rows, &required));
        let mut changed = Units::load(repo.directory.path(), None).unwrap();
        changed.units = units.units.clone();
        changed.units[first].paths.clear();
        assert!(
            !agrees(&units, &path_selections(&changed), &required),
            "the projection omitted its first path"
        );
        changed.units[first + 1].paths.push(inputs[0].clone());
        assert!(
            !agrees(&units, &path_selections(&changed), &required),
            "the projection put the first path in the wrong row"
        );
        println!(
            "budget projection size={size} paths={} row-visit-bound={}",
            rows.len(),
            rows.len() * units.units.len()
        );
    }
}

#[test]
fn js_tool_helper_has_a_declared_hourly_row() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let units = Units::load(root, None).unwrap();
    assert!(units
        .units
        .iter()
        .any(|u| !u.gate() && u.check == "bun test ./loop/tests/tools.test.mjs"));
}

#[test]
fn coincident_copied_locations_are_refused_before_pricing() {
    let repo = crate::tests::Repo::new();
    repo.write("one", "first input");
    repo.write("two", "second input");
    repo.write(
        "copied/demo.toml",
        r#"
[a.b]
check = "true # first"
paths = ["one"]
gate = true
measured_ms = 16000
budget_ms = 32000

["a.b"]
check = "true # second"
paths = ["two"]
gate = true
measured_ms = 16000
budget_ms = 32000
"#,
    );
    let error = crate::measure::selections(repo.directory.path(), Some(30000)).unwrap_err();
    assert!(error.starts_with("duplicate unit ids {\"copied/demo.toml#a.b\"}"), "{error}");
}

#[test]
fn old_budget_prices_copy_rows_independently() {
    let repo = crate::tests::Repo::new();
    repo.write(
        "copied/price.toml",
        "[trial]\ncheck = 'true'\ngate = true\npackage = 'leaf'\nmeasured_ms = 4000\nbudget_ms = 8000\n",
    );
    let units = Units::load(repo.directory.path(), None).unwrap();
    let (reference, errors) = super::legacy::Walk(&units).report();
    assert!(errors.is_empty(), "{errors:?}");
    assert!(reference.largest.contains(&("copied/price.toml#trial".into(), 4000)), "{reference:?}");
}

#[test]
fn budget_and_selection_match_the_exhaustive_walk() {
    use std::cmp::Reverse;
    use std::collections::BTreeSet;

    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let units = Units::load(root, None).unwrap();
    let walk = super::legacy::Walk(&units);
    let paths: BTreeSet<_> =
        walk.paths().into_iter().chain(units.copy_rows.keys().map(String::as_str)).collect();
    let compare = |units: &Units, paths: BTreeSet<String>, controls| {
        let expected = super::legacy::Walk(units).select(&paths, controls);
        let actual = units.select(&paths, |_| false, false, controls);
        assert_eq!(actual.gate, expected.gate, "{paths:?}");
        assert_eq!(actual.hourly, expected.hourly, "{paths:?}");
        assert_eq!(actual.widened, expected.widened, "{paths:?}");
        actual
    };
    for path in &paths {
        compare(&units, [path.to_string()].into(), None);
    }

    let mut selections: Vec<_> = walk
        .rows()
        .into_iter()
        .map(|(rows, path)| {
            serde_json::json!({"path": path, "measured_ms": walk.price(&rows),
            "units": rows.iter().map(|&i| serde_json::json!({"id": units.units[i].id,
                "check": units.units[i].check, "measured_ms": units.units[i].measured_ms}))
                .collect::<Vec<_>>()})
        })
        .collect();
    selections.sort_by_key(|r| {
        (Reverse(r["measured_ms"].as_u64().unwrap()), r["path"].as_str().unwrap().to_owned())
    });
    let (distribution, errors) = walk.report();
    assert_eq!(
        serde_json::to_vec(&crate::measure::selections(root, None).unwrap()).unwrap(),
        serde_json::to_vec(&serde_json::json!({"passed": errors.is_empty(),
            "margin_ms": units.selection_margin_ms, "selections": selections, "failures": errors}))
        .unwrap(),
    );
    assert_eq!(
        serde_json::to_value(distribution).unwrap(),
        serde_json::to_value(units.budget_report().0).unwrap()
    );
    println!(
        "walk compared {} declared paths and {} selection rows",
        paths.len(),
        selections.len()
    );

    let repo = crate::tests::Repo::new();
    for file in ["leaf/deleted.txt", "leaf/from.txt", "spare/edit.txt", "loop/input"] {
        repo.write(file, file);
    }
    repo.write_units(
        r#"
[settings]
selection_margin_ms = 8000

---
check = "true # everywhere"
paths = ["."]
gate = true
measured_ms = 4000
budget_ms = 8000

---
check = "true # loop"
paths = ["loop"]
gate = true
measured_ms = 32000
budget_ms = 60000

---
check = "true # duplicate"
package = "leaf"
gate = true
measured_ms = 5000
budget_ms = 10000

---
check = "true # duplicate"
package = "spare"
gate = true
measured_ms = 6000
budget_ms = 12000

---
check = "true # hourly"
package = "leaf"
gate = false
"#,
    );
    repo.write(
        "copied/fixture.toml",
        r#"
[parent]
check = "true # everywhere"
paths = ["loop"]
gate = true
measured_ms = 4000
budget_ms = 8000

[parent.child]
check = "true # child"
paths = ["spare"]
gate = true
measured_ms = 5000
budget_ms = 10000
"#,
    );
    repo.commit();
    let root = repo.directory.path();
    let units = Units::load(root, None).unwrap();
    let changed = || {
        repo.command(&["git", "add", "-A"]);
        let diff = crate::process::capture(
            root,
            &["git", "diff", "--cached", "--name-only", "--no-renames", "-z"],
            &[],
            None,
        )
        .unwrap();
        diff.split_terminator('\0').map(str::to_owned).collect::<BTreeSet<_>>()
    };
    fs::remove_file(root.join("leaf/deleted.txt")).unwrap();
    let paths = changed();
    assert_eq!(paths, ["leaf/deleted.txt".into()].into());
    let deleted = compare(&units, paths, None);
    assert!(deleted
        .hourly
        .iter()
        .any(|(_, reason)| reason.contains("depends on changed package leaf")));
    assert!(deleted.hourly.iter().any(|(_, reason)| reason == "declared gate = false"));
    repo.commit();

    fs::rename(root.join("leaf/from.txt"), root.join("spare/to.txt")).unwrap();
    let paths = changed();
    assert_eq!(paths, ["leaf/from.txt".into(), "spare/to.txt".into()].into());
    compare(&units, paths, None);

    repo.write("spare/edit.txt", "new");
    let paths = changed();
    assert_eq!(
        paths,
        ["leaf/from.txt".into(), "spare/to.txt".into(), "spare/edit.txt".into()].into()
    );
    compare(&units, paths, None);
    repo.commit();

    repo.write("spare/edit.txt", "again");
    let lock = fs::read_to_string(root.join("Cargo.lock")).unwrap();
    repo.write("Cargo.lock", &format!("{lock}\n# Control edit\n"));
    let paths = changed();
    assert_eq!(paths, ["Cargo.lock".into(), "spare/edit.txt".into()].into());
    assert!(compare(&units, paths.clone(), None).widened.is_some());
    let scoped = [("Cargo.lock".into(), vec![false; units.units.len()])].into();
    assert!(compare(&units, paths, Some(&scoped)).widened.is_none());

    let (reference, errors) = super::legacy::Walk(&units).report();
    let expected = (serde_json::to_value(reference).unwrap(), errors);
    let compare_report = |mutate: fn(&mut Units)| {
        let mut candidate = Units::load(root, None).unwrap();
        mutate(&mut candidate);
        let (actual, errors) = candidate.budget_report();
        (serde_json::to_value(actual).unwrap(), errors)
    };
    assert_eq!(compare_report(|_| {}), expected);
    assert!(expected.1.iter().any(|e| e.contains("identical commands")));
    assert!(expected.1.iter().any(|e| e.contains("every path selects it")));
    assert!(expected.1.iter().any(|e| e.contains("loop: blocking measurements sum to 36000 ms")));
    assert!(expected.1.iter().any(|e| e.contains("blocking measurements sum")));
    assert!(expected.1.iter().any(|e| e.contains("copied declaration selects")));
    let seed = compare_report(|candidate| {
        candidate.copy_rows.get_mut("copied/fixture.toml").unwrap().remove(0);
    });
    assert!(seed.1.iter().all(|e| !e.contains("copied declaration selects")), "{seed:?}");
    assert_ne!(seed, expected, "the oracle must reject a missing copied ancestor");
}

#[test]
fn recorded_apple_writers_respect_the_real_schedule() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    crate::hourly::apple_trace_tests::shared_products(root);
}

#[test]
fn apple_simulator_calls_hold_a_slot() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    crate::hourly::apple_trace_tests::simulator_resources(root);
}

#[test]
fn blocking_unit_file_discovery_refuses_ambiguous_identities() {
    let mut missed = Vec::new();
    for (seed, reason) in [
        ("duplicate.toml", "duplicate unit"),
        ("nested", "directory"),
        ("Wrong_Name.toml", "unit name"),
        ("default:leaf.toml", "unit name"),
    ] {
        let repo = crate::tests::Repo::new();
        let original = "check = 'true'\ngate = false\npackage = 'leaf'\n";
        repo.write("loop/tables/units/original.toml", original);
        let path = format!("loop/tables/units/{seed}");
        if seed == "nested" {
            repo.write(&format!("{path}/nested.toml"), original);
        } else {
            repo.write(&path, original);
        }
        match Units::load(repo.directory.path(), None) {
            Err(e) if e.contains(seed) && e.contains(reason) => {}
            Err(e) => missed.push(format!("{seed}: {e}")),
            Ok(_) => missed.push(format!("{seed}: admitted")),
        }
    }
    assert!(missed.is_empty(), "{missed:?}");
}

#[path = "units/reader_tests.rs"]
mod reader_tests;
