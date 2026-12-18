use crate::units::{Unit, Units};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Exception {
    reason: String,
    hits: Vec<String>,
    #[serde(default)]
    shared: bool,
}

const MAX_EXCEPTION_HITS: usize = 44;

struct Source {
    hits: Vec<String>,
    imports: Vec<String>,
}

fn pattern() -> regex::Regex {
    regex::Regex::new(r#"(?x)
        \btarget/(?:[^"'`\s/]+/)*(?:debug|release)/[^"'\s`]+
        | \btarget/(?:\$\{?[\w.]+\}?|\{[^{}\n]*\})/[^"'\s`]+
        | ["'`](?:debug|release)/(?:examples/)?[\w.\-]+
        | \b(?:resolve|join)\([^;\n]*?["'](?:debug|release)["']\s*,\s*["'][\w.\-]+
        | \.join\(\s*["'](?:debug|release)["']\s*\)\s*\.join\(\s*["'][\w.\-]+["']\s*\)
        | \[[^\[\];]*["'](?:target|debug|release)["'][^\[\];]*\]\s*\.join\(\s*["']/["']\s*\)
        | ["'`](?:target/?|[^"'`\n]*/target/?)["'`]\s*\+\s*(?:["'`]/*(?:debug|release)/?|\w+\s*\+\s*["'`]/)
        | \b(?:resolve|join)\([^;\n]*?,\s*`\$\{[^{}\n]*[Pp][Rr][Oo][Ff][Ii][Ll][Ee][^{}\n]*\}/[^"'\s`]+
    "#).unwrap()
}

fn writes_fixture_paths(code: &str) -> bool {
    let creation = regex::Regex::new(concat!(
        r"(?m)\A[ \t]*for \(const (?P<item>\w+) of \[(?:'[^'\\\n]*'(?:, )?)+\]\) \{\n",
        r"[ \t]*mkdirSync\(dirname\((?P<dir>join\(\w+, (?P<arg>\w+)\))\), \{ recursive: true \}\);\n",
        r"[ \t]*writeFileSync\((?P<file>join\(\w+, \w+\)), '(?:[^'\\\n]|\\[^\n])*'\);\n",
        r"[ \t]*\}[ \t]*$",
    ))
    .unwrap();
    creation.captures(code).is_some_and(|matched| {
        matched["item"] == matched["arg"] && matched["dir"] == matched["file"]
    })
}

fn compares_command_text(line: &str) -> bool {
    static ASSERTION: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    ASSERTION
        .get_or_init(|| {
            regex::Regex::new(r"^expect\(\w+(?:\[\d+\])?\)\.(?:toBe|toContain)\('[^'\\]+'\);$")
                .unwrap()
        })
        .is_match(line.trim())
}

fn fixed(source: &str, pattern: &regex::Regex) -> Vec<String> {
    let code = source
        .lines()
        .filter(|l| !l.trim_start().starts_with("//") && !l.trim_start().starts_with("# "))
        .collect::<Vec<_>>()
        .join("\n");
    // A published web document sits in a directory named for its mode, and Cargo writes no
    // document there. A bare `release/name` string is a label unless its line builds or opens a path.
    const PATH_USES: [&str; 8] =
        ["join(", "resolve(", "target", "spawn", "exec", "Command", "open", "read"];
    pattern
        .find_iter(&code)
        .filter(|hit| {
            let text = hit.as_str();
            let line_start = code[..hit.start()].rfind('\n').map_or(0, |at| at + 1);
            let line_end = code[hit.end()..].find('\n').map_or(code.len(), |at| hit.end() + at);
            let line = &code[line_start..line_end];
            let bare = text.starts_with(['"', '\'', '`']);
            !text.ends_with(".html")
                && !compares_command_text(line)
                && (!bare || PATH_USES.iter().any(|u| line.contains(u)))
                && !(line.trim_start().starts_with("for (const ")
                    && writes_fixture_paths(&code[line_start..]))
        })
        .map(|hit| hit.as_str().into())
        .collect()
}

#[test]
fn a_published_document_and_a_mode_label_are_no_build_products() {
    let pattern = pattern();
    assert!(fixed("resolve(temp,'cold-region','release','index.html');", &pattern).is_empty());
    let product = format!("resolve(temp,'{}','tool');", "release");
    assert_eq!(fixed(&product, &pattern).len(), 1);
    let label = format!("expect(failures('{}/mobile_lab', moves)).toEqual([]);", "release");
    assert!(fixed(&label, &pattern).is_empty());
    let opened = format!("spawnSync('{}/tool');", "release");
    assert_eq!(fixed(&opened, &pattern).len(), 1);
}

#[test]
fn comparing_copied_command_text_does_not_run_it() {
    let path = format!("{}/debug/tool", "target");
    let pattern = pattern();
    for literal in [
        format!("expect(lines[2]).toBe('{path} help');"),
        format!("expect(copied).toContain('{path} help build');"),
    ] {
        assert!(fixed(&literal, &pattern).is_empty());
    }
    let run = format!("expect(spawnSync('{path}')).toBe('ok');");
    assert_eq!(fixed(&run, &pattern), [path]);
}

#[test]
fn writing_fixture_names_does_not_open_build_products() {
    let work = "app/target";
    let path = format!("{work}/debug/build.rs");
    let source = |operation| {
        format!(
            "for (const made of ['{path}', 'other/file']) {{\n\
             mkdirSync(dirname(join(fixture, made)), {{ recursive: true }});\n\
             {operation}\n}}"
        )
    };
    let pattern = pattern();
    let writes = source(r"writeFileSync(join(fixture, made), 'made\n');");
    assert!(fixed(&writes, &pattern).is_empty());

    let reads = source("readFileSync(join(fixture, made));");
    assert_eq!(fixed(&reads, &pattern), [path.trim_start_matches("app/")]);
}

fn inventory(root: &Path) -> Vec<String> {
    crate::process::capture(
        root,
        &["git", "ls-files", "-z", "--cached", "--others", "--exclude-standard"],
        &[],
        None,
    )
    .unwrap()
    .split('\0')
    .filter(|s| !s.is_empty())
    .map(str::to_string)
    .collect()
}

fn files(
    root: &Path,
    units: &Units,
    unit: &Unit,
    known: &BTreeMap<String, Source>,
) -> BTreeSet<String> {
    let words = shlex::split(&format!(
        "{} {} {} {}",
        unit.prepare.as_deref().unwrap_or(""),
        unit.build_prepare.as_deref().unwrap_or(""),
        unit.tool_build.as_deref().unwrap_or(""),
        unit.check
    ))
    .unwrap_or_default();
    let refs: Vec<_> = words.iter().map(String::as_str).collect();
    let selected = crate::hourly::artifacts::option_values(&refs, "--package", "-p");
    let tests = crate::hourly::artifacts::option_values(&refs, "--test", "--test");
    let library = refs.contains(&"--lib") || refs.contains(&"--doc");
    let workspace = refs.contains(&"--workspace");
    let mut result = BTreeSet::new();
    for (name, package) in &units.packages {
        if !selected.contains(&name.as_str()) && !(workspace && package.member) {
            continue;
        }
        for section in ["src", "tests"] {
            if section == "tests" && library && tests.is_empty() {
                continue;
            }
            let prefix = format!("{}/{section}/", package.directory);
            for (file, _) in
                known.range(prefix.clone()..).take_while(|(file, _)| file.starts_with(&prefix))
            {
                let relative = file.strip_prefix(&prefix).unwrap();
                if section == "src"
                    || tests.is_empty()
                    || tests.iter().any(|test| {
                        relative == format!("{test}.rs")
                            || relative.starts_with(&format!("{test}/"))
                    })
                {
                    result.insert(file.clone());
                }
            }
        }
    }
    let mut cwd = PathBuf::new();
    for pair in words.windows(2) {
        if pair[0] == "cd" {
            cwd = PathBuf::from(&pair[1]);
        }
    }
    for word in &words {
        let path = cwd.join(word);
        let path: PathBuf = path.components().collect();
        let file = path.to_string_lossy();
        if known.contains_key(file.as_ref()) {
            result.insert(file.into_owned());
        }
    }
    let mut pending: Vec<_> = result.iter().cloned().collect();
    while let Some(file) = pending.pop() {
        for import in &known[&file].imports {
            let path = root.join(&file).parent().unwrap().join(import);
            if let Ok(path) = path.canonicalize() {
                if let Ok(path) = path.strip_prefix(root) {
                    let name = path.to_string_lossy().into_owned();
                    if known.contains_key(&name) && result.insert(name.clone()) {
                        pending.push(name);
                    }
                }
            }
        }
    }
    result
}

#[test]
fn fixed_tool_audit_accepts_cargo_artifact_paths() {
    assert!(fixed(r#"Command::new(env!("CARGO_BIN_EXE_tool"));"#, &pattern()).is_empty());
}

#[test]
#[ignore = "the hourly whole-table policy shares its discovery with this audit"]
fn unit_commands_open_only_declared_tool_paths() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    audit(root, &Units::load(root, None).unwrap());
}

fn excess_hits(actual: &[String], allowed: &[String]) -> Vec<String> {
    let mut remaining = allowed.to_vec();
    actual
        .iter()
        .filter(|hit| match remaining.iter().position(|known| known == *hit) {
            Some(index) => {
                remaining.swap_remove(index);
                false
            }
            None => true,
        })
        .cloned()
        .collect()
}

pub(crate) fn audit(root: &Path, units: &Units) {
    let start = std::time::Instant::now();
    let root = root.canonicalize().unwrap();
    let all = inventory(&root);
    let exception_path = "loop/tables/tool-path-exceptions.toml";
    let exceptions: BTreeMap<String, Exception> =
        toml::from_str(&std::fs::read_to_string(root.join(exception_path)).unwrap()).unwrap();
    let pattern = pattern();
    let imports =
        regex::Regex::new(r#"(?:from\s*|import\s*|require\(|path\s*=\s*)["']([^"']+)["']"#)
            .unwrap();
    let mut files_read = 0;
    let mut bytes_read = 0;
    let mut findings = Vec::new();
    let mut known = BTreeMap::new();
    for file in &all {
        let path = root.join(file);
        // `js/bench` holds the reading commands of a workspace the root neither gates
        // nor runs hourly (LLP 1207 D3); they name that workspace's own products.
        if file.starts_with("vendor/")
            || file.starts_with("js/bench/")
            || path.extension().is_some_and(|ext| {
                !["rs", "mjs", "js", "py", "sh"].iter().any(|candidate| ext == *candidate)
            })
        {
            continue;
        }
        let bytes = match std::fs::read(&path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => {
                findings.push(format!("{file}: {e}"));
                continue;
            }
        };
        files_read += 1;
        bytes_read += bytes.len();
        if path.extension().is_none() && !bytes.starts_with(b"#!") {
            continue;
        }
        let Ok(source) = std::str::from_utf8(&bytes) else {
            findings.push(format!("{file}: expected UTF-8 source"));
            continue;
        };
        known.insert(
            file.clone(),
            Source {
                hits: fixed(source, &pattern),
                imports: imports
                    .captures_iter(source)
                    .map(|capture| capture[1].to_string())
                    .filter(|import| import.starts_with('.') || file.ends_with(".rs"))
                    .collect(),
            },
        );
    }
    for (file, source) in &known {
        let allowed = exceptions.get(file).map_or(&[][..], |exception| exception.hits.as_slice());
        for hit in excess_hits(&source.hits, allowed) {
            findings.push(format!("{file}: unlisted fixed lookup {hit:?}"));
        }
    }
    for (file, exception) in &exceptions {
        let actual = known.get(file).map_or(&[][..], |source| source.hits.as_slice());
        for hit in excess_hits(&exception.hits, actual) {
            findings.push(format!("{file}: remove stale exception for {hit:?}"));
        }
        if exception.reason.trim().is_empty() || exception.hits.is_empty() {
            findings.push(format!("{file}: an exception must name its occurrences and reason"));
        }
    }
    for unit in units.units.iter().filter(|u| !u.exclusive.iter().any(|r| r == "build-directory")) {
        for file in files(&root, units, unit, &known) {
            if !known[&file].hits.is_empty() && exceptions.get(&file).is_none_or(|ex| ex.shared) {
                findings
                    .push(format!("{}: {file} needs shared build-directory ownership", unit.check));
            }
        }
    }
    if let Ok(before) = crate::process::capture(
        &root,
        &["git", "show", &format!("main:{exception_path}")],
        &[],
        None,
    ) {
        let before: BTreeMap<String, Exception> = toml::from_str(&before).unwrap();
        for (file, exception) in &exceptions {
            let allowed = before.get(file).map_or(&[][..], |ex| ex.hits.as_slice());
            for hit in excess_hits(&exception.hits, allowed) {
                findings.push(format!("{file}: exceptions may only shrink; added {hit:?}"));
            }
        }
    }
    let count: usize = exceptions.values().map(|ex| ex.hits.len()).sum();
    if count > MAX_EXCEPTION_HITS {
        findings.push(format!("tool-path exceptions grew to {count} occurrences"));
    }
    println!(
        "FIXED_TOOL_AUDIT inventory={} reads={files_read} bytes={bytes_read} sources={} exceptions={count} elapsed_us={}",
        all.len(), known.len(), start.elapsed().as_micros()
    );
    assert!(findings.is_empty(), "\n{}", findings.join("\n"));
}

#[test]
fn fixed_lookup_in_another_package_selects_the_hourly_audit() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let real_units = Units::load(root, None).unwrap();
    let policy = real_units
        .units
        .iter()
        .find(|u| {
            u.gate() && u.check == "cargo test -p exact-loop --lib units::table_checks::blocking_"
        })
        .unwrap();
    let auditor = real_units
        .units
        .iter()
        .find(|u| {
            !u.gate()
                && u.check
                    == concat!(
                        "cargo test -p exact-loop --lib units::table_checks ",
                        "-- --skip units::table_checks::blocking_"
                    )
        })
        .unwrap();
    let repo = crate::tests::Repo::new();
    let root = repo.directory.path();
    repo.write("copied/fixture.toml", "");
    repo.write_units(&format!(
        "---\ncheck = 'true # policy'\ngate = true\nbudget_ms = 100\npaths = {:?}\n\n\
             ---\ncheck = 'true # audit'\ngate = false\npaths = {:?}\n\n\
             ---\ncheck = 'true # spare'\ngate = false\npackage = 'spare'\n",
        policy.paths, auditor.paths
    ));
    repo.commit();
    let units = Units::load(root, None).unwrap();
    let key = || {
        let (tree, index) = crate::gate::tree_id(root, None).unwrap();
        let inputs = crate::receipt::Inputs::load_with(
            root,
            (&tree, &index),
            &BTreeSet::new(),
            &Default::default(),
            std::time::Instant::now() + std::time::Duration::from_secs(10),
            "main",
            &crate::work::Work::default(),
        )
        .unwrap();
        inputs.key(&units, &units.units[0], "true # policy", "fixture", &|_| false).unwrap()
    };
    let before = key();
    let path = "spare/src/lookup.rs";
    repo.write(path, r#"let _ = root.join("target/debug/tool");"#);
    let selection = units.select(&[path.into()].into(), |_| false, false, None);
    let after = key();
    assert_ne!(before, after, "the table policy reads source edits");
    assert!(selection.gate.contains(&0), "{:?}", selection.gate);
    assert!(
        selection.hourly.iter().any(|(index, _)| *index == 1),
        "a new fixed lookup must select the hourly audit; hourly={:?}",
        selection.hourly
    );
}

#[test]
fn tool_path_audit_refuses_every_profile_seed_through_the_inventory() {
    let repo = crate::tests::Repo::new();
    let sources = [
        ("chain.rs", "root.join(\"target\")\n.join(\"release\")\n.join(\"x\");"),
        ("env.rs", "PathBuf::from(var_os(\"ROOT\").unwrap()).join(\"debug\").join(\"x\");"),
        ("format.rs", r#"format!("target/{}/x", profile);"#),
        ("array.mjs", r#"['target', profile, 'x'].join('/');"#),
        ("template.mjs", "resolve(root, `target/${profile}/x`);"),
        ("single.mjs", "root.join('target').join('release').join('x');"),
        ("concat.mjs", "spawnSync('target/' + profile + '/x');"),
        ("profile.sh", "#!/bin/sh\nexec target/$PROFILE/x"),
        ("driver", "#!/bin/sh\nexec target/$PROFILE/driver"),
    ];
    for (name, source) in sources {
        repo.write(&format!("spare/src/{name}"), source);
    }
    repo.write_units(
        r#"
---
check = "cargo test -p spare --lib"
gate = false
package = "spare"
"#,
    );
    repo.write("loop/tables/tool-path-exceptions.toml", "");
    let units = Units::load(repo.directory.path(), None).unwrap();
    let refused = std::panic::catch_unwind(|| audit(repo.directory.path(), &units));
    let report =
        refused.err().and_then(|error| error.downcast::<String>().ok()).unwrap_or_default();
    let absent: Vec<_> = sources
        .iter()
        .filter(|(name, _)| !report.contains(&format!("spare/src/{name}")))
        .map(|(name, _)| *name)
        .collect();
    assert!(absent.is_empty(), "audit missed {absent:?}; {report}");
}

#[test]
fn tool_path_audit_refuses_an_extra_lookup_in_an_excepted_file() {
    let repo = crate::tests::Repo::new();
    repo.write(
        "loop/tables/tool-path-exceptions.toml",
        r#"
["engine/carrier/src/build.rs"]
reason = "The fixture owns the first build directory."
hits = ["target/debug/owned"]
"#,
    );
    let file = "engine/carrier/src/build.rs";
    let source = r#"let owned = root.join("target/debug/owned");"#;
    repo.write(file, source);
    repo.commit();
    let units = Units::load(repo.directory.path(), None).unwrap();
    audit(repo.directory.path(), &units);
    repo.write(file, &format!("{source}\nlet extra = root.join(\"target/debug/extra\");"));
    let refused = std::panic::catch_unwind(|| audit(repo.directory.path(), &units));
    let report =
        refused.err().and_then(|error| error.downcast::<String>().ok()).unwrap_or_default();
    assert!(report.contains(r#"unlisted fixed lookup "target/debug/extra""#), "{report}");
}

#[test]
fn tool_path_audit_refuses_exception_growth_before_main_has_the_table() {
    let repo = crate::tests::Repo::new();
    let hit = "target/debug/owned";
    let hits = vec![hit; MAX_EXCEPTION_HITS + 1];
    repo.write(
        "engine/carrier/src/build.rs",
        &format!("let owned = root.join(\"{hit}\");\n").repeat(hits.len()),
    );
    repo.write(
        "loop/tables/tool-path-exceptions.toml",
        &format!(
            "[\"engine/carrier/src/build.rs\"]\nreason = \"A counted fixture.\"\nhits = {hits:?}\n"
        ),
    );
    let units = Units::load(repo.directory.path(), None).unwrap();
    let refused = std::panic::catch_unwind(|| audit(repo.directory.path(), &units));
    let report =
        refused.err().and_then(|error| error.downcast::<String>().ok()).unwrap_or_default();
    assert!(report.contains(&format!("exceptions grew to {} occurrences", hits.len())), "{report}");
}
