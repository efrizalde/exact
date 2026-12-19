use super::*;
use exact_android::entries_delta::EntryDeltaRow;
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
#[path = "../jvm/tools.rs"]
mod tools;
use tools::{cached_jar, cached_kotlin, Release};

#[derive(Clone)]
struct ParityCase {
    name: String,
    deltas: Vec<Vec<u8>>,
    expected_outgoing_visit: u64,
    expected_outgoing_node_id: u32,
    guard_byte: u8,
    expected_incoming: Vec<(u32, u64)>,
}

enum BackOutcome {
    Pop,
    Intercept,
    Disabled,
}

fn published_top_matches(entries: &[EntryDeltaRow], live: Option<u64>) -> bool {
    let mut marked = entries.iter().filter(|row| row.is_back_top);
    match live {
        None => marked.next().is_none(),
        Some(visit) => {
            marked
                .next()
                .is_some_and(|row| row.visit == visit && row.selected && !row.is_placeholder())
                && marked.next().is_none()
        }
    }
}

fn revealed_visit(
    entries: &[EntryDeltaRow],
    incoming: &[u32],
    live: Option<u64>,
) -> Option<(u32, u64)> {
    let &[id] = incoming else { return None };
    let mut matching = entries.iter().filter(|row| row.node_id == id);
    let row = matching.next()?;
    // These cases have one active stack. Revealing its root ends the pop sequence.
    (row.selected
        && !row.is_placeholder()
        && matching.next().is_none()
        && live == (row.order != 0).then_some(row.visit))
    .then_some((id, row.visit))
}

/// Drive a real `Session` to a pushed state, capture every wire `delta_buf`, execute `session.back()`,
/// and derive the exact expected outgoing/incoming target from the engine's real Back transition.
fn capture_parity(
    name: &str,
    source: &str,
    vp: (f32, f32),
    button_sequence: &[&str],
    expected: BackOutcome,
) -> ParityCase {
    let mut session = boot_session_viewport(source, vp.0, vp.1);
    let mut deltas = Vec::new();
    let mut mirror = Mirror::default();
    let d0 = session.take_and_acknowledge_delta().expect("initial delta");
    mirror.apply(&d0);
    deltas.push(d0);

    let mut now = 10u64;
    for test_id in button_sequence {
        let id = mirror
            .by_test_id(test_id)
            .unwrap_or_else(|| panic!("{name}: missing button {test_id}"));
        let gen = mirror.nodes[&id].generation;
        assert!(session.press(mirror.revision, id, gen, now));
        now += 10;
        let delta = session
            .take_and_acknowledge_delta()
            .unwrap_or_else(|| panic!("{name}: missing delta after {test_id}"));
        mirror.apply(&delta);
        deltas.push(delta);
    }

    let before_entries = decode_entr_from_delta(deltas.last().unwrap());
    let before_covered: BTreeSet<u32> = before_entries
        .iter()
        .filter(|e| {
            mirror
                .nodes
                .get(&e.node_id)
                .is_some_and(|n| (n.flags & wire::COVERED) != 0)
        })
        .map(|e| e.node_id)
        .collect();
    let expected_top_visit = session
        .back_top_visit()
        .unwrap_or_else(|| panic!("{name}: expected poppable top visit"));
    let outgoing_row = before_entries
        .iter()
        .find(|e| e.visit == expected_top_visit)
        .unwrap_or_else(|| panic!("{name}: missing top entry for visit {expected_top_visit}"));
    assert!(
        published_top_matches(&before_entries, Some(expected_top_visit)),
        "{name}: published Back top must select the outgoing visit"
    );

    let guarded = !matches!(expected, BackOutcome::Pop);
    let disabled = matches!(expected, BackOutcome::Disabled);
    assert_eq!(
        outgoing_row.back_guarded, guarded,
        "{name}: ENTR back guard"
    );
    assert_eq!(session.back(now), !disabled, "{name}: Back acceptance");
    let delta = session.take_and_acknowledge_delta();
    assert_eq!(session.last_error(), "", "{name}: session error after Back");
    if disabled {
        assert!(delta.is_none(), "{name}: disabled Back published a change");
    }
    if let Some(after_delta) = delta.as_deref() {
        mirror.apply(after_delta);
    }
    let after_top = session.back_top_visit();
    if guarded {
        assert_eq!(
            after_top,
            Some(expected_top_visit),
            "{name}: guarded Back popped the visit"
        );
    } else {
        assert_ne!(
            after_top,
            Some(expected_top_visit),
            "{name}: Back did not pop the visit"
        );
    }

    let incoming_ids: Vec<u32> = before_covered
        .into_iter()
        .filter(|id| {
            mirror
                .nodes
                .get(id)
                .is_some_and(|n| n.flags & wire::COVERED == 0)
        })
        .collect();
    let mut wire_incoming_ids: Vec<u32> = before_entries
        .iter()
        .filter(|e| e.is_back_incoming)
        .map(|e| e.node_id)
        .collect();
    wire_incoming_ids.sort_unstable();
    assert_eq!(
        wire_incoming_ids, incoming_ids,
        "{name}: raw ENTR bit 4 (is_back_incoming) must exactly match entries revealed by Event::Back"
    );
    let expected_incoming = if guarded {
        assert!(
            incoming_ids.is_empty(),
            "{name}: guarded Back revealed a visit"
        );
        Vec::new()
    } else {
        let after = decode_entr_from_delta(delta.as_deref().expect("Back must publish a delta"));
        assert!(
            published_top_matches(&after, after_top),
            "{name}: published Back top and live Back fence disagree"
        );
        let revealed = revealed_visit(&after, &incoming_ids, after_top).unwrap_or_else(|| {
            panic!("{name}: Back must reveal one selected entry matching the live fence")
        });
        vec![revealed]
    };
    ParityCase {
        name: name.to_string(),
        deltas,
        expected_outgoing_visit: outgoing_row.visit,
        expected_outgoing_node_id: outgoing_row.node_id,
        guard_byte: u8::from(outgoing_row.back_guarded),
        expected_incoming,
    }
}

