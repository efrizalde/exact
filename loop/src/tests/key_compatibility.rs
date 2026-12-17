use super::*;
use crate::tests::receipts::fixture;
use crate::tests::{gate, Repo};

#[test]
fn optimized_keys_equal_existing_receipts_for_every_fixture_unit() {
    let repo = fixture(true);
    repo.write("leaf-before.txt", "a sibling sorts before the directory\n");
    let original = repo.units_text();
    for (path, bytes) in [
        ("leaf/src/lib.rs", "working bytes\n"),
        ("leaf/new.txt", "untracked\n"),
        ("notes.md", "prose\n"),
    ] {
        repo.write(path, bytes);
        for staged in [false, true] {
            if staged {
                repo.command(&["git", "add", path]);
            }
            for dot in [false, true] {
                repo.write_units(&if dot {
                    original.replace("data/leaf.txt", ".")
                } else {
                    original.clone()
                });
                let trees = crate::gate::tree_id(repo.directory.path(), None).unwrap();
                let inputs = Inputs::load_with(
                    repo.directory.path(),
                    (&trees.0, &trees.1),
                    &BTreeSet::new(),
                    &Default::default(),
                    Instant::now() + std::time::Duration::from_secs(30),
                    "main",
                    &crate::work::Work::default(),
                )
                .unwrap();
                let units = Units::load(repo.directory.path(), None).unwrap();
                for unit in units.units.iter().filter(|u| u.gate()) {
                    let prose = |p: &str| p.ends_with(".md");
                    let mut parts = vec![
                        GATE_VERSION.into(),
                        "command".into(),
                        "tools".into(),
                        unit.budget_ms.unwrap().to_string(),
                    ];
                    for (path, entries) in &inputs.entries {
                        let values: Vec<_> = entries[..4]
                            .chunks(2)
                            .map(|e| {
                                if partial(path) {
                                    inputs
                                        .tables
                                        .get(&e[0])
                                        .and_then(|t| units.reads(unit, path, Some(t)))
                                        .map(|v| format!("{}{v}", e[1]))
                                } else {
                                    (control(path)
                                        || units.reads(unit, path, None).is_some()
                                        || units.undeclared(path, &prose))
                                    .then(|| format!("{e:?}"))
                                }
                            })
                            .collect();
                        if values.iter().any(Option::is_some) {
                            parts.push(format!("{path}{values:?}"));
                        }
                    }
                    let existing = digest(parts.iter().map(|p| p.as_bytes()));
                    assert_eq!(
                        inputs.key(&units, unit, "command", "tools", &prose).unwrap().hash,
                        existing,
                        "{path}, staged={staged}, dot={dot}, {}",
                        unit.id
                    );
                }
            }
        }
    }
}

