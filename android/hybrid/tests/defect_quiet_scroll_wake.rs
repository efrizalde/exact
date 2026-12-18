//! Seeded defect witness for `asymmetric-throttling-and-quiet-scroll-wake-android` (`LLP 1207` D7):
//! builds a real Android hybrid ARM64 APK (`org.exact.scrollprobe`) with a quiet scrollable
//! container (`scroll_quiet_interval == (-Inf, +Inf)`), installs and launches it on an attached
//! Android emulator, drives real multi-frame touch drags via `adb shell input swipe`, verifies
//! outside-process via `uiautomator dump` that the content genuinely scrolled on screen, and
//! reads the live session's counted `Native.scroll` wakes via `dumpsys activity org.exact.scrollprobe`
//! (`ExactSession: scrollWakes=...`), asserting zero wakes during and after a quiet scroll.
//!
//! It also verifies bounded virtualized-list quiet intervals via `Session::quiet_interval`, then
//! repackages an out-of-band seeded APK whose temporary `ExactCanvasView.kt` copy bypasses quiet
//! scroll suppression, runs the exact same live touch swipe on the emulator, and asserts the
//! counted-wake check refuses the spurious engine wakes.

use exact_android::{FixedMeasure, Session};
use exact_engine_api::{SafeAreaInsets, Viewport};
use exact_scene::flag;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

const PKG: &str = "org.exact.scrollprobe";
const DUMP_PATH: &str = "/sdcard/exact-scroll-probe.xml";
const SEED_NAME: &str = "android-quiet-scroll-wake";

const SCROLL_PROBE_APP: &str = r##"
component App:
  view:
    column width="100%" height="100%" box-sizing="border-box" background-color="-exact-background" padding=16 gap=12:
      text "Quiet Scroll Probe" role="heading" aria-level=1 font-size=22 testId="scroll-hdr"
      scroll width="100%" flex=1 min-height=0 testId="quiet-scroll":
        column width="100%" gap=12:
          column width="100%" height=96 padding=12 box-sizing="border-box" background-color="-exact-secondary-grouped-background" testId="row-01":
            text "Quiet Row 01" font-size=18
          column width="100%" height=96 padding=12 box-sizing="border-box" background-color="-exact-secondary-grouped-background" testId="row-02":
            text "Quiet Row 02" font-size=18
          column width="100%" height=96 padding=12 box-sizing="border-box" background-color="-exact-secondary-grouped-background" testId="row-03":
            text "Quiet Row 03" font-size=18
          column width="100%" height=96 padding=12 box-sizing="border-box" background-color="-exact-secondary-grouped-background" testId="row-04":
            text "Quiet Row 04" font-size=18
          column width="100%" height=96 padding=12 box-sizing="border-box" background-color="-exact-secondary-grouped-background" testId="row-05":
            text "Quiet Row 05" font-size=18
          column width="100%" height=96 padding=12 box-sizing="border-box" background-color="-exact-secondary-grouped-background" testId="row-06":
            text "Quiet Row 06" font-size=18
          column width="100%" height=96 padding=12 box-sizing="border-box" background-color="-exact-secondary-grouped-background" testId="row-07":
            text "Quiet Row 07" font-size=18
          column width="100%" height=96 padding=12 box-sizing="border-box" background-color="-exact-secondary-grouped-background" testId="row-08":
            text "Quiet Row 08" font-size=18
          column width="100%" height=96 padding=12 box-sizing="border-box" background-color="-exact-secondary-grouped-background" testId="row-09":
            text "Quiet Row 09" font-size=18
          column width="100%" height=96 padding=12 box-sizing="border-box" background-color="-exact-secondary-grouped-background" testId="row-10":
            text "Quiet Row 10" font-size=18
          column width="100%" height=96 padding=12 box-sizing="border-box" background-color="-exact-secondary-grouped-background" testId="row-11":
            text "Quiet Row 11" font-size=18
          column width="100%" height=96 padding=12 box-sizing="border-box" background-color="-exact-secondary-grouped-background" testId="row-12":
            text "Quiet Row 12" font-size=18
          column width="100%" height=96 padding=12 box-sizing="border-box" background-color="-exact-secondary-grouped-background" testId="row-13":
            text "Quiet Row 13" font-size=18
          column width="100%" height=96 padding=12 box-sizing="border-box" background-color="-exact-secondary-grouped-background" testId="row-14":
            text "Quiet Row 14" font-size=18
          column width="100%" height=96 padding=12 box-sizing="border-box" background-color="-exact-secondary-grouped-background" testId="row-15":
            text "Quiet Row 15" font-size=18
          column width="100%" height=96 padding=12 box-sizing="border-box" background-color="-exact-secondary-grouped-background" testId="row-16":
            text "Quiet Row 16" font-size=18
