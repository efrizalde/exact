//! Source checks on the Swift and Kotlin adapters, which compile only on their own
//! toolchains: each slice's declared inputs, the Android ephemeral profile name, and the
//! iOS partition index.

use exact_module_schema::Target;
use std::collections::BTreeSet;
use std::path::PathBuf;

pub(crate) const SWIFT_SHARED: (&str, &str) = (
    "swift/ExactWebViewProfileHelpers.swift",
    include_str!("../swift/ExactWebViewProfileHelpers.swift"),
);
pub(crate) const KOTLIN_SHARED: (&str, &str) = (
    "android/ExactWebViewProfileHelpers.kt",
    include_str!("../android/ExactWebViewProfileHelpers.kt"),
);
const SWIFT_EMBED_ADAPTER: (&str, &str) = (
    "swift/ExactWebViewEmbed.swift",
    include_str!("../swift/ExactWebViewEmbed.swift"),
);
const SWIFT_READER: (&str, &str) = (
    "swift/ExactWebView.swift",
    include_str!("../swift/ExactWebView.swift"),
);
const SWIFT_PARTITIONED_ADAPTER: (&str, &str) = (
    "swift/ExactWebViewPartitioned.swift",
    include_str!("../swift/ExactWebViewPartitioned.swift"),
);
const KOTLIN_EMBED_ADAPTER: (&str, &str) = (
    "android/ExactWebView.kt",
    include_str!("../android/ExactWebView.kt"),
);
const KOTLIN_PARTITIONED_ADAPTER: (&str, &str) = (
    "android/ExactWebViewPartitioned.kt",
    include_str!("../android/ExactWebViewPartitioned.kt"),
);

/// The implementation inputs `slice` declares for `target` in its `AdapterSources`, with
/// their contents: what a standalone build compiles and the qualification digest hashes.
pub(crate) fn declared(slice: &str, target: Target) -> Vec<(&'static str, String)> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let schema = crate::schema();
    let paths = schema
        .slice(slice)
        .and_then(|s| s.adapter_sources(target))
        .unwrap_or_else(|| panic!("{slice} declares no {} sources", target.as_str()));
    paths
        .iter()
        .map(|rel| {
            let rel: &'static str = [
                SWIFT_SHARED.0,
                KOTLIN_SHARED.0,
                SWIFT_EMBED_ADAPTER.0,
                SWIFT_READER.0,
                SWIFT_PARTITIONED_ADAPTER.0,
                KOTLIN_EMBED_ADAPTER.0,
                KOTLIN_PARTITIONED_ADAPTER.0,
            ]
            .into_iter()
            .find(|known| known == rel)
            .unwrap_or_else(|| panic!("{rel} is not a webview adapter file"));
            (rel, std::fs::read_to_string(root.join(rel)).unwrap())
        })
        .collect()
}