#[test]
fn timing_files_select_and_key_only_exact_readers_and_run_the_audit() {
    use crate::{hourly::timings::RECORD_PATHS, pieces::REPLAY_PATHS};

    const BOUNDS: &str =
        "[seconds]\nceiling = 100\n[shared_writers]\nceiling = 100\n[measured_seconds]\nceiling = 100\n";
    for (record, bounds) in RECORD_PATHS.0.into_iter().zip(REPLAY_PATHS.0) {
        let repo = Repo::new();
        repo.write(
            "Cargo.toml",
            "[workspace]\nmembers = ['app', 'leaf', 'spare', 'loop']\nresolver = '2'\n",
        );
        repo.write(
            "loop/Cargo.toml",
            "[package]\nname = 'timing-fixture'\nversion = '0.1.0'\nedition = '2021'\n",
        );
        repo.write("loop/src/lib.rs", "");
        repo.write_units(&format!(
            r#"---
check = "true # explicit directory"
gate = true
budget_ms = 1000
package = "timing-fixture"
paths = ["loop"]
---
check = "true # implicit package directory"
gate = true
budget_ms = 1000
package = "timing-fixture"
---
check = "true # explicit file"
gate = true
budget_ms = 1000
package = "timing-fixture"
paths = ["{record}"]
---
check = "true # workspace directory"
gate = true
budget_ms = 1000
package = "timing-fixture"
paths = ["."]
---
check = "true # hourly directory"
gate = false
platform = "linux"
paths = ["loop"]
"#,
        ));
        repo.command(&["cargo", "generate-lockfile", "--offline"]);
        repo.write(record, "");
        repo.write(bounds, BOUNDS);
        let root = repo.directory.path();
        let units = Units::load(root, None).unwrap();
        let line = |command: &str| {
            serde_json::json!({"command": command, "seconds": 0.001, "build_seconds": 0})
                .to_string()
                + "\n"
        };
        let original = crate::hourly::timings::HOSTS
            .into_iter()
            .flat_map(|host| crate::hourly::commands_for(&units, host))
            .map(|scheduled| line(&scheduled.command))
            .collect::<String>();
        assert!(!original.is_empty());
        repo.write(record, &original);
        repo.commit();

        let keys = || {
            let trees = crate::gate::tree_id(root, None).unwrap();
            let inputs = Inputs::load_with(
                root,
                (&trees.0, &trees.1),
                &BTreeSet::new(),
                &Default::default(),
                std::time::Instant::now() + std::time::Duration::from_secs(30),
                "main",
                &crate::work::Work::default(),
            )
            .unwrap();
            units
                .units
                .iter()
                .filter(|unit| unit.gate())
                .map(|unit| inputs.key(&units, unit, "command", "tools", &|_| false).unwrap())
                .collect::<Vec<_>>()
        };
        let baseline = keys();
        let append = line("true # new recorded command");
        for (path, text, edited, expected) in [
            (record, original.as_str(), original.clone() + &append, vec![2]),
            (bounds, BOUNDS, format!("{BOUNDS}# A ceiling comment.\n"), vec![]),
        ] {
            repo.write(path, &edited);
            let actual = units.select(&[path.into()].into(), |_| false, false, None);
            assert_eq!(actual.gate, expected, "{path}");
            assert!(actual.hourly.is_empty() && actual.widened.is_none(), "{path}");
            let invalidated = keys()
                .iter()
                .zip(&baseline)
                .enumerate()
                .filter_map(|(i, (changed, original))| (changed != original).then_some(i))
                .collect::<Vec<_>>();
            assert_eq!(invalidated, expected, "{path}");

            let verdict = gate(&repo.options());
            assert!(verdict.passed, "{path}: {:?}", verdict.failures);
            assert_eq!(verdict.changed, [path]);
            assert_eq!(verdict.cost.units_run, expected.len(), "{path}");
            assert_eq!(verdict.cost.build_seconds, 0.0, "{path}");
            if path == record {
                assert_eq!(verdict.passed_units[0].unit, units.units[2].id);
            }
            #[cfg(debug_assertions)]
            assert_eq!(
                verdict.work_counts.replay_timing_lines,
                if path == record { edited.lines().count() } else { original.lines().count() }
                    as u64,
                "{path}",
            );
            repo.write(path, text);
        }

        let mut prices = Vec::new();
        let (_, errors) = units.budget_report_for(Some(&mut prices));
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(
            prices.iter().find(|(path, _, _)| path == record),
            Some(&(record.into(), 1000, vec![2])),
        );
        assert!(prices.iter().all(|(path, _, _)| path != bounds));

        // The schedule still has every required identity after this rewrite.
        // Only the retained-line check can refuse the changed history.
        repo.write(record, &original.replacen("\"seconds\":0.001", "\"seconds\":0.002", 1));
        let verdict = gate(&repo.options());
        assert_eq!(verdict.failures.len(), 1, "{:?}", verdict.failures);
        assert_eq!(verdict.failures[0].unit, "revision:hourly-timing");
        assert!(verdict.failures[0].reason.contains("restore base timing line 1"));
        repo.write(record, &original);

        repo.write(bounds, "[seconds]\nceiling = 100\n");
        let verdict = gate(&repo.options());
        assert_eq!(verdict.cost.units_run, 0);
        assert_eq!(verdict.failures.len(), 1, "{:?}", verdict.failures);
        assert_eq!(verdict.failures[0].unit, "revision:hourly-timing");
        assert!(verdict.failures[0].reason.contains("#shared_writers: retain this bound table"));
    }
}

const RECEIPTS: &str = include_str!("../receipt.rs");
const GATE: &str = include_str!("../gate.rs");
const UNITS: &str = include_str!("../units.rs");
const MEASURE: &str = include_str!("../measure.rs");
const LOCK: &str = include_str!("../lock.rs");
const EVIDENCE: &str = include_str!("../hourly/artifacts/evidence.rs");
const WORKSPACES: &str = include_str!("../hourly/artifacts/workspaces.rs");
const PROCESS: &str = include_str!("../process.rs");

