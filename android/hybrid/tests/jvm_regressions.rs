//! Host-side JVM harness compiling the Android hybrid Kotlin host in both full and zero-cost
//! stub configurations against `android-36/android.jar` and running
//! `exact.android.AndroidHybridRegressionTest` (`LLP 1177.010` W1 executable check).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("canonical repo root")
}

fn find_kotlinc() -> Option<PathBuf> {
    if let Ok(path) = std::env::var("KOTLINC") {
        let p = PathBuf::from(path);
        if p.is_file() {
            return Some(p);
        }
    }
    let home = std::env::var("HOME").unwrap_or_default();
    for cand in [
        PathBuf::from(
            "/Applications/Android Studio.app/Contents/plugins/Kotlin/kotlinc/bin/kotlinc",
        ),
        PathBuf::from(&home).join(".local/kotlinc/bin/kotlinc"),
    ] {
        if cand.is_file() {
            return Some(cand);
        }
    }
    let which = Command::new("sh")
        .args(["-c", "command -v kotlinc"])
        .output()
        .ok()?;
    if which.status.success() {
        let s = String::from_utf8_lossy(&which.stdout).trim().to_owned();
        if !s.is_empty() {
            return Some(PathBuf::from(s));
        }
    }
    None
}

fn find_android_jar() -> Option<PathBuf> {
    let home = std::env::var("HOME").unwrap_or_default();
    let sdk = std::env::var("ANDROID_HOME")
        .or_else(|_| std::env::var("ANDROID_SDK_ROOT"))
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from(home).join("Library/Android/sdk"));
    let jar = sdk.join("platforms/android-36/android.jar");
    jar.is_file().then_some(jar)
}

fn collect_files(dir: &Path, ext: &str, exclude_suffix: Option<&str>, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.filter_map(|e| e.ok().map(|d| d.path())).collect();
    paths.sort();
    for path in paths {
        if path.is_dir() {
            collect_files(&path, ext, exclude_suffix, out);
        } else if path.extension().and_then(|s| s.to_str()) == Some(ext) {
            let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
            if exclude_suffix.is_none_or(|suf| !name.ends_with(suf)) {
                out.push(path);
            }
        }
    }
}

fn run_checked(cmd: &mut Command, label: &str) -> String {
    let out = cmd
        .output()
        .unwrap_or_else(|e| panic!("failed to spawn {label}: {e}"));
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(
        out.status.success(),
        "{label} failed ({}):\nstdout:\n{stdout}\nstderr:\n{stderr}",
        out.status
    );
    stdout
}

