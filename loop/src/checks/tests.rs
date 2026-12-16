use super::check_fixture as check;
use super::*;
use crate::tests::Repo;

mod apple_trace;
mod conflicts;
mod file_cache;
mod format;
mod hourly_timings;

fn options(repo: &Repo) -> CheckOptions {
    CheckOptions { root: repo.directory.path().into(), range: None, deny: None }
}

#[test]
fn cap_privacy_external_list_and_vendor_exemption() {
    let repo = Repo::new();
    repo.write("leaf/src/long.rs", &"// line\n".repeat(1501));
    let address = ["sample", "fixture.org"].join("@");
    let home = ["/", "Users", "/fixture/file"].concat();
    repo.write("leaf/readme.txt", &format!("{address}\n{home}\n"));
    repo.write("vendor/unit/source.rs", &format!("// Copyright {address}\n// {address}\n"));
    repo.write("loop/tables/revision.toml", "generator = []\n[[vendor]]\npath = \"vendor/unit\"\n");
    let deny = repo.cache.path().join("deny.txt");
    fs::write(&deny, "# fixture\nfixture-category\tFORBIDDEN_TOKEN\n").unwrap();
    repo.write("leaf/fixture.txt", "forbidden_token\n");
    let mut opts = options(&repo);
    opts.deny = Some(deny);
    let result = check(&opts).unwrap();
    assert!(!result.passed);
    assert_eq!(result.by_category["source-cap"], 1);
    assert_eq!(result.by_category["email"], 2);
    assert_eq!(result.by_category["home-path"], 1);
    assert_eq!(result.by_category["fixture-category"], 1);
    assert!(result.unchecked.is_empty());
    assert!(result.findings.iter().any(|f| f.file == "leaf/src/long.rs" && f.line == 1501));
}

#[test]
fn missing_list_is_explicit_and_invalid_pattern_is_not_echoed() {
    let repo = Repo::new();
    let mut opts = options(&repo);
    assert_eq!(check(&opts).unwrap().unchecked.len(), 4);
    let path = repo.cache.path().join("deny.txt");
    fs::write(&path, "fixture-category\t(secret[\n").unwrap();
    opts.deny = Some(path);
    let error = check(&opts).unwrap_err();
    assert!(error.contains("line 1"));
    assert!(!error.contains("secret"));
}

