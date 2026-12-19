//! The Beta Slice 2 Android adapters compile with `-Werror` from the sources each slice
//! declares, against the interfaces `generate_kotlin` emits and the runtime types; their
//! Kotlin unit tests (`android/test/*.kt`) run under Robolectric (LLP 1172.008 E3).
//!
//! Each slice compiles alone, so one that needs a file it does not declare fails. The
//! WebView slices' sources are read from the shipped declaration
//! (`declarations/webview.json`, `slices.<slice>.adapterSources.android`).
//!
//! The Kotlin compiler, Java and runtime types are found as `kotlin_tools` says; the
//! Android platform library from `ANDROID_HOME` (else `Library/Android/sdk` in the home
//! directory), and the libraries from the Gradle cache.
#![forbid(unsafe_code)]

mod kotlin_tools;

use exact_module_schema::codegen::generate_kotlin;
use exact_module_schema::ModuleSchema;
use kotlin_tools::*;
use std::path::{Path, PathBuf};
use std::process::Command;

/// One slice's Android build: its package directory, generated interface and sources. A
/// package with one slice per adapter file names the slice's file in `kotlin`.
struct Slice {
    dir: &'static str,
    slice: &'static str,
    schema: fn() -> ModuleSchema,
    kotlin: &'static [&'static str],
}

const SLICES: &[Slice] = &[
    Slice {
        dir: "background",
        slice: "sync",
        schema: exact_pkg_background::schema,
        kotlin: &[],
    },
    Slice {
        dir: "notifications",
        slice: "local",
        schema: exact_pkg_notifications::schema,
        kotlin: &[],
    },
    Slice {
        dir: "photos",
        slice: "picker",
        schema: exact_pkg_photos::schema,
        kotlin: &[],
    },
    Slice {
        dir: "webview",
        slice: "embed",
        schema: exact_pkg_webview::schema,
        kotlin: &[],
    },
    Slice {
        dir: "webview",
        slice: "partitioned",
        schema: exact_pkg_webview::schema,
        kotlin: &[],
    },
    Slice {
        dir: "auth-session",
        slice: "core",
        schema: exact_pkg_auth_session::schema,
        kotlin: &["android/ExactAuthSession.kt"],
    },
    Slice {
        dir: "oauth",
        slice: "protocol",
        schema: exact_pkg_oauth::schema,
        kotlin: &["android/ExactOAuth.kt"],
    },
    Slice {
        dir: "sign-in",
        slice: "google",
        schema: exact_pkg_sign_in::schema,
        kotlin: &["android/ExactSignIn.kt"],
    },
    Slice {
        dir: "local-auth",
        slice: "core",
        schema: exact_pkg_local_auth::schema,
        kotlin: &["android/ExactLocalAuth.kt"],
    },
    Slice {
        dir: "media",
        slice: "audio",
        schema: exact_pkg_media::schema,
        kotlin: &["android/ExactMedia.kt"],
    },
    Slice {
        dir: "media",
        slice: "camera",
        schema: exact_pkg_media::schema,
        kotlin: &["android/ExactMediaCamera.kt"],
    },
];

/// Kotlin unit tests, by package directory and class.
const KOTLIN_TESTS: &[(&str, &str, &str)] = &[
    (
        "background",
        "android/test/ExactBackgroundOwnershipTest.kt",
        "exact.modules.exact_background.ExactBackgroundOwnershipTest",
    ),
    (
        "notifications",
        "android/test/ExactNotificationsDeliveryFenceTest.kt",
        "exact.modules.exact_notifications.ExactNotificationsDeliveryFenceTest",
    ),
    (
        "notifications",
        "android/test/ExactNotificationsGroupTest.kt",
        "exact.modules.exact_notifications.ExactNotificationsGroupTest",
    ),
    (
        "photos",
        "android/test/ExactPhotosDestroyDuringDeliveryTest.kt",
        "exact.modules.exact_photos.ExactPhotosDestroyDuringDeliveryTest",
    ),
    (
        "photos",
        "android/test/ExactPhotosDestroyOffMainTest.kt",
        "exact.modules.exact_photos.ExactPhotosDestroyOffMainTest",
    ),
    (
        "webview",
        "android/test/ExactWebViewProfileSweepTest.kt",
        "exact.modules.exact_webview.ExactWebViewProfileSweepTest",
    ),
    (
        "auth-session",
        "android/test/ExactAuthSessionLaunchCancelTest.kt",
        "exact.modules.exact_auth_session.ExactAuthSessionLaunchCancelTest",
    ),
    (
        "auth-session",
        "android/test/ExactAuthSessionUserinfoTest.kt",
        "exact.modules.exact_auth_session.ExactAuthSessionUserinfoTest",
    ),
    (
        "auth-session",
        "android/test/ExactAuthSessionAppContextLaunchTest.kt",
        "exact.modules.exact_auth_session.ExactAuthSessionAppContextLaunchTest",
    ),
    (
        "sign-in",
        "android/test/ExactSignInDestroyTest.kt",
        "exact.modules.exact_sign_in.ExactSignInDestroyTest",
    ),
    // One slice of a package per compilation: two slices' generated files both declare the
    // package's shared types.
    (
        "media",
        "android/test/ExactMediaAudioOutputTest.kt",
        "exact.modules.exact_media.ExactMediaAudioOutputTest",
    ),
];