pub(crate) fn borrowed<'a>(inputs: &'a [(&'static str, String)]) -> Vec<(&'static str, &'a str)> {
    inputs
        .iter()
        .map(|(rel, src)| (*rel, src.as_str()))
        .collect()
}

pub(crate) fn paths(inputs: &[(&'static str, String)]) -> Vec<&'static str> {
    inputs.iter().map(|(rel, _)| *rel).collect()
}

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn code_lines(src: &str) -> impl Iterator<Item = &str> {
    src.lines().filter(|line| {
        let t = line.trim_start();
        !(t.starts_with("//") || t.starts_with('*') || t.starts_with("/*"))
    })
}

/// Names declared at file scope: functions, constants, types.
fn top_level_names(src: &str) -> BTreeSet<String> {
    const MODIFIERS: [&str; 8] = [
        "public",
        "internal",
        "private",
        "fileprivate",
        "final",
        "data",
        "const",
        "open",
    ];
    const KEYWORDS: [&str; 10] = [
        "fun", "func", "val", "let", "var", "class", "struct", "enum", "protocol", "object",
    ];
    let mut names = BTreeSet::new();
    for line in code_lines(src) {
        if line.starts_with(char::is_whitespace) {
            continue;
        }
        let mut words = line
            .split_whitespace()
            .skip_while(|w| MODIFIERS.contains(w));
        if words.next().is_some_and(|w| KEYWORDS.contains(&w)) {
            if let Some(word) = words.next() {
                let name: String = word.chars().take_while(|c| is_ident(*c)).collect();
                if !name.is_empty() {
                    names.insert(name);
                }
            }
        }
    }
    names
}

fn references(src: &str, name: &str) -> bool {
    code_lines(src).any(|line| {
        line.match_indices(name).any(|(at, _)| {
            let before = line[..at].chars().next_back();
            let after = line[at + name.len()..].chars().next();
            !before.is_some_and(is_ident) && !after.is_some_and(is_ident)
        })
    })
}

/// Refuses a slice whose declared inputs use a file-scope name declared only in another
/// file of the same adapter directory: that slice cannot compile from its inputs, and a
/// change to the name's definition would leave its qualification digest unchanged.
fn slice_inputs_are_closed(
    slice: &str,
    declared: &[(&str, &str)],
    directory: &[(String, String)],
) -> Result<(), String> {
    let inside: BTreeSet<String> = declared
        .iter()
        .flat_map(|(_, src)| top_level_names(src))
        .collect();
    for (rel, src) in directory {
        if declared.iter().any(|(d, _)| d == rel) {
            continue;
        }
        for name in top_level_names(src).difference(&inside) {
            for (user, user_src) in declared {
                if references(user_src, name) {
                    return Err(format!(
                        "{slice}: {user} uses `{name}`, declared in {rel} outside its inputs"
                    ));
                }
            }
        }
    }
    Ok(())
}

fn adapter_directory(dir: &str, extension: &str) -> Vec<(String, String)> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let mut files: Vec<(String, String)> = std::fs::read_dir(root.join(dir))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|e| e == extension))
        .map(|path| {
            let rel = format!("{dir}/{}", path.file_name().unwrap().to_str().unwrap());
            (rel, std::fs::read_to_string(&path).unwrap())
        })
        .collect();
    files.sort();
    files
}

#[test]
fn native_slices_compile_from_their_declared_inputs() {
    let kotlin = adapter_directory("android", "kt");
    let swift = adapter_directory("swift", "swift");
    for (slice, target, adapter, shared, directory) in [
        (
            "embed",
            Target::Android,
            KOTLIN_EMBED_ADAPTER,
            KOTLIN_SHARED,
            &kotlin,
        ),
        (
            "partitioned",
            Target::Android,
            KOTLIN_PARTITIONED_ADAPTER,
            KOTLIN_SHARED,
            &kotlin,
        ),
        (
            "embed",
            Target::Ios,
            SWIFT_EMBED_ADAPTER,
            SWIFT_SHARED,
            &swift,
        ),
        (
            "partitioned",
            Target::Ios,
            SWIFT_PARTITIONED_ADAPTER,
            SWIFT_SHARED,
            &swift,
        ),
    ] {
        let inputs = declared(slice, target);
        if slice == "embed" && target == Target::Ios {
            assert_eq!(paths(&inputs), [SWIFT_READER.0, adapter.0, shared.0]);
        } else {
            assert_eq!(paths(&inputs), [adapter.0, shared.0]);
        }
        let declared = borrowed(&inputs);
        let label = format!("{} {slice}", target.as_str());
        assert_eq!(
            slice_inputs_are_closed(&label, &declared, directory),
            Ok(())
        );
        for (rel, src) in &declared {
            assert_eq!(
                directory
                    .iter()
                    .find(|(r, _)| r == rel)
                    .map(|(_, s)| s.as_str()),
                Some(*src),
                "{rel} must be a file of the adapter directory"
            );
        }
    }
    // The shipped declaration carries the same per-target inputs.
    let declaration: serde_json::Value = serde_json::from_str(
        &exact_module_schema::export::export_declaration_json(&crate::schema()).unwrap(),
    )
    .unwrap();
    for (slice, android, ios) in [
        (
            "embed",
            crate::ANDROID_EMBED_SOURCES,
            crate::IOS_EMBED_SOURCES.as_slice(),
        ),
        (
            "partitioned",
            crate::ANDROID_PARTITIONED_SOURCES,
            crate::IOS_PARTITIONED_SOURCES.as_slice(),
        ),
    ] {
        let row = &declaration["slices"][slice]["adapterSources"];
        assert_eq!(row["android"], serde_json::json!(android));
        assert_eq!(row["ios"], serde_json::json!(ios));
    }
    for name in [
        "requireMultiProfile",
        "partitionIdOfProfile",
        "exactPartitionProfileName",
    ] {
        assert!(top_level_names(KOTLIN_SHARED.1).contains(name));
        assert!(references(KOTLIN_PARTITIONED_ADAPTER.1, name));
    }
    assert!(top_level_names(SWIFT_SHARED.1).contains("exactPartitionUUID"));
    assert!(top_level_names(SWIFT_SHARED.1).contains("ExactPartitionIndex"));

    // Seeded: the partitioned slice declared without the shared helpers it calls.
    let seeded = slice_inputs_are_closed(
        "android partitioned",
        &[KOTLIN_PARTITIONED_ADAPTER],
        &kotlin,
    );
    assert!(seeded.is_err_and(|e| e.contains("ExactWebViewProfileHelpers.kt")));
    let seeded = slice_inputs_are_closed("ios embed", &[SWIFT_READER, SWIFT_EMBED_ADAPTER], &swift);
    assert!(seeded.is_err_and(|e| e.contains("ExactWebViewProfileHelpers.swift")));
    let seeded = slice_inputs_are_closed("ios embed", &[SWIFT_EMBED_ADAPTER, SWIFT_SHARED], &swift);
    assert!(seeded.is_err_and(|e| e.contains("ExactWebView.swift")));
    assert_eq!(
        slice_inputs_are_closed("AppKit reader", &[SWIFT_READER], &swift),
        Ok(())
    );
}

/// Refuses an Android ephemeral profile name that is not freshly random. Session and view
/// counters restart after process death, so a counter-derived name reopens the cookies
/// and storage a previous ephemeral view left in that profile.
fn ephemeral_names_are_random(embed: &str, helpers: &str) -> Result<(), String> {
    if references(embed, "EPHEMERAL_PROFILE_PREFIX") {
        return Err("the embed adapter builds an ephemeral profile name itself".into());
    }
    if !embed.contains("newEphemeralProfileName()") {
        return Err("ephemeral views do not take newEphemeralProfileName()".into());
    }
    let start = helpers
        .find("fun newEphemeralProfileName")
        .ok_or("newEphemeralProfileName is missing")?;
    let body = &helpers[start..];
    let body = &body[..body.find("\n\n").unwrap_or(body.len())];
    if !body.contains("$EPHEMERAL_PROFILE_PREFIX${UUID.randomUUID()}\"") {
        return Err("the ephemeral profile name is not the prefix and a random UUID".into());
    }
    for counter in ["appId", "sessionId", "generation", "viewId", "nextViewId"] {
        if references(body, counter) {
            return Err(format!(
                "the ephemeral profile name is derived from `{counter}`"
            ));
        }
    }
    Ok(())
}

fn kotlin_const<'a>(src: &'a str, name: &str) -> &'a str {
    let decl = format!("internal const val {name} = \"");
    let start = src.find(&decl).unwrap() + decl.len();
    &src[start..start + src[start..].find('"').unwrap()]
}

