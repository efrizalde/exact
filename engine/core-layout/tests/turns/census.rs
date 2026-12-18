//! The calls of the contract of LLP 1186 §3.1, each with its place: every public method
//! of a type listed here, every method of the traits `Job` and `LayoutDriver`, and any
//! public method whose signature takes a budget, of whatever type. One added later is in
//! none of these lists, and fails until it has a place and, where it can come between an
//! operation's calls, a call in this test. A method of another type that takes no budget
//! is not in the census.
use std::collections::BTreeSet;
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Place {
    /// A call of an operation that takes several, or the one that gives it up.
    Operation,
    /// A part of a turn: one call, made where the driver makes it.
    Part,
    /// A call that means something while an operation is unfinished.
    Beside,
    /// Changes nothing that an operation reads.
    Read,
    /// Called by a solver inside the job's own poll, and by nothing between two.
    Within,
    /// Used to configure a job before it runs, or for a separate check.
    Outside,
}
use Place::*;

const PLACES: &[(&str, Place, &[&str])] = &[
    (
        "LayoutJob",
        Operation,
        &[
            "start",
            "step",
            "txn_remove_begin",
            "txn_remove_step",
            "txn_revalidate_roots",
            "commit_txn",
            "rollback_txn",
        ],
    ),
    (
        "LayoutJob",
        Part,
        &[
            "begin_txn",
            "txn_insert",
            "txn_insert_shared",
            "txn_set_style",
            "txn_set_shared_style",
            "txn_set_leaf",
            "txn_set_text",
            "txn_set_text_style",
            "txn_set_paragraph_limit",
            "txn_reparent",
            "mark_dirty",
            "intern_calc",
            "intern_calc_value",
        ],
    ),
    (
        "LayoutJob",
        Beside,
        &["write", "cancel", "deliver_shaping", "drain_releases"],
    ),
    (
        "LayoutJob",
        Read,
        &[
            "arena",
            "tree",
            "with_lines",
            "published_child",
            "accepted_root",
            "accepted_fragment",
            "accepted_child_layout",
            "consecutive_cancellations",
            "queued_writes",
            "paint_order",
            "sticky_constraints",
            "state_text",
        ],
    ),
    (
        "LayoutJob",
        Outside,
        &["compare_observations", "set_shaper"],
    ),
    // The job's own calls under its trait.
    ("Job", Outside, &["step", "deliver_shaping", "cancel"]),
    ("LiveJob", Read, &["releases"]),
    ("LayoutSession", Operation, &["retire"]),
    ("LayoutReleases", Operation, &["step"]),
    ("LayoutReleases", Outside, &["job", "into_job"]),
    ("FragmentArena", Operation, &["poll_lines"]),
    (
        "FragmentArena",
        Read,
        &[
            "get",
            "with",
            "contains",
            "fragment_count",
            "release_queue",
            "space",
            "exclusions",
            "lines",
            "with_lines",
            "column_record",
            "lanes_record",
            "natural_flag",
            "prev_child_at",
        ],
    ),
    (
        "FragmentArena",
        Within,
        &[
            "insert",
            "insert_in_space",
            "insert_leaf_in_space",
            "reuse_child_if_matches",
            "set_natural_flag",
            "retain",
            "release",
            "retire_values",
            "retire_list",
            "intern_space",
            "intern_space_for",
            "release_space",
            "intern_exclusions",
            "release_exclusions",
            "release_lines",
            "intern_break",
            "set_column_record",
            "set_lanes_record",
        ],
    ),
    ("ReleaseQueue", Read, &["is_empty"]),
    ("ReleaseQueue", Within, &["drain"]),
    ("LineIntern", Operation, &["of"]),
    ("LineIntern", Within, &["new", "into_records"]),
    ("LinesHash", Read, &["lines", "is_empty", "finish"]),
    ("LinesHash", Within, &["add_glyphs", "add_part"]),
    ("LinesHash", Outside, &["of"]),
    ("LayoutCheckpoints", Operation, &["poll"]),
    ("LayoutCheckpoints", Within, &["charge"]),
    ("LayoutCheckpoints", Outside, &["run_to_completion"]),
    ("Budget", Operation, &["new"]),
    ("Budget", Within, &["charge"]),
    ("ReceiptDiffJob", Within, &["new", "step"]),
    (
        "ColdContext",
        Read,
        &[
            "has_builtin_leaf",
            "is_declined",
            "has_patched",
            "recording_obs",
            "obs_mark",
            "last_serial",
            "prev_serial",
            "has_caches",
            "lookup_cached",
            "bookmark_dirty",
            "bookmark_overlays",
            "patched_fragment",
        ],
    ),
    (
        "ColdContext",
        Within,
        &[
            "has_builtin",
            "try_answer",
            "mark_declined",
            "mark_transient_decline",
            "take_transient_decline",
            "truncate_obs",
            "alloc_serial",
            "set_last_serial",
            "record_obs",
            "record_bookmark",
        ],
    ),
    (
        "BoxChildren",
        Within,
        &[
            "new",
            "measured",
            "restarted",
            "has_raw_text",
            "scan_text",
            "step",
        ],
    ),
    (
        "CoreLayoutDriver",
        Operation,
        &["flush_at", "commit_step", "rollback_step", "retire"],
    ),
    ("CoreLayoutDriver", Read, &["solver_box", "state_text"]),
    ("LayoutDriver", Operation, &["unmount"]),
    (
        "LayoutDriver",
        Outside,
        &["set_text_source", "set_native_button_sizing"],
    ),
    (
        "LayoutDriver",
        Read,
        &[
            "view_regions",
            "scroll_padding",
            "glyph_lines",
            "glyph_lines_styled",
        ],
    ),
    (
        "LayoutDriver",
        Part,
        &[
            "begin",
            "mount",
            "place_before",
            "set_style",
            "set_text",
            "set_text_runs",
            "set_and_retain_style",
            "set_markdown",
            "set_text_reservation",
            "set_button_symbol",
            "set_root_font",
            "set_owner",
            "set_view_regions",
            "remeasure_text",
            "tight_text_width",
            "set_env_revision",
            "set_kind",
            "set_intrinsic_size",
            "set_table_span",
            "set_insets",
            "set_env",
            "set_covered",
            "constrain_root",
        ],
    ),
    // The driver's own steps, polled to their end in one call.
    (
        "LayoutDriver",
        Outside,
        &["flush", "flush_sync", "commit", "rollback", "retire"],
    ),
];