/// AndroidX and Kotlin libraries the adapters compile against, from the Gradle cache. The
/// newest `listenablefuture` is an empty placeholder, so its 1.0 is named.
const ADAPTER_LIBRARIES: &[(&str, &str)] = &[
    ("androidx.core", "core"),
    ("androidx.work", "work-runtime"),
    ("androidx.activity", "activity"),
    ("androidx.webkit", "webkit"),
    ("androidx.lifecycle", "lifecycle-livedata-core"),
    ("androidx.lifecycle", "lifecycle-common-jvm"),
    ("androidx.arch.core", "core-common"),
    ("androidx.arch.core", "core-runtime"),
    ("androidx.annotation", "annotation-jvm"),
    ("com.google.guava", "listenablefuture:1.0"),
    ("org.jspecify", "jspecify"),
    ("androidx.browser", "browser"),
    ("androidx.biometric", "biometric"),
    ("androidx.fragment", "fragment"),
    ("androidx.lifecycle", "lifecycle-viewmodel-android"),
    ("androidx.lifecycle", "lifecycle-runtime-android"),
    ("androidx.savedstate", "savedstate-android"),
    ("androidx.camera", "camera-core"),
    ("androidx.credentials", "credentials"),
    ("com.google.android.libraries.identity.googleid", "googleid"),
];

/// Robolectric 4.17 and what its runner loads, from the Gradle cache.
const ROBOLECTRIC: &[(&str, &[&str])] = &[
    (
        "org.robolectric",
        &[
            "robolectric",
            "shadows-framework",
            "sandbox",
            "utils",
            "utils-reflector",
            "pluginapi",
            "resources",
            "annotations",
            "shadowapi",
            "junit",
            "nativeruntime",
            "nativeruntime-dist-compat",
            "plugins-maven-dependency-resolver",
        ],
    ),
    ("javax.inject", &["javax.inject"]),
    ("javax.annotation", &["javax.annotation-api"]),
    ("androidx.test", &["monitor"]),
    ("org.bouncycastle", &["bcprov-jdk18on"]),
    ("org.conscrypt", &["conscrypt-openjdk-uber"]),
    ("com.almworks.sqlite4java", &["sqlite4java"]),
    ("com.ibm.icu", &["icu4j"]),
    ("com.google.auto.value", &["auto-value-annotations"]),
    (
        "org.ow2.asm",
        &["asm", "asm-commons", "asm-tree", "asm-analysis", "asm-util"],
    ),
    ("com.google.guava", &["guava", "failureaccess"]),
    ("androidx.collection", &["collection-jvm"]),
    ("junit", &["junit"]),
    ("org.hamcrest", &["hamcrest-core"]),
];

fn android_jar() -> PathBuf {
    let sdk = std::env::var_os("ANDROID_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home().join("Library/Android/sdk"));
    let mut platforms: Vec<(u32, PathBuf)> = entries(&sdk.join("platforms"))
        .into_iter()
        .filter_map(|p| {
            let level = name_of(&p)
                .strip_prefix("android-")?
                .split('.')
                .next()?
                .parse()
                .ok()?;
            Some((level, p.join("android.jar")))
        })
        .filter(|(_, jar)| jar.is_file())
        .collect();
    platforms.sort();
    platforms
        .pop()
        .map(|(_, jar)| jar)
        .expect("no Android platform: set ANDROID_HOME")
}

/// The newest cached version of `group:artifact` (or the version `artifact:version` names)
/// that has a file ending `ext`.
fn find_cached(group: &str, artifact: &str, ext: &str) -> Option<PathBuf> {
    let (artifact, pinned) = match artifact.split_once(':') {
        Some((artifact, version)) => (artifact, Some(version)),
        None => (artifact, None),
    };
    let versions = home()
        .join(".gradle/caches/modules-2/files-2.1")
        .join(group)
        .join(artifact);
    let mut found: Vec<(Vec<u32>, PathBuf)> = Vec::new();
    for version in entries(&versions) {
        if pinned.is_some_and(|v| v != name_of(&version)) {
            continue;
        }
        let key: Vec<u32> = name_of(&version)
            .split(['.', '-'])
            .map_while(|n| n.parse().ok())
            .collect();
        let file = format!("{artifact}-{}{ext}", name_of(&version));
        // A multiplatform library's Android artifact is stored as `<name>-release.aar`.
        let release = format!("{}-release{ext}", artifact.trim_end_matches("-android"));
        for hash in entries(&version) {
            for name in [&file, &release] {
                if hash.join(name).is_file() {
                    found.push((key.clone(), hash.join(name)));
                }
            }
        }
    }
    found.sort();
    found.pop().map(|(_, path)| path)
}

/// The newest cached `group:artifact`: its jar, or its archive's classes extracted into `out`.
fn library(group: &str, artifact: &str, out: &Path) -> PathBuf {
    if let Some(jar) = find_cached(group, artifact, ".jar") {
        return jar;
    }
    let aar = find_cached(group, artifact, ".aar")
        .unwrap_or_else(|| panic!("no {group}:{artifact} in the Gradle cache"));
    let classes = out.join(format!("{group}-{}.jar", artifact.replace(':', "-")));
    let extracted = Command::new("unzip")
        .arg("-p")
        .arg(&aar)
        .arg("classes.jar")
        .output()
        .expect("unzip");
    assert!(extracted.status.success(), "unzip {}", aar.display());
    std::fs::write(&classes, extracted.stdout).unwrap();
    classes
}

/// The Android sources `slice` declares, relative to its package directory. The WebView
/// slices name theirs in the shipped declaration; the other packages have one adapter file.
fn declared_sources(slice: &Slice) -> Vec<String> {
    if !slice.kotlin.is_empty() {
        return slice.kotlin.iter().map(|s| s.to_string()).collect();
    }
    if slice.dir != "webview" {
        return entries(
            &modules_root()
                .join("packages")
                .join(slice.dir)
                .join("android"),
        )
        .into_iter()
        .filter(|p| p.extension().is_some_and(|e| e == "kt"))
        .map(|p| format!("android/{}", name_of(&p)))
        .collect();
    }
    let declaration: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(modules_root().join("registry/declarations/webview.json"))
            .unwrap(),
    )
    .unwrap();
    declaration["slices"][slice.slice]["adapterSources"]["android"]
        .as_array()
        .unwrap_or_else(|| {
            panic!(
                "webview.json declares no Android sources for {}",
                slice.slice
            )
        })
        .iter()
        .map(|p| p.as_str().unwrap().to_string())
        .collect()
}

