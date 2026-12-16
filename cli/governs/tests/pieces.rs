//! The three properties of LLP 1177.010, checked without running their commands.

#[path = "../../../piece-table/tests/pieces.rs"]
mod piece_table;

mod pieces {
    use std::collections::{BTreeMap, BTreeSet};
    use std::path::{Path, PathBuf};
    use std::process::Command;

    use exact_governs::{checks::Workspace, copied};
    use exact_piece_table::{is_counted, source_lines, SOURCE_REVIEW};
    use serde::Deserialize;

    #[test]
    fn every_tracked_directory_has_a_row() {
        refuses_none(repository().listed());
    }

    #[test]
    fn every_fresh_piece_is_under_its_ceiling() {
        refuses_none(repository().ceilings());
    }

    #[test]
    fn every_fresh_piece_names_a_check_and_a_seeded_failure() {
        refuses_none(repository().checks());
    }

    #[test]
    fn physics_acceptance_includes_the_package_its_seed_runs() {
        let tree = repository();
        let physics = tree.owner("game/physics").unwrap();
        let check = physics.check.as_deref().unwrap();
        let args: Vec<_> = check.split_whitespace().collect();
        for package in ["exact-game-physics-3d", "exact-game-physics-core"] {
            assert!(
                args.windows(2).any(|pair| pair == ["-p", package]),
                "physics acceptance must run {package}: {check}"
            );
        }
    }

    #[test]
    fn consolidated_rows_keep_live_interims() {
        let tree = repository();
        let observed = ["session/host/engine", "store/collection-host/tests"].map(|interim| {
            let row = tree.owner(interim).unwrap();
            (row.path.as_str(), row.interim.as_deref())
        });
        assert_eq!(
            observed,
            [
                ("session", Some("session/host/engine")),
                ("store", Some("store/collection-host/tests")),
            ]
        );
        refuses_none(tree.checks());
    }