"##;

const VIRTUAL_LIST_APP: &str = r##"
type Row = {
  id: string,
  title: string,
}

source fetchRows() -> Row[200]:
  url "https://scrollprobe.example/rows"

component App:
  resource rows = fetchRows() as shape Row[200] else empty()
  view:
    column width="100%" height="100%":
      list virtualized=true flex=1 min-height=0 width="100%" estimated-item-height=48:
        for row in rows key=row.id:
          column width="100%" height=48:
            text row.title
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

#[derive(Clone, Debug)]
struct AxNode {
    resource_id: String,
    bounds: (i32, i32, i32, i32),
}

fn decode_xml_entities(s: &str) -> String {
    s.replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

fn parse_bounds(raw: &str) -> Option<(i32, i32, i32, i32)> {
    let trimmed = raw.strip_prefix('[')?.strip_suffix(']')?;
    let (a, b) = trimmed.split_once("][")?;
    let (x1, y1) = a.split_once(',')?;
    let (x2, y2) = b.split_once(',')?;
    Some((
        x1.parse().ok()?,
        y1.parse().ok()?,
        x2.parse().ok()?,
        y2.parse().ok()?,
    ))
}

fn parse_uiautomator_nodes(xml: &str) -> Vec<AxNode> {
    let mut nodes = Vec::new();
    let mut cursor = xml;
    while let Some(pos) = cursor.find("<node ") {
        let rest = &cursor[pos + 6..];
        let Some(end) = rest.find('>') else { break };
        let tag = &rest[..end];
        cursor = &rest[end + 1..];

        let mut attrs: BTreeMap<String, String> = BTreeMap::new();
        let bytes = tag.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            while i < bytes.len() && (bytes[i].is_ascii_whitespace() || bytes[i] == b'/') {
                i += 1;
            }
            let key_start = i;
            while i < bytes.len() && bytes[i] != b'=' && !bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            if i >= bytes.len() || bytes[i] != b'=' {
                break;
            }
            let key = &tag[key_start..i];
            i += 1;
            if i >= bytes.len() || bytes[i] != b'"' {
                break;
            }
            i += 1;
            let val_start = i;
            while i < bytes.len() && bytes[i] != b'"' {
                i += 1;
            }
            let val = decode_xml_entities(&tag[val_start..i]);
            if i < bytes.len() {
                i += 1;
            }
            attrs.insert(key.to_owned(), val);
        }

        let bounds = attrs
            .get("bounds")
            .and_then(|b| parse_bounds(b))
            .unwrap_or((0, 0, 0, 0));
        nodes.push(AxNode {
            resource_id: attrs.remove("resource-id").unwrap_or_default(),
            bounds,
        });
    }
    nodes
}

fn dump_tree(serial: &str) -> Vec<AxNode> {
    let (ok, out, err) = adb(serial, &["shell", "uiautomator", "dump", DUMP_PATH]);
    assert!(
        ok && (out.contains("UI hierchary dumped") || out.contains("dumped to")),
        "uiautomator dump failed on {serial}: stdout={out:?} stderr={err:?}"
    );
    let (ok, xml, err) = adb(serial, &["shell", "cat", DUMP_PATH]);
    assert!(ok, "cat {DUMP_PATH} failed: {err}");
    parse_uiautomator_nodes(&xml)
}