#[test]
fn android_ephemeral_profiles_are_random_retained_and_deleted() {
    let embed = KOTLIN_EMBED_ADAPTER.1;
    let helpers = KOTLIN_SHARED.1;
    assert_eq!(ephemeral_names_are_random(embed, helpers), Ok(()));

    // Retained in session state; ephemeral mounts require profile-scoped DELETE_BROWSING_DATA,
    // teardown never calls app-wide view.clearCache, clears profile browsing data before
    // attempting deletion via finishEphemeralTeardown, and sweeps orphans once per ExactWebViewHost.
    assert!(embed.contains("class ExactWebViewHost"));
    assert!(embed.contains("requireDeleteBrowsingData()"));
    assert!(!embed.contains("clearCache("));
    assert!(embed.contains("val ephemeralProfile = profile.takeIf { partitionId == null }"));
    assert!(embed.contains("liveViews[viewId] = LiveView(view, ephemeralProfile)"));
    assert!(embed.contains("val ephemeral = views.mapNotNull { it.ephemeralProfile }"));
    assert!(embed.contains("clearProfileBrowsingData(profile, done)"));
    assert!(embed.contains("finishEphemeralTeardown("));
    assert!(embed.contains("sweepOrphanEphemeralProfiles(orphanSweepDone"));
    assert!(!embed.contains("mainHandler.post { store.deleteProfile"));

    // Seeded: dropping finishEphemeralTeardown or clearProfileBrowsingData fails.
    let unguarded = replace_once(
        embed,
        "finishEphemeralTeardown(",
        "for (name in ephemeral) { store.deleteProfile(name) } //",
    );
    assert!(!unguarded.contains("finishEphemeralTeardown("));
    let uncleared = replace_once(embed, "clearProfileBrowsingData(profile, done)", "done()");
    assert!(!uncleared.contains("clearProfileBrowsingData(profile, done)"));

    // An ephemeral profile is never reported as a partition.
    let ephemeral = kotlin_const(helpers, "EPHEMERAL_PROFILE_PREFIX");
    let persistent = kotlin_const(helpers, "PERSISTENT_PROFILE_PREFIX");
    assert!(!ephemeral.starts_with(persistent) && !persistent.starts_with(ephemeral));
    assert!(helpers.contains("if (profileName.startsWith(EPHEMERAL_PROFILE_PREFIX)) return null"));

    // Seeded: the counter-derived name, built in the adapter or in the helper.
    let seeded_embed = embed.replace(
        "newEphemeralProfileName()",
        "\"$EPHEMERAL_PROFILE_PREFIX$appId.$sessionId.$generation.$viewId\"",
    );
    assert!(ephemeral_names_are_random(&seeded_embed, helpers).is_err());
    let seeded_helpers = helpers.replace("${UUID.randomUUID()}", "$sessionId.$viewId");
    assert!(ephemeral_names_are_random(embed, &seeded_helpers).is_err());
    let seeded_helpers = helpers.replace(
        "\"$EPHEMERAL_PROFILE_PREFIX${UUID.randomUUID()}\"",
        "\"$EPHEMERAL_PROFILE_PREFIX${UUID.randomUUID()}\" + sessionId",
    );
    assert!(ephemeral_names_are_random(embed, &seeded_helpers).is_err());
}