/// The slice's generated interface and its sources, each passed through `edit`, written
/// into `out`.
fn slice_sources(
    slice: &Slice,
    sources: &[String],
    out: &Path,
    edit: &dyn Fn(&str, &str, String) -> String,
) -> Vec<PathBuf> {
    let generated = generate_kotlin(&(slice.schema)(), slice.slice).unwrap();
    let mut written = vec![out.join(name_of(Path::new(&generated.relative_path)))];
    std::fs::write(&written[0], generated.content).unwrap();
    let package = modules_root().join("packages").join(slice.dir);
    for rel in sources {
        let original = std::fs::read_to_string(package.join(rel)).unwrap();
        let path = out.join(name_of(Path::new(rel)));
        std::fs::write(&path, edit(slice.dir, rel, original)).unwrap();
        written.push(path);
    }
    written
}

fn adapter_classpath(out: &Path) -> Vec<PathBuf> {
    let lib = kotlin_lib();
    let mut classpath = vec![
        jar(&lib, "kotlin-stdlib-"),
        jar(&lib, "kotlinx-coroutines-core-jvm-"),
        android_jar(),
    ];
    classpath.extend(ADAPTER_LIBRARIES.iter().map(|(g, a)| library(g, a, out)));
    classpath
}

/// Compiles `slice` alone with `-Werror` from `sources`; the compiler's report when it refuses.
fn compile_slice(slice: &Slice, sources: &[String], tag: &str) -> Result<(), String> {
    let out = scratch(&format!("betapkg-s2-kotlin-{tag}"));
    let src = out.join("src");
    std::fs::create_dir_all(&src).unwrap();
    let mut files = vec![runtime()];
    files.extend(slice_sources(slice, sources, &src, &|_, _, s| s));
    let compiled = kotlinc(
        &adapter_classpath(&out),
        &["-Werror"],
        &out.join("classes"),
        &files,
    );
    let _ = std::fs::remove_dir_all(&out);
    if compiled.status.success() {
        Ok(())
    } else {
        Err(report(&compiled))
    }
}

#[test]
#[ignore = "needs a JDK, a Kotlin compiler, the Android platform library and AndroidX"]
fn kotlin_slices_compile_alone_from_their_declared_sources() {
    for slice in SLICES {
        let sources = declared_sources(slice);
        let tag = format!("{}-{}", slice.dir, slice.slice);
        compile_slice(slice, &sources, &tag)
            .unwrap_or_else(|err| panic!("{tag} ({sources:?}):\n{err}"));
        println!("{tag}: compiled with -Werror from {sources:?}");
    }
    let partitioned = &SLICES[4];
    assert_eq!(
        declared_sources(partitioned),
        exact_pkg_webview::ANDROID_PARTITIONED_SOURCES
    );
}

/// Seed: the partitioned slice built without the profile helpers it declares fails.
#[test]
#[ignore = "needs a JDK, a Kotlin compiler, the Android platform library and AndroidX"]
fn seeded_partitioned_slice_without_its_declared_helpers_fails_to_compile() {
    let partitioned = &SLICES[4];
    let sources: Vec<String> = declared_sources(partitioned)
        .into_iter()
        .filter(|s| !s.ends_with("ExactWebViewProfileHelpers.kt"))
        .collect();
    let err = compile_slice(partitioned, &sources, "webview-partitioned-seeded").unwrap_err();
    assert!(
        err.contains("unresolved reference 'requireMultiProfile'"),
        "{err}"
    );
}