fn wait_for_tree(
    serial: &str,
    timeout: Duration,
    pred: impl Fn(&[AxNode]) -> bool,
) -> Result<Vec<AxNode>, Vec<AxNode>> {
    let deadline = Instant::now() + timeout;
    let mut last = Vec::new();
    while Instant::now() < deadline {
        let nodes = dump_tree(serial);
        if pred(&nodes) {
            return Ok(nodes);
        }
        last = nodes;
        thread::sleep(Duration::from_millis(200));
    }
    Err(last)
}

fn find_by_id<'a>(nodes: &'a [AxNode], id: &str) -> Option<&'a AxNode> {
    let full = format!("{PKG}:id/{id}");
    nodes.iter().find(|n| n.resource_id == full)
}

fn read_scroll_wake_count(serial: &str) -> Result<u64, String> {
    let (ok, out, err) = adb(serial, &["shell", "dumpsys", "activity", PKG]);
    if !ok {
        return Err(format!("dumpsys activity {PKG} failed: {err}"));
    }
    for line in out.lines() {
        if let Some(rest) = line.split("ExactSession: scrollWakes=").nth(1) {
            let num = rest.split_whitespace().next().unwrap_or("");
            return num
                .parse::<u64>()
                .map_err(|e| format!("parse scrollWakes from {line:?}: {e}"));
        }
    }
    Err(format!(
        "ExactSession: scrollWakes= missing from dumpsys activity {PKG}"
    ))
}

fn install_and_launch(serial: &str, apk: &Path) {
    let _ = adb(serial, &["shell", "am", "force-stop", PKG]);
    let (ok, out, err) = adb(serial, &["install", "-r", apk.to_str().unwrap()]);
    assert!(ok, "adb install failed on {serial}: {out} {err}");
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
    assert!(ok, "am start failed on {serial}: {out} {err}");
}

fn drive_quiet_scroll_journey(serial: &str, apk: &Path) -> Result<(), String> {
    install_and_launch(serial, apk);

    let initial = wait_for_tree(serial, Duration::from_secs(15), |nodes| {
        find_by_id(nodes, "scroll-hdr").is_some()
            && find_by_id(nodes, "quiet-scroll").is_some()
            && find_by_id(nodes, "row-01").is_some()
    })
    .map_err(|last| format!("initial quiet scroll screen did not mount: {last:#?}"))?;

    let scroller = find_by_id(&initial, "quiet-scroll").expect("quiet-scroll");
    let row01_top_before = find_by_id(&initial, "row-01").expect("row-01").bounds.1;
    let wakes_before = read_scroll_wake_count(serial)?;

    // Drive two smooth touch drags inside the quiet scroll viewport.
    let cx = (scroller.bounds.0 + scroller.bounds.2) / 2;
    let y_start = scroller.bounds.1 + ((scroller.bounds.3 - scroller.bounds.1) * 3) / 4;
    let y_end = scroller.bounds.1 + (scroller.bounds.3 - scroller.bounds.1) / 4;
    for _ in 0..2 {
        let (ok, out, err) = adb(
            serial,
            &[
                "shell",
                "input",
                "swipe",
                &cx.to_string(),
                &y_start.to_string(),
                &cx.to_string(),
                &y_end.to_string(),
                "600",
            ],
        );
        if !ok {
            return Err(format!("adb input swipe failed: {out} {err}"));
        }
        thread::sleep(Duration::from_millis(250));
    }

    // Confirm the HWUI scroller genuinely moved on screen.
    let after = wait_for_tree(serial, Duration::from_secs(8), |nodes| {
        match find_by_id(nodes, "row-01") {
            None => find_by_id(nodes, "row-10").is_some() || find_by_id(nodes, "row-12").is_some(),
            Some(r1) => r1.bounds.1 < row01_top_before - 200,
        }
    })
    .map_err(|last| format!("quiet scroll swipe did not move list rows: {last:#?}"))?;
    let _ = after;

    // Wait briefly after settle to catch any trailing post-settle engine wakes.
    thread::sleep(Duration::from_millis(350));
    let wakes_after = read_scroll_wake_count(serial)?;
    let delta_wakes = wakes_after.saturating_sub(wakes_before);
    if delta_wakes != 0 {
        return Err(format!(
            "quiet scroll woke the engine {delta_wakes} times instead of 0 (before={wakes_before}, after={wakes_after})"
        ));
    }

    Ok(())
}

