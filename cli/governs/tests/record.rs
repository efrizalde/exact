//! The repository's own design record, held to its form (LLP 1172.025 B3):
//! every header parses, every property's check names something that exists,
//! every `**Governs:**` pattern matches a tracked file, every tracked path is
//! governed, and every copy record names its oracle.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;

use exact_governs::answer::{self, Scope};
use exact_governs::checks::Workspace;
use exact_governs::copied;
use exact_governs::record::Record;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn record() -> Record {
    Record::read(&root()).expect("llp/ reads")
}

/// The files git tracks, from the root.
fn tracked() -> Vec<String> {
    let out = Command::new("git")
        .args(["ls-files", "-z"])
        .current_dir(root())
        .output()
        .expect("git runs");
    assert!(out.status.success(), "git ls-files fails");
    String::from_utf8(out.stdout)
        .expect("tracked paths are UTF-8")
        .split('\0')
        .filter(|p| !p.is_empty())
        .map(str::to_string)
        .collect()
}

#[test]
fn every_header_parses() {
    let record = record();
    let mut failures: Vec<String> = record
        .problems
        .iter()
        .map(|p| format!("{}:{}: {}", p.range.file, p.range.line, p.message))
        .collect();
    let workspace = Workspace::read(&root()).expect("the workspace reads");
    let files = tracked();
    let mut ids = BTreeSet::new();
    for doc in &record.documents {
        for p in &doc.properties {
            if !ids.insert(p.id.as_str()) {
                failures.push(format!(
                    "{}:{}: `{}` is declared twice",
                    doc.file, p.line, p.id
                ));
            }
            if let Some(check) = &p.check {
                if let Err(e) = workspace.resolve(check) {
                    failures.push(format!(
                        "{}:{}: `{}`: `{check}`: {e}",
                        doc.file, p.line, p.id
                    ));
                }
            }
        }
        for pattern in &doc.governs {
            if !files.iter().any(|f| pattern.contains(f)) {
                failures.push(format!(
                    "{}:{}: `**Governs:**` pattern `{}` matches no tracked file",
                    doc.file, pattern.line, pattern.text
                ));
            }
        }
        if !doc.properties.is_empty() {
            println!("{}  {} properties", doc.number, doc.properties.len());
        }
    }
    println!(
        "{} documents, {} properties",
        record.documents.len(),
        ids.len()
    );
    assert!(failures.is_empty(), "\n{}", failures.join("\n"));
}

#[test]
fn every_tracked_path_is_governed() {
    let record = record();
    let mut failures = Vec::new();
    let files = tracked();
    let tops: BTreeSet<&str> = files
        .iter()
        .filter_map(|f| f.split_once('/').map(|(top, _)| top))
        .collect();
    for top in &tops {
        let found = answer::governing(&record, top);
        match found.first() {
            None => failures.push(format!("{top}/: no LLP governs it")),
            Some(d) => println!("{top}/  LLP {} ({:?})", d.number, d.scope),
        }
    }
    for file in &files {
        let covered = answer::governing(&record, file)
            .iter()
            .any(|d| d.scope == Scope::Path);
        if !covered {
            failures.push(format!("{file}: no `**Governs:**` line covers it"));
        }
    }
    assert!(failures.is_empty(), "\n{}", failures.join("\n"));
}

#[test]
fn every_cli_and_diagnostic_table_citation_resolves() {
    let record = record();
    for path in ["cli/tables", "diag/tables"] {
        let answer = answer::answer(&root(), &record, path);
        assert!(answer.files_read > 0, "no tables under {path}");
        assert!(answer.unknown.is_empty(), "{path}: {:#?}", answer.unknown);
    }
}

#[test]
fn every_copy_record_names_its_oracle() {
    let (copies, malformed) = copied::read_copies(&root());
    let mut failures: Vec<String> = malformed
        .iter()
        .map(|m| format!("{}: {}", m.file, m.message))
        .collect();
    let files = tracked();
    for c in &copies {
        let named = c.from.starts_with("exact2 ") && c.from.contains(':');
        if !named || c.oracle.trim().is_empty() || c.check.trim().is_empty() {
            failures.push(format!(
                "{}: `{}` must name `exact2 <commit>:<path>`, its oracle and its check",
                c.file, c.path
            ));
        }
        let own = c.path.trim_end_matches('/');
        if !files
            .iter()
            .any(|f| f == own || f.starts_with(&format!("{own}/")))
        {
            failures.push(format!("{}: `{}` is no tracked path", c.file, c.path));
        }
    }
    assert!(!copies.is_empty(), "copied/ holds no record");
    assert!(failures.is_empty(), "\n{}", failures.join("\n"));
}

#[test]
fn a_check_that_names_nothing_is_refused() {
    let workspace = Workspace::read(&root()).expect("the workspace reads");
    for bad in [
        "cargo test -p exact-model no_test_has_this_name",
        "cargo test -p exact-nothing",
        "cargo test -p exact-cli --test no_such_target",
        "cargo test -p exact-cli --test table exit_status_agrees_with_the_verdict_for_every_verb",
        "cargo test -p exact-location other::comparison -- --exact",
        "cargo test -p exact-model retirement_survives_ancestor_lifecycle -- --exact",
        "cargo test -p exact-location comparison -- --exact",
        "cargo test -p exact-location -- --exact no_such_test",
        "cargo test -p exact-location -- no_such_test",
        "cargo test -p exact-cli a_filter_selects_as_the_harness_does",
    ] {
        assert!(workspace.resolve(bad).is_err(), "`{bad}` resolves");
    }
    let refusal = workspace
        .resolve("cargo test -p exact-location comparison -- --exact")
        .unwrap_err();
    assert!(refusal.contains("`trial::comparison`"), "{refusal}");
    for good in [
        "cargo test -p exact-location trial::comparison -- --exact",
        "cargo test -p exact-core-layout --test fresh everything_published_is_a_fresh_layout_after_every_generated_turn",
        "cargo test -p exact-model tests_fix::retirement_survives_ancestor_lifecycle -- --exact",
        "cargo test -p exact-location -- --exact trial::comparison",
        "cargo test -p exact-governs a_filter_selects_as_the_harness_does",
        "cargo run -p exact-cli -- governs .",
        "bun test web/tests/activation-delivery.test.mjs",
    ] {
        assert_eq!(workspace.resolve(good), Ok(()), "`{good}`");
    }
}
