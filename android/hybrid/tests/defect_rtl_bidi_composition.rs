//! Seeded defect witness for `rtl-and-bidi-composition-android` (`LLP 1207` D7):
//! builds a real Android hybrid ARM64 release APK (`org.exact.bidiprobe`) via
//! `android/hybrid/build.sh`, runs an Android `Instrumentation` driver on an attached Android
//! emulator against the real `ExactActivity`, `ExactFieldHost`, `ExactEditText`,
//! `InputConnectionWrapper`, and `libexact_android.so` JNI UTF-16 bridge, verifies mixed-direction
//! Arabic/Hebrew/Latin atomic batch composition, exact text and selection preservation across
//! authoritative engine updates, and outside-process accessibility rendering, and refuses an
//! out-of-band seeded `ExactFieldHost.kt` APK that leaks mid-batch commits and clobbers BiDi
//! selection.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

const PKG: &str = "org.exact.bidiprobe";
const DUMP_PATH: &str = "/sdcard/exact-bidi-probe.xml";

const BIDI_PROBE_APP: &str = r##"
component App:
  state draft = ""
  state edits = 0
  action onEdit(v: string):
    draft = v
    edits = edits + 1
  action serverUpdate:
    draft = "مرحبا Exact 99 שלום"
  view:
    column width="100%" height="100%" background-color="#f8fafc" padding=24 gap=16:
      text "BiDi Probe" role="heading" aria-level=1 font-size=22 testId="bidi-hdr"
      input value=draft input=onEdit autocapitalize="none" placeholder="BiDi" aria-label="BiDi field" width=300 height=56 background-color="#ffffff" testId="bidi-field"
      button press=serverUpdate width=240 height=52 background-color="#e2e8f0" testId="btn-update":
        text "Server Update"
      text `State | v=${draft} | n=${edits}` font-size=16 testId="bidi-state"
"##;

const INSTRUMENTATION_KT: &str = r##"
package exact.android

import android.app.Activity
import android.app.Instrumentation
import android.content.Intent
import android.os.Bundle
import android.view.View
import android.view.ViewGroup
import android.view.accessibility.AccessibilityNodeInfo
import android.view.accessibility.AccessibilityNodeProvider
import android.view.inputmethod.BaseInputConnection
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import android.widget.EditText

class BidiProbeInstrumentation : Instrumentation() {
    override fun onCreate(arguments: Bundle?) {
        super.onCreate(arguments)
        start()
    }