fn find_scroll_node(snap: &exact_scene::Snapshot, id: u32) -> Option<u32> {
    let item = snap.item(id)?;
    if item.node.flags & flag::SCROLLS != 0 {
        return Some(id);
    }
    for &c in &item.children {
        if let Some(found) = find_scroll_node(snap, c) {
            return Some(found);
        }
    }
    None
}

fn verify_virtualized_quiet_band() {
    let plan = contract::compile(VIRTUAL_LIST_APP)
        .expect("compile virtualized list")
        .encode();
    let mut session = Session::boot(
        &plan,
        1,
        Viewport {
            width: 390.0,
            height: 844.0,
            font: 16.0,
        },
        SafeAreaInsets::default(),
        FixedMeasure,
    )
    .expect("boot virtualized list");
    let _ = session.take_and_acknowledge_delta();
    let reqs = session.take_http_requests();
    let rows: Vec<String> = (1..=120)
        .map(|i| format!(r#"{{"id":"r-{i}","title":"Item #{i}"}}"#))
        .collect();
    let body = format!("[{}]", rows.join(",")).into_bytes();
    assert!(session.complete_http(
        reqs[0].id,
        200,
        vec![("content-type".into(), "application/json".into())],
        body,
        10,
    ));
    let _ = session.take_and_acknowledge_delta();
    let list_id = session
        .roots()
        .iter()
        .copied()
        .find_map(|root| find_scroll_node(session.snapshot(), root))
        .expect("virtualized list scroll node");
    assert!(session.scroll(list_id, 1.0, 15));
    let _ = session.take_and_acknowledge_delta();
    let (lo, hi) = session
        .quiet_interval(list_id)
        .expect("virtualized list exposes bounded quiet scroll interval");
    assert!(
        lo <= 1.0 && hi > 100.0 && hi.is_finite(),
        "expected finite upper quiet bound > 100dp, got ({lo}, {hi})"
    );
}

#[test]
#[ignore = "builds and drives unseeded and seeded Android hybrid APKs on an attached Android emulator to verify zero quiet-scroll engine wakes"]
fn android_quiet_scroll_wake_and_seeded_regression() {
    let root = repo_root();
    verify_virtualized_quiet_band();

    let serial = pick_available_device();
    let stage = TempStage::new("exact-android-scroll-probe");
    let app_dir = stage.path().join("scroll-probe-app");
    fs::create_dir_all(&app_dir).expect("create probe app dir");
    fs::write(
        app_dir.join("app.json"),
        format!(
            "{{\n  \"app\": {{\n    \"id\": \"{PKG}\",\n    \"name\": \"Scroll Probe\"\n  }}\n}}\n"
        ),
    )
    .expect("write app.json");
    fs::write(app_dir.join("app.contract"), SCROLL_PROBE_APP).expect("write app.contract");

    // 1. Build the real unseeded ARM64 release APK outside the repository tree.
    let unseeded_apk = stage.path().join("scroll-probe-unseeded.apk");
    let build_out = Command::new(root.join("android/hybrid/build.sh"))
        .current_dir(&root)
        .arg(&app_dir)
        .args([
            "--out",
            unseeded_apk.to_str().unwrap(),
            "--profile",
            "release",
        ])
        .output()
        .expect("run android/hybrid/build.sh");
    assert!(
        build_out.status.success(),
        "android/hybrid/build.sh failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&build_out.stdout),
        String::from_utf8_lossy(&build_out.stderr),
    );
    assert!(
        unseeded_apk.is_file(),
        "expected unseeded APK at {}",
        unseeded_apk.display()
    );

    let _installed = InstalledApk {
        serial: serial.clone(),
        pkg: PKG.to_owned(),
    };

    // 2. Drive the unseeded APK live on the emulator and confirm 0 engine wakes on quiet scroll.
    drive_quiet_scroll_journey(&serial, &unseeded_apk)
        .expect("unseeded Android APK must emit 0 engine wakes during and after a quiet scroll");

    // 3. Repackage an out-of-band seeded APK whose temporary ExactCanvasView.kt copy drops the
    //    quiet-scroll wake guard, reusing the exact native library and resources.
    let seeded_apk = stage.path().join("scroll-probe-seeded.apk");
    build_seeded_quiet_wake_apk(&root, stage.path(), &unseeded_apk, &seeded_apk);

    // 4. Drive the seeded APK live on the emulator and assert the counted-wake check refuses it.
    let seed_err = drive_quiet_scroll_journey(&serial, &seeded_apk)
        .expect_err("seeded APK bypassing quiet-scroll suppression must be refused");
    assert!(
        seed_err.contains("quiet scroll woke the engine"),
        "unexpected seeded refusal diagnostic: {seed_err}"
    );
    eprintln!("seed refused: android-quiet-scroll-wake :: {seed_err}");
    assert_eq!(SEED_NAME, "android-quiet-scroll-wake");
}

fn latest_child_dir(parent: &Path, prefix: Option<&str>) -> PathBuf {
    let mut dirs: Vec<PathBuf> = fs::read_dir(parent)
        .unwrap_or_else(|e| panic!("read_dir {}: {e}", parent.display()))
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|p| {
            p.is_dir()
                && prefix.is_none_or(|pfx| {
                    p.file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n.starts_with(pfx))
                })
        })
        .collect();
    dirs.sort_by(|a, b| {
        let an = a.file_name().and_then(|n| n.to_str()).unwrap_or("");
        let bn = b.file_name().and_then(|n| n.to_str()).unwrap_or("");
        an.len().cmp(&bn.len()).then_with(|| an.cmp(bn))
    });
    dirs.pop()
        .unwrap_or_else(|| panic!("no matching subdirectory under {}", parent.display()))
}