/// Compiles the Kotlin unit tests with their adapters (each source passed through `edit`),
/// the generated interfaces and the runtime, and runs them with JUnit under Robolectric on
/// Android 15 (SDK 35). JUnit's report, or the compiler's or JUnit's report on failure.
fn run_kotlin_tests(
    tag: &str,
    edit: &dyn Fn(&str, &str, String) -> String,
) -> Result<String, String> {
    let out = scratch(&format!("betapkg-s2-robolectric-{tag}"));
    let mut files = vec![runtime()];
    let mut compiled_dirs = Vec::new();
    for (dir, test, _) in KOTLIN_TESTS {
        if !compiled_dirs.contains(dir) {
            compiled_dirs.push(*dir);
            let slice = SLICES.iter().find(|s| s.dir == *dir).unwrap();
            let src = out.join("src").join(dir);
            std::fs::create_dir_all(&src).unwrap();
            files.extend(slice_sources(slice, &declared_sources(slice), &src, edit));
        }
        files.push(modules_root().join("packages").join(dir).join(test));
    }
    let lib = kotlin_lib();
    let mut libraries = vec![
        jar(&lib, "kotlin-stdlib-"),
        jar(&lib, "kotlinx-coroutines-core-jvm-"),
    ];
    for (group, artifact) in ADAPTER_LIBRARIES {
        libraries.push(library(group, artifact, &out));
    }
    for (group, artifacts) in ROBOLECTRIC {
        libraries.extend(artifacts.iter().map(|a| library(group, a, &out)));
    }
    libraries.push(android_jar());
    let compiled = kotlinc(&libraries, &["-nowarn"], &out.join("classes"), &files);
    if !compiled.status.success() {
        let _ = std::fs::remove_dir_all(&out);
        return Err(format!("compiling: {}", report(&compiled)));
    }
    let res = out.join("res");
    std::fs::create_dir_all(&res).unwrap();
    std::fs::write(res.join("robolectric.properties"), "sdk=35\n").unwrap();
    let mut classpath = vec![out.join("classes"), res];
    classpath.extend(libraries);
    let ran = Command::new(java())
        .arg("-cp")
        .arg(join_paths(&classpath))
        .arg("org.junit.runner.JUnitCore")
        .args(KOTLIN_TESTS.iter().map(|(_, _, class)| *class))
        .output()
        .expect("java");
    let _ = std::fs::remove_dir_all(&out);
    if ran.status.success() {
        Ok(report(&ran))
    } else {
        Err(report(&ran))
    }
}

/// `source` with each anchor, present exactly once, replaced.
fn mutated(mut source: String, edits: &[(&str, &str)]) -> String {
    for (anchor, replacement) in edits {
        assert_eq!(source.matches(anchor).count(), 1, "{anchor}");
        source = source.replace(anchor, replacement);
    }
    source
}

const KOTLIN_TEST_COUNT: usize = 39;

#[test]
#[ignore = "needs a JDK, a Kotlin compiler, Robolectric and Android 15's instrumented platform"]
fn kotlin_unit_tests_pass_under_robolectric() {
    let report = run_kotlin_tests("pass", &|_, _, source| source).unwrap();
    let ok = report.lines().find(|l| l.starts_with("OK ("));
    let expected = format!("OK ({KOTLIN_TEST_COUNT} tests)");
    assert_eq!(ok, Some(expected.as_str()), "{report}");
    println!("Kotlin unit tests under Robolectric: {}", ok.unwrap());
}

/// One fix removed from a package's adapter: the edits that remove it, the Kotlin test and
/// failure message that refuse it, and how many tests fail in all.
struct Seed {
    tag: &'static str,
    dir: &'static str,
    edits: &'static [(&'static str, &'static str)],
    test: &'static str,
    message: &'static str,
    failures: usize,
}

