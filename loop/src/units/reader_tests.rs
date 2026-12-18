use crate::under;
use crate::units::{Unit, Units};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

// Inputs read by commands that used to rely on another row's declaration.
// Keep this independent of the current unit declarations so removing a path is caught.
const RETAINED: &[(&str, &[&str])] = &[
    (
        "apple-inputs-lib",
        &[
            "apple/link_table.rs",
            "apple/src",
            "contract",
            "engine/api",
            "engine/cost",
            "kernel",
            "scene",
        ],
    ),
    ("apple-session-lib", &["apps/apple-alerts", "engine", "scene"]),
    ("apple-session-roles", &["engine", "scene"]),
    (
        "canvas-painter",
        &["canvas", "gpu/device", "gpu/manifest", "gpu/metal", "gpu/painter", "gpu/wgpu"],
    ),
    ("collection-host", &["store/web-host/src"]),
    ("collection-reading", &["store/api", "store/collection-api", "store/memory", "store/sqlite"]),
    (
        "contract-difftest-generation",
        &["location", "plan", "semantics/corpus", "tools/browser/cargo.rs"],
    ),
    (
        "contract-it",
        &[
            "apps/caltrain",
            "canvas/types.d.ts",
            "contract/corpus",
            "contract/lib",
            "contract/reference/operations.txt",
            "contract/tests",
            "data/storage.d.ts",
            "diag/fixtures/lower-termination-bound",
            "forma/tests/fmt/bluesky-clone.forma",
            "forma/tests/import/shadcn-neutral.css",
            "kernel/tables/schema.json",
            "route/tests/corpus.json",
            "semantics/corpus",
            "session/src/observed_tests.rs",
            "web/src/list_maximum.rs",
            "web/src/output_tests.rs",
        ],
    ),
    (
        "contract-lib-release",
        &[
            "apps/caltrain",
            "canvas/types.d.ts",
            "contract/lib",
            "contract/reference",
            "data/storage.d.ts",
            "diag/fixtures/lower-termination-bound",
            "forma/tests/fmt/bluesky-clone.forma",
            "kernel/tables/schema.json",
            "session/src/observed_tests.rs",
            "web/src/list_maximum.rs",
            "web/src/output_tests.rs",
        ],
    ),
    (
        "copied/contract.toml#copy[11]",
        &[
            "contract/cli/tests/fixtures/read-after-write",
            "diag/fixtures/analyze-read-after-assign",
        ],
    ),
    ("core-engine-generated", &["apps/caltrain", "engine/cost/fixtures/rows.contract"]),
    (
        "duo-lab-publication",
        &[
            "apps/caltrain",
            "bun.lock",
            "contract",
            "engine",
            "kernel",
            "location",
            "model",
            "package.json",
            "plan",
            "route",
            "tools/browser",
        ],
    ),
    ("engine-api", &["engine/carrier", "logic/abi"]),
    ("engine-carrier", &["apps/caltrain/data"]),
    (
        "engine-field-input",
        &[
            "apps/caltrain",
            "apps/hello/app.contract",
            "apps/navigation-forms/app.contract",
            "contract/cli/src/map.rs",
            "contract/corpus/records.contract",
            "engine/carrier",
            "engine/slice",
            "logic/abi",
            "plan/src/collection.rs",
        ],
    ),
    (
        "layout-parity-evidence",
        &[
            "kernel/style/build.rs",
            "kernel/tables",
            "layout/api",
            "layout/block",
            "layout/columns",
            "layout/flex",
            "layout/grid",
            "layout/unit",
            "text/engine",
            "text/tables",
        ],
    ),
    ("loop-core-checks", &["owners.toml"]),
    ("loop-day-two", &["owners.toml"]),
    ("loop-followup", &["owners.toml"]),
    ("loop-hourly-artifacts", &["owners.toml"]),
    ("loop-queue-checks", &["owners.toml"]),
    ("loop-queue-regressions", &["owners.toml"]),
    ("loop-receipts", &["owners.toml"]),
    ("loop-revision-checks", &["owners.toml"]),
    ("scene-lib-tests-subset", &["apple/tool/tests/navigation/tabbed.contract"]),
    (
        "session-lib-tests-subset",
        &["apps/caltrain", "apps/web-fixture/feed", "tools/browser/launch.mjs"],
    ),
    (
        "static-web-lib-subset",
        &[
            "bun.lock",
            "contract",
            "kernel",
            "location",
            "package.json",
            "plan",
            "route",
            "toolchain/web-bake",
            "tools/browser",
        ],
    ),
    ("store-sqlite", &["store/collection/tests/reading/sqlite.rs"]),
    ("studio-lib-subset", &["session/web", "tools/browser/launch.mjs", "web"]),
];