/// Refuses an iOS partition index that is read, modified and rewritten as one value:
/// two sessions doing that under separate locks drop each other's entries.
fn partition_index_is_per_key(sources: &[&str]) -> Result<(), String> {
    for src in sources {
        for whole_value in ["stringArray(", "array(forKey", "dictionary(forKey"] {
            if src.contains(whole_value) {
                return Err(format!("the partition index reads `{whole_value}`"));
            }
        }
    }
    let helpers = SWIFT_SHARED.1;
    for per_key in [
        "defaults.set(true, forKey: prefix + partitionId)",
        "defaults.removeObject(forKey: prefix + partitionId)",
        "defaults.dictionaryRepresentation().keys",
    ] {
        if !helpers.contains(per_key) {
            return Err(format!("the partition index lacks `{per_key}`"));
        }
    }
    Ok(())
}

/// Refuses an Android `deletePartition` that loads the partition's profile before deleting it.
/// WebView refuses to delete a profile this process loaded, so such a delete always fails, and
/// clearing the data needs the loaded profile, so a delete placed after clearing fails too.
fn android_delete_changes_nothing_when_refused(partitioned: &str) -> Result<(), String> {
    let delete = partitioned
        .find("deleteReleasedPartition(partitionId) { store.deleteProfile(name) }")
        .ok_or("deletePartition does not delete through deleteReleasedPartition")?;
    let load = partitioned
        .find("store.getProfile(name)")
        .ok_or("no profile load")?;
    if delete > load {
        return Err("the partition's profile is loaded before it is deleted".into());
    }
    Ok(())
}