/// The type of the block of `impl` or `trait` that `line` opens.
fn opens(line: &str) -> Option<String> {
    let head = line.strip_prefix("pub trait ").or_else(|| {
        let head = line.strip_prefix("impl")?;
        let head = match head.strip_prefix('<') {
            // The parameters end at the bracket that closes them.
            Some(rest) => {
                let mut depth = 1;
                let end = rest.find(|c| {
                    depth += (c == '<') as i32 - (c == '>') as i32;
                    depth == 0
                })?;
                &rest[end + 1..]
            }
            None => head,
        };
        Some(head.rsplit(" for ").next().unwrap())
    })?;
    let name = head.trim_start().chars();
    Some(name.take_while(|c| c.is_alphanumeric()).collect())
}

/// Every public method in `file`: its type, its name and its signature.
fn methods(file: &Path, found: &mut Vec<(String, String, String)>) {
    let text = std::fs::read_to_string(file).unwrap();
    let mut block = String::new();
    let mut lines = text.lines();
    while let Some(line) = lines.next() {
        if line.starts_with(|c: char| c.is_alphabetic()) {
            block = opens(line).unwrap_or_default();
        }
        // A trait's methods are as public as it is, whether or not they have a body.
        let traits = ["LayoutDriver", "Job"].contains(&block.as_str());
        if !line.starts_with("    pub ") && !(traits && line.starts_with("    fn ")) {
            continue;
        }
        let Some((before, after)) = line.split_once("fn ") else {
            continue;
        };
        if before.contains('(') || block.is_empty() {
            continue;
        }
        let name = after.chars();
        let name: String = name
            .take_while(|c| c.is_alphanumeric() || *c == '_')
            .collect();
        let mut signature = line.to_string();
        while !signature.contains(['{', ';']) {
            signature.push_str(lines.next().unwrap());
        }
        found.push((block.clone(), name, signature));
    }
}

fn walk(dir: &Path, found: &mut Vec<(String, String, String)>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            walk(&path, found);
        } else if path.extension().is_some_and(|e| e == "rs") {
            methods(&path, found);
        }
    }
}

#[test]
fn every_public_call_has_a_place() {
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut found = vec![];
    walk(&here.join("../../layout/api/src"), &mut found);
    walk(&here.join("src"), &mut found);
    methods(&here.join("../core/src/layout_seam/driver.rs"), &mut found);

    let listed: BTreeSet<_> = PLACES.iter().map(|(of, ..)| *of).collect();
    let mut placed = BTreeSet::new();
    for (of, place, names) in PLACES {
        for name in *names {
            assert!(placed.insert((*of, *name)), "{of}::{name} has two places");
            let method = found.iter().find(|(t, n, _)| t == of && n == name);
            let (_, _, signature) = method.unwrap_or_else(|| panic!("{of}::{name} is no call"));
            if *place == Read {
                assert!(!signature.contains("&mut self"), "{of}::{name} is no read");
            }
        }
    }
    for (of, name, signature) in &found {
        // A call that takes a budget is a part of an operation, whatever its type.
        let counts = listed.contains(of.as_str()) || signature.contains("Budget");
        assert!(
            !counts || placed.contains(&(of.as_str(), name.as_str())),
            "{of}::{name} is a public call with no place in {}",
            file!()
        );
    }

    // What can come between an operation's calls is called by the test it belongs to.
    let tests = [
        include_str!("../turns.rs"),
        include_str!("drops.rs"),
        include_str!("page.rs"),
        include_str!("shapes.rs"),
        include_str!("stage.rs"),
    ]
    .concat();
    let mut calls = 0;
    for (of, place, names) in PLACES {
        let called = matches!(place, Operation | Part | Beside);
        for name in names.iter().filter(|_| called) {
            let made = [format!(".{name}("), format!("{of}::{name}(")];
            assert!(
                made.iter().any(|call| tests.contains(call)),
                "{of}::{name} is not called here"
            );
            calls += 1;
        }
    }
    println!("CENSUS {} calls placed, {calls} made here", placed.len());
}
