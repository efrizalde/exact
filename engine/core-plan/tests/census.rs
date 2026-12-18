#[path = "census/audit.rs"]
mod audit;

use exact_core::layout_seam::Constraints;
use exact_core_link::{admit, boot};
use exact_core_plan::{Admission, Counts};
use exact_plan::Plan;
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write,
    fs,
    path::{Path, PathBuf},
};

fn app_dirs(dir: &Path, dirs: &mut Vec<PathBuf>) {
    if dir.join("app.contract").is_file() {
        dirs.push(dir.to_owned());
    }
    for entry in fs::read_dir(dir).unwrap() {
        let entry = entry.unwrap();
        if entry.file_type().unwrap().is_dir()
            && entry.file_name() != "target"
            && entry.file_name() != "node_modules"
        {
            app_dirs(&entry.path(), dirs);
        }
    }
}

fn first_revision(p: &Plan, session_id: u64) -> (u64, u64, Vec<u8>) {
    let mut session = boot(
        p,
        session_id,
        Constraints::new(320 * 64, 640 * 64),
        exact_core_plan::StyleColumn::Web,
    )
    .unwrap();
    let r = session.take_revision().expect("admitted app publishes");
    (r.base, r.epoch, r.delta.encode().unwrap())
}

fn write_row(ledger: &mut String, label: &str, counts: &Counts) {
    write!(
        ledger,
        "{label}\t{}\t{}",
        counts.len(),
        counts.values().sum::<usize>()
    )
    .unwrap();
    if !counts.is_empty() {
        let pairs = counts
            .iter()
            .map(|(key, n)| format!("{key}={n}"))
            .collect::<Vec<_>>();
        write!(ledger, "\t{}", pairs.join(" ")).unwrap();
    }
    ledger.push('\n');
}

/// Scene admission accepts document metadata without changing its use counts.
fn with_scene_metadata(stored: &str) -> String {
    let metadata = |key| matches!(key, "node.Head" | "prop.headTitle");
    let mut result = String::new();
    for line in stored.lines() {
        let fields: Vec<_> = line.split('\t').collect();
        let (prefix, pairs) = match fields.as_slice() {
            ["missing", key, ..] if metadata(*key) => continue,
            ["plan", app, entry, _, _, pairs] => (format!("plan\t{app}\t{entry}"), *pairs),
            ["app", app, _, _, pairs] => (format!("app\t{app}"), *pairs),
            _ => {
                writeln!(result, "{line}").unwrap();
                continue;
            }
        };
        let counts: Counts = pairs
            .split_ascii_whitespace()
            .map(|pair| pair.split_once('=').unwrap())
            .filter(|(key, _)| !metadata(*key))
            .map(|(key, n)| (key.to_owned(), n.parse().unwrap()))
            .collect();
        write_row(&mut result, &prefix, &counts);
    }
    result
}

/// The apps this census does not read, each with why: an app with an origin collection,
/// which the ordinary compile refuses for want of the collection port, runs on the origin
/// engine, not the core. Each must still refuse by that id.
const NAMED: &[(&str, &str)] = &[
    (
        "notes/fixtures/local",
        "an origin collection: the ordinary compile has no collection port and the core no origin engine",
    ),
    (
        "notes/release",
        "an origin collection: the ordinary compile has no collection port and the core no origin engine",
    ),
];

/// Leave out each app [`NAMED`] names, having seen its compile refuse by the port's id.
fn named(root: &Path, dirs: &mut Vec<PathBuf>) {
    for (app, why) in NAMED {
        let at = dirs
            .iter()
            .position(|dir| dir.strip_prefix(root) == Ok(Path::new(app)));
        let dir = dirs.remove(at.unwrap_or_else(|| panic!("{app}: named, and no such app")));
        match contract::compile_path(&dir.join("app.contract")) {
            Err(e) if e.id == "lower-collection-port" => println!("{app}: not read, {why}"),
            other => panic!(
                "{app}: named for the collection port, compiled {:?}",
                other.err()
            ),
        }
    }
}