const SEEDS: &[Seed] = &[
    // An application-context launch starts its Custom Tab without a task, which Android refuses.
    Seed {
        tag: "auth-session-new-task",
        dir: "auth-session",
        edits: &[(
            "    if (!hasActivityContext(context)) customTabsIntent.intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)\n",
            "",
        )],
        test: "theDefaultLauncherStartsANewTaskFromTheApplicationContext",
        message: "outside of an Activity context requires the FLAG_ACTIVITY_NEW_TASK flag",
        failures: 1,
    },
    // Launchers unregister on whichever thread destroy() came from.
    Seed {
        tag: "photos-off-main",
        dir: "photos",
        edits: &[("            unregisterOnMain(single, multi)\n", "            single?.unregister()\n            multi?.unregister()\n")],
        test: "destroyOffTheMainThreadSettlesThePickAndUnregisters",
        message: "destroy() off the main thread threw",
        failures: 1,
    },
    // Removing launcher unregistration entirely leaks both registrations.
    Seed {
        tag: "photos-skip-unregister",
        dir: "photos",
        edits: &[("            unregisterOnMain(single, multi)\n", "")],
        test: "destroyOffTheMainThreadSettlesThePickAndUnregisters",
        message: "both launchers must unregister during destroy()",
        failures: 1,
    },
    // destroy() leaves a sign-in the provider never answers suspended.
    Seed {
        tag: "sign-in-destroy",
        dir: "sign-in",
        edits: &[(
            "        activeRequest.getAndSet(null)?.failDestroyed(\n            IllegalStateException(\"$PACKAGE_ID session is destroyed\"),\n        )\n",
            "",
        )],
        test: "destroyEndsASignInTheProviderNeverAnswers",
        message: "a sign-in the provider never answered outlived destroy()",
        failures: 2,
    },
    // Delayed cleanup from an earlier sign-in unconditionally wipes a later request's slot.
    Seed {
        tag: "sign-in-stale-clear",
        dir: "sign-in",
        edits: &[(
            "        } finally {\n            activeRequest.compareAndSet(active, null)\n        }\n",
            "        } finally {\n            activeRequest.set(null)\n        }\n",
        )],
        test: "aCompletedRequestCannotStrandASubsequentRequestOnDestroy",
        message: "second sign-in was stranded after first request's delayed cleanup",
        failures: 1,
    },
    // An MPEG_4 recording claims crash-safe fragmented framing it does not have.
    Seed {
        tag: "media-fragmented",
        dir: "media",
        edits: &[(
            "fragmentedMp4 = false)",
            "fragmentedMp4 = true)",
        )],
        test: "aRecordingDoesNotClaimFragmentedFraming",
        message: "an MPEG_4 recording claimed fragmented MP4 framing",
        failures: 1,
    },
    // A reminder the OS would drop is accepted and dropped without a word.
    Seed {
        tag: "notifications-deliverable",
        dir: "notifications",
        edits: &[("            requireDeliverable(reminder.channelId)\n", "")],
        test: "aReminderTheOsWouldDropIsRefusedAndLeavesNoRecord",
        message: "a reminder was accepted while notifications are off",
        failures: 1,
    },
    // A blocked channel or blocked channel group is silently accepted.
    Seed {
        tag: "notifications-blocked-channel-group",
        dir: "notifications",
        edits: &[(
            "        if (groupId != null) {\n            check(manager.getNotificationChannelGroup(groupId)?.isBlocked != true) {\n                \"PermissionDenied: notification channel group $groupId for channel $channelId is blocked; enable it in Settings\"\n            }\n        }\n",
            "",
        )],
        test: "aReminderTheOsWouldDropIsRefusedAndLeavesNoRecord",
        message: "a reminder in a blocked channel group was accepted",
        failures: 1,
    },
    // A partition WebView still holds is refused with the raw in-use error, not by name.
    Seed {
        tag: "webview-partition-in-use",
        dir: "webview",
        edits: &[(
            "    } catch (inUse: IllegalStateException) {\n",
            "    } catch (inUse: UnsupportedOperationException) {\n",
        )],
        test: "aPartitionInUseIsRefusedByNameAndAReleasedOneIsDeleted",
        message: "an in-use partition was not refused by name with nothing deleted",
        failures: 1,
    },
    // A second destroy while teardown is still erasing reports completion early.
    Seed {
        tag: "webview-second-destroy-early",
        dir: "webview",
        edits: &[(
            "        if (teardownFinished) {\n            onDone?.invoke()\n            return\n        }\n        if (onDone != null) {\n            teardownWaiters += onDone\n        }\n        if (destroyed) {\n            return\n        }\n",
            "        if (destroyed) {\n            onDone?.invoke()\n            return\n        }\n        if (onDone != null) {\n            teardownWaiters += onDone\n        }\n",
        )],
        test: "aSecondDestroyWhileTeardownIsInProgressWaitsForTheSameCompletion",
        message: "second destroy reported completion while first teardown was in progress",
        failures: 1,
    },
    // Reporting completion before both cookie and browsing-data callbacks finish is refused.
    Seed {
        tag: "webview-teardown-early-done",
        dir: "webview",
        edits: &[(
            "        if (remaining.decrementAndGet() == 0) onDone()\n",
            "        onDone()\n",
        )],
        test: "browsingDataClearWaitsForBothCookieAndProfileErasureCallbacks",
        message: "completion fired while",
        failures: 1,
    },
    // A profile WebView still holds is deleted unguarded; its refusal ends the app.
    Seed {
        tag: "webview-in-use",
        dir: "webview",
        edits: &[(
            "        } catch (_: IllegalStateException) {\n            false\n        }\n",
            "        } finally {\n        }\n",
        )],
        test: "theSweepDeletesReleasedEphemeralProfilesAndSkipsOnesInUse",
        message: "Cannot delete in-use profile",
        // The host sweep-token test exercises the same in-use guard.
        failures: 2,
    },
    Seed {
        tag: "notifications",
        dir: "notifications",
        edits: &[(
            "        synchronized(fence) {\n            if (fence.getString(tag, null) != token) return\n",
            "        run {\n            if (fence.getString(tag, null) != token) return\n",
        )],
        test: "destroyReturnsOnlyAfterAPostThatPassedItsCheckIsSwept",
        message: "destroy() returned while a checked post was still to come",
        failures: 1,
    },
    // Two posts whose tags hash alike share one PendingIntent, and the second's extras.
    Seed {
        tag: "notifications-distinct-intents",
        dir: "notifications",
        edits: &[(
            "private fun distinct(intent: Intent, tag: String, slot: String): Intent = intent.setIdentifier(\"$tag/$slot\")\n",
            "private fun distinct(intent: Intent, tag: String, slot: String): Intent = intent\n",
        )],
        test: "postsWhoseTagsHashAlikeKeepTheirOwnTapsAndAlarms",
        message: "a colliding tag's post opened another post",
        failures: 1,
    },
    // A post outside its session's group is bundled by the system, not under the app's summary.
    Seed {
        tag: "notifications-group",
        dir: "notifications",
        edits: &[(
            "child.setGroup(group).setDeleteIntent(onDismiss).build()",
            "child.setDeleteIntent(onDismiss).build()",
        )],
        test: "fourPostsKeepTheirTapsUnderOneSummaryThatNeverAlerts",
        message: "a post outside its session's group",
        failures: 1,
    },
    // The summary alerts beside its child, and again on every update.
    Seed {
        tag: "notifications-summary-silent",
        dir: "notifications",
        edits: &[("        .setGroupAlertBehavior(NotificationCompat.GROUP_ALERT_CHILDREN)\n", "")],
        test: "fourPostsKeepTheirTapsUnderOneSummaryThatNeverAlerts",
        message: "the summary alerts (four posts)",
        failures: 1,
    },
    // The summary stays after its last post is cancelled.
    Seed {
        tag: "notifications-summary-retired",
        dir: "notifications",
        edits: &[("        NotificationManagerCompat.from(context).cancel(group, group.hashCode())\n", "")],
        test: "fourPostsKeepTheirTapsUnderOneSummaryThatNeverAlerts",
        message: "the summary outlived its last post",
        // The dismissal, tap, lagging and mid-post tests need the same cancel.
        failures: 6,
    },
    // An immediate post runs outside the fence's monitor, so a cancel between its child and its
    // summary leaves the summary behind.
    Seed {
        tag: "notifications-post-under-fence",
        dir: "notifications",
        edits: &[(
            "                synchronized(liveAlarms(context)) {\n                    postGrouped(",
            "                run {\n                    postGrouped(",
        )],
        test: "aCancelDuringAnImmediatePostWaitsForItAndLeavesNoSummary",
        message: "cancelLocal returned while a post was half made",
        failures: 1,
    },
    // The summary is kept while the system's active notifications, which apply a cancel later,
    // still show a post just cancelled.
    Seed {
        tag: "notifications-summary-recorded-posts",
        dir: "notifications",
        edits: &[(
            "    if (recorded.keys == gone) {\n",
            "    if (active.none { it.notification.group == group && it.notification.flags and android.app.Notification.FLAG_GROUP_SUMMARY == 0 }) {\n",
        )],
        test: "theSummaryGoesWithTheLastPostWhileTheSystemStillShowsCancelledOnes",
        message: "the summary outlived its session's last post",
        failures: 1,
    },
    // A post the user dismissed stays recorded, so the summary outlives the last one.
    Seed {
        tag: "notifications-dismissal-ignored",
        dir: "notifications",
        edits: &[("        if (intent.action == DISMISSED_ACTION) return onDismissed(context, intent)\n", "")],
        test: "aPostTheUserDismissesIsForgottenAndTheSummaryGoesWithTheLast",
        message: "the summary outlived its session's last dismissed post",
        failures: 1,
    },
    // A dismissal that arrives after its post was made again forgets the new post.
    Seed {
        tag: "notifications-dismissal-stale",
        dir: "notifications",
        edits: &[(
            "            val posted = postedTags(context)\n            if (posted.all[tag] == post) posted.edit().remove(tag).commit()\n            settleSummary(context, intent.getLongExtra(",
            "            val posted = postedTags(context)\n            posted.edit().remove(tag).commit()\n            settleSummary(context, intent.getLongExtra(",
        )],
        test: "aPostTheUserDismissesIsForgottenAndTheSummaryGoesWithTheLast",
        message: "the summary went while a post made again remained",
        failures: 1,
    },
    // A post a tap auto-cancelled, which sends no delete intent, stays recorded.
    Seed {
        tag: "notifications-gone-kept",
        dir: "notifications",
        edits: &[(
            "    val gone = recorded.filter { (tag, post) -> tag !in shown && post is Long && post <= applied }.keys\n",
            "    val gone = emptySet<String>()\n",
        )],
        test: "aPostATapRemovedIsForgottenWhenAnotherIsCancelled",
        message: "the summary outlived its session's last post after a tap removed another",
        failures: 2,
    },
    // A post the system has not yet applied counts as gone.
    Seed {
        tag: "notifications-gone-unapplied",
        dir: "notifications",
        edits: &[("tag !in shown && post is Long && post <= applied", "tag !in shown && post is Long")],
        test: "theSummaryStaysWithAPostTheSystemHasNotYetShown",
        message: "the summary went while a post the system had not yet shown remained",
        failures: 1,
    },
    Seed {
        tag: "photos-await",
        dir: "photos",
        edits: &[("        inFlight?.done?.await()\n", "")],
        test: "destroyWaitsUntilAClaimedPickIsDelivered",
        message: "destroy() returned while a claimed pick was being delivered",
        // The two-destroy race relies on the same wait.
        failures: 2,
    },
    // The pick a `destroy()` won belongs to that call alone, so a teardown by another call
    // drops it.
    Seed {
        tag: "photos-claim",
        dir: "photos",
        edits: &[
            (
                "    fun destroy() {\n        val inFlight = synchronized(stateMonitor) {",
                "    fun destroy() {\n        var mine: PendingPick? = null\n        val inFlight = synchronized(stateMonitor) {",
            ),
            (
                "                destroyClaimed = pending?.let { claimLocked(it.id) }\n",
                "                mine = pending?.let { claimLocked(it.id) }\n",
            ),
            (
                "        inFlight?.done?.await()\n        tearDown()\n",
                "        inFlight?.done?.await()\n        synchronized(stateMonitor) { destroyClaimed = mine }\n        tearDown()\n",
            ),
        ],
        test: "aPickPendingWhenTwoDestroysRaceIsSettledExactlyOnce",
        message: "a pick pending across two destroys was settled 0 times",
        failures: 1,
    },
    // A `destroy()` inside the callback tears down at once.
    Seed {
        tag: "photos-reentrant",
        dir: "photos",
        edits: &[(
            "                teardownDeferred = true\n                return\n",
            "                return tearDown()\n",
        )],
        test: "destroyInsideTheSuccessCallbackDeletesFilesOnlyAfterItReturns",
        message: "destroy() inside the callback deleted the file it was reading",
        failures: 1,
    },
    Seed {
        tag: "background-restore",
        dir: "background",
        edits: &[(
            "                putPrior(restore, request.taskId, prior)\n",
            "",
        )],
        test: "registerSyncIsIdempotentEnforcesInitialDelayAndSurvivesSceneDestroy",
        message: "a failed enqueue took ownership",
        failures: 1,
    },
    // An interrupt ends the wait for WorkManager's result.
    Seed {
        tag: "background-interrupt",
        dir: "background",
        edits: &[(
            "            } catch (_: InterruptedException) {\n                interrupted = true\n            }\n",
            "            } catch (stop: InterruptedException) {\n                throw stop\n            }\n",
        )],
        test: "anInterruptedEnqueueThatSucceedsKeepsStateAndRestoresInterruptFlag",
        message: "interrupted enqueue reported failure",
        failures: 1,
    },
    // The rollback's commit result is ignored.
    Seed {
        tag: "background-commit",
        dir: "background",
        edits: &[(
            "                if (!restore.commit()) {\n",
            "                if (!restore.commit() && false) {\n",
        )],
        test: "aRollbackThatCannotBeCommittedIsReportedAndRetriedBeforeNextWrite",
        message: "a failed rollback went unreported",
        failures: 1,
    },
    // Idempotent registerSync re-enqueues on every repeat call instead of returning early.
    Seed {
        tag: "background-idempotent",
        dir: "background",
        edits: &[(
            "            if (priorAccount == request.accountId && priorSpec == specString) {\n                if (!owners.getBoolean(pendingConfirmKey(request.taskId), false)) {\n                    return\n                }\n            }\n",
            "",
        )],
        test: "registerSyncIsIdempotentEnforcesInitialDelayAndSurvivesSceneDestroy",
        message: "expected:<1> but was:<2>",
        // Both registerSyncIsIdempotent... and registrationTokenActiveAttempt... assert idempotency.
        failures: 2,
    },
    // Later longer one-shot delay overwrites an earlier pending one-shot due time.
    Seed {
        tag: "background-min-due",
        dir: "background",
        edits: &[(
            "            val effectiveDue = minOf(existingDue, desiredDue)\n",
            "            val effectiveDue = desiredDue\n",
        )],
        test: "requestSyncPreservesEarliestDueSupportsNetworkAnyAndClearsInFlightOnProcessRestart",
        message: "expected:<5000> but was:<60000>",
        // Three tests assert earliest-due preservation via the same minOf line.
        failures: 3,
    },
    // Sign-out skips bumping durable accountPartitionEpoch.
    Seed {
        tag: "background-signout-epoch",
        dir: "background",
        edits: &[(
            "        val nextEpoch = maxOf(owners.getLong(epochKey, 0L), inMemoryAccountEpochs[accountId] ?: 0L) + 1L\n",
            "        val nextEpoch = maxOf(owners.getLong(epochKey, 0L), inMemoryAccountEpochs[accountId] ?: 0L)\n",
        )],
        test: "signOutBumpsDurableAccountPartitionEpochAndCancelsAccountTag",
        message: "expected:<1> but was:<0>",
        // Both signOutBumpsDurable... and aRollbackThatCannotBeCommitted... (soper callback-first) assert epoch bump.
        failures: 2,
    },
    // Scene destroy cancels app-owned WorkManager schedules.
    Seed {
        tag: "background-destroy-wipes",
        dir: "background",
        edits: &[(
            "    fun destroy() {\n        rwLock.write { destroyed = true }\n    }\n",
            "    fun destroy() {\n        rwLock.write { destroyed = true }\n        coordinator.unregisterSync(\"telemetry\")\n    }\n",
        )],
        test: "registerSyncIsIdempotentEnforcesInitialDelayAndSurvivesSceneDestroy",
        message: "scene destroy canceled app-owned work",
        failures: 1,
    },
    // Successor keys are cleared before the follow-up WorkManager enqueue succeeds.
    Seed {
        tag: "background-successor-early-clear",
        dir: "background",
        edits: &[(
            "            scheduler.enqueueUniqueOneTimeWork(\n                ExactBackgroundSession.uniqueOneShotWorkName(taskId),\n                ExistingWorkPolicy.REPLACE,\n                next.work,\n            )\n",
            "            clearSuccessorLocked(taskId)\n            scheduler.enqueueUniqueOneTimeWork(\n                ExactBackgroundSession.uniqueOneShotWorkName(taskId),\n                ExistingWorkPolicy.REPLACE,\n                next.work,\n            )\n",
        )],
        test: "aFailedSuccessorEnqueuePreservesDurableSuccessorDemand",
        message: "failed follow-up enqueue dropped durable successor demand",
        // Both aFailedSuccessorEnqueue... and aRollbackThatCannotBeCommitted... assert pre-enqueue durability.
        failures: 2,
    },
];