fn item<'a>(source: &'a str, marker: &str) -> &'a str {
    let hits: Vec<_> = source.match_indices(marker).collect();
    assert_eq!(hits.len(), 1, "expected one compatibility source item {marker:?}");
    let (start, _) = hits[0];
    let start = start + 1;
    if marker.starts_with("\nconst ") {
        return source[start..].lines().next().unwrap();
    }
    if let Some((indent, label)) = marker.split_once("// receipt compatibility: ") {
        let end = format!("{indent}// end receipt compatibility: {label}");
        let ends: Vec<_> = source.match_indices(&end).collect();
        assert_eq!(ends.len(), 1, "expected one end for {marker:?}");
        return &source[start..ends[0].0];
    }
    let indent = marker[1..].len() - marker[1..].trim_start().len();
    let end = format!("\n{}}}\n", " ".repeat(indent));
    let body = source[start..].split_once(&end).expect("source item has its closing brace").0;
    &source[start..start + body.len() + end.len() - 1]
}

/// The sources whose items decide what a passing receipt means.
#[derive(Clone, Copy)]
struct Sources<'a> {
    receipts: &'a str,
    gate: &'a str,
    units: &'a str,
    lock: &'a str,
    evidence: &'a str,
    process: &'a str,
}

const SOURCES: Sources<'static> = Sources {
    receipts: RECEIPTS,
    gate: GATE,
    units: UNITS,
    lock: LOCK,
    evidence: EVIDENCE,
    process: PROCESS,
};

fn compatibility_digest(sources: Sources<'_>) -> String {
    let Sources { receipts, gate, units, lock, evidence, process } = sources;
    digest(
        [
            (receipts, "\nfn key_hash("),
            (receipts, "\n    pub(crate) fn load_with("),
            (receipts, "\nconst CONTROL_PATHS:"),
            (receipts, "\n    fn input_parts("),
            (receipts, "\n    fn reading("),
            (receipts, "\n    pub(crate) fn reads("),
            (receipts, "\n    pub(crate) fn receipt_paths"),
            (receipts, "\npub(crate) fn declares_timing_input("),
            (receipts, "\n    pub(crate) fn command_packages"),
            (receipts, "\nfn cargo_packages("),
            (receipts, "\npub(crate) fn partial("),
            (units, "\n    pub(crate) fn selection_packages"),
            (units, "\n    pub(crate) fn undeclared("),
            (units, "\npub(crate) fn control("),
            (units, "\npub(crate) fn file_unit("),
            (units, "\n    pub(crate) fn reads_unit_file("),
            (lock, "\npub(crate) fn graph("),
            (lock, "\npub(crate) fn project("),
            (gate, "\npub(crate) fn text("),
            (gate, "\npub(crate) fn build_command("),
            (gate, "\npub(crate) fn prepare_part_only_builds("),
            (gate, "\n    fn read("),
            (gate, "\n        // receipt compatibility: command limits"),
            (gate, "\n        // receipt compatibility: processor confirmation"),
            (gate, "\n        // receipt compatibility: receipt admission"),
            (units, "\n    pub(crate) fn hard_over("),
            (MEASURE, "\npub(crate) fn reading("),
            (MEASURE, "\npub(crate) fn format_drift("),
            (evidence, "\nfn assignment("),
            (evidence, "\npub(crate) fn steps("),
            (evidence, "\n    pub(crate) fn new<'a>("),
            (evidence, "\n    pub(crate) fn add<'a>("),
            (evidence, "\n    fn selected("),
            (WORKSPACES, "\npub(crate) fn relative_manifest("),
            (evidence, "\nfn header("),
            (evidence, "\nfn words<'a>("),
            (evidence, "\n    fn read(&mut self"),
            (evidence, "\n    fn matches("),
            (evidence, "\n    fn satisfied<'a>("),
            (evidence, "\nfn bun_summary("),
            (evidence, "\nfn bun_passes("),
            (evidence, "\npub(crate) fn chained_bun_steps("),
            (evidence, "\n    pub(super) fn required("),
            (evidence, "\n    pub(super) fn satisfied("),
            (evidence, "\npub(crate) fn needs_test_evidence("),
            (evidence, "\nfn libtest_count_line("),
            (evidence, "\npub(crate) fn refuse_empty_tests("),
            (process, "\n    fn apply("),
            (process, "\npub(crate) fn scrubbed("),
            (process, "\npub(crate) fn cargo_configuration("),
            (process, "\npub(crate) fn configuration_digest("),
            (process, "\nfn configuration_file("),
        ]
        .map(|(source, marker)| item(source, marker).as_bytes()),
    )
}