struct TempDir(PathBuf);
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
#[ignore = "compiles Android hybrid Kotlin host against android-36/android.jar and runs AndroidHybridRegressionTest on the JVM"]
fn android_hybrid_kotlin_compiles_full_and_stub_and_passes_jvm_regressions() {
    let javac_major = Command::new("javac")
        .arg("-version")
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| {
            let text = format!(
                "{} {}",
                String::from_utf8_lossy(&o.stdout),
                String::from_utf8_lossy(&o.stderr)
            );
            text.split_whitespace()
                .nth(1)
                .and_then(|ver| ver.split('.').next())
                .and_then(|major| major.parse::<u32>().ok())
        });
    if javac_major.is_none_or(|v| v < 17) {
        eprintln!(
            "Android JVM test unavailable (exit 77): javac >= 17 required (found {javac_major:?})"
        );
        std::process::exit(77);
    }
    let Some(kotlinc) = find_kotlinc() else {
        eprintln!("Android JVM test unavailable (exit 77): kotlinc not found");
        std::process::exit(77);
    };
    let Some(android_jar) = find_android_jar() else {
        eprintln!(
            "Android JVM test unavailable (exit 77): platforms/android-36/android.jar not found"
        );
        std::process::exit(77);
    };
    let kotlinc = fs::canonicalize(&kotlinc).unwrap_or(kotlinc);
    let Some(stdlib) = std::env::var("KOTLIN_STDLIB")
        .map(PathBuf::from)
        .ok()
        .filter(|p| p.is_file())
        .or_else(|| {
            let prefix = kotlinc.parent()?.parent()?;
            [
                prefix.join("lib/kotlin-stdlib.jar"),
                prefix.join("libexec/lib/kotlin-stdlib.jar"),
            ]
            .into_iter()
            .find(|p| p.is_file())
        })
    else {
        eprintln!(
            "Android JVM test unavailable (exit 77): kotlin-stdlib.jar not found beside {}",
            kotlinc.display()
        );
        std::process::exit(77);
    };

    let root = repo_root();
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let stage = TempDir(
        std::env::temp_dir().join(format!("exact-android-jvm-{}-{nanos}", std::process::id())),
    );
    let shell_classes = stage.0.join("shell-classes");
    let stub_android_classes = stage.0.join("stub-android-classes");
    let full_classes = stage.0.join("full-classes");
    let stub_classes = stage.0.join("stub-classes");
    let stub_video_classes = stage.0.join("stub-video-classes");
    for d in [
        &shell_classes,
        &stub_android_classes,
        &full_classes,
        &stub_classes,
        &stub_video_classes,
    ] {
        fs::create_dir_all(d).unwrap();
    }

    let mut shell_java = Vec::new();
    collect_files(
        &root.join("android/shell/java"),
        "java",
        None,
        &mut shell_java,
    );
    run_checked(
        Command::new("javac")
            .args(["--release", "17", "-cp"])
            .arg(&android_jar)
            .arg("-d")
            .arg(&shell_classes)
            .args(&shell_java),
        "javac android/shell/java",
    );

    let mut jvm_stubs = Vec::new();
    collect_files(
        &root.join("android/hybrid/tests/jvm/stubs"),
        "java",
        None,
        &mut jvm_stubs,
    );
    run_checked(
        Command::new("javac")
            .args(["--release", "17", "-cp"])
            .arg(&android_jar)
            .arg("-d")
            .arg(&stub_android_classes)
            .args(&jvm_stubs),
        "javac jvm stubs",
    );

    let mut full_kt = Vec::new();
    collect_files(
        &root.join("android/hybrid/app/src/main/java"),
        "kt",
        Some("Stub.kt"),
        &mut full_kt,
    );
    full_kt.push(root.join("android/hybrid/app/src/main/java/exact/android/ExactProtocolStub.kt"));
    full_kt.push(root.join("modules/packages/clipboard/android/ClipboardText.kt"));
    full_kt.push(root.join("android/hybrid/tests/jvm/AndroidHybridRegressionTest.kt"));
    full_kt.push(root.join("android/hybrid/tests/jvm/GeometryProjectionTest.kt"));
    full_kt.push(root.join("android/hybrid/tests/jvm/ScrollSnapTest.kt"));
    full_kt.push(root.join("android/hybrid/tests/jvm/Wave3AccessibilityTest.kt"));
    full_kt.push(root.join("android/hybrid/tests/jvm/DatePickerTest.kt"));
    full_kt.push(root.join("android/hybrid/tests/jvm/VideoCanvasTest.kt"));
    full_kt.push(root.join("android/hybrid/tests/jvm/WallClockTest.kt"));
    let full_cp = format!("{}:{}", android_jar.display(), shell_classes.display());
    run_checked(
        Command::new(&kotlinc)
            .args(["-jvm-target", "17", "-cp", &full_cp])
            .args(&full_kt)
            .arg("-d")
            .arg(&full_classes),
        "kotlinc full + AndroidHybridRegressionTest",
    );

    let mut stub_kt = Vec::new();
    for entry in fs::read_dir(root.join("android/hybrid/app/src/main/java/exact/android")).unwrap()
    {
        let p = entry.unwrap().path();
        if p.extension().and_then(|s| s.to_str()) == Some("kt") {
            let name = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
            if name != "Tier2Shaper.kt" {
                stub_kt.push(p);
            }
        } else if p.is_dir() {
            let mut sub = Vec::new();
            collect_files(&p, "kt", None, &mut sub);
            stub_kt.extend(sub.into_iter().filter(|f| {
                f.file_name()
                    .and_then(|s| s.to_str())
                    .is_some_and(|n| n.ends_with("Stub.kt"))
            }));
        }
    }
    stub_kt.sort();
    run_checked(
        Command::new(&kotlinc)
            .args(["-jvm-target", "17", "-cp"])
            .arg(&android_jar)
            .args(&stub_kt)
            .arg("-d")
            .arg(&stub_classes),
        "kotlinc core stub variant",
    );

    // Compile behavioral plain-app tests against `stub_classes` (`EXACT_NATIVE_VIEWS_ENABLED = false`),
    // then delete the inline-only stub facade class (mirroring `build.sh`) BEFORE executing on `java`
    // to prove zero runtime references to `ExactNativeViewHostStubKt` (no `NoClassDefFoundError` on D8)
    // alongside plain-app occlusion/hit-test/video parity.
    let plain_test_src = stage.0.join("PlainStubParityTest.kt");
    fs::write(
        &plain_test_src,
        r#"package exact.android

import android.view.View

object PlainStubParityTest {
    @JvmStatic
    fun main(args: Array<String>) {
        check(!ROOT_SETTINGS)
        check(!EXACT_NATIVE_VIEWS_ENABLED) { "stub build must compile with EXACT_NATIVE_VIEWS_ENABLED=false" }
        check(!EXACT_WALL_CLOCK) { "stub build must compile with EXACT_WALL_CLOCK=false" }
        check(!SCROLL_SNAP)
        val s = SceneState()
        val rail = SceneNode(4).apply {
            width = 240f
            contentWidth = 720f
            scrollX = 156f
        }
        val scroller = android.widget.OverScroller(null)
        check(!scroller.releaseScroll(s, rail, true, 0f, 50, 1f))
        check(scroller.releaseScroll(s, rail, true, 400f, 50, 1f) && scroller.finalX == 256)
        val p = SceneNode(1).apply {
            kind = KIND_BOX
            width = 200f
            height = 200f
            opacity = 0.5f
            children = intArrayOf(2, 3)
        }
        val vid = SceneNode(2).apply {
            parentId = 1
            kind = KIND_VIDEO
            width = 100f
            height = 100f
        }
        val roundedCover = SceneNode(3).apply {
            parentId = 1
            kind = KIND_BOX
            width = 100f
            height = 100f
            bgColor = 0xFFFF0000.toInt()
            radiusTL = 24f
            radiusTR = 24f
            radiusBR = 24f
            radiusBL = 24f
        }
        s.nodes[1] = p
        s.nodes[2] = vid
        s.nodes[3] = roundedCover
        s.roots = intArrayOf(1)
        // Plain video app keeps accumulated parentAlpha occlusion so rounded cover inside a 0.5 group never retires visible video.
        check(!s.coveredByLaterSibling(2, 0f, 0f, 100f, 100f, strictOpaqueUnrounded = EXACT_NATIVE_VIEWS_ENABLED)) {
            "plain stub build must not retire video under rounded cover inside translucent group"
        }
        check(!s.isOverflowAncestor(1)) { "plain stub build disables overflow ancestry" }
        val btn = SceneNode(4).apply {
            parentId = 1
            kind = KIND_BUTTON
            x = 120f
            y = 10f
            width = 60f
            height = 40f
            flags = FLAG_PRESSABLE
            label = "Tap"
        }
        s.nodes[4] = btn
        p.children = intArrayOf(2, 3, 4)
        check(hitTestScene(s, 0, { null }, 150f, 30f).pressableId == 4) { "plain stub hitTest hits button" }
        check(CanvasAccessibility.hitVirtualAt(s, 150f, 30f, 200f, 200f) == 4) { "plain stub TalkBack hitVirtualAt hits button" }
        check(CanvasAccessibility.hitVirtualAt(s, 50f, 50f, 200f, 200f) == View.NO_ID) { "plain stub TalkBack hitVirtualAt returns NO_ID on non-exposable box" }
        // Plain stub build preserves baseline zero-size occlusion stop and baseline opaque-child check.
        val sZero = SceneState()
        sZero.nodes[1] = SceneNode(1).apply {
            kind = KIND_BOX
            width = 200f
            height = 200f
            children = intArrayOf(2, 3)
        }
        sZero.nodes[2] = SceneNode(2).apply {
            parentId = 1
            kind = KIND_BOX
            width = 80f
            height = 80f
        }
        sZero.nodes[3] = SceneNode(3).apply {
            parentId = 1
            kind = KIND_BOX
            width = 0f
            height = 0f
            children = intArrayOf(4)
        }
        sZero.nodes[4] = SceneNode(4).apply {
            parentId = 3
            kind = KIND_BOX
            width = 80f
            height = 80f
            bgColor = 0xFF000000.toInt()
        }
        sZero.roots = intArrayOf(1)
        check(!sZero.coveredByLaterSibling(2, 0f, 0f, 80f, 80f)) {
            "plain stub build keeps baseline zero-size occlusion early exit"
        }
        val parentBox = SceneNode(10).apply {
            kind = KIND_BOX
            width = 100f
            height = 100f
            children = intArrayOf(11)
        }
        val opaqueChild = SceneNode(11).apply {
            parentId = 10
            kind = KIND_BOX
            width = 100f
            height = 100f
            bgColor = 0xFF000000.toInt()
        }
        val sOcc = SceneState().apply {
            nodes[10] = parentBox
            nodes[11] = opaqueChild
            roots = intArrayOf(10)
        }
        val movedGt = GestureController.TransformState().apply { tx = 40f }
        check(isNodeOccludedByOpaqueChild(sOcc, parentBox, false, 0, false) { if (it == 11) movedGt else null }) {
            "plain stub build keeps baseline opaque-child check"
        }
        println("PlainStubParityTest passed")
    }
}
"#,
    )
    .unwrap();
    let plain_test_classes = stage.0.join("plain-test-classes");
    fs::create_dir_all(&plain_test_classes).unwrap();
    let plain_compile_cp = format!("{}:{}", stub_classes.display(), android_jar.display());
    run_checked(
        Command::new(&kotlinc)
            .args(["-jvm-target", "17", "-cp", &plain_compile_cp])
            .arg(format!("-Xfriend-paths={}", stub_classes.display()))
            .arg(&plain_test_src)
            .arg("-d")
            .arg(&plain_test_classes),
        "kotlinc PlainStubParityTest against stub_classes",
    );
    fs::remove_file(stub_classes.join("exact/android/ExactPickerHostStubKt.class")).unwrap();
    let android = stub_classes.join("exact/android");
    fs::remove_file(android.join("SettingsStubKt.class")).unwrap();
    fs::remove_file(android.join("ScrollSnapStubKt.class")).unwrap();
    assert!(!android.join("SettingsNative.class").exists());
    for (classes, selected) in [(&full_classes, true), (&stub_classes, false)] {
        let app = fs::read(classes.join("exact/android/ExactApplication.class")).unwrap();
        for name in ["SettingsKt", "createApp", "getSharedPreferences"] {
            let present = app.windows(name.len()).any(|part| part == name.as_bytes());
            assert_eq!(present, selected, "{name} in {classes:?}");
        }
    }
    for facade in [
        "exact/android/ExactNativeViewHostStubKt.class",
        "exact/android/ExactWallClockStubKt.class",
    ] {
        let path = stub_classes.join(facade);
        if path.exists() {
            fs::remove_file(&path).unwrap();
        }
    }
    let plain_run_cp = format!(
        "{}:{}:{}:{}:{}",
        stub_android_classes.display(),
        plain_test_classes.display(),
        stub_classes.display(),
        android_jar.display(),
        stdlib.display(),
    );
    let plain_stdout = run_checked(
        Command::new("java").args(["-cp", &plain_run_cp, "exact.android.PlainStubParityTest"]),
        "java PlainStubParityTest (stub variant with ExactNativeViewHostStubKt.class deleted)",
    );
    assert!(
        plain_stdout.contains("PlainStubParityTest passed"),
        "unexpected PlainStubParityTest output: {plain_stdout}"
    );

    // Compile and run VideoCanvasTest against a plain-video stub variant (real ExactVideoHost.kt +
    // ExactNativeViewHostStub.kt, EXACT_NATIVE_VIEWS_ENABLED = false) with ExactNativeViewHostStubKt.class
    // deleted to prove plain video apps keep full parity and zero native-view runtime dependencies.
    let mut stub_video_kt: Vec<PathBuf> = stub_kt
        .iter()
        .filter(|p| p.file_name().and_then(|s| s.to_str()) != Some("ExactVideoHostStub.kt"))
        .cloned()
        .collect();
    stub_video_kt
        .push(root.join("android/hybrid/app/src/main/java/exact/android/video/ExactVideoHost.kt"));
    stub_video_kt.push(root.join("android/hybrid/tests/jvm/VideoCanvasTest.kt"));
    stub_video_kt.sort();
    run_checked(
        Command::new(&kotlinc)
            .args(["-jvm-target", "17", "-cp"])
            .arg(&android_jar)
            .args(&stub_video_kt)
            .arg("-d")
            .arg(&stub_video_classes),
        "kotlinc plain-video stub variant + VideoCanvasTest",
    );
    fs::remove_file(stub_video_classes.join("exact/android/ExactPickerHostStubKt.class")).unwrap();
    let stub_video_facade =
        stub_video_classes.join("exact/android/ExactNativeViewHostStubKt.class");
    if stub_video_facade.exists() {
        fs::remove_file(&stub_video_facade).unwrap();
    }
    let stub_video_run_cp = format!(
        "{}:{}:{}:{}",
        stub_android_classes.display(),
        stub_video_classes.display(),
        android_jar.display(),
        stdlib.display(),
    );
    let stub_video_stdout = run_checked(
        Command::new("java").args(["-cp", &stub_video_run_cp, "exact.android.VideoCanvasTest"]),
        "java VideoCanvasTest (plain-video stub variant with ExactNativeViewHostStubKt.class deleted)",
    );
    assert!(
        stub_video_stdout.contains("VideoCanvasTest: all 10 suites passed"),
        "unexpected plain-video stub VideoCanvasTest output: {stub_video_stdout}"
    );

    let run_cp = format!(
        "{}:{}:{}:{}:{}",
        stub_android_classes.display(),
        full_classes.display(),
        shell_classes.display(),
        android_jar.display(),
        stdlib.display(),
    );
    let stdout = run_checked(
        Command::new("java")
            .args(["-cp", &run_cp, "exact.android.AndroidHybridRegressionTest"])
            .arg(root.join("android/hybrid/app/proguard-rules.pro")),
        "java AndroidHybridRegressionTest",
    );
    assert!(
        stdout.contains("AndroidHybridRegressionTest passed"),
        "unexpected JVM output: {stdout}"
    );
    let video_stdout = run_checked(
        Command::new("java").args(["-cp", &run_cp, "exact.android.VideoCanvasTest"]),
        "java VideoCanvasTest",
    );
    assert!(
        video_stdout.contains("VideoCanvasTest: all 10 suites passed"),
        "unexpected VideoCanvasTest output: {video_stdout}"
    );
    let wall_clock_stdout = run_checked(
        Command::new("java").args(["-cp", &run_cp, "exact.android.WallClockTest"]),
        "java WallClockTest",
    );
    assert!(
        wall_clock_stdout.contains("WallClockTest passed"),
        "unexpected WallClockTest output: {wall_clock_stdout}"
    );
}