fn parity_fixture(cases: &[ParityCase]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&(cases.len() as u32).to_le_bytes());
    for c in cases {
        let nb = c.name.as_bytes();
        out.extend_from_slice(&(nb.len() as u32).to_le_bytes());
        out.extend_from_slice(nb);
        out.extend_from_slice(&(c.deltas.len() as u32).to_le_bytes());
        for d in &c.deltas {
            out.extend_from_slice(&(d.len() as u32).to_le_bytes());
            out.extend_from_slice(d);
        }
        out.extend_from_slice(&c.expected_outgoing_visit.to_le_bytes());
        out.extend_from_slice(&c.expected_outgoing_node_id.to_le_bytes());
        out.push(c.guard_byte);
        out.extend_from_slice(&(c.expected_incoming.len() as u32).to_le_bytes());
        for &(id, visit) in &c.expected_incoming {
            out.extend_from_slice(&id.to_le_bytes());
            out.extend_from_slice(&visit.to_le_bytes());
        }
    }
    out
}

fn push_detail(name: &str) -> ParityCase {
    capture_parity(
        name,
        PARITY_GUARDED_AND_MODAL_APP,
        (390.0, 844.0),
        &["open-detail"],
        BackOutcome::Pop,
    )
}

fn check_parity(jdk: &tools::Jdk, classpath: &std::ffi::OsStr, dir: &Path, cases: &[ParityCase]) {
    let path = dir.join("engine-parity.bin");
    let run = |args: &[&Path]| {
        jdk.command("java")
            .arg("-cp")
            .arg(classpath)
            .arg("exact.android.PredictiveBackTest")
            .args(args)
            .output()
            .expect("invoke PredictiveBackTest")
    };
    let refuse = |files: &[&Path], reason: &str| {
        let out = run(files);
        let stderr = tools::diagnostic(&out.stderr);
        let prefix = "Exception in thread \"main\" java.lang.";
        let error = stderr.lines().find_map(|line| line.strip_prefix(prefix));
        assert!(
            out.status.code() == Some(1) && error == Some(reason),
            "PredictiveBackTest expected {reason}, got {}\nstdout: {}\nstderr: {stderr}",
            out.status,
            tools::diagnostic(&out.stdout)
        );
    };
    let valid = parity_fixture(cases);
    fs::write(&path, &valid).unwrap();
    let usage = "IllegalArgumentException: Expected one engine parity file";
    refuse(&[], usage);
    refuse(&[&path, &path], usage);

    let reject = |bytes: &[u8], reason: &str| {
        fs::write(&path, bytes).unwrap();
        refuse(&[&path], &format!("AssertionError: {reason}"));
    };
    reject(
        &parity_fixture(&cases[..9]),
        "real-engine parity cases: expected <10>, got <9>",
    );
    let seed = |reason: &str, change: fn(&mut [ParityCase])| {
        let mut altered = cases.to_vec();
        change(&mut altered);
        reject(&parity_fixture(&altered), reason);
    };
    seed(
        "distinct real-engine parity cases: expected <10>, got <9>",
        |cases| cases[9].name = cases[0].name.clone(),
    );
    let duplicate = "repeated engine transition for wide-split-col1-push";
    let mut repeated = cases.to_vec();
    let last = repeated.last_mut().unwrap();
    *last = ParityCase {
        name: last.name.clone(),
        ..cases[0].clone()
    };
    reject(&parity_fixture(&repeated), duplicate);

    let last = repeated.last_mut().unwrap();
    *last = push_detail(&last.name);
    assert!(
        last.deltas != cases[0].deltas,
        "expected a fresh engine generation"
    );
    reject(&parity_fixture(&repeated), duplicate);
    let mut replay = repeated.clone();
    let deltas = &mut replay.last_mut().unwrap().deltas;
    deltas.insert(0, deltas[0].clone());
    reject(
        &parity_fixture(&replay),
        "engine revision did not advance during wide-split-col1-push",
    );
    for (index, delta) in replay.last_mut().unwrap().deltas.iter_mut().enumerate() {
        delta[..size_of::<u64>()].copy_from_slice(&(index as u64 + 1).to_le_bytes());
    }
    reject(&parity_fixture(&replay), duplicate);

    fn change_entries(case: &mut ParityCase, change: impl FnOnce(&mut [EntryDeltaRow])) {
        let delta = case.deltas.last_mut().unwrap();
        let mut entries = decode_entr_from_delta(delta);
        let mut tail = Vec::new();
        encode_entries_tail(&mut tail, &entries);
        assert!(delta.ends_with(&tail));
        delta.truncate(delta.len() - tail.len());
        change(&mut entries);
        encode_entries_tail(delta, &entries);
    }
    let mut missing = repeated.clone();
    let last = missing.last_mut().unwrap();
    last.expected_incoming.clear();
    change_entries(last, |rows| {
        for row in rows {
            row.is_back_incoming = false;
        }
    });
    reject(
        &parity_fixture(&missing),
        "parity[wide-split-col1-push] revealed entries: expected <1>, got <0>",
    );
    seed(
        "unselected incoming entry during wide-split-col1-push",
        |cases| {
            change_entries(cases.last_mut().unwrap(), |rows| {
                rows.iter_mut()
                    .find(|row| row.is_back_incoming)
                    .unwrap()
                    .selected = false;
            });
        },
    );
    let mut marked = repeated.clone();
    change_entries(marked.last_mut().unwrap(), |rows| {
        rows.iter_mut()
            .find(|row| row.is_back_top)
            .unwrap()
            .is_back_incoming = true;
    });
    reject(
        &parity_fixture(&marked),
        "incorrect engine incoming markers during wide-split-col1-push",
    );
    seed(
        "duplicate engine visit during wide-split-col1-push",
        |cases| {
            change_entries(cases.last_mut().unwrap(), |rows| {
                rows[0].visit = rows[1].visit
            });
        },
    );
    let successor = cases[0].expected_incoming[0].1;
    let wrong = successor ^ 0x1000;
    let mut altered = cases.to_vec();
    change_entries(&mut altered[0], |rows| {
        rows.iter_mut()
            .find(|row| row.is_back_incoming)
            .unwrap()
            .visit = wrong;
    });
    reject(
        &parity_fixture(&altered),
        &format!("parity[push-detail] singleIncomingVisit: expected <{successor}>, got <{wrong}>"),
    );

    // Layout, row order and wire padding do not change which pages a push connects.
    let last = repeated.last_mut().unwrap();
    change_entries(last, |rows| {
        rows[0].column += 1;
        rows[0].order += 1;
        rows[0].presentation = 1;
        rows.reverse();
    });
    let delta = last.deltas.last_mut().unwrap();
    let entries = decode_entr_from_delta(delta);
    *delta.last_mut().unwrap() = 1;
    assert_eq!(decode_entr_from_delta(delta), entries);
    reject(&parity_fixture(&repeated), duplicate);

    seed("engine generation changed during push-detail", |cases| {
        cases[0].deltas[1] = push_detail("push-detail").deltas.remove(1);
    });
    seed("invalid engine guard byte for guarded-top", |cases| {
        cases[2].guard_byte = 2
    });
    seed(
        "parity[guarded-top] backGuarded: expected <false>, got <true>",
        |cases| cases[2].guard_byte = 0,
    );
    seed("empty engine case name", |cases| cases[0].name.clear());

    let mut malformed = valid.clone();
    let name = 2 * size_of::<u32>();
    malformed[name] = 0xff;
    reject(&malformed, "invalid engine case name");

    let delta_count = name + cases[0].name.len();
    let incoming = &cases.last().unwrap().expected_incoming;
    let incoming_count =
        valid.len() - size_of::<u32>() - incoming.len() * (size_of::<u32>() + size_of::<u64>());
    let too_many = (valid.len() as u32 + 1).to_le_bytes();
    for (field, offset) in [
        ("name length", size_of::<u32>()),
        ("delta count", delta_count),
        ("delta length", delta_count + size_of::<u32>()),
        ("incoming count", incoming_count),
    ] {
        let mut bytes = valid.clone();
        bytes[offset..offset + too_many.len()].copy_from_slice(&too_many);
        reject(&bytes, &format!("invalid engine {field}"));
    }
    reject(
        &valid.repeat(2),
        "trailing bytes after the engine parity cases",
    );

    fs::write(&path, valid).unwrap();
    let out = run(&[&path]);
    let stdout = tools::diagnostic(&out.stdout);
    assert!(
        out.status.success()
            && stdout
                .lines()
                .any(|line| line == "PredictiveBackTest: all 9 suites passed"),
        "PredictiveBackTest exited with {}\nstdout: {stdout}\nstderr: {}",
        out.status,
        tools::diagnostic(&out.stderr)
    );
}