fn find_android_sdk() -> PathBuf {
    if let Ok(home) = std::env::var("ANDROID_HOME") {
        let p = PathBuf::from(home);
        if p.is_dir() {
            return p;
        }
    }
    let home = std::env::var("HOME").expect("HOME env");
    let mac = PathBuf::from(&home).join("Library/Android/sdk");
    if mac.is_dir() {
        return mac;
    }
    PathBuf::from(&home).join("Android/Sdk")
}

fn find_kotlin_toolchain() -> (Option<PathBuf>, PathBuf, Option<String>) {
    let home = std::env::var("HOME").expect("HOME env");
    let studio_kotlinc = PathBuf::from(
        "/Applications/Android Studio.app/Contents/plugins/Kotlin/kotlinc/bin/kotlinc",
    );
    let local_kotlinc = PathBuf::from(&home).join(".local/kotlinc/bin/kotlinc");
    let kotlinc = std::env::var("KOTLINC")
        .ok()
        .map(PathBuf::from)
        .filter(|p| p.is_file())
        .or_else(|| studio_kotlinc.is_file().then_some(studio_kotlinc))
        .or_else(|| local_kotlinc.is_file().then_some(local_kotlinc))
        .or_else(|| {
            Command::new("which")
                .arg("kotlinc")
                .output()
                .ok()
                .filter(|o| o.status.success())
                .map(|o| PathBuf::from(String::from_utf8_lossy(&o.stdout).trim()))
                .filter(|p| p.is_file())
        });

    let studio_stdlib = PathBuf::from(
        "/Applications/Android Studio.app/Contents/plugins/Kotlin/kotlinc/lib/kotlin-stdlib.jar",
    );
    let mut stdlib = std::env::var("KOTLIN_STDLIB")
        .ok()
        .map(PathBuf::from)
        .filter(|p| p.is_file())
        .or_else(|| studio_stdlib.is_file().then_some(studio_stdlib));

    if stdlib.is_none() {
        if let Some(ref k) = kotlinc {
            if let Some(kroot) = k.parent().and_then(Path::parent) {
                let candidate = kroot.join("lib/kotlin-stdlib.jar");
                if candidate.is_file() {
                    stdlib = Some(candidate);
                }
            }
        }
    }

    let gradle_cache = PathBuf::from(&home).join(".gradle/caches/modules-2/files-2.1");
    let mut compiler_cp: Option<String> = None;
    if stdlib.is_none() {
        stdlib = find_latest_jar(
            &gradle_cache.join("org.jetbrains.kotlin/kotlin-stdlib"),
            "kotlin-stdlib-",
        );
    }
    let stdlib_path = stdlib.expect("locate kotlin-stdlib.jar");
    if kotlinc.is_none() {
        let compiler_jar = find_latest_jar(
            &gradle_cache.join("org.jetbrains.kotlin/kotlin-compiler-embeddable"),
            "kotlin-compiler-embeddable-",
        )
        .expect("locate kotlinc or kotlin-compiler-embeddable jar");
        let mut parts = vec![
            compiler_jar.to_string_lossy().into_owned(),
            stdlib_path.to_string_lossy().into_owned(),
        ];
        for (sub, pfx) in [
            (
                "org.jetbrains.kotlinx/kotlinx-coroutines-core-jvm",
                "kotlinx-coroutines-core-jvm-",
            ),
            (
                "org.jetbrains.kotlin/kotlin-script-runtime",
                "kotlin-script-runtime-",
            ),
            ("org.jetbrains.kotlin/kotlin-reflect", "kotlin-reflect-"),
            ("org.jetbrains/annotations", "annotations-"),
        ] {
            if let Some(jar) = find_latest_jar(&gradle_cache.join(sub), pfx) {
                parts.push(jar.to_string_lossy().into_owned());
            }
        }
        compiler_cp = Some(parts.join(":"));
    }
    (kotlinc, stdlib_path, compiler_cp)
}