/// Fast static guard verifying every Android seed anchor matches its Kotlin adapter once and
/// every named test exists in `KOTLIN_TESTS` (so seed drift never hides when Robolectric is skipped).
#[test]
fn android_seed_anchors_and_test_count_stay_synchronized() {
    let root = modules_root().join("packages");
    let total_tests: usize = KOTLIN_TESTS
        .iter()
        .map(|(dir, rel, _)| {
            let src = std::fs::read_to_string(root.join(dir).join(rel)).unwrap();
            src.matches("@Test").count()
        })
        .sum();
    assert_eq!(total_tests, KOTLIN_TEST_COUNT);
    for seed in SEEDS {
        let pkg_dir = root.join(seed.dir).join("android");
        let kotlin_sources: Vec<String> = std::fs::read_dir(&pkg_dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.path().extension().and_then(|s| s.to_str()) == Some("kt"))
            .map(|e| std::fs::read_to_string(e.path()).unwrap())
            .collect();
        let matching_files = kotlin_sources
            .iter()
            .filter(|src| seed.edits.iter().all(|(a, _)| src.matches(a).count() == 1))
            .count();
        assert_eq!(
            matching_files, 1,
            "seed `{}` anchor did not match exactly one Kotlin source file in `{}`",
            seed.tag, seed.dir
        );
        let test_files: Vec<String> = KOTLIN_TESTS
            .iter()
            .filter(|(dir, _, _)| *dir == seed.dir)
            .map(|(dir, rel, _)| std::fs::read_to_string(root.join(dir).join(rel)).unwrap())
            .collect();
        assert!(
            test_files
                .iter()
                .any(|t| t.contains(&format!("fun {}()", seed.test))),
            "seed `{}` names missing Kotlin test `{}()`",
            seed.tag,
            seed.test
        );
    }
}