#[test]
fn commit_trailers_exempt_authorship_only_in_the_final_block() {
    let repo = Repo::new();
    let base = crate::test_environment::command("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(repo.directory.path())
        .output()
        .unwrap();
    let address = ["fixture", "fixture.org"].join("@");
    repo.write("leaf/new.txt", "ok\n");
    repo.command(&["git", "add", "."]);
    repo.command(&[
        "git",
        "-c",
        "commit.gpgsign=false",
        "commit",
        "-qm",
        &format!("Contact {address}.\n\nCo-authored-by: Fixture <{address}>"),
    ]);
    let mut opts = options(&repo);
    opts.range = Some(format!("{}..HEAD", String::from_utf8_lossy(&base.stdout).trim()));
    let result = check(&opts).unwrap();
    assert_eq!(result.by_category["email"], 1);
    assert!(result.findings[0].file.starts_with("commits/"));
    assert!(result.findings[0].command.contains(opts.range.as_ref().unwrap()));
    assert!(result.findings[0].command.contains("--deny"));
}

#[test]
fn generator_compares_committed_bytes_and_preserves_checkout() {
    let repo = Repo::new();
    repo.write("generated.txt", "old\n");
    repo.write("loop/tables/revision.toml", "[[generator]]\nname = \"fixture\"\ncommand = [\"sh\", \"-c\", \"printf 'new\\n' > generated.txt\"]\noutputs = [\"generated.txt\"]\n");
    repo.commit();
    let result = check(&options(&repo)).unwrap();
    assert_eq!(result.by_category["generator-drift"], 1);
    assert_eq!(fs::read_to_string(repo.directory.path().join("generated.txt")).unwrap(), "old\n");
    repo.write("generated.txt", "new\n");
    repo.commit();
    assert!(check(&options(&repo)).unwrap().passed);
}

#[test]
fn generator_compares_working_tree_snapshot_across_uncommitted_changes() {
    let repo = Repo::new();
    repo.write("table.txt", "v1\n");
    repo.write("generated.txt", "v1\n");
    repo.write(
        "loop/tables/revision.toml",
        "[[generator]]\nname = \"fixture\"\ncommand = [\"cp\", \"table.txt\", \"generated.txt\"]\noutputs = [\"generated.txt\"]\n",
    );
    repo.commit();
    assert!(check(&options(&repo)).unwrap().passed);

    // 1. Hand-edited uncommitted output must fail with generator-drift.
    repo.write("generated.txt", "hand-edited\n");
    let drifted = check(&options(&repo)).unwrap();
    assert!(
        !drifted.passed && drifted.by_category.get("generator-drift") == Some(&1),
        "{drifted:?}"
    );

    // 2. Uncommitted updated input table + matching regenerated output must pass.
    repo.write("table.txt", "v2\n");
    repo.write("generated.txt", "v2\n");
    let updated = check(&options(&repo)).unwrap();
    assert!(updated.passed, "{updated:?}");

    // 3. Newly added uncommitted output (not in HEAD) passes when matching and drifts when absent.
    repo.write(
        "loop/tables/revision.toml",
        "[[generator]]\nname = \"fixture\"\ncommand = [\"sh\", \"-c\", \"cp table.txt generated.txt && cp table.txt generated2.txt\"]\noutputs = [\"generated.txt\", \"generated2.txt\"]\n",
    );
    let missing = check(&options(&repo)).unwrap();
    assert!(
        !missing.passed && missing.by_category.get("generator-drift") == Some(&1),
        "{missing:?}"
    );
    repo.write("generated2.txt", "v2\n");
    let added = check(&options(&repo)).unwrap();
    assert!(added.passed, "{added:?}");
}

#[test]
fn builtins_report_categories_without_matched_text() {
    let patterns = Patterns::load(None).unwrap();
    let text = [
        ["https://unit", ".internal/path"].concat(),
        ["issue ", "42"].concat(),
        ["(Fixture", ", 2026-01-01)"].concat(),
    ]
    .join("\n");
    let mut report = CheckReport::default();
    patterns.scan("fixture", &text, false, false, &mut report);
    assert_eq!(report.findings.len(), 3, "{report:?}");
    assert!(!serde_json::to_string(&report).unwrap().contains("Fixture"));
}

#[test]
fn color_literals_are_not_issue_references() {
    let patterns = Patterns::load(None).unwrap();
    let mut report = CheckReport::default();
    patterns.scan(
        "style.css",
        &format!("color: #{}; background: #{};", 123, 112233),
        false,
        false,
        &mut report,
    );
    assert!(report.findings.is_empty(), "{report:?}");
}

#[test]
fn cached_revision_checks_invalidate_when_external_rules_change() {
    let repo = Repo::new();
    repo.write("leaf/input.txt", "fixture_word\n");
    let path = repo.cache.path().join("deny.txt");
    fs::write(&path, "# fixture rules\n").unwrap();
    let mut opts = options(&repo);
    opts.deny = Some(path.clone());
    let inputs = inputs::inventory(&repo.directory.path().canonicalize().unwrap(), None).unwrap();
    let first =
        check_inputs(&opts, &inputs, Some(repo.cache.path()), None, &crate::work::Work::default())
            .unwrap();
    assert!(first.passed && !first.reused);
    assert!(
        check_inputs(&opts, &inputs, Some(repo.cache.path()), None, &crate::work::Work::default())
            .unwrap()
            .reused
    );
    fs::write(path, "fixture-category\tfixture_word\n").unwrap();
    let changed =
        check_inputs(&opts, &inputs, Some(repo.cache.path()), None, &crate::work::Work::default())
            .unwrap();
    assert!(!changed.passed && !changed.reused);
    assert_eq!(changed.by_category["fixture-category"], 1);
}

#[test]
fn nul_cannot_hide_text_and_binary_skips_are_counted() {
    let repo = Repo::new();
    let address = ["sample", "fixture.org"].join("@");
    repo.write("leaf/src/nul.rs", &format!("\0// {address}"));
    repo.write("leaf/nul.md", &format!("\0{address}"));
    repo.write("leaf/unknown", &format!("\0{address}"));
    repo.write("leaf/image.png", &format!("\0{address}"));
    let report = check(&options(&repo)).unwrap();
    assert_eq!(report.by_category["email"], 3);
    assert_eq!(report.by_category["unrecognized-nul"], 1);
    assert_eq!(report.binary_unchecked["leaf"], 1);
}

#[test]
fn legal_lines_only_exempt_person_and_email_on_legal_paths() {
    let patterns = Patterns::load(None).unwrap();
    let address = ["sample", "fixture.org"].join("@");
    let home = ["/", "Users", "/fixture/"].concat();
    let mut report = CheckReport::default();
    patterns.scan("vendor/unit/file", &format!("// Copyright {address} {home}\nlet license = \"{address}\";\n// Licensed under {address}"), false, true, &mut report);
    assert_eq!(report.by_category["email"], 1);
    assert_eq!(report.by_category["home-path"], 1);
    patterns.scan("leaf/file", &format!("// Copyright {address}"), false, false, &mut report);
    assert_eq!(report.by_category["email"], 2);
}

#[test]
fn bare_issue_contexts_and_css_colors_are_distinct() {
    let patterns = Patterns::load(None).unwrap();
    for prefix in ["fixes", "closes", "resolves", "see", "refs"] {
        let mut report = CheckReport::default();
        patterns.scan("fixture", &format!("{prefix} #{}", 123), false, false, &mut report);
        assert_eq!(report.by_category["issue-reference"], 1);
    }
    let mut report = CheckReport::default();
    patterns.scan("fixture", &format!("change (#{})", 123), false, false, &mut report);
    assert_eq!(report.by_category["issue-reference"], 1);
    for color in [
        format!("#{};", 123),
        format!("color: #{}", 123),
        format!("'#{}'", 123),
        format!("\"#{}\"", 1234),
        format!("'#{}'", 123456),
        format!("'#{}'", 12345678),
    ] {
        let mut report = CheckReport::default();
        patterns.scan("fixture", &format!("see {color}"), false, false, &mut report);
        assert!(report.findings.is_empty(), "{report:?}");
    }
}

#[test]
fn one_file_edit_reuses_other_file_checks() {
    let repo = Repo::new();
    let opts = options(&repo);
    let inventory =
        || inputs::inventory(&repo.directory.path().canonicalize().unwrap(), None).unwrap();
    let first = check_inputs(
        &opts,
        &inventory(),
        Some(repo.cache.path()),
        None,
        &crate::work::Work::default(),
    )
    .unwrap();
    assert_eq!(first.files_reused, 0);
    repo.write("leaf/src/lib.rs", "// changed\n");
    let second = check_inputs(
        &opts,
        &inventory(),
        Some(repo.cache.path()),
        None,
        &crate::work::Work::default(),
    )
    .unwrap();
    assert_eq!(second.files_reused + 1, second.files_checked);
}

#[test]
fn home_paths_start_tokens_and_preserve_case() {
    let patterns = Patterns::load(None).unwrap();
    let prefix = ["/", "Users", "/fixture/"].concat();
    let lower = ["/", "home", "/fixture/"].concat();
    let file_mac = ["file://", "/", "Users", "/fixture/src"].concat();
    let file_linux = ["file://", "/", "home", "/fixture/src"].concat();
    let text = format!("{prefix}src\n\"{lower}src\"\n{file_mac}\n{file_linux}\nhttps://api.test{prefix}src\nhttps://api.test/?path={prefix}src\n//api.test/?path={prefix}src\n/api/users/login\n~/.cache/unit\n~fixture/src\n/users/fixture/src\n/HOME/fixture/src");
    let mut report = CheckReport::default();
    patterns.scan("fixture", &text, false, false, &mut report);
    assert_eq!(report.by_category["home-path"], 6, "{report:?}");
}

#[test]
fn email_excludes_url_authorities_and_reserved_domains() {
    let patterns = Patterns::load(None).unwrap();
    let mut report = CheckReport::default();
    let address = ["sample", "fixture.org"].join("@");
    let comment_email = format!("//{address}");
    let doc_comment_email = format!("///{address}");
    let mut lines = vec![
        address,
        comment_email,
        doc_comment_email,
        "https://user:pw@api.example.com".into(),
        "https://api.example.com@evil.com".into(),
        "//user:pw@api.fixture.org/path".into(),
    ];
    for domain in [
        "example.com",
        "sub.example.org",
        "example.net",
        "unit.test",
        "test",
        "unit.example",
        "unit.invalid",
        "unit.localhost",
    ] {
        lines.push(["sample", domain].join("@"));
    }
    patterns.scan("fixture", &lines.join("\n"), false, false, &mut report);
    assert_eq!(report.by_category["email"], 3, "{report:?}");
}

#[test]
fn builtin_hosts_and_external_rules_keep_attribution_context() {
    let repo = Repo::new();
    repo.write("leaf/fixture.txt", &[
        "cli.internal\nhttps://127.0.0.1\nhttp://192.168.1.1\nhttp://unit.local\nlocalhost\n",
        "Editor's Draft, 2026-02-23\nChrome answers (headless Chrome, 2026-09-27)\nchosen file's path (2026-11-04)\n",
        &["Decision: ", "2026-01-01\n"].concat(), &['(', 'F', 'i', 'x', 't', 'u', 'r', 'e'].iter().collect::<String>(), ", 2026-01-01)\n",
    ].concat());
    let mut opts = options(&repo);
    let deny = repo.cache.path().join("deny.txt");
    fs::write(&deny, "internal-host\tunit[.]local\n").unwrap();
    opts.deny = Some(deny);
    let report = check(&opts).unwrap();
    assert_eq!(report.by_category["attribution"], 2, "{report:?}");
    assert_eq!(report.by_category["internal-host"], 4, "{report:?}");
}

#[test]
fn final_authorship_trailer_is_exempt_from_external_categories() {
    let repo = Repo::new();
    let deny = repo.cache.path().join("deny.txt");
    fs::write(&deny, "people\tAUTHORED_FIXTURE\n").unwrap();
    let patterns = Patterns::load(Some(&deny)).unwrap();
    let address = ["sample", "fixture.org"].join("@");
    let mut report = CheckReport::default();
    patterns.scan("commit", &format!("A change holds.\n\nCo-Authored-By: AUTHORED_FIXTURE <{address}>\nSigned-off-by: fixture"), true, false, &mut report);
    assert!(report.findings.is_empty(), "{report:?}");
    patterns.scan(
        "commit",
        "Co-Authored-By: AUTHORED_FIXTURE\n\nThis is body text.",
        true,
        false,
        &mut report,
    );
    assert_eq!(report.by_category["people"], 1);
}

#[test]
fn seeded_public_label_is_scoped_to_its_file_and_external_category() {
    let repo = Repo::new();
    let mut opts = options(&repo);
    repo.write("leaf/menu.txt", "Open Editor\n");
    repo.write(
        "loop/tables/privacy-exemptions.toml",
        r#"[[exemption]]
path = "leaf/menu.txt"
category = "fixture"
line_pattern = '^Open [Ee]ditor$'
reason = "Public command label."
"#,
    );
    let local = check(&opts).unwrap();
    assert!(!local.unchecked.is_empty());
    assert!(local.passed, "{local:?}");

    let deny = repo.cache.path().join("deny.txt");
    fs::write(&deny, "fixture\t^Open Editor\\b\n").unwrap();
    opts.deny = Some(deny);
    let report = check(&opts).unwrap();
    assert!(report.passed && report.unchecked.is_empty(), "{report:?}");
    assert_eq!(report.exemptions[0].exempted_lines, 1);

    repo.write("leaf/menu.txt", "Open Editor with an attribution\n");
    repo.write("leaf/other.txt", "Open Editor\n");
    let report = check(&opts).unwrap();
    assert_eq!(report.by_category["fixture"], 2);
    assert_eq!(report.by_category["unused-exemption"], 1);
}

#[test]
fn exemptions_count_lines_and_refuse_stale_rows() {
    let repo = Repo::new();
    let address = ["sample", "fixture.org"].join("@");
    repo.write("leaf/fixture.txt", &format!("{address} {address}\n"));
    repo.write("loop/tables/privacy-exemptions.toml", "[[exemption]]\npath = \"leaf\"\ncategory = \"email\"\nline_pattern = \"sample\"\nreason = \"Synthetic parser fixture.\"\n");
    let report = check(&options(&repo)).unwrap();
    assert!(report.passed, "{report:?}");
    assert_eq!(report.exemptions[0].exempted_lines, 1);
    repo.write("leaf/fixture.txt", "removed\n");
    let report = check(&options(&repo)).unwrap();
    assert_eq!(report.by_category["unused-exemption"], 1);
    let stale = &report.findings[0];
    assert_eq!(stale.line, 1, "{report:?}");
    assert!(stale.fix.as_ref().unwrap().contains("row 1 matches no finding"));
}

#[test]
fn unowned_directory_names_its_missing_row_and_an_owned_directory_passes() {
    let repo = Repo::new();
    let mut rows =
        [".gitignore", "Cargo.toml", "Cargo.lock", "leaf", "app", "spare", "loop", "owners.toml"]
            .iter()
            .map(|path| format!("[[owner]]\npath = {path:?}\nowner = \"fixture\"\n"))
            .collect::<String>();
    repo.write("owners.toml", &rows);
    assert!(check(&options(&repo)).unwrap().passed);
    repo.write("new-directory/source.rs", "// source\n");
    let report = check(&options(&repo)).unwrap();
    assert_eq!(report.by_category["ownership-coverage"], 1);
    let fix = report.findings[0].fix.as_ref().unwrap();
    assert!(fix.contains("new-directory") && fix.contains("owners.toml"), "{fix}");
    rows.push_str("[[owner]]\npath = \"new-directory\"\nowner = \"fixture\"\n");
    repo.write("owners.toml", &rows);
    assert!(check(&options(&repo)).unwrap().passed);
}

#[test]
fn internal_hosts_and_private_addresses_are_builtin_findings() {
    let repo = Repo::new();
    let mut text = String::new();
    for suffix in ["internal", "corp", "lan", "local", "ts.net"] {
        text.push_str(&format!("unit.{suffix}\nhttps://unit.{suffix}:443/path\n"));
    }
    for address in
        [[10, 0, 0, 1], [10, 255, 255, 255], [172, 16, 0, 0], [172, 31, 255, 255], [192, 168, 1, 1]]
    {
        text.push_str(&format!(
            "http://{}.{}.{}.{}\n",
            address[0], address[1], address[2], address[3]
        ));
    }
    repo.write("leaf/hosts.txt", &text);
    let report = check(&options(&repo)).unwrap();
    assert_eq!(report.by_category.get("internal-host"), Some(&15), "{report:?}");
    repo.write("leaf/hosts.txt", "localhost\nunit.localhost\nhttp://127.0.0.1\nhttp://[::1]\n172.15.255.255\n172.32.0.0\n192.169.1.1\n110.0.0.1\n10.999.0.1\n192.168.0.999\n.env.local\nunit.internal.example\n");
    assert!(check(&options(&repo)).unwrap().passed);
}

#[test]
fn authorship_exempts_only_a_valid_identity_and_scans_other_trailers() {
    let repo = Repo::new();
    let deny = repo.cache.path().join("deny.txt");
    fs::write(&deny, "people\tAUTHORED_FIXTURE\n").unwrap();
    let patterns = Patterns::load(Some(&deny)).unwrap();
    let address = ["sample", "fixture.org"].join("@");
    for line in [
        format!("Co-Authored-By: AUTHORED_FIXTURE <{address}> {}", ["issue ", "42"].concat()),
        format!("Co-Authored-By: AUTHORED_FIXTURE <{address}>"),
        "Co-Authored-By: AUTHORED_FIXTURE".into(),
        format!("Signed-off-by: AUTHORED_FIXTURE <{address}>"),
    ] {
        let mut report = CheckReport::default();
        patterns.scan("commit", &format!("A change holds.\n\n{line}"), true, false, &mut report);
        if line.ends_with('>') && line.starts_with("Co-Authored-By:") {
            assert!(report.findings.is_empty(), "{report:?}");
        } else {
            assert!(!report.findings.is_empty(), "unchecked trailer: {line}");
            if line.contains("42") {
                assert_eq!(report.by_category.get("issue-reference"), Some(&1));
            } else {
                assert_eq!(report.by_category.get("people"), Some(&1));
            }
        }
    }
}

#[test]
fn privacy_exemptions_require_patterns_and_only_exempt_matching_lines() {
    let repo = Repo::new();
    let address = ["sample", "fixture.org"].join("@");
    repo.write("leaf/example.txt", &format!("allowed {address}\nother {address}\n"));
    let row =
        "[[exemption]]\npath = \"leaf\"\ncategory = \"email\"\nreason = \"Synthetic address.\"\n";
    repo.write("loop/tables/privacy-exemptions.toml", row);
    let options = CheckOptions { root: repo.directory.path().into(), range: None, deny: None };
    let error = check(&options).unwrap_err();
    assert!(error.contains("line_pattern"), "{error}");
    repo.write(
        "loop/tables/privacy-exemptions.toml",
        &format!("{row}line_pattern = \"^allowed \"\n"),
    );
    let report = check(&options).unwrap();
    assert_eq!(report.exemptions[0].exempted_lines, 1);
    assert_eq!(report.by_category["email"], 1);
}

#[test]
fn tracked_target_files_and_home_directory_roots_are_checked() {
    let repo = Repo::new();
    let homes =
        [["~", "/"].concat(), ["/", "Users/fixture"].concat(), ["/", "home/fixture"].concat()];
    repo.write("target/tracked.txt", &homes.join("\n"));
    repo.command(&["git", "add", "-f", "target/tracked.txt"]);
    let report = check(&options(&repo)).unwrap();
    assert_eq!(report.by_category.get("home-path"), Some(&3), "{report:?}");
    assert!(report.findings.iter().all(|f| f.file == "target/tracked.txt"));
}

#[test]
fn repository_discovery_counts_owner_and_cargo_input_probes() {
    let fixture = tempfile::tempdir().unwrap();
    crate::test_environment::isolate_cargo(fixture.path());
    let cargo = crate::test_environment::cargo_home(fixture.path());
    let rustup = cargo.join("rustup");
    let tools = [("CARGO_HOME", cargo.as_path()), ("RUSTUP_HOME", rustup.as_path())];
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let units = Units::load(root, None).unwrap();
    let snapshots = inputs::inventory(root, None).unwrap();
    let cargo_inputs = units.work.counts().cargo_input_probes;
    let before = units.work.counts().path_checks;
    let start = Instant::now();
    declared::undeclared(&units, &snapshots, None).unwrap();
    let declared_probes = units.work.counts().path_checks - before;
    let declared_wall = start.elapsed();
    let revision =
        |name| capture(root, &["git", "rev-parse", name], &[], None).unwrap().trim().to_owned();
    let before = units.work.counts().path_checks;
    let start = Instant::now();
    super::format::refusals(
        root,
        (&revision("main^{tree}"), &revision("HEAD^{tree}")),
        &units,
        &snapshots,
        None,
        &crate::work::Work::default(),
        &tools,
    )
    .unwrap();
    let format_probes = units.work.counts().path_checks - before;
    let format_wall = start.elapsed();
    let before = units.work.counts();
    let start = Instant::now();
    let (budget, failures) = units.budget_report();
    let after = units.work.counts();
    let sweep = after.steps - before.steps + after.path_checks - before.path_checks;
    println!(
        "discovery: packages={} cases={} sweep={sweep} ({:?}), declared owner={declared_probes} ({declared_wall:?}), cargo input={cargo_inputs}, format owner={format_probes} ({format_wall:?})",
        units.packages.len(),
        budget.count,
        start.elapsed()
    );
    assert!(failures.is_empty(), "{failures:?}");
}

#[test]
fn seeded_new_package_substitute_in_runtime_is_refused() {
    let repo = Repo::new();
    repo.write("packages/geolocation/src/lib.rs", "const PKG: &str = \"@exact/geolocation\";\n");
    repo.write("apps/demo/app.contract", "use read from \"@exact/geolocation\"\n");
    let clean = check(&options(&repo)).unwrap();
    assert!(
        !clean.by_category.contains_key("package-substitute"),
        "packages and apps must pass: {clean:?}"
    );

    repo.write("engine/src/door.rs", "const BAD: &str = \"@exact/geolocation\";\n");
    repo.write("apple/src/host.swift", "final class AgentStore {}\n");
    repo.write("session/src/new_sub.rs", "const BAD: &str = \"@exact/recording\";\n");
    repo.write("host/src/calendar.rs", "struct AgentCalendar;\n");
    let seeded = check(&options(&repo)).unwrap();
    assert!(!seeded.passed);
    assert_eq!(seeded.by_category.get("package-substitute"), Some(&4), "{seeded:?}");
    for expected in [
        "engine/src/door.rs",
        "apple/src/host.swift",
        "session/src/new_sub.rs",
        "host/src/calendar.rs",
    ] {
        assert!(
            seeded
                .findings
                .iter()
                .any(|f| f.file == expected && f.category == "package-substitute"),
            "missing package-substitute finding for {expected}: {:?}",
            seeded.findings
        );
    }
}