fn find_latest_jar(dir: &Path, prefix: &str) -> Option<PathBuf> {
    let mut found = Vec::new();
    collect_jars(dir, prefix, &mut found);
    found.sort();
    found.pop()
}

fn collect_jars(dir: &Path, prefix: &str, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            collect_jars(&p, prefix, out);
        } else if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
            if name.starts_with(prefix)
                && name.ends_with(".jar")
                && !name.ends_with("-sources.jar")
                && !name.ends_with("-javadoc.jar")
            {
                out.push(p);
            }
        }
    }
}

fn build_seeded_quiet_wake_apk(root: &Path, stage: &Path, unseeded_apk: &Path, out_apk: &Path) {
    let sdk = find_android_sdk();
    let build_tools = latest_child_dir(&sdk.join("build-tools"), None);
    let platform = latest_child_dir(&sdk.join("platforms"), Some("android-"));
    let android_jar = platform.join("android.jar");
    let (kotlinc, kotlin_stdlib, compiler_cp) = find_kotlin_toolchain();

    let seed_work = stage.join("seed-work");
    let seed_classes = seed_work.join("classes");
    let seed_dex = seed_work.join("dex");
    fs::create_dir_all(&seed_classes).expect("mkdir seed classes");
    fs::create_dir_all(&seed_dex).expect("mkdir seed dex");

    // Mutate only a temporary out-of-band copy of ExactCanvasView.kt to ignore quiet intervals.
    let java_dir = root.join("android/hybrid/app/src/main/java/exact/android");
    let orig_canvas =
        fs::read_to_string(java_dir.join("ExactCanvasView.kt")).expect("read ExactCanvasView.kt");
    let seeded_canvas = orig_canvas.replace(
        "quietLo == Float.NEGATIVE_INFINITY && quietHi == Float.POSITIVE_INFINITY",
        "false // seeded: ignore unbounded quiet interval",
    );
    assert_ne!(
        orig_canvas, seeded_canvas,
        "out-of-band seed must mutate ExactCanvasView.kt quiet-scroll suppression"
    );
    let seeded_kt = seed_work.join("ExactCanvasView.kt");
    fs::write(&seeded_kt, seeded_canvas).expect("write seeded ExactCanvasView.kt");

    let mut kt_sources: Vec<PathBuf> = Vec::new();
    for entry in fs::read_dir(&java_dir).expect("read exact/android dir") {
        let p = entry.expect("dir entry").path();
        if p.extension().and_then(|e| e.to_str()) != Some("kt") {
            continue;
        }
        let base = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if matches!(base, "ExactCanvasView.kt" | "Tier2Shaper.kt") {
            continue;
        }
        kt_sources.push(p);
    }
    kt_sources.push(seeded_kt);

    let compile_cp = format!(
        "{}:{}:{}",
        android_jar.display(),
        kotlin_stdlib.display(),
        seed_classes.display()
    );
    let mut kcmd = if let Some(cp) = compiler_cp {
        let mut c = Command::new("java");
        c.args([
            "-cp",
            &cp,
            "org.jetbrains.kotlin.cli.jvm.K2JVMCompiler",
            "-jvm-target",
            "17",
            "-no-stdlib",
            "-no-reflect",
            "-classpath",
            &compile_cp,
            "-d",
            seed_classes.to_str().unwrap(),
        ]);
        c
    } else {
        let mut c = Command::new(kotlinc.expect("kotlinc"));
        c.args([
            "-jvm-target",
            "17",
            "-no-reflect",
            "-classpath",
            &compile_cp,
            "-d",
            seed_classes.to_str().unwrap(),
        ]);
        c
    };
    for src in &kt_sources {
        kcmd.arg(src);
    }
    let kout = kcmd.output().expect("compile seeded Kotlin");
    assert!(
        kout.status.success(),
        "seeded Kotlin compile failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&kout.stdout),
        String::from_utf8_lossy(&kout.stderr)
    );

    let classes_jar = seed_work.join("seeded-classes.jar");
    let zjar = Command::new("zip")
        .current_dir(&seed_classes)
        .args(["-q", "-r", classes_jar.to_str().unwrap(), "."])
        .output()
        .expect("zip seeded classes");
    assert!(zjar.status.success(), "zip seeded classes failed");

    let d8_out = Command::new(build_tools.join("d8"))
        .args([
            "--release",
            "--min-api",
            "29",
            "--lib",
            android_jar.to_str().unwrap(),
            "--output",
            seed_dex.to_str().unwrap(),
            classes_jar.to_str().unwrap(),
            kotlin_stdlib.to_str().unwrap(),
        ])
        .output()
        .expect("run d8 on seeded classes");
    assert!(
        d8_out.status.success(),
        "d8 failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&d8_out.stdout),
        String::from_utf8_lossy(&d8_out.stderr)
    );

    let unsigned = seed_work.join("unsigned.apk");
    fs::copy(unseeded_apk, &unsigned).expect("copy unseeded APK");
    let _ = Command::new("zip")
        .args(["-q", "-d", unsigned.to_str().unwrap(), "classes*.dex"])
        .output();
    let dex_files: Vec<String> = fs::read_dir(&seed_dex)
        .expect("read seed dex dir")
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            (name.starts_with("classes") && name.ends_with(".dex")).then_some(name)
        })
        .collect();
    assert!(!dex_files.is_empty(), "d8 produced no classes*.dex");
    let mut zadd = Command::new("zip");
    zadd.current_dir(&seed_dex)
        .args(["-q", "-0", "-u", unsigned.to_str().unwrap()]);
    for d in &dex_files {
        zadd.arg(d);
    }
    let zadd_out = zadd.output().expect("update APK with seeded dex");
    assert!(zadd_out.status.success(), "zip -u seeded dex failed");

    let aligned = seed_work.join("aligned.apk");
    let align_out = Command::new(build_tools.join("zipalign"))
        .args([
            "-f",
            "-P",
            "16",
            "4",
            unsigned.to_str().unwrap(),
            aligned.to_str().unwrap(),
        ])
        .output()
        .expect("zipalign seeded APK");
    assert!(align_out.status.success(), "zipalign seeded APK failed");

    let keystore = root.join("target/android/debug.keystore");
    let sign_out = Command::new(build_tools.join("apksigner"))
        .args([
            "sign",
            "--v1-signing-enabled",
            "false",
            "--ks",
            keystore.to_str().unwrap(),
            "--ks-pass",
            "pass:android",
            "--ks-key-alias",
            "exact",
            "--key-pass",
            "pass:android",
            "--out",
            out_apk.to_str().unwrap(),
            aligned.to_str().unwrap(),
        ])
        .output()
        .expect("apksigner seeded APK");
    assert!(
        sign_out.status.success(),
        "apksigner seeded APK failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&sign_out.stdout),
        String::from_utf8_lossy(&sign_out.stderr)
    );
}