/// Compiles `AppFiles` with five seeded copies, each in a package of its own, and runs
/// `AppFilesTest`, which requires the real reader to pass and each copy to fail.
#[test]
#[ignore = "compiles the Android app file reader with kotlinc and runs AppFilesTest on the JVM"]
fn app_files_resolve_like_apple_and_refuse_each_seed() {
    let Some(kotlinc) = find_kotlinc() else {
        eprintln!("Android JVM test unavailable (exit 77): kotlinc not found");
        std::process::exit(77);
    };
    let root = repo_root().join("android/hybrid");
    let reader = root.join("app/src/main/java/exact/android/images/AppFiles.kt");
    let source = fs::read_to_string(&reader).unwrap();
    let nanos = std::time::UNIX_EPOCH.elapsed().unwrap().as_nanos();
    let stage = TempDir(
        std::env::temp_dir().join(format!("exact-app-files-{}-{nanos}", std::process::id())),
    );
    fs::create_dir_all(&stage.0).unwrap();
    let mut compile = Command::new(kotlinc);
    compile.args(["-jvm-target", "17"]).arg(&reader);
    let seeds = [
        ("dots", r#" || it == "..""#, ""),
        ("backslash", r" || it == '\\'", ""),
        (
            "links",
            "BasicFileAttributes::class.java, LinkOption.NOFOLLOW_LINKS)",
            "BasicFileAttributes::class.java)",
        ),
        ("percent", " || it == '%'", ""),
        ("limit", " || size > limit", ""),
        ("roots", r#"File(cacheDir, "tmp")"#, "cacheDir"),
        ("unmount", "held.keys.retainAll { urlOf(it) in shown }", ""),
        ("misses", "        missed.clear()\n", ""),
    ];
    for (name, from, to) in seeds {
        assert_eq!(source.matches(from).count(), 1, "{name} seed");
        let seeded = source.replacen(
            "package exact.android.images\n",
            &format!("package exact.android.images.{name}\n"),
            1,
        );
        let staged = stage.0.join(format!("{name}.kt"));
        fs::write(&staged, seeded.replacen(from, to, 1)).unwrap();
        compile.arg(staged);
    }
    let jar = stage.0.join("app-files.jar");
    run_checked(
        compile
            .arg(root.join("tests/jvm/AppFilesTest.kt"))
            .args(["-include-runtime", "-d"])
            .arg(&jar),
        "kotlinc AppFiles",
    );
    let stdout = run_checked(
        Command::new("java")
            .arg("-cp")
            .arg(&jar)
            .arg("exact.android.images.AppFilesTest")
            .args(seeds.map(|(name, ..)| name)),
        "java AppFilesTest",
    );
    assert!(stdout.contains("AppFilesTest passed"), "{stdout}");
}