    override fun onStart() {
        val results = Bundle()
        val errors = ArrayList<String>()
        try {
            val intent = Intent(targetContext, ExactActivity::class.java).apply {
                addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TASK)
            }
            val activity = startActivitySync(intent) as ExactActivity
            waitForSync(activity)

            val edit = waitForEditText(activity, 10_000L)
                ?: throw AssertionError("ExactEditText did not mount")
            val canvas = findCanvasView(activity.window.decorView)
                ?: throw AssertionError("ExactCanvasView did not mount")

            // Verify first-strong BiDi direction is configured on native EditText.
            var textDir = 0
            runOnMainSync { textDir = edit.textDirection }
            if (textDir != View.TEXT_DIRECTION_FIRST_STRONG) {
                errors.add("EditText textDirection=$textDir expected TEXT_DIRECTION_FIRST_STRONG")
            }

            // Wait for initial engine state.
            val initialState = waitForStateText(canvas, 10_000L) { it == "State | v= | n=0" }
            if (initialState != "State | v= | n=0") {
                errors.add("initial state mismatch: $initialState")
            }

            // Focus the real ExactEditText and bind its real InputConnectionWrapper.
            var ic: InputConnection? = null
            runOnMainSync {
                edit.requestFocus()
                ic = edit.onCreateInputConnection(EditorInfo())
            }
            val conn = ic ?: throw AssertionError("onCreateInputConnection returned null")

            // Journey 1: Atomic mixed-direction batch composition.
            // Finishing Arabic composing text and immediately starting Latin composing text
            // inside one batch must NOT leak an intermediate commit to the engine.
            runOnMainSync {
                conn.beginBatchEdit()
                conn.setComposingText("\u0645\u0631\u062d\u0628", 1)
                conn.finishComposingText()
                conn.setComposingText(" Exact", 1)
                conn.endBatchEdit()
            }
            Thread.sleep(250L)
            var live1 = ""
            var selStart1 = -1
            var selEnd1 = -1
            var compStart1 = -1
            runOnMainSync {
                live1 = edit.text?.toString() ?: ""
                selStart1 = edit.selectionStart
                selEnd1 = edit.selectionEnd
                val editable = edit.text
                compStart1 = if (editable != null) BaseInputConnection.getComposingSpanStart(editable) else -1
            }
            val stateAfterBatch = readStateText(canvas)
            if (live1 != "\u0645\u0631\u062d\u0628 Exact" || selStart1 != 10 || selEnd1 != 10 || compStart1 < 0) {
                errors.add("atomic BiDi batch corrupted live/selection/composing: live=$live1 sel=($selStart1,$selEnd1) comp=$compStart1")
            }
            if (stateAfterBatch != "State | v= | n=0") {
                errors.add("mid-batch commit leaked during mixed-direction composition: $stateAfterBatch")
            }

            // Journey 2: Commit mixed Arabic + Latin + digits + Hebrew in one atomic batch.
            val expectedMixed = "\u0645\u0631\u062d\u0628\u0627 Exact 42 \u05e9\u05dc\u05d5\u05dd"
            runOnMainSync {
                conn.beginBatchEdit()
                conn.commitText(" Exact 42 ", 1)
                conn.setSelection(0, 4)
                conn.commitText("\u0645\u0631\u062d\u0628\u0627", 1)
                val endPos = edit.text?.length ?: 0
                conn.setSelection(endPos, endPos)
                conn.commitText("\u05e9\u05dc\u05d5\u05dd", 1)
                conn.endBatchEdit()
            }
            val stateAfterCommit = waitForStateText(canvas, 5_000L) {
                it.startsWith("State | v=$expectedMixed | n=")
            }
            var live2 = ""
            var selStart2 = -1
            var selEnd2 = -1
            var compStart2 = -1
            runOnMainSync {
                live2 = edit.text?.toString() ?: ""
                selStart2 = edit.selectionStart
                selEnd2 = edit.selectionEnd
                val editable = edit.text
                compStart2 = if (editable != null) BaseInputConnection.getComposingSpanStart(editable) else -1
            }
            if (live2 != expectedMixed || selStart2 != expectedMixed.length || selEnd2 != expectedMixed.length || compStart2 >= 0) {
                errors.add("mixed-direction commit wrong: live=$live2 sel=($selStart2,$selEnd2) comp=$compStart2")
            }
            if (stateAfterCommit != "State | v=$expectedMixed | n=1") {
                errors.add("mixed-direction delivery mismatch: $stateAfterCommit")
            }

            fun expectSelection(start: Int, end: Int, reason: String) = runOnMainSync {
                if (edit.selectionStart != start || edit.selectionEnd != end) {
                    errors.add("$reason: expected ($start,$end) got (${edit.selectionStart},${edit.selectionEnd})")
                }
            }
            runOnMainSync {
                edit.restoreSelection(9, 6)
                val shorter = ExactFieldHost.ExactEditText(activity)
                shorter.setText("a\uD83D\uDE03")
                shorter.restoreSelection(9, 2)
                if (shorter.selectionStart != 3 || shorter.selectionEnd != 1) {
                    errors.add("shortened UTF-16 range: expected (3,1) got (${shorter.selectionStart},${shorter.selectionEnd})")
                }
            }
            expectSelection(9, 6, "restoring a backward selection collapsed it")

            // Journey 3: Mid-string selection across RTL/LTR boundary stays preserved across
            // authoritative engine update (draft = "مرحبا Exact 99 שלום").
            val expectedUpdated = "\u0645\u0631\u062d\u0628\u0627 Exact 99 \u05e9\u05dc\u05d5\u05dd"
            runOnMainSync {
                conn.setSelection(6, 11)
            }
            expectSelection(6, 11, "pre-update BiDi selection failed")
            val clicked = clickVirtualButton(canvas, "${targetContext.packageName}:id/btn-update")
            if (!clicked) {
                errors.add("failed to click btn-update via CanvasAccessibility")
            }
            val updatedLive = waitForEditTextValue(edit, 5_000L, expectedUpdated)
            if (updatedLive != expectedUpdated) {
                errors.add("authoritative BiDi update did not sync to EditText: $updatedLive")
            }
            expectSelection(6, 11, "authoritative BiDi update clobbered mid-string selection")

            // Journey 4: Replace mid-string selection via composing span + finishComposingText.
            val expectedReplaced = "\u0645\u0631\u062d\u0628\u0627 App 99 \u05e9\u05dc\u05d5\u05dd"
            runOnMainSync {
                conn.setComposingText("App", 1)
                conn.finishComposingText()
            }
            val stateAfterReplace = waitForStateText(canvas, 5_000L) {
                it.startsWith("State | v=$expectedReplaced | n=")
            }
            var live4 = ""
            var selStart4 = -1
            var selEnd4 = -1
            runOnMainSync {
                live4 = edit.text?.toString() ?: ""
                selStart4 = edit.selectionStart
                selEnd4 = edit.selectionEnd
            }
            if (live4 != expectedReplaced || selStart4 != 9 || selEnd4 != 9) {
                errors.add("mid-string BiDi replacement wrong: live=$live4 sel=($selStart4,$selEnd4)")
            }
            if (stateAfterReplace != "State | v=$expectedReplaced | n=2") {
                errors.add("mid-string BiDi replacement delivery wrong: $stateAfterReplace")
            }

            results.putString("final_live", live4)
            results.putString("final_state", stateAfterReplace)
            if (errors.isEmpty()) {
                results.putString("status", "ok")
                finish(Activity.RESULT_OK, results)
            } else {
                results.putString("error", errors.joinToString(" ; "))
                finish(Activity.RESULT_CANCELED, results)
            }
        } catch (t: Throwable) {
            results.putString("error", "${t.javaClass.simpleName}: ${t.message}")
            finish(Activity.RESULT_CANCELED, results)
        }
    }

    private fun waitForSync(activity: Activity) {
        val deadline = System.currentTimeMillis() + 5_000L
        while (System.currentTimeMillis() < deadline) {
            if (findCanvasView(activity.window.decorView) != null) return
            Thread.sleep(50L)
        }
    }

    private fun waitForEditText(activity: Activity, timeoutMs: Long): ExactFieldHost.ExactEditText? {
        val deadline = System.currentTimeMillis() + timeoutMs
        while (System.currentTimeMillis() < deadline) {
            var found: ExactFieldHost.ExactEditText? = null
            runOnMainSync { found = findEditText(activity.window.decorView) }
            if (found != null) return found
            Thread.sleep(100L)
        }
        return null
    }

    private fun findEditText(view: View): ExactFieldHost.ExactEditText? {
        if (view is ExactFieldHost.ExactEditText) return view
        if (view is ViewGroup) {
            for (i in 0 until view.childCount) {
                val hit = findEditText(view.getChildAt(i))
                if (hit != null) return hit
            }
        }
        return null
    }

    private fun findCanvasView(view: View): ExactCanvasView? {
        if (view is ExactCanvasView) return view
        if (view is ViewGroup) {
            for (i in 0 until view.childCount) {
                val hit = findCanvasView(view.getChildAt(i))
                if (hit != null) return hit
            }
        }
        return null
    }

    private fun readStateText(canvas: ExactCanvasView): String {
        var found = ""
        runOnMainSync {
            val provider = canvas.accessibilityNodeProvider
            provider.createAccessibilityNodeInfo(AccessibilityNodeProvider.HOST_VIEW_ID)
            val targetId = "${targetContext.packageName}:id/bidi-state"
            for (vid in 1..64) {
                val info = provider.createAccessibilityNodeInfo(vid) ?: continue
                if (info.viewIdResourceName == targetId) {
                    found = info.text?.toString() ?: ""
                    break
                }
            }
        }
        return found
    }

    private fun waitForStateText(
        canvas: ExactCanvasView,
        timeoutMs: Long,
        pred: (String) -> Boolean,
    ): String {
        val deadline = System.currentTimeMillis() + timeoutMs
        var last = ""
        while (System.currentTimeMillis() < deadline) {
            last = readStateText(canvas)
            if (pred(last)) return last
            Thread.sleep(100L)
        }
        return last
    }

    private fun waitForEditTextValue(edit: EditText, timeoutMs: Long, expected: String): String {
        val deadline = System.currentTimeMillis() + timeoutMs
        var last = ""
        while (System.currentTimeMillis() < deadline) {
            runOnMainSync { last = edit.text?.toString() ?: "" }
            if (last == expected) return last
            Thread.sleep(100L)
        }
        return last
    }

    private fun clickVirtualButton(canvas: ExactCanvasView, fullId: String): Boolean {
        var ok = false
        runOnMainSync {
            val provider = canvas.accessibilityNodeProvider
            provider.createAccessibilityNodeInfo(AccessibilityNodeProvider.HOST_VIEW_ID)
            for (vid in 1..64) {
                val info = provider.createAccessibilityNodeInfo(vid) ?: continue
                if (info.viewIdResourceName == fullId) {
                    ok = provider.performAction(vid, AccessibilityNodeInfo.ACTION_CLICK, null)
                    break
                }
            }
        }
        return ok
    }
}
"##;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("canonical repo root")
}