fn census() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps");
    let schema = serde_json::from_str(include_str!("../../../plan/tables/format.json")).unwrap();
    let mut dirs = Vec::new();
    app_dirs(&root, &mut dirs);
    dirs.sort();
    named(&root, &mut dirs);
    let mut corpus = BTreeMap::new();
    let mut expected = BTreeSet::new();
    let mut failures = Vec::new();
    for dir in &dirs {
        let app = dir.strip_prefix(&root).unwrap().to_str().unwrap();
        let manifest = contract::Manifest::read(dir).unwrap();
        let primary = (app.to_owned(), "app".to_owned());
        expected.insert(primary.clone());
        for kind in manifest
            .widgets()
            .unwrap()
            .into_iter()
            .map(|w| w.kind)
            .chain(
                manifest
                    .live_activities()
                    .unwrap()
                    .into_iter()
                    .map(|a| a.kind),
            )
            .chain(manifest.watch().unwrap().map(|_| "watch".into()))
        {
            assert!(expected.insert((app.to_owned(), kind)));
        }
        match contract::compile_path(&dir.join("app.contract")) {
            Ok(p) => {
                corpus.insert(primary, p);
            }
            Err(e) => failures.push(format!("{app}: {e}")),
        }
        match contract::snapshot::compile_entries(dir, &manifest) {
            Ok(entries) => {
                for (name, e) in entries {
                    assert!(corpus.insert((app.to_owned(), name), e.plan).is_none());
                }
            }
            Err(errors) => failures.push(format!("{app} entries: {errors:?}")),
        }
    }
    let fixtures: Vec<_> = include_str!("entries.tsv")
        .lines()
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .collect();
    for entry in &fixtures {
        let path = Path::new(entry);
        let app = path.parent().unwrap();
        assert!(
            dirs.contains(&root.join(app)),
            "{entry}: fixture needs an app directory"
        );
        let key = (
            app.to_str().unwrap().to_owned(),
            path.file_name().unwrap().to_str().unwrap().to_owned(),
        );
        assert_ne!(key.1, "app.contract", "primary plan in fixture entries");
        assert!(expected.insert(key.clone()), "duplicate fixture {entry}");
        match contract::compile_path(&root.join(path)) {
            Ok(p) => assert!(corpus.insert(key, p).is_none()),
            Err(e) => failures.push(format!("{entry}: {e}")),
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    assert_eq!(expected, corpus.keys().cloned().collect());
    let mut ledger = format!(
        "apps\t{}\nplans\t{}\nfixtures\t{}\n",
        dirs.len(),
        expected.len(),
        fixtures.len()
    );
    let mut all = Counts::new();
    let mut missing: BTreeMap<String, (BTreeSet<String>, usize)> = BTreeMap::new();
    let mut refused_plans = Counts::new();
    let mut per_app = BTreeMap::<String, (usize, Counts)>::new();
    let mut read = BTreeSet::new();
    for ((app, entry), compiled) in corpus {
        let bytes = compiled.encode();
        let p = if compiled.snapshot_entry.is_empty() {
            Plan::decode(&bytes)
        } else {
            Plan::decode_snapshot(&bytes, &entry)
        }
        .unwrap();
        let Admission {
            used,
            missing: gaps,
        } = admit(&p).unwrap();
        audit::check(&p, &bytes, &used, &schema);
        assert!(read.insert((app.clone(), entry.clone())));
        if gaps.is_empty() {
            assert_eq!(
                first_revision(&p, 1),
                first_revision(&p, 2),
                "{app}/{entry}"
            );
        }
        write_row(&mut ledger, &format!("plan\t{app}\t{entry}"), &gaps);
        let (plans, counts) = per_app.entry(app.clone()).or_default();
        *plans += 1;
        for (key, n) in &gaps {
            *counts.entry(key.clone()).or_default() += n;
        }
        for (key, n) in used {
            *all.entry(key).or_default() += n;
        }
        for (key, n) in gaps {
            *refused_plans.entry(key.clone()).or_default() += 1;
            let (apps, total) = missing.entry(key).or_default();
            apps.insert(app.clone());
            *total += n;
        }
    }
    assert_eq!(read, expected);
    assert!(read.contains(&(
        "web-fixture/requests".into(),
        "joined-index.contract".into()
    )));
    assert!(!read.contains(&("web-fixture".into(), "article.contract".into())));
    for (app, (plans, counts)) in per_app {
        if plans > 1 {
            write_row(&mut ledger, &format!("app\t{app}"), &counts);
        }
    }
    for (key, n) in &all {
        writeln!(ledger, "used\t{key}\t{n}").unwrap();
    }
    let mut rank: Vec<_> = missing
        .iter()
        .map(|(key, (apps, uses))| (std::cmp::Reverse(apps.len()), std::cmp::Reverse(*uses), key))
        .collect();
    rank.sort();
    for (apps, uses, key) in rank {
        writeln!(ledger, "missing\t{key}\t{}\t{}", apps.0, uses.0).unwrap();
    }
    // The request and route dispositions are counted by plan, including separate
    // entries of the same app. Their remedy is recorded with each refusal.
    for record in include_str!("awaited.tsv").lines() {
        let Some((key, _)) = record.split_once('\t') else {
            continue;
        };
        if !matches!(
            key,
            "opcode.FailureResource"
                | "opcode.FailureMutation"
                | "resources.signature"
                | "resources.each"
                | "routes.render.request"
                | "regions.match-keyed-generation"
        ) {
            continue;
        }
        if let Some((_, uses)) = missing.get(key) {
            writeln!(ledger, "refused\t{key}\t{}\t{uses}", refused_plans[key]).unwrap();
        }
    }
    let catalogue = format!("census{}.tsv", exact_core_plan::CATALOGUE);
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join(catalogue);
    let stored = fs::read_to_string(&path).unwrap();
    let stored = if cfg!(all(exact_native, exact_scene_admission)) {
        with_scene_metadata(&stored)
    } else {
        stored
    };
    if let Some(out) = std::env::var_os("EXACT_CORE_PLAN_CENSUS_OUTPUT") {
        let out = PathBuf::from(out);
        assert_ne!(
            out.canonicalize().ok(),
            path.canonicalize().ok(),
            "write the candidate to a separate file"
        );
        fs::write(out, &ledger).unwrap();
    }
    if ledger != stored {
        let mismatch = ledger
            .lines()
            .zip(stored.lines())
            .position(|(a, b)| a != b)
            .unwrap_or_else(|| ledger.lines().count().min(stored.lines().count()));
        panic!("census differs at line {}; inspect EXACT_CORE_PLAN_CENSUS_OUTPUT before updating the ledger", mismatch+1);
    }
}

#[test]
fn app_and_declared_fixture_plans() {
    std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(census)
        .unwrap()
        .join()
        .unwrap();
}

#[cfg(exact_native)]
#[test]
fn review_native_document_title_requires_its_scene_row() {
    let plan = contract::compile(
        "component App\n  view\n    column\n      head title=\"Cart\"\n      text \"Cart\"\n",
    )
    .unwrap();
    let missing = admit(&plan).unwrap().missing;
    if cfg!(exact_scene_admission) {
        assert!(missing.is_empty(), "{missing:?}");
    } else {
        assert_eq!(missing.get("node.Head"), Some(&1));
        assert_eq!(missing.get("prop.headTitle"), Some(&1));
    }
}