fn check_compatibility(sources: Sources<'_>) -> Result<(), String> {
    let after = sources
        .receipts
        .split_once("\n// Receipt compatibility ")
        .ok_or("missing receipt compatibility record beside GATE_VERSION")?
        .1;
    let (version, expected) = after.lines().next().unwrap().split_once(' ').unwrap();
    let actual = compatibility_digest(sources);
    if version == GATE_VERSION && expected == actual {
        Ok(())
    } else {
        Err(format!("receipt compatibility changed; bump the version or, if behaviour is unchanged, restate the digest ({GATE_VERSION} {actual})"))
    }
}

#[test]
fn receipt_compatibility_is_guarded() {
    check_compatibility(SOURCES).unwrap();
    let receipts = |from: &str, to: &str| RECEIPTS.replace(from, to);
    let gate = |from: &str, to: &str| GATE.replace(from, to);
    let changed = [
        (receipts("[GATE_VERSION, command", "[command, GATE_VERSION"), "receipts"),
        (
            receipts(
                "if values.iter().any(Option::is_some)",
                "if values.iter().all(Option::is_some)",
            ),
            "receipts",
        ),
        (gate("if failure.is_none()", "if failure.is_some()"), "gate"),
        (UNITS.replace("saturating_mul(10)", "saturating_mul(11)"), "units"),
        (LOCK.replace("format!(\"{:?}\", (key, dependencies))", "format!(\"{key}\")"), "lock"),
        (
            EVIDENCE.replace("\"ok\" => self.passed.push(name),", "_ => self.passed.push(name),"),
            "evidence",
        ),
        (EVIDENCE.replace("bun.len() >= self.bun", "bun.len() + 1 >= self.bun"), "evidence"),
        (
            EVIDENCE.replace("            name == filter\n", "            name.contains(filter)\n"),
            "evidence",
        ),
        (EVIDENCE.replace("run.harness.is_none() && run.summary", "run.summary"), "evidence"),
        (
            EVIDENCE.replace("self.0.get(path).or_else", "self.0.get(\"Cargo.toml\").or_else"),
            "evidence",
        ),
        (
            EVIDENCE.replace(
                "[shell, flag, script] if shell == \"sh\"",
                "[shell, flag, script] if shell == \"bash\"",
            ),
            "evidence",
        ),
        (PROCESS.replace("            | \"RUST_TEST_NOCAPTURE\"\n", ""), "process"),
        (
            PROCESS.replace(
                "if scrubbed(&name.to_string_lossy())",
                "if !scrubbed(&name.to_string_lossy())",
            ),
            "process",
        ),
        (PROCESS.replace("[\"config\", \"config.toml\"]", "[\"config.toml\"]"), "process"),
        (PROCESS.replace("    for include in includes {", "    for include in [] {"), "process"),
    ];
    for (source, kind) in &changed {
        let original = match *kind {
            "receipts" => RECEIPTS,
            "gate" => GATE,
            "units" => UNITS,
            "lock" => LOCK,
            "evidence" => EVIDENCE,
            _ => PROCESS,
        };
        assert_ne!(source, original, "a {kind} seed's anchor matched nothing");
    }
    for (source, kind) in &changed {
        let mut sources = SOURCES;
        match *kind {
            "receipts" => sources.receipts = source,
            "gate" => sources.gate = source,
            "units" => sources.units = source,
            "lock" => sources.lock = source,
            "evidence" => sources.evidence = source,
            _ => sources.process = source,
        }
        let err = check_compatibility(sources).unwrap_err();
        assert!(err.contains("bump the version or, if behaviour is unchanged, restate the digest"));
    }
    let admission =
        "changed = !unchanged(&snapshot, &root, &before, &unit.check, verdict, allowance)?;";
    assert_eq!(GATE.matches(admission).count(), 1);
    let bypass = GATE.replace(admission, "changed = false;");
    assert!(check_compatibility(Sources { gate: &bypass, ..SOURCES }).is_err());
    let reporting = GATE.replace("qualification-history-unavailable:", "history-unavailable:");
    assert_ne!(GATE, reporting);
    check_compatibility(Sources { gate: &reporting, ..SOURCES }).unwrap();
}