/// Seeds: each fix removed fails the test written for it.
#[test]
#[ignore = "needs a JDK, a Kotlin compiler, Robolectric and Android 15's instrumented platform"]
fn seeded_teardown_races_fail_their_kotlin_tests() {
    for batch in SEEDS.chunks(4) {
        std::thread::scope(|scope| {
            let runs: Vec<_> = batch
                .iter()
                .map(|seed| {
                    scope.spawn(move || {
                        run_kotlin_tests(&format!("seed-{}", seed.tag), &|d, rel, source| {
                            let applies = seed.edits.iter().all(|(a, _)| source.contains(a));
                            if d == seed.dir && !rel.contains("/test/") && applies {
                                return mutated(source, seed.edits);
                            }
                            source
                        })
                    })
                })
                .collect();
            for (seed, run) in batch.iter().zip(runs) {
                let tag = seed.tag;
                let err = run.join().unwrap().unwrap_err();
                assert!(err.contains(&format!(") {}(", seed.test)), "{tag}: {err}");
                assert!(err.contains(seed.message), "{tag}: {err}");
                let summary = format!(
                    "Tests run: {KOTLIN_TEST_COUNT},  Failures: {}",
                    seed.failures
                );
                assert!(err.contains(&summary), "{tag}: {err}");
                println!("{tag}: refused by {}", seed.test);
            }
        });
    }
}