/// `source` with its one `anchor` replaced; panics unless `anchor` occurs exactly once.
fn replace_once(source: &str, anchor: &str, replacement: &str) -> String {
    assert_eq!(source.matches(anchor).count(), 1, "{anchor}");
    source.replace(anchor, replacement)
}

#[test]
fn android_delete_partition_deletes_without_loading_the_profile() {
    let partitioned = KOTLIN_PARTITIONED_ADAPTER.1;
    assert_eq!(
        android_delete_changes_nothing_when_refused(partitioned),
        Ok(())
    );
    let loaded = Err("the partition's profile is loaded before it is deleted".into());
    let load = "            val profile: Profile = store.getProfile(name) ?: return@withContext\n";
    let exists = "            if (name !in store.allProfileNames) return@withContext\n";

    // Seeded: the earlier order, which loaded the profile, cleared its data, then failed to delete.
    let delete = "            if (deleteProfile) {\n                // `getProfile` loads the profile, and WebView refuses to delete a loaded one.\n                deleteReleasedPartition(partitionId) { store.deleteProfile(name) }\n                return@withContext\n            }\n";
    let cleared = "                clearProfileBrowsingData(profile) {\n";
    let seeded = replace_once(partitioned, delete, "");
    let seeded = replace_once(
        &seeded,
        cleared,
        "                clearProfileBrowsingData(profile) {\n                    if (deleteProfile) deleteReleasedPartition(partitionId) { store.deleteProfile(name) }\n",
    );
    assert_eq!(android_delete_changes_nothing_when_refused(&seeded), loaded);

    // Seeded: only the load moved first, which made every delete fail, even in a fresh process.
    let seeded = replace_once(&replace_once(partitioned, load, ""), exists, load);
    assert_eq!(android_delete_changes_nothing_when_refused(&seeded), loaded);
}

/// Refuses a persistent iOS mount that does not record its partition, which the
/// partitioned slice could then not list after relaunch.
fn persistent_mount_records(embed: &str) -> Result<(), String> {
    let store = embed
        .find("WKWebsiteDataStore(forIdentifier: uuid)")
        .ok_or("no persistent store")?;
    let (branch, _) = embed[store..]
        .split_once('}')
        .ok_or("unclosed persistent store branch")?;
    if !branch.contains("partitionIndex.record(partitionId)") {
        return Err("the persistent mount does not record its partition".into());
    }
    Ok(())
}

#[test]
fn ios_partition_index_is_per_key_and_recorded_on_persistent_mount() {
    let embed = SWIFT_EMBED_ADAPTER.1;
    let partitioned = SWIFT_PARTITIONED_ADAPTER.1;
    assert_eq!(partition_index_is_per_key(&[embed, partitioned]), Ok(()));
    assert_eq!(persistent_mount_records(embed), Ok(()));
    let removed = partitioned
        .find("try await Self.removeStore(uuid: uuid)")
        .unwrap();
    assert!(partitioned[removed..].contains("index.remove(args.partitionId)"));
    assert!(partitioned.contains("try await WKWebsiteDataStore.remove(forIdentifier: uuid)"));
    assert!(partitioned.contains("return index.list().map"));

    // Seeded: the one-array index and a persistent mount that records nothing.
    let seeded = partitioned.replace(
        "return index.list().map",
        "return (defaults.stringArray(forKey: indexKey) ?? []).map",
    );
    assert!(partition_index_is_per_key(&[embed, &seeded]).is_err());
    let seeded = embed.replace("partitionIndex.record(partitionId)", "");
    assert!(persistent_mount_records(&seeded).is_err());
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "hourly: compiles ExactWebViewProfileHelpers.swift with swiftc"]
fn swift_partition_index_probe() {
    assert_eq!(run_partition_index_probe(SWIFT_SHARED.1, "real"), Ok(()));
    let unfiltered = SWIFT_SHARED.1.replace(
        "      .filter { (try? exactPartitionUUID(appId: appId, partitionId: $0)) != nil }\n",
        "",
    );
    assert_ne!(unfiltered, SWIFT_SHARED.1);
    assert!(run_partition_index_probe(&unfiltered, "seeded").is_err());
}