    #[test]
    fn excluded_workspace_subsystems_are_explicitly_capped() {
        fn check_excludes(manifest: &str) -> Vec<String> {
            const ALLOWED: &[&str] = &[
                "vendor",
                "gpu",
                "game",
                "canvas-painter/checks",
                "js/test262",
            ];
            let table: toml::Table = toml::from_str(manifest).expect("parse Cargo.toml");
            let excludes = table
                .get("workspace")
                .and_then(|w| w.get("exclude"))
                .and_then(|e| e.as_array())
                .map(|entries| {
                    entries
                        .iter()
                        .filter_map(|v| v.as_str())
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            excludes
                .into_iter()
                .filter(|entry| !ALLOWED.contains(entry))
                .map(|entry| {
                    format!(
                        "{entry}: unattached workspace exclusion is not allowed; join the main workspace or record an explicit exception"
                    )
                })
                .collect()
        }

        let manifest =
            std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Cargo.toml"))
                .unwrap();
        refuses_none(check_excludes(&manifest));
        let seeded = "[workspace]\nmembers = []\nexclude = [\"vendor\", \"gpu\", \"game\", \"canvas-painter/checks\", \"extra\"]\n";
        refused(
            check_excludes(seeded),
            "extra: unattached workspace exclusion",
        );
    }

    #[test]
    fn seeded_listing_failures_are_refused() {
        let tree = invented("listing");
        let good = "[[piece]]\npath = 'p'\nexception = 'trial'\nreason = 'An experiment.'\n";
        tree.table(good);
        refuses_none(tree.read().listed());
        for (table, expected) in [
            ("", "p: expected a covering row"),
            (
                &good.replace("'p'", "'missing'"),
                "missing: expected tracked files",
            ),
            (
                &good.replace("reason = 'An experiment.'", "reason = ''"),
                "p: expected exception and reason",
            ),
        ] {
            tree.table(table);
            refused(tree.read().listed(), expected);
        }
        tree.write("copied/p.toml", "[[copy]]\npath = 'p/deep'\nfrom = 'exact2 9d95ed765:p/deep'\noracle = 'tests'\ncheck = 'cargo test -p p'\ngate = true\n");
        tree.table("[[piece]]\npath = 'copied'\nexception = 'record'\nreason = 'Copy records.'\n");
        refused(tree.read().listed(), "p/deep: expected a covering row");
        for bad in [
            format!("{good}unknown = true\n"),
            format!("{good}check = 'cargo test -p p'\n"),
            good.replace("'trial'", "'unknown'"),
            format!("{good}{good}"),
        ] {
            tree.table(&bad);
            assert!(!tree.read().listed().is_empty(), "{bad}");
        }
    }

    #[test]
    fn seeded_ceiling_growth_is_refused_and_shrinkage_passes() {
        let tree = invented("ceiling");
        tree.table(&fresh(1));
        tree.write("p/src/lib.rs", "#[test]\nfn acceptance() {}\n");
        let failures = tree.read().ceilings();
        assert!(failures.iter().any(|reason| reason.contains(SOURCE_REVIEW)));
        refused(failures, "p: 2 source lines exceed ceiling 1");
        tree.table(&fresh(2));
        refuses_none(tree.read().ceilings());
        tree.table(&fresh(50));
        refuses_none(tree.read().ceilings());
        for path in [
            "p/tests/a.rs",
            "p/src/tests.rs",
            "p/src/a_tests.rs",
            "p/a.test.js",
        ] {
            tree.write(path, &"ignored\n".repeat(60));
        }
        tree.write("p/sub/a.ts", "counted\n");
        tree.table(&format!(
            "{}[[piece]]\npath = 'p/sub'\nexception = 'trial'\nreason = 'Separate experiment.'\n",
            fresh(2)
        ));
        refuses_none(tree.read().ceilings());
    }

    #[test]
    fn seeded_additive_ceiling_uses_the_sum_and_refuses_malformed_growth() {
        let tree = invented("growths");
        tree.table(&format!(
            "{}grow = [[2, 'extension'], [-1, 'deletion']]\n",
            fresh(1)
        ));
        refuses_none(tree.read().ceilings());
        tree.write("p/src/lib.rs", "fn one() {}\nfn two() {}\nfn three() {}\n");
        refused(tree.read().ceilings(), "p: 3 source lines exceed ceiling 2");
        for seed in ["grow = [[1, '']]", "grow = [1]", "ceiling = 2"] {
            tree.table(&format!("{}{seed}\n", fresh(1)));
            refused(tree.read().ceilings(), "piece[p]");
        }
    }

    #[test]
    fn seeded_comment_counter_is_refused_and_code_growth_still_fails() {
        let tree = invented("comments");
        tree.table(&fresh(2));
        tree.write("p/src/lib.rs", "//! Interface.\n\n/* Block\n * documentation.\n */\n#[test] // counts\nfn acceptance() {}\n");
        refuses_none(tree.read().ceilings());
        tree.write(
            "p/src/lib.rs",
            "#[test]\nfn acceptance() {}\nfn extra() {}\n",
        );
        refused(tree.read().ceilings(), "p: 3 source lines exceed ceiling 2");
    }

    #[test]
    fn seeded_quoted_block_opener_cannot_hide_growth() {
        let tree = invented("quoted-block");
        tree.table(&fresh(2));
        tree.write(
            "p/src/lib.rs",
            "let path = \"/cli/*.tmp\";\nfn acceptance() {}\nfn extra() {}\n",
        );
        refused(tree.read().ceilings(), "p: 3 source lines exceed ceiling 2");
        tree.table(&fresh(4));
        tree.write(
            "p/src/lib.rs",
            "const TEXT: &str = \"opening\n/*\nclosing\";\nfn first() {}\nfn second() {}\n",
        );
        refused(tree.read().ceilings(), "p: 5 source lines exceed ceiling 4");
        tree.table(&fresh(5));
        refuses_none(tree.read().ceilings());
        assert_eq!(
            source_lines(
                "p/src/lib.rs",
                "let url = \"https://example.test\";\nfn next() {}\n"
            ),
            2
        );
    }

    #[test]
    fn seeded_commands_and_interfaces_are_refused() {
        let tree = invented("commands");
        let good = fresh(50);
        tree.table(&good);
        refuses_none(tree.read().checks());
        for (table, expected) in [
            (
                good.replace(
                    "check = 'cargo test -p p'",
                    "check = 'cargo test -p p absent'",
                ),
                "p: check",
            ),
            (
                good.replace("seeded = 'cargo test -p p acceptance'", "seeded = ''"),
                "p: seeded is empty",
            ),
            (
                good.replace("interface = 'p/src/lib.rs'", "interface = 'p/absent'"),
                "p: interface",
            ),
            (
                good.replace("check = 'cargo test -p p'", "check = 'echo success'"),
                "p: check",
            ),
            (
                good.replace(
                    "check = 'cargo test -p p'",
                    "check = 'cargo run -p p --bin absent'",
                ),
                "p: check",
            ),
        ] {
            tree.table(&table);
            refused(tree.read().checks(), expected);
        }
        tree.write("p/src/main.rs", "fn main() {}\n");
        tree.table(&good.replace(
            "check = 'cargo test -p p'",
            "check = 'cargo run -p p --bin p'",
        ));
        refuses_none(tree.read().checks());
    }

    #[test]
    fn seeded_interim_failures_are_refused() {
        let tree = invented("interim");
        let good = format!("{}interim = 'p/src'\n", fresh(50));
        tree.table(&good);
        refuses_none(tree.read().checks());
        tree.write("outside/data", "");
        std::fs::create_dir(tree.0.join("p/empty")).unwrap();
        for path in [
            "p/missing",
            "p/src/lib.rs",
            "p/empty",
            "outside",
            "p/../outside",
            "",
        ] {
            tree.table(&good.replace("'p/src'", &format!("'{path}'")));
            refused(tree.read().checks(), "p: interim");
        }
        tree.table("[[piece]]\npath = 'p'\nexception = 'trial'\nreason = 'An experiment.'\ninterim = 'p/src'\n");
        refused(tree.read().listed(), "p: expected exception and reason");
    }

    fn refuses_none(failures: Vec<String>) {
        assert!(failures.is_empty(), "\n{}", failures.join("\n"));
    }

    fn refused(failures: Vec<String>, expected: &str) {
        assert!(
            failures.iter().any(|f| f.contains(expected)),
            "{failures:?}"
        );
        println!("seed refused: {}", failures.join("; "));
    }

    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Row {
        path: String,
        check: Option<String>,
        seeded: Option<String>,
        interface: Option<String>,
        interim: Option<String>,
        ceiling: Option<usize>,
        exception: Option<String>,
        reason: Option<String>,
    }

    struct Tree {
        root: PathBuf,
        files: Vec<String>,
        rows: Vec<Row>,
        problems: Vec<String>,
    }

    fn git(root: &Path, args: &[&str]) -> Vec<u8> {
        let out = Command::new("git")
            .current_dir(root)
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?} failed");
        out.stdout
    }

    fn repository() -> Tree {
        Tree::read(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../..")
                .as_path(),
        )
    }

    fn covers(prefix: &str, path: &str) -> bool {
        path == prefix
            || path
                .strip_prefix(prefix)
                .is_some_and(|s| s.starts_with('/'))
    }

    impl Tree {
        fn read(root: &Path) -> Self {
            let files = String::from_utf8(git(root, &["ls-files", "-z"]))
                .unwrap()
                .split('\0')
                .filter(|f| !f.is_empty())
                .map(str::to_string)
                .collect();
            let text =
                std::fs::read_to_string(root.join("pieces.toml")).expect("write pieces.toml");
            let mut tree = Self {
                root: root.into(),
                files,
                rows: Vec::new(),
                problems: Vec::new(),
            };
            if let Err(error) = exact_piece_table::validate(&text) {
                tree.problems.push(error);
                return tree;
            }
            let table: toml::Table = toml::from_str(&text).expect("validated pieces table");
            let ceilings = exact_piece_table::ceilings(&text).unwrap();
            for key in table.keys().filter(|k| k.as_str() != "piece") {
                tree.problems
                    .push(format!("pieces.toml: remove unknown key `{key}`"));
            }
            if let Some(rows) = table.get("piece") {
                for value in rows.as_array().expect("write [[piece]] rows") {
                    let mut value = value.clone();
                    value.as_table_mut().unwrap().remove("grow");
                    match value.clone().try_into::<Row>() {
                        Ok(mut row) => {
                            row.ceiling = ceilings.get(&row.path).copied();
                            tree.rows.push(row);
                        }
                        Err(e) => tree.problems.push(format!(
                            "{}: write only the fresh or exception keys: {e}",
                            value
                                .get("path")
                                .and_then(|p| p.as_str())
                                .unwrap_or("pieces.toml")
                        )),
                    }
                }
            }
            tree
        }

        fn owner(&self, file: &str) -> Option<&Row> {
            self.rows
                .iter()
                .filter(|r| covers(&r.path, file))
                .max_by_key(|r| r.path.len())
        }

        fn listed(&self) -> Vec<String> {
            let mut failures = self.problems.clone();
            let mut paths = BTreeSet::new();
            for row in &self.rows {
                let path = &row.path;
                if path
                    .split('/')
                    .any(|s| s.is_empty() || s == "." || s == "..")
                    || !paths.insert(path)
                {
                    failures.push(format!(
                        "{path}: write one unique root-relative directory path"
                    ));
                }
                if !self
                    .files
                    .iter()
                    .any(|f| f.starts_with(&format!("{path}/")))
                {
                    failures.push(format!(
                        "{path}: expected tracked files; remove this row or track its files"
                    ));
                }
                let fresh = row.check.is_some()
                    && row.seeded.is_some()
                    && row.interface.is_some()
                    && row.ceiling.is_some();
                let any_fresh = row.check.is_some()
                    || row.interim.is_some()
                    || row.seeded.is_some()
                    || row.interface.is_some()
                    || row.ceiling.is_some();
                let exception = row.exception.as_deref().is_some_and(|e| {
                    [
                        "copied", "edges", "trial", "platform", "vendored", "data", "record",
                    ]
                    .contains(&e)
                }) && row.reason.as_deref().is_some_and(|r| !r.trim().is_empty());
                if !(fresh && row.exception.is_none() && row.reason.is_none()
                    || exception && !any_fresh)
                {
                    failures.push(format!("{path}: expected exception and reason, or check, seeded, interface and ceiling; write exactly one form"));
                }
            }
            let mut required: BTreeSet<String> = self
                .files
                .iter()
                .filter_map(|f| f.split_once('/').map(|(top, _)| top.to_string()))
                .collect();
            let (copies, malformed) = copied::read_copies(&self.root);
            failures.extend(
                malformed
                    .into_iter()
                    .map(|m| format!("{}: {}; repair the copy record", m.file, m.message)),
            );
            required.extend(
                copies
                    .into_iter()
                    .map(|c| c.path.trim_end_matches('/').to_string())
                    .filter(|p| self.root.join(p).is_dir()),
            );
            for path in required {
                if self.owner(&path).is_none() {
                    failures.push(format!("{path}: expected a covering row; write [[piece]] with path = {path:?} and its fresh fields or exception and reason"));
                }
            }
            failures
        }

        fn ceilings(&self) -> Vec<String> {
            let mut failures = self.problems.clone();
            let mut counts = BTreeMap::<_, usize>::new();
            for file in self.files.iter().filter(|file| is_counted(file)) {
                let Some(row) = self
                    .owner(file)
                    .filter(|row| row.exception.is_none() && row.ceiling.is_some())
                else {
                    continue;
                };
                match std::fs::read_to_string(self.root.join(file)) {
                    Ok(text) => {
                        *counts.entry(row.path.as_str()).or_default() += source_lines(file, &text);
                    }
                    Err(e) => failures.push(format!(
                        "{}: cannot count {file}: {e}; restore a readable tracked source",
                        row.path
                    )),
                }
            }
            for row in self.rows.iter().filter(|r| r.exception.is_none()) {
                let Some(ceiling) = row.ceiling else { continue };
                let lines = counts.get(row.path.as_str()).copied().unwrap_or_default();
                println!("{}: {lines} / {ceiling} source lines", row.path);
                if lines > ceiling {
                    failures.push(format!(
                        "{}: {lines} source lines exceed ceiling {ceiling}. Remove the excess ({}) or consult {SOURCE_REVIEW} before requesting a raise.",
                        row.path,
                        lines - ceiling
                    ));
                }
            }
            failures
        }

        fn checks(&self) -> Vec<String> {
            let mut failures = self.problems.clone();
            let workspace = Workspace::read(&self.root).expect("write the workspace members");
            for row in self.rows.iter().filter(|r| r.exception.is_none()) {
                for (key, command) in [("check", &row.check), ("seeded", &row.seeded)] {
                    match command.as_deref() {
                        None | Some("") => failures.push(format!("{}: {key} is empty; write a command naming an acceptance test or seeded refusal", row.path)),
                        Some(command) => if let Err(e) = workspace.resolve_piece(command) {
                            failures.push(format!("{}: {key} = {command:?}: {e}; write a command selecting an existing test or binary", row.path));
                        }
                    }
                }
                if let Some(p) = &row.interim {
                    if !covers(&row.path, p)
                        || p.split('/').any(|s| s.is_empty() || s == "." || s == "..")
                        || !self.root.join(p).is_dir()
                        || !self.files.iter().any(|f| f.starts_with(&format!("{p}/")))
                    {
                        failures.push(format!("{}: interim must name a directory with tracked files under its path; write interim = <directory under {}> or remove interim", row.path, row.path));
                    }
                }
                if row
                    .interface
                    .as_deref()
                    .is_none_or(|p| p.is_empty() || !self.files.iter().any(|f| covers(p, f)))
                {
                    failures.push(format!("{}: interface must name a tracked file or directory; write interface = <boundary path>", row.path));
                }
            }
            failures
        }
    }

    struct Invented(PathBuf);
    impl Invented {
        fn write(&self, file: &str, text: &str) {
            let path = self.0.join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
            git(&self.0, &["add", "--", file]);
        }
        fn table(&self, text: &str) {
            self.write("pieces.toml", text);
        }
        fn read(&self) -> Tree {
            Tree::read(&self.0)
        }
    }
    impl Drop for Invented {
        fn drop(&mut self) {
            std::fs::remove_dir_all(&self.0).unwrap();
        }
    }
    fn invented(name: &str) -> Invented {
        let root = std::env::temp_dir().join(format!("exact-pieces-{name}-{}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        git(&root, &["init", "-q"]);
        let tree = Invented(root);
        tree.write("Cargo.toml", "[workspace]\nmembers = ['p']\n");
        tree.write("p/Cargo.toml", "[package]\nname = 'p'\nversion = '0.1.0'\n");
        tree.write("p/src/lib.rs", "#[test]\nfn acceptance() {}\n");
        tree.write("p/deep/data", "");
        tree
    }
    fn fresh(ceiling: usize) -> String {
        format!(
            "[[piece]]\npath = 'p'\ncheck = 'cargo test -p p'\nseeded = 'cargo test -p p acceptance'\ninterface = 'p/src/lib.rs'\nceiling = {ceiling}\n"
        )
    }
}
