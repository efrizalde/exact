//! The hybrid JVM check compiles the full host and its stubs against Android 36.
//! The app file reader needs only the JDK and Kotlin.

#[path = "jvm/tools.rs"]
mod tools;

#[cfg(exact_android_open_url)]
mod wire;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("canonical repo root")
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
    let stdout = tools::diagnostic(&out.stdout);
    let stderr = tools::diagnostic(&out.stderr);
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
    let jdk = tools::Jdk::resolve(&["java", "javac"]);
    let android_jar = tools::android_jar(36, false);
    let (kotlinc, stdlib) = tools::kotlin(&jdk);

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
        jdk.command("javac")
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
    collect_files(
        &root.join("android/hybrid/tests/jvm/image_stubs"),
        "java",
        None,
        &mut jvm_stubs,
    );
    run_checked(
        jdk.command("javac")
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
    full_kt.push(root.join("android/hybrid/tests/jvm/url/Grants.kt"));
    full_kt.push(root.join("android/hybrid/tests/jvm/GeometryProjectionTest.kt"));
    full_kt.push(root.join("android/hybrid/tests/jvm/GrowingFieldTest.kt"));
    full_kt.push(root.join("android/hybrid/tests/jvm/ListRevealsTest.kt"));
    full_kt.push(root.join("android/hybrid/tests/jvm/ScrollSnapTest.kt"));
    full_kt.push(root.join("android/hybrid/tests/jvm/Wave3AccessibilityTest.kt"));
    full_kt.push(root.join("android/hybrid/tests/jvm/DatePickerTest.kt"));
    full_kt.push(root.join("android/hybrid/tests/jvm/ImageEventsTest.kt"));
    full_kt.push(root.join("android/hybrid/tests/jvm/VideoCanvasTest.kt"));
    full_kt.push(root.join("android/hybrid/tests/jvm/ListPlacementTest.kt"));
    full_kt.push(root.join("android/hybrid/tests/jvm/WallClockTest.kt"));
    full_kt.push(root.join("android/hybrid/tests/jvm/VideoControlsTest.kt"));
    full_kt.push(root.join("android/hybrid/tests/jvm/DialogSheetTest.kt"));
    full_kt.push(root.join("android/hybrid/tests/jvm/GradientCanvasTest.kt"));
    let full_cp = std::env::join_paths([&android_jar, &shell_classes, &stdlib]).unwrap();
    run_checked(
        kotlinc()
            .args(["-jvm-target", "17", "-no-stdlib", "-no-reflect", "-cp"])
            .arg(&full_cp)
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
                    .is_some_and(|n| n.ends_with("Stub.kt") && n != "ExactVideoControlsStub.kt")
            }));
        }
    }
    stub_kt.sort();
    let stub_cp = std::env::join_paths([&android_jar, &stdlib]).unwrap();
    run_checked(
        kotlinc()
            .args(["-jvm-target", "17", "-no-stdlib", "-no-reflect", "-cp"])
            .arg(&stub_cp)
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
        check(!EXACT_FIELD_SIZING_ENABLED) { "stub build must compile with EXACT_FIELD_SIZING_ENABLED=false" }
        check(!EXACT_WALL_CLOCK) { "stub build must compile with EXACT_WALL_CLOCK=false" }
        check(!SCROLL_SNAP)
        check(!LIST_REVEALS && !FIELD_COMMANDS)
        val s = SceneState()
        val empty = java.nio.ByteBuffer.allocate(45).order(java.nio.ByteOrder.LITTLE_ENDIAN)
        check(s.applyDelta(empty.putLong(1L).putInt(1).put(1.toByte()).array()) == null)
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
        check(!s.gradients.hasGradient(1) && !s.gradients.isOpaque(1)) { "plain stub build disables gradients" }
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
    let plain_compile_cp = std::env::join_paths([&stub_classes, &android_jar, &stdlib]).unwrap();
    run_checked(
        kotlinc()
            .args(["-jvm-target", "17", "-no-stdlib", "-no-reflect", "-cp"])
            .arg(&plain_compile_cp)
            .arg(format!("-Xfriend-paths={}", stub_classes.display()))
            .arg(&plain_test_src)
            .arg("-d")
            .arg(&plain_test_classes),
        "kotlinc PlainStubParityTest against stub_classes",
    );
    fs::remove_file(stub_classes.join("exact/android/ExactPickerHostStubKt.class")).unwrap();
    fs::remove_file(stub_classes.join("exact/android/ListRevealsStubKt.class")).unwrap();
    for class in ["PlacementStubKt", "PlacementStub", "PlacementNative"] {
        fs::remove_file(stub_classes.join(format!("exact/android/{class}.class"))).unwrap();
    }
    fs::remove_file(stub_classes.join("exact/android/FieldCommandsStubKt.class")).unwrap();
    let android = stub_classes.join("exact/android");
    fs::remove_file(android.join("SceneCommandsKt.class")).unwrap();
    fs::remove_file(android.join("SettingsStubKt.class")).unwrap();
    fs::remove_file(android.join("OpenUrlStubKt.class")).unwrap();
    fs::remove_file(android.join("ScrollSnapStubKt.class")).unwrap();
    assert!(!android.join("SettingsNative.class").exists());
    // D8 keeps unused methods and the callbacks Kotlin generates for them.
    for entry in fs::read_dir(&android).unwrap() {
        let file = entry.unwrap().path();
        if file.extension().is_some_and(|ext| ext == "class") {
            let bytes = fs::read(&file).unwrap();
            for name in [
                "readSceneCommands",
                "applyFieldCommand",
                "focusCommand",
                "FieldCommandsStubKt",
                "ListRevealsStubKt",
            ] {
                assert!(
                    !bytes
                        .windows(name.len())
                        .any(|part| part == name.as_bytes()),
                    "plain host retained {name} in {file:?}"
                );
            }
        }
    }
    for (classes, selected) in [(&full_classes, true), (&stub_classes, false)] {
        let host = classes.join("exact/android");
        for name in ["GrowingEditText.class", "OpenUrlNative.class"] {
            assert_eq!(host.join(name).exists(), selected, "{name} in {classes:?}");
        }
        // Source maps name the inline stub even when no instruction calls it.
        let activity = run_checked(
            jdk.command("javap")
                .args(["-p", "-c"])
                .arg(host.join("ExactActivity.class")),
            "javap ExactActivity",
        );
        assert_eq!(activity.contains("OpenUrlKt.drainOpenUrls:"), selected);
        assert!(!activity.contains("OpenUrlStubKt."));
        let app = fs::read(host.join("ExactApplication.class")).unwrap();
        for name in ["SettingsKt", "createApp", "getSharedPreferences"] {
            let present = app.windows(name.len()).any(|part| part == name.as_bytes());
            assert_eq!(present, selected, "{name} in {classes:?}");
        }
    }
    for facade in [
        "exact/android/ExactNativeViewHostStubKt.class",
        "exact/android/ExactWallClockStubKt.class",
        "exact/android/GrowingFieldStubKt.class",
    ] {
        let path = stub_classes.join(facade);
        if path.exists() {
            fs::remove_file(&path).unwrap();
        }
    }
    let image_classes = stage.0.join("image-classes");
    let java = root.join("android/hybrid/app/src/main/java/exact/android");
    let mut image_kt = stub_kt.clone();
    image_kt.retain(|p| !p.ends_with("ImageStoreStub.kt") && !p.ends_with("ExactSymbolStub.kt"));
    image_kt.push(java.join("symbols/ExactSymbolRenderer.kt"));
    image_kt.push(java.join("images/AppFiles.kt"));
    image_kt.push(java.join("images/ImageStore.kt"));
    image_kt.push(java.join("images/ImageDiskCache.kt"));
    image_kt.push(root.join("android/hybrid/compile/ImageResultsStub.kt"));
    run_checked(
        kotlinc()
            .args(["-jvm-target", "17", "-no-stdlib", "-no-reflect", "-cp"])
            .arg(&stub_cp)
            .args(&image_kt)
            .arg("-d")
            .arg(&image_classes),
        "kotlinc images without handlers",
    );
    fs::remove_file(image_classes.join("exact/android/images/ImageResultsStubKt.class")).unwrap();
    for classes in [&stub_classes, &image_classes] {
        fs::remove_file(classes.join("exact/android/ImageEventsStubKt.class")).unwrap();
        let mut plain_classes = Vec::new();
        collect_files(classes, "class", None, &mut plain_classes);
        for class in plain_classes {
            let bytes = fs::read(&class).unwrap();
            for absent in [
                "ImageEventsStubKt",
                "ImageResultsStubKt",
                "ImageResults",
                "ImageRequest",
                "bindImageEvents",
            ] {
                assert!(
                    !bytes.windows(absent.len()).any(|s| s == absent.as_bytes()),
                    "plain app references {absent} in {class:?}"
                );
            }
        }
    }
    let plain_run_cp = std::env::join_paths([
        &stub_android_classes,
        &plain_test_classes,
        &stub_classes,
        &android_jar,
        &stdlib,
    ])
    .unwrap();
    let plain_stdout = run_checked(
        jdk.command("java")
            .arg("-cp")
            .arg(&plain_run_cp)
            .arg("exact.android.PlainStubParityTest"),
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
    stub_video_kt.push(
        root.join("android/hybrid/app/src/main/java/exact/android/video/ExactVideoControlsStub.kt"),
    );
    stub_video_kt
        .push(root.join("android/hybrid/app/src/main/java/exact/android/video/VideoGeometry.kt"));
    stub_video_kt
        .push(root.join("android/hybrid/app/src/main/java/exact/android/video/ExactVideoHost.kt"));
    stub_video_kt.push(root.join("android/hybrid/tests/jvm/VideoCanvasTest.kt"));
    stub_video_kt.sort();
    run_checked(
        kotlinc()
            .args(["-jvm-target", "17", "-no-stdlib", "-no-reflect", "-cp"])
            .arg(&stub_cp)
            .args(&stub_video_kt)
            .arg("-d")
            .arg(&stub_video_classes),
        "kotlinc plain-video stub variant + VideoCanvasTest",
    );
    fs::remove_file(stub_video_classes.join("exact/android/ExactPickerHostStubKt.class")).unwrap();
    fs::remove_file(stub_video_classes.join("exact/android/ListRevealsStubKt.class")).unwrap();
    fs::remove_file(stub_video_classes.join("exact/android/FieldCommandsStubKt.class")).unwrap();
    fs::remove_file(stub_video_classes.join("exact/android/SceneCommandsKt.class")).unwrap();
    fs::remove_file(stub_video_classes.join("exact/android/ScrollSnapStubKt.class")).unwrap();
    let stub_video_facade =
        stub_video_classes.join("exact/android/ExactNativeViewHostStubKt.class");
    if stub_video_facade.exists() {
        fs::remove_file(&stub_video_facade).unwrap();
    }
    let stub_video_growing_facade =
        stub_video_classes.join("exact/android/GrowingFieldStubKt.class");
    if stub_video_growing_facade.exists() {
        fs::remove_file(&stub_video_growing_facade).unwrap();
    }
    let stub_video_run_cp = std::env::join_paths([
        &stub_android_classes,
        &stub_video_classes,
        &android_jar,
        &stdlib,
    ])
    .unwrap();
    let stub_video_stdout = run_checked(
        jdk.command("java").arg("-cp").arg(&stub_video_run_cp).arg("exact.android.VideoCanvasTest"),
        "java VideoCanvasTest (plain-video stub variant with ExactNativeViewHostStubKt.class deleted)",
    );
    assert!(
        stub_video_stdout.contains("VideoCanvasTest: all 10 suites passed"),
        "unexpected plain-video stub VideoCanvasTest output: {stub_video_stdout}"
    );

    let run_cp = std::env::join_paths([
        &stub_android_classes,
        &full_classes,
        &shell_classes,
        &android_jar,
        &stdlib,
    ])
    .unwrap();
    let stdout = run_checked(
        jdk.command("java")
            .arg("-cp")
            .arg(&run_cp)
            .arg("exact.android.AndroidHybridRegressionTest")
            .arg(root.join("android/hybrid/app/proguard-rules.pro")),
        "java AndroidHybridRegressionTest",
    );
    assert!(
        stdout.contains("AndroidHybridRegressionTest passed"),
        "unexpected JVM output: {stdout}"
    );
    run_checked(
        jdk.command("java")
            .arg("-cp")
            .arg(&run_cp)
            .arg("exact.android.ListPlacementTest"),
        "java ListPlacementTest",
    );
    let video_stdout = run_checked(
        jdk.command("java")
            .arg("-cp")
            .arg(&run_cp)
            .arg("exact.android.VideoCanvasTest"),
        "java VideoCanvasTest",
    );
    assert!(
        video_stdout.contains("VideoCanvasTest: all 10 suites passed"),
        "unexpected VideoCanvasTest output: {video_stdout}"
    );
    let wall_clock_stdout = run_checked(
        jdk.command("java")
            .arg("-cp")
            .arg(&run_cp)
            .arg("exact.android.WallClockTest"),
        "java WallClockTest",
    );
    assert!(
        wall_clock_stdout.contains("WallClockTest passed"),
        "unexpected WallClockTest output: {wall_clock_stdout}"
    );
    let gradient_stdout = run_checked(
        jdk.command("java")
            .arg("-cp")
            .arg(&run_cp)
            .arg("exact.android.GradientCanvasTest"),
        "java GradientCanvasTest",
    );
    assert!(
        gradient_stdout.contains("GradientCanvasTest: all 6 suites passed"),
        "unexpected GradientCanvasTest output: {gradient_stdout}"
    );
    let video_controls_stdout = run_checked(
        jdk.command("java")
            .arg("-cp")
            .arg(&run_cp)
            .arg("exact.android.VideoControlsTest"),
        "java VideoControlsTest",
    );
    assert!(
        video_controls_stdout.contains("VideoControlsTest: all 13 suites passed"),
        "unexpected VideoControlsTest output: {video_controls_stdout}"
    );
}

// Build and test exact-android with --cfg exact_android_canvas --cfg exact_android_open_url.
// Point EXACT_ANDROID_JNI at the resulting host cdylib.
#[cfg(exact_android_open_url)]
#[test]
#[ignore = "loads the selected hybrid JNI library into the desktop JVM"]
fn open_url_across_jni() {
    let jdk = tools::Jdk::resolve(&["java"]);
    let android_jar = tools::android_jar(36, false);
    let (kotlinc, stdlib) = tools::kotlin(&jdk);
    let lib = PathBuf::from(std::env::var_os("EXACT_ANDROID_JNI").expect("set EXACT_ANDROID_JNI"));
    let root = repo_root().join("android/hybrid");
    let stage = TempDir(std::env::temp_dir().join(format!("exact-url-{}", std::process::id())));
    fs::create_dir(&stage.0).unwrap();
    let jar = stage.0.join("url.jar");
    let mut sources = Vec::new();
    collect_files(&root.join("tests/jvm/url"), "kt", None, &mut sources);
    run_checked(
        kotlinc()
            .args(["-jvm-target", "17", "-no-stdlib", "-no-reflect", "-cp"])
            .arg(std::env::join_paths([&android_jar, &stdlib]).unwrap())
            .arg(root.join("app/src/main/java/exact/android/url/OpenUrl.kt"))
            .args(sources)
            .arg("-d")
            .arg(&jar),
        "kotlinc OpenUrlTest",
    );
    let mut ids = Vec::new();
    for (name, update) in [("command", ""), ("update", "    label = \"Done\"\n")] {
        let plan = contract::compile(&format!(
            r#"
routes nav
  home "/" Home
    when signedIn else redirect login
  login "/login" Login
  notfound NotFound

component App
  state signedIn = true
  action signOut
    signedIn = false
    nav = reset(nav, "/login")
  provide
    signOut = signOut
  view
    main width="100%" height="100%"
      outlet

component Home
  state label = "Open"
  action go
{update}    openURL("app-settings:")
    openURL("https://example.com")
    openURL("EDITOR://item/🚀")
  inject
    signOut: action
  view
    column
      button press=go testId="open"
        text label
      button press=signOut testId="sign-out"
        text "Sign Out"

component Login
  view
    text "Please Sign In"

component NotFound
  props
    url: string
  view
    text url
"#
        ))
        .unwrap();
        assert!(!plan.route_guards.is_empty());
        let bytes = plan.encode();
        fs::write(stage.0.join(format!("{name}.plan")), &bytes).unwrap();
        let app = exact_android::window::AndroidApp::from_bytes(&bytes).unwrap();
        let mut session = exact_android::Session::new_in_app(
            &app,
            1,
            true,
            false,
            "/",
            None,
            exact_engine_api::Viewport {
                width: 390.0,
                height: 844.0,
                font: 16.0,
            },
            Default::default(),
            exact_android::FixedMeasure,
            || {},
        )
        .unwrap();
        let mut mirror = wire::Mirror::default();
        mirror.apply(session.take_delta().unwrap());
        for test_id in ["open", "sign-out"] {
            let id = mirror.by_test_id(test_id).unwrap();
            ids.push((id, mirror.nodes[&id].generation));
        }
    }
    assert_eq!(ids[..2], ids[2..]);
    run_checked(
        jdk.command("java")
            .arg("-cp")
            .arg(std::env::join_paths([jar, android_jar, stdlib]).unwrap())
            .arg("exact.android.OpenUrlTest")
            .arg(lib.canonicalize().unwrap())
            .arg(&stage.0)
            .args(
                ids[..2]
                    .iter()
                    .flat_map(|(id, generation)| [id.to_string(), generation.to_string()]),
            ),
        "java OpenUrlTest",
    );
}

/// Each seeded copy needs its own package so the JVM can load it alongside the real reader.
#[test]
#[ignore = "compiles the Android app file reader with kotlinc and runs AppFilesTest on the JVM"]
fn app_files_resolve_like_apple_and_refuse_each_seed() {
    let jdk = tools::Jdk::resolve(&["java"]);
    let (kotlinc, stdlib) = tools::kotlin(&jdk);
    let root = repo_root().join("android/hybrid");
    let reader = root.join("app/src/main/java/exact/android/images/AppFiles.kt");
    let source = fs::read_to_string(&reader).unwrap();
    let nanos = std::time::UNIX_EPOCH.elapsed().unwrap().as_nanos();
    let stage = TempDir(
        std::env::temp_dir().join(format!("exact-app-files-{}-{nanos}", std::process::id())),
    );
    fs::create_dir_all(&stage.0).unwrap();
    let mut compile = kotlinc();
    compile
        .args(["-jvm-target", "17", "-no-stdlib", "-no-reflect", "-cp"])
        .arg(&stdlib)
        .arg(&reader);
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
        ("cancelled", "if (!current()) return false", ""),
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
            .arg("-d")
            .arg(&jar),
        "kotlinc AppFiles",
    );
    let stdout = run_checked(
        jdk.command("java")
            .arg("-cp")
            .arg(std::env::join_paths([&jar, &stdlib]).unwrap())
            .arg("exact.android.images.AppFilesTest")
            .args(seeds.map(|(name, ..)| name)),
        "java AppFilesTest",
    );
    let receipt = format!("AppFilesTest passed; refused {} seeds", seeds.len());
    assert!(stdout.lines().any(|line| line == receipt), "{stdout}");
}