fn adb(serial: &str, args: &[&str]) -> (bool, String, String) {
    let out = Command::new("adb")
        .arg("-s")
        .arg(serial)
        .args(args)
        .output()
        .expect("invoke adb");
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

fn pick_available_device() -> String {
    if let Ok(serial) = std::env::var("EXACT_ANDROID_SERIAL") {
        let trimmed = serial.trim();
        if !trimmed.is_empty() {
            return trimmed.to_owned();
        }
    }
    let out = Command::new("adb")
        .arg("devices")
        .output()
        .expect("run adb devices");
    assert!(
        out.status.success(),
        "adb devices failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    let mut online: Vec<String> = Vec::new();
    for line in stdout.lines().skip(1) {
        let mut parts = line.split_whitespace();
        if let (Some(serial), Some("device")) = (parts.next(), parts.next()) {
            online.push(serial.to_owned());
        }
    }
    if online.is_empty() {
        eprintln!(
            "Android emulator unavailable (exit 77): no online device in `adb devices`:\n{stdout}"
        );
        std::process::exit(77);
    }
    for serial in &online {
        let (ok, dump, _) = adb(serial, &["shell", "dumpsys", "accessibility"]);
        if ok && !dump.contains("Ui Automation[") {
            return serial.clone();
        }
    }
    eprintln!(
        "Android emulator unavailable (exit 77): every online device ({online:?}) holds a foreign UiAutomation connection"
    );
    std::process::exit(77);
}

struct TempStage(PathBuf);

impl TempStage {
    fn new(prefix: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("{prefix}-{}-{nanos}", std::process::id()));
        fs::create_dir_all(&dir).expect("create temp stage dir");
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempStage {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct InstalledApk {
    serial: String,
    pkg: String,
}

impl Drop for InstalledApk {
    fn drop(&mut self) {
        let _ = adb(&self.serial, &["shell", "am", "force-stop", &self.pkg]);
        let _ = adb(&self.serial, &["shell", "rm", "-f", DUMP_PATH]);
        let _ = adb(&self.serial, &["uninstall", &self.pkg]);
    }
}

fn resolve_android_sdk() -> PathBuf {
    if let Some(sdk) =
        std::env::var_os("ANDROID_HOME").or_else(|| std::env::var_os("ANDROID_SDK_ROOT"))
    {
        return PathBuf::from(sdk)
            .canonicalize()
            .expect("canonical ANDROID_HOME");
    }
    let home = std::env::var_os("HOME").expect("HOME set");
    let default = if cfg!(target_os = "macos") {
        PathBuf::from(home).join("Library/Android/sdk")
    } else {
        PathBuf::from(home).join("Android/Sdk")
    };
    default
        .canonicalize()
        .expect("canonical default Android SDK")
}

fn latest_versioned_dir(parent: &Path, prefix: &str) -> PathBuf {
    let mut dirs: Vec<(Vec<u32>, String, PathBuf)> = fs::read_dir(parent)
        .expect("read sdk subdir")
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            if !p.is_dir() {
                return None;
            }
            let name = e.file_name().to_str()?.to_owned();
            let trimmed = name.strip_prefix(prefix)?;
            let parts = trimmed
                .split('.')
                .map(|seg| seg.parse::<u32>().ok())
                .collect::<Option<Vec<u32>>>()?;
            Some((parts, name, p))
        })
        .collect();
    dirs.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    dirs.pop()
        .unwrap_or_else(|| panic!("no versioned dir in {}", parent.display()))
        .2
}

fn locate_kotlin_tools() -> (Option<PathBuf>, Option<PathBuf>, PathBuf) {
    let home = PathBuf::from(std::env::var_os("HOME").expect("HOME"));
    let mut kotlinc: Option<PathBuf> = std::env::var_os("KOTLINC")
        .map(PathBuf::from)
        .filter(|p| p.is_file());
    for cand in [
        PathBuf::from(
            "/Applications/Android Studio.app/Contents/plugins/Kotlin/kotlinc/bin/kotlinc",
        ),
        home.join(".local/kotlinc/bin/kotlinc"),
    ] {
        if kotlinc.is_none() && cand.is_file() {
            kotlinc = Some(cand);
        }
    }
    if kotlinc.is_none() {
        if let Ok(out) = Command::new("which").arg("kotlinc").output() {
            if out.status.success() {
                let p = PathBuf::from(String::from_utf8_lossy(&out.stdout).trim());
                if p.is_file() {
                    kotlinc = Some(p);
                }
            }
        }
    }

    let find_gradle_jar = |group_pkg: &str, prefix: &str| -> Option<PathBuf> {
        let base = home
            .join(".gradle/caches/modules-2/files-2.1")
            .join(group_pkg);
        let mut found = Vec::new();
        for ver in fs::read_dir(base).ok()?.flatten() {
            for hash in fs::read_dir(ver.path()).ok()?.flatten() {
                for f in fs::read_dir(hash.path()).ok()?.flatten() {
                    let name = f.file_name().to_string_lossy().into_owned();
                    if name.starts_with(prefix)
                        && name.ends_with(".jar")
                        && !name.ends_with("-sources.jar")
                        && !name.ends_with("-javadoc.jar")
                    {
                        found.push(f.path());
                    }
                }
            }
        }
        found.sort();
        found.pop()
    };

    let compiler_jar = if kotlinc.is_none() {
        find_gradle_jar(
            "org.jetbrains.kotlin/kotlin-compiler-embeddable",
            "kotlin-compiler-embeddable-",
        )
    } else {
        None
    };

    let stdlib = std::env::var_os("KOTLIN_STDLIB")
        .map(PathBuf::from)
        .filter(|p| p.is_file())
        .or_else(|| {
            kotlinc
                .as_ref()
                .and_then(|k| k.parent()?.parent())
                .map(|root| root.join("lib/kotlin-stdlib.jar"))
                .filter(|p| p.is_file())
        })
        .or_else(|| {
            let p = PathBuf::from(
                "/Applications/Android Studio.app/Contents/plugins/Kotlin/kotlinc/lib/kotlin-stdlib.jar",
            );
            p.is_file().then_some(p)
        })
        .or_else(|| find_gradle_jar("org.jetbrains.kotlin/kotlin-stdlib", "kotlin-stdlib-"))
        .expect("locate kotlin-stdlib.jar");

    (kotlinc, compiler_jar, stdlib)
}

fn build_shipping_apk(root: &Path, stage: &Path) -> PathBuf {
    let app_dir = stage.join("bidi-probe-app");
    fs::create_dir_all(&app_dir).unwrap();
    fs::write(app_dir.join("app.contract"), BIDI_PROBE_APP).unwrap();
    fs::write(
        app_dir.join("app.json"),
        format!(r#"{{"name":"BiDiProbe","app":{{"name":"BiDiProbe","id":"{PKG}"}}}}"#),
    )
    .unwrap();
    let apk_path = stage.join("bidi-shipping.apk");
    let status = Command::new(root.join("android/hybrid/build.sh"))
        .arg(&app_dir)
        .args(["--out"])
        .arg(&apk_path)
        .args(["--pkg", PKG, "--name", "BiDiProbe", "--profile", "release"])
        .current_dir(root)
        .status()
        .expect("run android/hybrid/build.sh");
    assert!(status.success(), "android/hybrid/build.sh failed: {status}");
    apk_path
}

/// Repackage a signed probe APK reusing `libexact_android.so` and `assets/app.plan` from
/// `shipping_apk`, adding test-only `BidiProbeInstrumentation`, and optionally applying an
/// out-of-band seeded mutation to `ExactFieldHost.kt`.
fn repackage_instrumented_apk(
    root: &Path,
    sdk: &Path,
    stage: &Path,
    shipping_apk: &Path,
    label: &str,
    mutate_field_host: Option<&dyn Fn(&str) -> String>,
) -> PathBuf {
    let bt = latest_versioned_dir(&sdk.join("build-tools"), "");
    let platform = latest_versioned_dir(&sdk.join("platforms"), "android-");
    let android_jar = platform.join("android.jar");
    let (kotlinc, compiler_jar, stdlib) = locate_kotlin_tools();

    let work = stage.join(format!("repack-{label}"));
    let src_dir = work.join("src");
    let classes_dir = work.join("classes");
    let dex_dir = work.join("dex");
    let assets_dir = work.join("assets");
    let lib_dir = work.join("lib/arm64-v8a");
    fs::create_dir_all(&src_dir).unwrap();
    fs::create_dir_all(&classes_dir).unwrap();
    fs::create_dir_all(&dex_dir).unwrap();
    fs::create_dir_all(&assets_dir).unwrap();
    fs::create_dir_all(&lib_dir).unwrap();

    // Extract assets/app.plan and lib/arm64-v8a/libexact_android.so from the shipping APK.
    let unzip_ok = Command::new("unzip")
        .current_dir(&work)
        .args(["-q", "-o"])
        .arg(shipping_apk)
        .args(["assets/app.plan", "lib/arm64-v8a/libexact_android.so"])
        .status()
        .expect("run unzip")
        .success();
    assert!(unzip_ok, "unzip failed extracting plan and .so");

    // Copy plain-app Kotlin sources out-of-band, applying optional seeded mutation.
    let kt_root = root.join("android/hybrid/app/src/main/java/exact/android");
    let mut kt_sources = Vec::new();
    for entry in fs::read_dir(&kt_root).expect("read kotlin dir") {
        let entry = entry.expect("kotlin dir entry");
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.ends_with(".kt") || name == "Tier2Shaper.kt" {
            continue;
        }
        let dst = src_dir.join(&name);
        if name == "ExactFieldHost.kt" {
            let orig = fs::read_to_string(&path).expect("read ExactFieldHost.kt");
            let content = match mutate_field_host {
                Some(f) => f(&orig),
                None => orig,
            };
            fs::write(&dst, content).expect("write ExactFieldHost.kt");
        } else {
            fs::copy(&path, &dst).expect("copy kotlin source");
        }
        kt_sources.push(dst);
    }
    let instr_kt = src_dir.join("BidiProbeInstrumentation.kt");
    fs::write(&instr_kt, INSTRUMENTATION_KT).expect("write BidiProbeInstrumentation.kt");
    kt_sources.push(instr_kt);

    let cp = format!("{}:{}", android_jar.display(), stdlib.display());
    let compile_ok = if let Some(bin) = kotlinc {
        Command::new(bin)
            .args([
                "-jvm-target",
                "17",
                "-no-stdlib",
                "-no-reflect",
                "-classpath",
                &cp,
                "-d",
            ])
            .arg(&classes_dir)
            .args(&kt_sources)
            .status()
            .expect("run kotlinc")
            .success()
    } else {
        let cjar = compiler_jar.expect("kotlinc or kotlin-compiler-embeddable jar required");
        let kcp = format!("{}:{}", cjar.display(), stdlib.display());
        Command::new("java")
            .args(["-cp", &kcp, "org.jetbrains.kotlin.cli.jvm.K2JVMCompiler"])
            .args([
                "-jvm-target",
                "17",
                "-no-stdlib",
                "-no-reflect",
                "-classpath",
                &cp,
                "-d",
            ])
            .arg(&classes_dir)
            .args(&kt_sources)
            .status()
            .expect("run K2JVMCompiler")
            .success()
    };
    assert!(compile_ok, "Kotlin compilation failed for {label}");

    let app_jar = work.join("app-classes.jar");
    let jar_ok = Command::new("jar")
        .args(["cf"])
        .arg(&app_jar)
        .args(["-C"])
        .arg(&classes_dir)
        .arg(".")
        .status()
        .expect("run jar")
        .success();
    assert!(jar_ok, "jar packaging failed for {label}");

    let d8_ok = Command::new(bt.join("d8"))
        .args(["--release", "--min-api", "29", "--lib"])
        .arg(&android_jar)
        .args(["--output"])
        .arg(&dex_dir)
        .arg(&app_jar)
        .arg(&stdlib)
        .status()
        .expect("run d8")
        .success();
    assert!(d8_ok, "d8 failed for {label}");

    let manifest_tmpl =
        fs::read_to_string(root.join("android/hybrid/app/src/main/AndroidManifest.xml"))
            .expect("read AndroidManifest.xml");
    let manifest_xml = manifest_tmpl
        .replace("EXACT_PACKAGE", PKG)
        .replace("EXACT_APP_NAME", "BiDiProbe")
        .replace(
            "</manifest>",
            &format!(
                "    <instrumentation\n        android:name=\"exact.android.BidiProbeInstrumentation\"\n        android:targetPackage=\"{PKG}\" />\n</manifest>"
            ),
        );
    let manifest_path = work.join("AndroidManifest.xml");
    fs::write(&manifest_path, manifest_xml).expect("write probe manifest");

    let unsigned = work.join("unsigned.apk");
    let aligned = work.join("aligned.apk");
    let signed = stage.join(format!("bidi-{label}.apk"));
    let aapt_ok = Command::new(bt.join("aapt2"))
        .args(["link", "-I"])
        .arg(&android_jar)
        .args(["--manifest"])
        .arg(&manifest_path)
        .args(["-A"])
        .arg(&assets_dir)
        .args(["-0", ".plan", "-o"])
        .arg(&unsigned)
        .status()
        .expect("run aapt2 link")
        .success();
    assert!(aapt_ok, "aapt2 link failed for {label}");

    let mut dex_names = Vec::new();
    for entry in fs::read_dir(&dex_dir).expect("read dex dir") {
        let entry = entry.expect("dex entry");
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with("classes") && name.ends_with(".dex") {
            fs::copy(entry.path(), work.join(&name)).expect("copy dex");
            dex_names.push(name);
        }
    }
    assert!(!dex_names.is_empty(), "d8 emitted no classes.dex");
    let mut zip_cmd = Command::new("zip");
    zip_cmd
        .current_dir(&work)
        .args([
            "-q",
            "-0",
            "-u",
            "unsigned.apk",
            "lib/arm64-v8a/libexact_android.so",
        ])
        .args(&dex_names);
    assert!(
        zip_cmd.status().expect("run zip").success(),
        "zip failed for {label}"
    );

    let align_ok = Command::new(bt.join("zipalign"))
        .args(["-f", "-P", "16", "4"])
        .arg(&unsigned)
        .arg(&aligned)
        .status()
        .expect("run zipalign")
        .success();
    assert!(align_ok, "zipalign failed for {label}");

    let keystore = root.join("target/android/debug.keystore");
    let sign_ok = Command::new(bt.join("apksigner"))
        .args(["sign", "--v1-signing-enabled", "false", "--ks"])
        .arg(&keystore)
        .args([
            "--ks-pass",
            "pass:android",
            "--ks-key-alias",
            "exact",
            "--key-pass",
            "pass:android",
            "--out",
        ])
        .arg(&signed)
        .arg(&aligned)
        .status()
        .expect("run apksigner")
        .success();
    assert!(sign_ok, "apksigner failed for {label}");
    signed
}

fn run_bidi_instrumentation(serial: &str, apk: &Path) -> (i32, String) {
    let _ = adb(serial, &["shell", "am", "force-stop", PKG]);
    let _ = adb(serial, &["uninstall", PKG]);
    let (ok, out, err) = adb(serial, &["install", "-r", apk.to_str().unwrap()]);
    assert!(ok, "adb install failed on {serial}: {out} {err}");
    let (ok, out, err) = adb(
        serial,
        &[
            "shell",
            "am",
            "instrument",
            "-w",
            &format!("{PKG}/exact.android.BidiProbeInstrumentation"),
        ],
    );
    assert!(
        ok,
        "am instrument invocation failed on {serial}: {out} {err}"
    );
    let code = out
        .lines()
        .find_map(|line| line.strip_prefix("INSTRUMENTATION_CODE:"))
        .and_then(|s| s.trim().parse::<i32>().ok())
        .unwrap_or_else(|| panic!("missing INSTRUMENTATION_CODE in output:\n{out}"));
    (code, out)
}

fn parse_bounds_center(xml: &str, resource_id: &str) -> Option<(i32, i32)> {
    let needle = format!("resource-id=\"{resource_id}\"");
    let at = xml.find(&needle)?;
    let tail = &xml[at..];
    let end = tail.find('>')?;
    let tag = &tail[..end];
    let b_at = tag.find("bounds=\"[")?;
    let b_rest = &tag[b_at + 9..];
    let b_end = b_rest.find('"')?;
    let raw = b_rest[..b_end].strip_suffix(']')?;
    let (lt, rb) = raw.split_once("][")?;
    let (l, t) = lt.split_once(',')?;
    let (r, b) = rb.split_once(',')?;
    let (l, t, r, b): (i32, i32, i32, i32) = (
        l.parse().ok()?,
        t.parse().ok()?,
        r.parse().ok()?,
        b.parse().ok()?,
    );
    Some(((l + r) / 2, (t + b) / 2))
}

fn verify_outside_process_shipping_bidi(serial: &str, shipping_apk: &Path) {
    let _ = adb(serial, &["shell", "am", "force-stop", PKG]);
    let _ = adb(serial, &["uninstall", PKG]);
    let (ok, out, err) = adb(serial, &["install", "-r", shipping_apk.to_str().unwrap()]);
    assert!(ok, "shipping APK install failed on {serial}: {out} {err}");
    let (ok, out, err) = adb(
        serial,
        &[
            "shell",
            "am",
            "start",
            "-W",
            "-n",
            &format!("{PKG}/exact.android.ExactActivity"),
        ],
    );
    assert!(ok, "shipping APK launch failed on {serial}: {out} {err}");

    let btn_id = format!("{PKG}:id/btn-update");
    let deadline = Instant::now() + Duration::from_secs(15);
    let mut center = None;
    let mut last_xml = String::new();
    while Instant::now() < deadline {
        let (dump_ok, _, _) = adb(serial, &["shell", "uiautomator", "dump", DUMP_PATH]);
        if dump_ok {
            let (cat_ok, xml, _) = adb(serial, &["shell", "cat", DUMP_PATH]);
            if cat_ok {
                if let Some(pt) = parse_bounds_center(&xml, &btn_id) {
                    center = Some(pt);
                    break;
                }
                last_xml = xml;
            }
        }
        thread::sleep(Duration::from_millis(250));
    }
    let (bx, by) = center.unwrap_or_else(|| {
        panic!(
            "btn-update did not appear in outside-process uiautomator dump; last xml={last_xml:?}"
        )
    });
    let (ok, out, err) = adb(
        serial,
        &["shell", "input", "tap", &bx.to_string(), &by.to_string()],
    );
    assert!(ok, "adb input tap failed: {out} {err}");

    let expected_bidi =
        "\u{0645}\u{0631}\u{062d}\u{0628}\u{0627} Exact 99 \u{05e9}\u{05dc}\u{05d5}\u{05dd}";
    let expected_state = format!("State | v={expected_bidi} | n=0");
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        let (dump_ok, _, _) = adb(serial, &["shell", "uiautomator", "dump", DUMP_PATH]);
        if dump_ok {
            let (cat_ok, xml, _) = adb(serial, &["shell", "cat", DUMP_PATH]);
            if cat_ok
                && xml.contains(&expected_state)
                && xml.contains(&format!("text=\"{expected_bidi}\""))
            {
                return;
            }
            last_xml = xml;
        }
        thread::sleep(Duration::from_millis(250));
    }
    panic!(
        "outside-process uiautomator dump did not observe expected BiDi state {expected_state:?}; last xml={last_xml:?}"
    );
}

#[test]
#[ignore = "requires an attached Android emulator and Android SDK"]
fn android_rtl_bidi_composition_and_selection_witnesses() {
    let serial = pick_available_device();
    let root = repo_root();
    let sdk = resolve_android_sdk();
    let stage = TempStage::new("exact-android-bidi-defect");
    let _cleanup = InstalledApk {
        serial: serial.clone(),
        pkg: PKG.to_owned(),
    };

    // 1. Build real shipping ARM64 release APK via android/hybrid/build.sh (passing verify-hybrid)
    //    and verify outside-process uiautomator observes mixed Arabic/Latin/Hebrew text live.
    let shipping_apk = build_shipping_apk(&root, stage.path());
    verify_outside_process_shipping_bidi(&serial, &shipping_apk);

    // 2. Unseeded probe APK: verify mixed Arabic/Hebrew/Latin atomic batch composition, exact
    //    JNI UTF-16 delivery count, and mid-string BiDi selection preservation across engine
    //    updates through the real ExactEditText InputConnection on the live emulator.
    let unseeded_apk =
        repackage_instrumented_apk(&root, &sdk, stage.path(), &shipping_apk, "unseeded", None);
    let (code, output) = run_bidi_instrumentation(&serial, &unseeded_apk);
    assert_eq!(
        code, -1,
        "unseeded RTL/BiDi instrumentation failed (code={code}):\n{output}"
    );
    let expected_final = "State | v=\u{0645}\u{0631}\u{062d}\u{0628}\u{0627} App 99 \u{05e9}\u{05dc}\u{05d5}\u{05dd} | n=2";
    assert!(
        output.contains(expected_final),
        "unseeded instrumentation output missing final BiDi state {expected_final:?}:\n{output}"
    );

    // 3. Seeded probe APK (out-of-band ExactFieldHost.kt mutation): re-introduce the mid-batch
    //    commit leak and unconditional end-of-field selection clobbering, then confirm the same
    //    live Android emulator probe catches and refuses both regressions.
    let seeded_apk = repackage_instrumented_apk(
        &root,
        &sdk,
        stage.path(),
        &shipping_apk,
        "seeded",
        Some(&|src: &str| {
            let a = "if (edit is ExactEditText && edit.inImeBatchEdit) return true";
            let b = "if (imeBatchDepth == 0) onCompositionChanged?.invoke()";
            let c = "edit.inImeBatchEdit || (s != null";
            let d = "edit.setSelection(selection.first, selection.second)";
            assert!(src.contains(a), "anchor a missing");
            assert!(src.contains(b), "anchor b missing");
            assert!(src.contains(c), "anchor c missing");
            assert!(src.contains(d), "anchor d missing");
            src.replacen(a, "", 1)
                .replace(b, "onCompositionChanged?.invoke()")
                .replacen(c, "(s != null", 1)
                .replacen(d, "edit.setSelection(value.length)", 1)
        }),
    );
    let (seeded_code, seeded_output) = run_bidi_instrumentation(&serial, &seeded_apk);
    assert_eq!(
        seeded_code, 0,
        "seeded RTL/BiDi regression unexpectedly passed (code={seeded_code}):\n{seeded_output}"
    );
    assert!(
        seeded_output.contains("mid-batch commit leaked")
            && seeded_output.contains("clobbered mid-string selection"),
        "seeded failure did not catch both BiDi batch leak and selection clobber:\n{seeded_output}"
    );

    eprintln!(
        "seed refused: android-rtl-bidi-composition :: mixed-direction composition leaked mid-batch commit and clobbered BiDi selection"
    );
}