/// Exercises `ExactPartitionIndex` on macOS: two sessions' indexes over one suite record
/// and remove concurrently, and listing keeps to the app's own valid partition IDs.
#[cfg(target_os = "macos")]
const PARTITION_INDEX_PROBE: &str = r#"
import Foundation

@main
struct Probe {
  static func main() {
    let suite = CommandLine.arguments[1]
    let first = ExactPartitionIndex(appId: "app.a", defaults: UserDefaults(suiteName: suite)!)
    let second = ExactPartitionIndex(appId: "app.a", defaults: UserDefaults(suiteName: suite)!)
    DispatchQueue.concurrentPerform(iterations: 400) { i in
      (i % 2 == 0 ? first : second).record("p\(i)")
    }
    precondition(Set(first.list()) == Set((0..<400).map { "p\($0)" }), "lost a record")
    precondition(first.list() == first.list().sorted(), "unsorted")
    DispatchQueue.concurrentPerform(iterations: 400) { i in
      if i % 2 == 0 { first.remove("p\(i)") } else { second.record("q\(i)") }
    }
    let odd = (0..<400).filter { $0 % 2 == 1 }
    let expected = Set(odd.map { "p\($0)" } + odd.map { "q\($0)" })
    precondition(Set(second.list()) == expected, "remove and record interfered")
    let shorter = ExactPartitionIndex(appId: "app", defaults: UserDefaults(suiteName: suite)!)
    let longer = ExactPartitionIndex(appId: "app.a.b", defaults: UserDefaults(suiteName: suite)!)
    longer.record("x")
    precondition(shorter.list().isEmpty, "another app's partitions listed")
    precondition(longer.list() == ["x"], "app.a.b lost its partition")
    UserDefaults(suiteName: suite)!.set(true, forKey: "exact.webview.partition.v1:app.a:b:x")
    precondition(Set(first.list()) == expected, "listed an invalid partition ID")
    print("ok")
  }
}
"#;

#[cfg(target_os = "macos")]
fn run_partition_index_probe(helpers_src: &str, tag: &str) -> Result<(), String> {
    use std::process::Command;

    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let runtime = root.join("../../apple-runtime/ExactModules.swift");
    let tmp =
        std::env::temp_dir().join(format!("exact-webview-index-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    std::fs::write(tmp.join("Helpers.swift"), helpers_src).unwrap();
    std::fs::write(tmp.join("Probe.swift"), PARTITION_INDEX_PROBE).unwrap();
    let run = |args: &[&str]| {
        let out = Command::new("xcrun")
            .current_dir(&tmp)
            .args(args)
            .output()
            .expect("xcrun is required on macOS to run the Swift partition index probe");
        assert!(
            out.status.success(),
            "{args:?} failed:\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
    };
    run(&[
        "swiftc",
        "-swift-version",
        "6",
        "-warnings-as-errors",
        "-parse-as-library",
        "-emit-library",
        "-static",
        "-emit-module",
        "-module-name",
        "ExactModules",
        "-o",
        "libExactModules.a",
        runtime.to_str().unwrap(),
    ]);
    run(&[
        "swiftc",
        "-swift-version",
        "6",
        "-warnings-as-errors",
        "-parse-as-library",
        "-I",
        ".",
        "-L",
        ".",
        "-lExactModules",
        "Helpers.swift",
        "Probe.swift",
        "-o",
        "probe",
    ]);
    let suite = format!("exact.webview.index.probe.{tag}.{}", std::process::id());
    let out = Command::new(tmp.join("probe"))
        .arg(&suite)
        .output()
        .unwrap();
    let _ = Command::new("defaults").args(["delete", &suite]).output();
    let _ = std::fs::remove_dir_all(&tmp);
    if out.status.success() && out.stdout == b"ok\n" {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).into_owned())
    }
}