struct TempDir(PathBuf);

impl TempDir {
    fn new(prefix: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("{prefix}-{}-{nanos}", std::process::id()));
        fs::create_dir_all(&dir).expect("create temp dir");
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn java_probes_require_a_recognized_version_or_a_known_missing_runtime() {
    use tools::{jdk_major, missing_mac_runtime};
    assert_eq!(jdk_major("java", br#"java version "1.8.0_372""#), Some(8));
    assert_eq!(
        jdk_major("java", br#"openjdk version "22-ea+10""#),
        Some(22)
    );
    assert_eq!(jdk_major("javac", b"javac 21+35"), Some(21));
    assert_eq!(jdk_major("java", b"javac 21.0.1"), None);
    assert_eq!(jdk_major("javac", b"compiler failed"), None);

    let stub = Path::new("/usr/bin/java");
    let absent = b"Unable to locate a Java Runtime that supports javac.";
    assert!(missing_mac_runtime(stub, Some(1), absent));
    assert!(missing_mac_runtime(
        Path::new("/usr/bin/javac"),
        Some(1),
        absent
    ));
    assert!(!missing_mac_runtime(
        Path::new("/opt/jdk/bin/java"),
        Some(1),
        absent
    ));
    assert!(!missing_mac_runtime(stub, Some(2), absent));
    assert!(!missing_mac_runtime(stub, None, absent));
    assert!(!missing_mac_runtime(stub, Some(1), b"broken launcher"));
}

#[cfg(unix)]
#[test]
fn a_broken_launcher_is_distinct_from_a_missing_compiler() {
    use std::os::unix::fs::PermissionsExt;

    let dir = TempDir::new("exact-jdk-search");
    let bin = dir.path().join("bin");
    fs::create_dir(&bin).unwrap();
    let java = bin.join("java");
    let find = || tools::Jdk::at(Some(dir.path().into()), &["java", "javac"]);
    assert!(matches!(find(), Err(e) if e.ends_with("not found")));
    for (script, expected) in [
        ("#!/missing/interpreter\n", "cannot run"),
        ("#!/bin/sh\nexit 42\n", "exit status: 42"),
    ] {
        fs::write(&java, script).unwrap();
        assert_eq!(tools::launcher(java.join("javac").as_os_str()), None);
        fs::set_permissions(&java, fs::Permissions::from_mode(0o755)).unwrap();
        let error = std::panic::catch_unwind(find)
            .err()
            .expect("broken java was skipped");
        let reason = error.downcast_ref::<String>().unwrap();
        assert!(
            reason.contains("-version") && reason.contains(expected),
            "{reason}"
        );
    }
}

#[cfg(unix)]
#[test]
fn sdk_discovery_distinguishes_absence_from_an_unreadable_installation() {
    let dir = TempDir::new("exact-sdk-search");
    let bad = dir.path().join("broken");
    std::os::unix::fs::symlink(&bad, &bad).unwrap();
    let sdk = dir.path().join("sdk");
    let jar = sdk.join("platforms/android-36/android.jar");
    fs::create_dir_all(jar.parent().unwrap()).unwrap();
    fs::write(&jar, []).unwrap();
    for newer in [false, true] {
        let roots = [bad.clone(), sdk.clone()];
        assert_eq!(tools::sdk_from(&roots, 36, newer), Some(jar.clone()));
        assert_eq!(
            tools::sdk_from(&[dir.path().join("absent")], 36, newer),
            None
        );
        let failure = std::panic::catch_unwind(|| tools::sdk_from(&roots[..1], 36, newer))
            .expect_err("a broken installation must fail");
        assert!(failure
            .downcast_ref::<String>()
            .unwrap()
            .starts_with("cannot inspect "));
    }
}

#[test]
fn gradle_fallback_selects_the_newest_primary_jar() {
    let cache = TempDir::new("exact-kotlin-cache");
    let module = "org.jetbrains.kotlin/kotlin-stdlib";
    let jar = |version: &str, suffix: &str| {
        let dir = cache.path().join(module).join(version).join("hash");
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join(format!("kotlin-stdlib-{version}{suffix}.jar"));
        fs::write(&file, []).unwrap();
        file
    };
    jar("2.5.0", "-sources");
    jar("2.4.20", "-javadoc");
    assert_eq!(cached_jar(cache.path(), module, Release::Latest), None);
    jar("2.4.9", "");
    let expected = jar("2.4.10", "");
    assert_eq!(
        cached_jar(cache.path(), module, Release::Exact("2.4.9")),
        Some(jar("2.4.9", ""))
    );
    assert_eq!(
        cached_jar(cache.path(), module, Release::Exact("2.3.0")),
        None
    );
    assert_eq!(
        cached_jar(cache.path(), module, Release::Latest),
        Some(expected)
    );
}

#[cfg(unix)]
#[test]
fn a_host_compiler_needs_permission_and_its_own_library() {
    use std::os::unix::fs::PermissionsExt;
    let dir = TempDir::new("exact-kotlinc");
    let compiler = dir.path().join("bin/kotlinc");
    let find =
        |explicit, library| tools::kotlin_from(vec![compiler.clone()], library, explicit, None);
    let absent = std::panic::catch_unwind(|| find(true, None)).expect_err("missing KOTLINC");
    assert!(absent
        .downcast_ref::<String>()
        .unwrap()
        .starts_with("KOTLINC not found"));
    assert_eq!(find(false, None), None);
    fs::create_dir_all(compiler.parent().unwrap()).unwrap();
    fs::write(&compiler, []).unwrap();
    fs::set_permissions(&compiler, fs::Permissions::from_mode(0o644)).unwrap();
    let error = std::panic::catch_unwind(|| find(true, None)).expect_err("non-executable KOTLINC");
    assert!(error
        .downcast_ref::<String>()
        .unwrap()
        .starts_with("KOTLINC is not executable:"));
    assert_eq!(find(false, None), None);
    fs::set_permissions(&compiler, fs::Permissions::from_mode(0o755)).unwrap();
    let missing = std::panic::catch_unwind(|| find(true, None))
        .expect_err("an explicit compiler must never pick an unrelated library");
    assert!(missing
        .downcast_ref::<String>()
        .unwrap()
        .starts_with("KOTLINC at "));
    assert_eq!(find(false, None), None);
    assert_eq!(
        tools::kotlin_from(vec![compiler.join("kotlinc")], None, false, None),
        None
    );
    let path = compiler.canonicalize().unwrap();
    let external = dir.path().join("standalone.jar");
    fs::write(&external, []).unwrap();
    assert_eq!(
        find(true, Some(external.clone())),
        Some((path.clone(), Vec::new(), external))
    );
    let adjacent = path
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("lib/kotlin-stdlib.jar");
    fs::create_dir_all(adjacent.parent().unwrap()).unwrap();
    fs::write(&adjacent, []).unwrap();
    assert_eq!(find(false, None), Some((path, Vec::new(), adjacent)));
}

#[cfg(unix)]
#[test]
fn broken_tool_links_and_non_file_sdk_jars_are_installation_errors() {
    let dir = TempDir::new("exact-android-jar");
    let sdk = dir.path();
    let jar = sdk.join("platforms/android-36/android.jar");
    fs::create_dir_all(&jar).unwrap();
    let reject = |wrong: &str| {
        for newer in [true, false] {
            let failure = std::panic::catch_unwind(|| tools::sdk_from(&[sdk.into()], 36, newer))
                .expect_err("invalid Android SDK jar");
            assert!(failure.downcast_ref::<String>().unwrap().starts_with(wrong));
        }
    };
    reject("not a file:");
    fs::remove_dir(&jar).unwrap();
    std::os::unix::fs::symlink(sdk.join("missing"), &jar).unwrap();
    reject("cannot resolve");
    let broken =
        std::panic::catch_unwind(|| tools::kotlin_from(vec![jar.clone()], None, true, None))
            .expect_err("dangling KOTLINC");
    assert!(broken
        .downcast_ref::<String>()
        .unwrap()
        .starts_with("cannot resolve"));
}

#[test]
fn gradle_kotlin_uses_the_newest_complete_release() {
    let dir = TempDir::new("exact-kotlin-releases");
    let cache = dir.path();
    let jar = |module: &str, version: &str| {
        let hash = cache
            .join("org.jetbrains.kotlin")
            .join(module)
            .join(version)
            .join("hash");
        fs::create_dir_all(&hash).unwrap();
        let file = hash.join(format!("{module}-{version}.jar"));
        fs::write(&file, []).unwrap();
        file
    };
    let compiler = |version| jar("kotlin-compiler-embeddable", version);
    let library = |version| jar("kotlin-stdlib", version);
    let newest = compiler("2.5.0");
    library("2.6.0");
    assert_eq!(cached_kotlin(cache, None), None);
    let expected = (
        String::from("2.4.10"),
        compiler("2.4.10"),
        library("2.4.10"),
    );
    compiler("2.4.9");
    library("2.4.9");
    assert_eq!(cached_kotlin(cache, None), Some(expected.clone()));
    #[cfg(unix)]
    {
        let stale = cache.join("kotlinc");
        std::os::unix::fs::symlink(cache.join("absent"), &stale).unwrap();
        let find = |cache| tools::kotlin_from(vec![stale.clone()], None, false, cache);
        let error = std::panic::catch_unwind(|| find(None)).expect_err("broken Kotlin link");
        assert!(error
            .downcast_ref::<String>()
            .unwrap()
            .starts_with("cannot resolve"));
        let older = jar("kotlin-reflect", "2.3.0");
        let matching = jar("kotlin-reflect", "2.4.10");
        fs::remove_file(&matching).unwrap();
        std::os::unix::fs::symlink(cache.join("absent"), &matching).unwrap();
        let (program, args, library) = find(Some(cache)).expect("a complete cached compiler");
        assert_eq!(program, Path::new("java"));
        assert_eq!(library, expected.2);
        let paths: Vec<_> = std::env::split_paths(&args[1]).collect();
        assert!(paths.contains(&expected.1) && paths.contains(&older));
        fs::remove_file(&matching).unwrap();
        fs::write(&matching, []).unwrap();
        let (_, args, _) = find(Some(cache)).unwrap();
        let paths: Vec<_> = std::env::split_paths(&args[1]).collect();
        assert!(paths.contains(&matching) && !paths.contains(&older));
    }
    let directory =
        cache.join("org.jetbrains.kotlin/kotlin-stdlib/2.5.0/hash/kotlin-stdlib-2.5.0.jar");
    fs::create_dir_all(&directory).unwrap();
    assert_eq!(cached_kotlin(cache, None), Some(expected));
    let explicit = cache.join("selected.jar");
    fs::write(&explicit, []).unwrap();
    assert_eq!(
        cached_kotlin(cache, Some(explicit.clone())),
        Some(("2.5.0".to_string(), newest, explicit))
    );
}

#[cfg(unix)]
#[test]
fn an_unreadable_gradle_jar_is_a_probe_error() {
    let cache = TempDir::new("exact-kotlin-unreadable");
    let module = "org.jetbrains.kotlin/kotlin-stdlib";
    let hash = cache.path().join(module).join("2.4.0/hash");
    fs::create_dir_all(&hash).unwrap();
    let jar = hash.join("kotlin-stdlib-2.4.0.jar");
    let reject = |prefix: &str| {
        let error = std::panic::catch_unwind(|| cached_jar(cache.path(), module, Release::Latest))
            .expect_err("a broken cache entry must fail");
        let reason = error.downcast_ref::<String>().unwrap();
        assert!(
            reason.starts_with(prefix) && reason.contains(jar.to_str().unwrap()),
            "{reason}"
        );
    };
    std::os::unix::fs::symlink(&jar, &jar).unwrap();
    reject("cannot inspect ");
    fs::remove_file(&jar).unwrap();
    std::os::unix::fs::symlink(hash.join("missing"), &jar).unwrap();
    reject("cannot resolve ");
    fs::remove_file(&jar).unwrap();
    fs::create_dir(&jar).unwrap();
    reject("not a file: ");

    let other = cache
        .path()
        .join(module)
        .join("2.3.0/hash/kotlin-stdlib-2.3.0.jar");
    fs::create_dir_all(other.parent().unwrap()).unwrap();
    fs::write(&other, []).unwrap();
    assert_eq!(
        cached_jar(cache.path(), module, Release::Latest),
        Some(other)
    );
}

#[test]
fn jvm_failures_omit_option_announcements() {
    let output = b"Picked up JAVA_TOOL_OPTIONS: hidden\n\
                   compiler warning\n\
                   NOTE: Picked up JDK_JAVA_OPTIONS: hidden\n\
                   Picked up _JAVA_OPTIONS: hidden\r\n\
                   AssertionError: parity mismatch";
    assert_eq!(
        tools::diagnostic(output),
        "compiler warning\nAssertionError: parity mismatch"
    );
    for key in ["JAVA_TOOL_OPTIONS", "_JAVA_OPTIONS", "JDK_JAVA_OPTIONS"] {
        let value = "-Dfirst=hidden\n-Dsecond=hidden\r\n-Dthird=hidden";
        let text = format!("warning\nNOTE: Picked up {key}: {value}\nassertion\n");
        assert_eq!(
            tools::without_options(text.as_bytes(), |name| (name == key).then(|| value.into())),
            "warning\nassertion\n"
        );
    }
}

#[cfg(unix)]
#[test]
fn probe_children_ignore_option_and_launcher_overrides() {
    use std::os::unix::fs::PermissionsExt;
    let dir = TempDir::new("exact-jdk-options");
    let home = dir.path();
    fs::create_dir(home.join("bin")).unwrap();
    let java = home.join("bin/java");
    let javac = home.join("bin/javac");
    for (file, version) in [(&java, "openjdk 17"), (&javac, "javac 17")] {
        fs::write(file, format!("#!/bin/sh\necho '{version}'\n")).unwrap();
        fs::set_permissions(file, fs::Permissions::from_mode(0o755)).unwrap();
    }
    let jdk = tools::Jdk::at(Some(home.into()), &["java", "javac"]).unwrap();
    fs::remove_file(&javac).unwrap();
    assert!(tools::Jdk::at(Some(home.into()), &["java"]).is_ok());
    assert!(matches!(
        tools::Jdk::at(Some(home.into()), &["java", "javac"]),
        Err(e) if e.ends_with("javac not found")
    ));
    for program in ["java", "javac", "kotlinc", "bash"] {
        let command = jdk.command(program);
        for key in [
            "JAVA_TOOL_OPTIONS",
            "JDK_JAVA_OPTIONS",
            "_JAVA_OPTIONS",
            "JDK_JAVAC_OPTIONS",
            "JAVA_OPTS",
            "KOTLIN_OPTS",
            "JAVACMD",
            "KOTLIN_RUNNER",
            "KOTLIN_COMPILER",
            "KOTLIN_TOOL",
            "KOTLIN_HOME",
        ] {
            assert!(
                command.get_envs().any(|(k, v)| k == key && v.is_none()),
                "{program} inherited {key}"
            );
        }
    }
}

#[test]
fn only_a_single_ignored_jvm_filter_can_report_unavailable() {
    let isolated = |args: &str| tools::isolated(args.split_whitespace().map(str::to_owned));
    assert!(isolated(
        "--ignored --exact probe --test-threads 1 --skip other"
    ));
    assert!(isolated("--ignored --exact --format=pretty -- probe"));
    assert!(!isolated("--ignored --exact --test-threads 1"));
    assert!(!isolated("--ignored --exact --skip probe"));
    assert!(!isolated("--ignored --exact probe -- other"));
    assert!(!isolated("--ignored -- probe --exact"));
    assert!(!isolated("--include-ignored --exact probe"));
}

fn engine_cases() -> Vec<ParityCase> {
    let p = (390.0, 844.0);
    vec![
        push_detail("push-detail"),
        capture_parity(
            "push-3-deep",
            GUARDED_LOWER_STACK_APP,
            p,
            &["open-detail", "open-extra"],
            BackOutcome::Pop,
        ),
        capture_parity(
            "guarded-top",
            PARITY_GUARDED_AND_MODAL_APP,
            p,
            &["open-guarded"],
            BackOutcome::Intercept,
        ),
        capture_parity(
            "outlet-guarded-top",
            PARITY_GUARDED_AND_MODAL_APP,
            p,
            &["open-outlet-guarded"],
            BackOutcome::Intercept,
        ),
        capture_parity(
            "disabled-guard-top",
            PARITY_GUARDED_AND_MODAL_APP,
            p,
            &["open-disabled-guard"],
            BackOutcome::Disabled,
        ),
        capture_parity(
            "modal-over-home",
            PARITY_GUARDED_AND_MODAL_APP,
            p,
            &["open-modal"],
            BackOutcome::Pop,
        ),
        capture_parity(
            "modal-over-detail",
            PARITY_GUARDED_AND_MODAL_APP,
            p,
            &["open-detail", "open-modal-from-detail"],
            BackOutcome::Pop,
        ),
        capture_parity(
            "nested-modal",
            PARITY_GUARDED_AND_MODAL_APP,
            p,
            &["open-modal", "open-nested-modal"],
            BackOutcome::Pop,
        ),
        capture_parity(
            "tabbed-push-with-inactive-tab",
            PARITY_TABBED_APP,
            p,
            &["open-item", "tab-settings", "open-sub", "tab-inbox"],
            BackOutcome::Pop,
        ),
        capture_parity(
            "wide-split-col1-push",
            PARITY_WIDE_SPLIT_APP,
            (840.0, 600.0),
            &["open-first", "open-next-7"],
            BackOutcome::Pop,
        ),
    ]
}

#[cfg(all(exact_native, exact_dialogs, exact_back_fence))]
#[test]
fn engine_back_transitions_run_without_the_android_toolchain() {
    let cases = engine_cases();
    assert_eq!(cases.len(), 10);
    let detail = cases
        .iter()
        .find(|case| case.name == "push-detail")
        .unwrap();
    let mut rows = decode_entr_from_delta(detail.deltas.last().unwrap());
    let visit = Some(detail.expected_outgoing_visit);
    let top = rows.iter().position(|row| row.is_back_top).unwrap();
    assert!(published_top_matches(&rows, visit));
    assert!(!published_top_matches(&rows, None));
    rows[top].is_back_top = false;
    assert!(!published_top_matches(&rows, visit));
    rows[top].is_back_top = true;
    rows[top].selected = false;
    assert!(!published_top_matches(&rows, visit));

    let roots = decode_entr_from_delta(&detail.deltas[0]);
    let [root] = roots.as_slice() else {
        panic!("expected one root before the push")
    };
    let ids = [root.node_id];
    assert_eq!(
        revealed_visit(&roots, &ids, None),
        Some(detail.expected_incoming[0])
    );
    let mut stale = *root;
    stale.selected = false;
    assert_eq!(
        revealed_visit(&[stale], &ids, None),
        None,
        "unselected root after Back"
    );
    let mut placeholder = *root;
    placeholder.visit |= exact_route::PLACEHOLDER_VISIT_BIT;
    assert_eq!(revealed_visit(&[placeholder], &ids, None), None);
    assert_eq!(revealed_visit(&roots, &[], None), None);
    assert_eq!(revealed_visit(&[*root, *root], &ids, None), None);
    assert_eq!(revealed_visit(&roots, &ids, Some(root.visit)), None);
}

#[test]
#[ignore = "compiles stub, dialog-only, routed-without-dialogs, and full Android hybrid Kotlin graphs against Android SDK and executes PredictiveBackTest with real-engine P11 wire parity on JVM"]
fn android_predictive_back_jvm_compile_and_regressions() {
    assert!(
        cfg!(all(exact_native, exact_dialogs, exact_back_fence)),
        "run with RUSTFLAGS='--cfg exact_native --cfg exact_dialogs --cfg exact_back_fence' so CoreEngine back-guard and fence enforcement are compiled"
    );
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let jdk = tools::Jdk::resolve(&["java", "javac"]);
    let android_jar = tools::android_jar(36, true);
    let (kotlinc, kotlin_stdlib) = tools::kotlin(&jdk);
    let stage = TempDir::new("exact-pb-jvm");

    let parity_cases = engine_cases();

    let script = r#"
set -euo pipefail
hybrid_root="$1"
stage="$2"
android_jar="$3"
kotlin_stdlib="$4"
shift 4
compiler=("$@")

run_kotlinc() {
    local out_dir="$1"
    shift
    local cp="$android_jar:$kotlin_stdlib:$out_dir"
    "${compiler[@]}" -jvm-target 17 -no-stdlib -no-reflect -classpath "$cp" -d "$out_dir" "$@"
}

java_dir="$hybrid_root/app/src/main/java/exact/android"

# The core Hello build uses stubs for both dialogs and routes.
mkdir -p "$stage/stub-classes"
stub_sources=()
for f in "$java_dir"/*.kt; do
    base=$(basename "$f")
    [ "$base" = "Tier2Shaper.kt" ] && continue
    stub_sources+=("$f")
done
run_kotlinc "$stage/stub-classes" "${stub_sources[@]}"

mkdir -p "$stage/dialog-only-classes"
dialog_only_sources=()
for f in "$java_dir"/*.kt; do
    base=$(basename "$f")
    case "$base" in
        Tier2Shaper.kt|ExactDialogHostStub.kt) continue ;;
    esac
    dialog_only_sources+=("$f")
done
dialog_only_sources+=("$java_dir/dialogs/ExactDialogHost.kt" "$java_dir/dialogs/SheetDetentState.kt" "$java_dir/dialogs/SheetPredictiveBackState.kt")
run_kotlinc "$stage/dialog-only-classes" "${dialog_only_sources[@]}"

# The core Notes build routes Back without a dialog host.
mkdir -p "$stage/routed-only-classes"
routed_only_sources=()
for f in "$java_dir"/*.kt; do
    base=$(basename "$f")
    case "$base" in
        Tier2Shaper.kt|ExactPredictiveBackStub.kt) continue ;;
    esac
    routed_only_sources+=("$f")
done
for f in "$java_dir/predictiveback/"*.kt; do
    routed_only_sources+=("$f")
done
run_kotlinc "$stage/routed-only-classes" "${routed_only_sources[@]}"

mkdir -p "$stage/full-classes"
full_sources=()
for f in "$java_dir"/*.kt; do
    base=$(basename "$f")
    case "$base" in
        ExactSymbolStub.kt|ImageStoreStub.kt|ImageEventsStub.kt|Tier2HostStub.kt|DeadlineWakeStub.kt|ExactVideoHostStub.kt|ExactFontRegistryStub.kt|ExactDialogHostStub.kt|ExactPredictiveBackStub.kt)
            continue
            ;;
    esac
    full_sources+=("$f")
done
full_sources+=(
    "$java_dir/clock/DeadlineWake.kt"
    "$java_dir/video/VideoGeometry.kt"
    "$java_dir/video/ExactVideoHost.kt"
    "$java_dir/video/ExactVideoControls.kt"
    "$java_dir/dialogs/ExactDialogHost.kt"
    "$java_dir/dialogs/SheetDetentState.kt"
    "$java_dir/dialogs/SheetPredictiveBackState.kt"
    "$java_dir/fonts/ExactFontRegistry.kt"
    "$java_dir/symbols/ExactSymbolRenderer.kt"
)
for f in "$java_dir/predictiveback/"*.kt "$java_dir/images/"*.kt "$java_dir/tier2/"*.kt; do
    full_sources+=("$f")
done
full_sources+=("$hybrid_root/tests/jvm/PredictiveBackTest.kt")
run_kotlinc "$stage/full-classes" "${full_sources[@]}"

mkdir -p "$stage/jvm-stubs"
stub_java=()
while IFS= read -r jf; do
    stub_java+=("$jf")
done < <(find "$hybrid_root/tests/jvm/stubs" -name '*.java' | sort)
if [ "${#stub_java[@]}" -gt 0 ]; then
    javac -source 17 -target 17 -cp "$android_jar" -d "$stage/jvm-stubs" "${stub_java[@]}"
fi
"#;

    let compiler = kotlinc();
    let out = jdk
        .command("bash")
        .args(["-c", script, "pb-jvm"])
        .arg(&root)
        .arg(stage.path())
        .arg(&android_jar)
        .arg(&kotlin_stdlib)
        .arg(compiler.get_program())
        .args(compiler.get_args())
        .output()
        .expect("invoke bash for PredictiveBackTest");
    assert!(
        out.status.success(),
        "PredictiveBackTest compilation failed with {}\nstdout: {}\nstderr: {}",
        out.status,
        tools::diagnostic(&out.stdout),
        tools::diagnostic(&out.stderr)
    );
    let classpath = std::env::join_paths([
        stage.path().join("full-classes"),
        stage.path().join("jvm-stubs"),
        kotlin_stdlib,
        android_jar,
    ])
    .unwrap();
    check_parity(&jdk, &classpath, stage.path(), &parity_cases);
}