fn missing_inputs(units: &Units, paths: &[&str], row: &Unit, inputs: &[&str]) -> Vec<String> {
    let mut missing = Vec::new();
    for input in inputs {
        let mut files = paths.iter().filter(|path| under(path, input)).peekable();
        if files.peek().is_none() {
            missing.push(format!("{}: audit names an absent input {input}", row.id));
        }
        for path in files {
            if !row.paths.iter().any(|prefix| prefix == "." || under(path, prefix))
                || units.reads(row, path, None).is_none()
            {
                missing.push(format!("{}: declare the input {path}", row.id));
            }
        }
    }
    missing
}

#[test]
fn blocking_rows_retain_their_inputs_from_the_pooled_selection() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let units = Units::load(root, None).unwrap();
    let listing = crate::process::capture(root, &["git", "ls-files", "-z"], &[], None).unwrap();
    let paths: Vec<_> = listing.split_terminator('\0').collect();
    let retained: BTreeMap<_, _> = RETAINED.iter().copied().collect();
    let mut audited = BTreeSet::new();
    let mut missing = Vec::new();
    let mut retired = 0;
    for row in units.units.iter().filter(|row| row.gate()) {
        let pool: BTreeSet<_> = units
            .selection_packages(row)
            .filter_map(|name| units.inputs.get(name))
            .flatten()
            .collect();
        let outside_own_paths: Vec<_> = pool
            .into_iter()
            .filter(|input| !row.paths.iter().any(|scope| scope == "." || under(input, scope)))
            .collect();
        if !outside_own_paths.is_empty() {
            for path in &paths {
                // Control files have their own projection. This compares the inherited
                // ordinary paths with the actual new row projection.
                if crate::receipt::partial(path) || crate::units::file_unit(path).is_some() {
                    continue;
                }
                let selected_by_pool = outside_own_paths.iter().any(|prefix| {
                    if prefix.as_str() == "." {
                        !matches!(*path, "pieces.toml" | "owners.toml")
                    } else {
                        under(path, prefix)
                    }
                });
                if selected_by_pool && units.reads(row, path, None).is_none() {
                    retired += 1;
                    if retained
                        .get(row.id.as_str())
                        .is_some_and(|inputs| inputs.iter().any(|input| under(path, input)))
                    {
                        missing.push(format!("{}: pooling used to select {path}", row.id));
                    }
                }
            }
        }
    }
    for row in &units.units {
        if let Some(inputs) = retained.get(row.id.as_str()) {
            missing.extend(missing_inputs(&units, &paths, row, inputs));
            audited.insert(row.id.as_str());
        }
    }
    assert!(retired > 0, "at least one row used to inherit an unread input");
    assert_eq!(audited, retained.keys().copied().collect());
    assert!(missing.is_empty(), "{}", missing.join("\n"));

    let row = units.units.iter().find(|r| r.id == "session-lib-tests-subset").unwrap();
    let feed = "apps/web-fixture/feed";
    let mut without_feed = row.clone();
    without_feed.paths.retain(|input| !under("apps/web-fixture/feed/app.contract", input));
    let seed = missing_inputs(&units, &paths, &without_feed, &[feed]);
    assert!(seed.contains(&format!("{}: declare the input {feed}/app.contract", row.id)));

    let parser = "piece-table/src/lib.rs";
    let selection = units.select(&[parser.into()].into(), |_| false, false, None);
    assert!(selection.widened.is_none());
    assert!(selection
        .gate
        .iter()
        .any(|i| units.units[*i].check == "cargo test -p exact-piece-table"));

    for path in ["apple/swift/TextSelection.swift", "apple/swift/TextSelectionLayout.swift"] {
        let selected = units.select(&[path.into()].into(), |_| false, false, None);
        assert!(
            selected.hourly.iter().any(|(index, _)| {
                let row = &units.units[*index];
                row.id == "apple-tool-text-styles-ignored" && units.reads(row, path, None).is_some()
            }),
            "{path} must select the native typography test"
        );
    }
}

#[test]
fn timing_reader_must_name_each_file_exactly() {
    let repo = crate::tests::Repo::new();
    let file = "loop/tables/units/timing-reader.toml";
    for path in crate::hourly::timings::DATA {
        repo.write(path, "");
        let check = format!("test -s ./{path}");
        let declare = |check: &str, paths: &str| {
            repo.write(file, &format!("check = {check:?}\ngate = false\npaths = [{paths}]\n"));
        };
        let refusal = || {
            let Err(reason) = Units::load(repo.directory.path(), None) else {
                panic!("timing-reader accepted a reference to {path} without its exact path");
            };
            assert_eq!(reason, format!("timing-reader: name {path} exactly in paths"));
            println!("{reason}");
        };

        declare(&check, r#""loop""#);
        refusal();

        let spelling = path.replace('/', "//");
        declare("true", &format!("{spelling:?}"));
        refusal();

        declare(&check, &format!(r#""loop", {path:?}"#));
        assert!(Units::load(repo.directory.path(), None).is_ok());
    }
}
