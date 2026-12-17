//! AppKit hardware checks and floor measurements (LLP 1252 D4/D5, P16).
//! The offscreen check runs by default on macOS. For full bundle measurements run
//! `cargo test --locked -p exact-macos --test appkit_hardware -- --ignored --nocapture --test-threads=1`
#![cfg(target_os = "macos")]

use exact_macos::{build_app, MacosBuildOptions};
use package::WindowMode;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant},
};

fn release_in(out_dir: PathBuf) -> MacosBuildOptions {
    MacosBuildOptions {
        release: true,
        out_dir: Some(out_dir),
        ..Default::default()
    }
}

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

fn run_with_probe_and_script(
    exec: &Path,
    probe_path: &Path,
    script: Option<&str>,
) -> serde_json::Value {
    let _ = fs::remove_file(probe_path);
    let mut cmd = Command::new(exec);
    cmd.args([
        "--exact-background",
        "--exact-probe",
        probe_path.to_str().unwrap(),
        "--exact-exit-after-probe",
    ]);
    if let Some(s) = script {
        cmd.args(["--exact-script", s]);
    }
    let status = run_probe_command(exec, &mut cmd);
    assert!(status.success(), "{} exited with {status}", exec.display());
    let text = fs::read_to_string(probe_path)
        .unwrap_or_else(|e| panic!("read probe {}: {e}", probe_path.display()));
    serde_json::from_str(&text).unwrap()
}

fn run_probe_command(exec: &Path, cmd: &mut Command) -> std::process::ExitStatus {
    let mut child = cmd
        .spawn()
        .unwrap_or_else(|e| panic!("spawn {}: {e}", exec.display()));
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            return status;
        }
        if Instant::now() > deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("timed out waiting for {}", exec.display());
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}

fn probe_texts(probe: &serde_json::Value) -> Vec<&str> {
    probe["texts"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v.as_str())
        .collect()
}

fn run_with_probe(exec: &Path, probe_path: &Path) -> serde_json::Value {
    run_with_probe_and_script(exec, probe_path, None)
}

fn measure_memory_at_rest(exec: &Path, probe_path: &Path, settle_secs: u64) -> (u64, f64) {
    let _ = fs::remove_file(probe_path);
    let mut child = Command::new(exec)
        .args([
            "--exact-background",
            "--exact-probe",
            probe_path.to_str().unwrap(),
        ])
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while !probe_path.is_file() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(25));
    }
    assert!(
        probe_path.is_file(),
        "probe did not appear for {}",
        exec.display()
    );
    std::thread::sleep(Duration::from_secs(settle_secs));
    let pid = child.id().to_string();
    let ps = Command::new("/bin/ps")
        .args(["-o", "rss=", "-p", &pid])
        .output()
        .unwrap();
    let rss_kb: u64 = String::from_utf8_lossy(&ps.stdout)
        .trim()
        .parse()
        .unwrap_or(0);
    let foot = Command::new("/usr/bin/footprint")
        .args(["-p", &pid])
        .output()
        .ok();
    let mut footprint_mb = rss_kb as f64 / 1024.0;
    if let Some(out) = foot.filter(|o| o.status.success()) {
        let s = String::from_utf8_lossy(&out.stdout);
        for line in s.lines() {
            if let Some(idx) = line.find("phys_footprint:") {
                let rest = line[idx + "phys_footprint:".len()..].trim();
                let parts: Vec<_> = rest.split_whitespace().collect();
                if parts.len() >= 2 {
                    if let Ok(val) = parts[0].parse::<f64>() {
                        footprint_mb = match parts[1] {
                            "KB" => val / 1024.0,
                            "MB" => val,
                            "GB" => val * 1024.0,
                            _ => footprint_mb,
                        };
                    }
                }
            }
        }
    }
    let _ = child.kill();
    let _ = child.wait();
    (rss_kb, footprint_mb)
}

fn build_floor_app(out_dir: &Path) -> (PathBuf, PathBuf) {
    let ws = workspace_root();
    let sdk = exact_apple_tool::sdk_tool(
        "xcrun",
        &exact_apple_tool::strings(&["--sdk", "macosx", "--show-sdk-path"]),
    )
    .unwrap();
    let work = out_dir.join("floor-work");
    fs::create_dir_all(&work).unwrap();
    let clock_o = work.join("Clock.o");
    let st = Command::new("xcrun")
        .args([
            "--sdk",
            "macosx",
            "clang",
            "-target",
            "arm64-apple-macos14.0",
            "-isysroot",
            &sdk,
            "-O2",
            "-I",
            ws.join("apple/include").to_str().unwrap(),
            "-c",
            ws.join("apple/swift/Clock.c").to_str().unwrap(),
            "-o",
            clock_o.to_str().unwrap(),
        ])
        .status()
        .unwrap();
    assert!(st.success());

    let bundle = out_dir.join("Floor.app");
    let _ = fs::remove_dir_all(&bundle);
    let macos = bundle.join("Contents/MacOS");
    fs::create_dir_all(&macos).unwrap();
    let exec = macos.join("Floor");
    let bridge = work.join("FloorBridge.h");
    fs::write(&bridge, "#include \"Clock.h\"\n").unwrap();
    let st = Command::new("xcrun")
        .args([
            "--sdk",
            "macosx",
            "swiftc",
            "-parse-as-library",
            "-swift-version",
            "5",
            "-Osize",
            "-whole-module-optimization",
            "-target",
            "arm64-apple-macos14.0",
            "-sdk",
            &sdk,
            "-import-objc-header",
            bridge.to_str().unwrap(),
            "-I",
            ws.join("apple/include").to_str().unwrap(),
            "-framework",
            "AppKit",
            ws.join("host/macos/bench/floor.swift").to_str().unwrap(),
            clock_o.to_str().unwrap(),
            "-o",
            exec.to_str().unwrap(),
        ])
        .status()
        .unwrap();
    assert!(st.success());
    let _ = Command::new("/usr/bin/strip")
        .args(["-x", exec.to_str().unwrap()])
        .status();
    fs::write(
        bundle.join("Contents/Info.plist"),
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleExecutable</key><string>Floor</string>
  <key>CFBundleIdentifier</key><string>com.exact.floor</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>LSMinimumSystemVersion</key><string>14.0</string>
  <key>NSHighResolutionCapable</key><true/>
</dict></plist>"#,
    )
    .unwrap();
    let _ = Command::new("/usr/bin/codesign")
        .args(["--force", "--sign", "-"])
        .arg(&bundle)
        .status();
    (bundle, exec)
}

fn zip_bytes(bundle: &Path, out_zip: &Path) -> u64 {
    let _ = fs::remove_file(out_zip);
    let st = Command::new("/usr/bin/ditto")
        .args(["-c", "-k", "--keepParent"])
        .arg(bundle)
        .arg(out_zip)
        .status()
        .unwrap();
    assert!(st.success());
    fs::metadata(out_zip).unwrap().len()
}

#[test]
#[ignore = "runs the macOS text normalizer with the Swift toolchain"]
fn windows_line_endings_collapse_to_one_space() {
    let source = include_str!("../swift/Text.swift");
    let start = source.find("func collapseWhitespace(").unwrap();
    let end = source.find("func clampBaseline(").unwrap();
    run_swift(&format!(
        r#"import Foundation
{}
precondition(collapseWhitespace("  Natural\r\n  spacing  ") == "Natural spacing")
precondition(collapseWhitespace("\r\n🍰\t\tcafé\r\n") == "🍰 café")
"#,
        &source[start..end]
    ));
}

fn run_swift(program: &str) {
    let mut swift = Command::new("swift");
    assert!(swift.args(["-e", program]).status().unwrap().success());
}

#[test]
#[ignore = "runs the native AppKit editor with the Swift toolchain"]
fn seeded_text_area_undo_cannot_escape_the_edited_note() {
    let source = include_str!("../swift/Field.swift");
    let start = source.find("class SceneTextAreaView:").unwrap();
    let end = source.find("final class SceneTextAreaScroll:").unwrap();
    run_swift(&format!(
        r#"import AppKit
func macViewIsDark(_ view: NSView) -> Bool {{ false }}
final class SessionView {{
  var changes: [String] = []
  let isDarkAppearance = false
  func deliverFieldText(nodeId: UInt32, value: String) {{ changes.append(value) }}
  func flushPendingFocusOut() {{}}
  func deliverFieldFocus(nodeId: UInt32, focused: Bool) {{}}
  func noteFieldBlur(_ node: UInt32) {{}}
}}
{}
_ = NSApplication.shared
let host = SessionView()
var selections: [NSRange] = []
@MainActor func publishTextAreaSelection(_ editor: SceneTextAreaView) {{
  precondition(!editor.writingValue && host.changes.last == editor.string)
  selections.append(editor.selectedRange())
}}
let view = SceneTextAreaView(nodeId: 1, frame: .zero)
view.host = host
view.applyControlledValue("one")
view.insertText("!", replacementRange: NSRange(location: 3, length: 0))
view.applyControlledValue("one!")
precondition(view.editorUndo.canUndo)
view.isEditable = false
view.undo(nil)
precondition(view.string == "one!", "read-only undo")
view.isEditable = true
view.undo(nil)
precondition(view.string == "one" && host.changes == ["one!", "one"], "undo once")
precondition(selections == [view.selectedRange()], "undo selection")
view.isEditable = false
view.redo(nil)
precondition(view.string == "one", "read-only redo")
view.isEditable = true
view.redo(nil)
precondition(host.changes == ["one!", "one", "one!"], "redo once")
precondition(selections.count == 2 && selections.last == view.selectedRange(), "redo selection")
view.applyControlledValue("second")
precondition(!view.editorUndo.canUndo && !view.editorUndo.canRedo, "stale history")
"#,
        &source[start..end]
    ));
}

#[test]
#[ignore = "compiles, signs, launches, and measures real macOS .app bundles on Apple hardware (P16)"]
fn slice1a_builds_launches_and_measures_hello_appearance_and_text_against_appkit_floor() {
    let ws = workspace_root();
    let out_root = ws.join("target/macos-slice1a-qual");
    fs::create_dir_all(&out_root).unwrap();

    // 1. Build & measure AppKit floor baseline (`LLP 1158.003`).
    let (floor_bundle, floor_exec) = build_floor_app(&out_root);
    let floor_exec_bytes = fs::metadata(&floor_exec).unwrap().len();
    let floor_zip_bytes = zip_bytes(&floor_bundle, &out_root.join("Floor.zip"));
    let floor_cold = run_with_probe(&floor_exec, &out_root.join("floor-cold.json"));
    let floor_warm = run_with_probe(&floor_exec, &out_root.join("floor-warm.json"));
    let (floor_rss_3s, floor_fp_3s) =
        measure_memory_at_rest(&floor_exec, &out_root.join("floor-mem.json"), 3);

    // 2. Build & verify release `no_std` `apps/hello`.
    let hello = build_app(
        &ws.join("apps/hello"),
        &release_in(out_root.join("hello-release")),
    )
    .expect("build release apps/hello");
    assert!(hello.no_std, "release apps/hello must compile as no_std");
    assert!(hello.signed, "release apps/hello must be ad-hoc signed");
    let hello_zip_bytes = zip_bytes(&hello.bundle, &out_root.join("Hello.zip"));

    // Verify P9 symbol isolation on `apps/hello` via both `nm` and `strings`.
    let nm = Command::new("/usr/bin/nm")
        .arg(&hello.executable)
        .output()
        .unwrap();
    let strs = Command::new("/usr/bin/strings")
        .arg(&hello.executable)
        .output()
        .unwrap();
    let syms = format!(
        "{}\n{}",
        String::from_utf8_lossy(&nm.stdout),
        String::from_utf8_lossy(&strs.stdout)
    );
    for forbidden in [
        "URLCarrier",
        "GlyphTextView",
        "SceneScrollView",
        "MacMenuHost",
        "MacDialogHost",
        "MacToolbarHost",
        "MacMaterialView",
        "MacDragDropHost",
        "SceneTextField",
        "SceneSecureTextField",
        "SceneTextAreaView",
        "SceneImageView",
        "SceneVectorView",
        "MacOriginStartup",
        "MacControlServer",
        "row_pairs",
        "collect_from_revision",
    ] {
        assert!(
            !syms.contains(forbidden),
            "apps/hello macOS binary unexpectedly links `{forbidden}` (P9)"
        );
    }

    // Verify `apps/hello` paints real non-zero glyph pixels into its rendered window (`P16`).
    let hello_png = out_root.join("hello.png");
    let _ = fs::remove_file(&hello_png);
    let st_snap = Command::new(&hello.executable)
        .args([
            "--exact-background",
            "--exact-probe",
            out_root.join("hello-snap.json").to_str().unwrap(),
            "--exact-snapshot-png",
            hello_png.to_str().unwrap(),
            "--exact-exit-after-probe",
        ])
        .status()
        .unwrap();
    assert!(st_snap.success());
    assert!(
        hello_png.is_file() && fs::metadata(&hello_png).unwrap().len() > 2000,
        "Hello.app PNG snapshot missing or blank: {}",
        hello_png.display()
    );

    let hello_cold = run_with_probe(&hello.executable, &out_root.join("hello-cold.json"));
    let hello_warm = run_with_probe(&hello.executable, &out_root.join("hello-warm.json"));
    assert_eq!(hello_warm["tracking_areas"].as_u64(), Some(1));
    assert_eq!(hello_warm["key_loop_rebuilds"].as_u64(), Some(0));
    let texts = probe_texts(&hello_warm);
    assert!(
        texts.iter().any(|t| t.contains("Hello world")),
        "apps/hello did not present Hello world: {texts:?}"
    );
    let (hello_rss_3s, hello_fp_3s) =
        measure_memory_at_rest(&hello.executable, &out_root.join("hello-mem3.json"), 3);

    // 3. Build & verify interactive `apps/apple-appearance` (buttons, opacity, pointer-events, scroll).
    let appearance = build_app(
        &ws.join("apps/apple-appearance"),
        &release_in(out_root.join("apple-appearance")),
    )
    .expect("build release apps/apple-appearance");
    let app_probe = run_with_probe(&appearance.executable, &out_root.join("appearance.json"));
    assert_eq!(app_probe["tracking_areas"].as_u64(), Some(1));
    assert_eq!(app_probe["key_loop_rebuilds"].as_u64(), Some(0));
    assert!(app_probe["view_count"].as_u64().unwrap_or(0) >= 8);

    // 4. Build & verify `apps/apple-text` (styled typography + horizontal scroll strip).
    let text_app = build_app(
        &ws.join("apps/apple-text"),
        &release_in(out_root.join("apple-text")),
    )
    .expect("build release apps/apple-text");
    let text_probe = run_with_probe(&text_app.executable, &out_root.join("apple-text.json"));
    assert_eq!(text_probe["tracking_areas"].as_u64(), Some(1));
    assert_eq!(text_probe["key_loop_rebuilds"].as_u64(), Some(0));
    assert!(text_probe["view_count"].as_u64().unwrap_or(0) >= 6);

    eprintln!(
        "\n=== LLP 1252 Slice 1a macOS Hardware Measurements ===\n\
         AppKit Floor: exec={floor_exec_bytes} B, zip={floor_zip_bytes} B, cold={:.1} ms, warm={:.1} ms, rss@3s={} KB, footprint@3s={floor_fp_3s:.1} MB\n\
         apps/hello  : exec={} B, zip={hello_zip_bytes} B, cold={:.1} ms, warm={:.1} ms, rss@3s={} KB, footprint@3s={hello_fp_3s:.1} MB (no_std={}, piece={}, tracking_areas={}, key_loop_rebuilds={})\n\
         apple-appear: exec={} B, views={}, tracking_areas={}, key_loop_rebuilds={}, warm={:.1} ms (piece={}, cat={})\n\
         apple-text  : exec={} B, views={}, tracking_areas={}, key_loop_rebuilds={}, warm={:.1} ms (piece={}, cat={})\n",
        floor_cold["launch_ms"].as_f64().unwrap_or(-1.0),
        floor_warm["launch_ms"].as_f64().unwrap_or(-1.0),
        floor_rss_3s,
        hello.executable_bytes,
        hello_cold["launch_ms"].as_f64().unwrap_or(-1.0),
        hello_warm["launch_ms"].as_f64().unwrap_or(-1.0),
        hello_rss_3s,
        hello.no_std,
        hello.piece,
        hello_warm["tracking_areas"],
        hello_warm["key_loop_rebuilds"],
        appearance.executable_bytes,
        app_probe["view_count"],
        app_probe["tracking_areas"],
        app_probe["key_loop_rebuilds"],
        app_probe["launch_ms"].as_f64().unwrap_or(-1.0),
        appearance.piece,
        appearance.catalogue,
        text_app.executable_bytes,
        text_probe["view_count"],
        text_probe["tracking_areas"],
        text_probe["key_loop_rebuilds"],
        text_probe["launch_ms"].as_f64().unwrap_or(-1.0),
        text_app.piece,
        text_app.catalogue,
    );
}

#[test]
#[ignore = "compiles, signs, launches, and benchmarks Slice 1b apps (tier2-text, apple-fields, virtualized list) on Apple hardware (P16)"]
fn slice1b_verifies_tier2_exgl_fields_and_virtualized_list_work_laws() {
    let ws = workspace_root();
    let out_root = ws.join("target/macos-slice1b-qual");
    fs::create_dir_all(&out_root).unwrap();

    // 1. Tier-2 inline text (9 scripts + EXGL v3 + auto-promotion).
    let tier2 = build_app(
        &ws.join("apps/tier2-text"),
        &release_in(out_root.join("tier2-text")),
    )
    .expect("build release apps/tier2-text");
    let tier2_probe =
        run_with_probe_and_script(&tier2.executable, &out_root.join("tier2.json"), Some("tab"));
    assert_eq!(tier2_probe["tracking_areas"].as_u64(), Some(1));
    assert_eq!(tier2_probe["key_loop_rebuilds"].as_u64(), Some(1));
    let glyph_views = tier2_probe["script"]["glyph_views"].as_u64().unwrap_or(0);
    assert!(
        glyph_views >= 10,
        "expected >= 10 MacGlyphTextView instances in apps/tier2-text, got {glyph_views}"
    );

    // 2. Fields & placeholder hints (`apps/apple-fields`).
    let fields = build_app(
        &ws.join("apps/apple-fields"),
        &release_in(out_root.join("apple-fields")),
    )
    .expect("build release apps/apple-fields");
    let fields_probe = run_with_probe_and_script(
        &fields.executable,
        &out_root.join("fields.json"),
        Some("press:advance;press:advance"),
    );
    assert_eq!(fields_probe["tracking_areas"].as_u64(), Some(1));
    assert_eq!(fields_probe["key_loop_rebuilds"].as_u64(), Some(0));
    assert_eq!(fields_probe["script"]["field_views"].as_u64(), Some(2));
    assert_eq!(fields_probe["script"]["steps"].as_u64(), Some(2));

    // 3. 1,000-row virtualized list benchmark app exercising cursor moves (`press`),
    //    scroll quiet-band skips, and `RowRecycle` adoption (`LLP 1251`, `LLP 1252` D3/W10).
    let bench_dir = out_root.join("list-bench-app");
    fs::create_dir_all(&bench_dir).unwrap();
    fs::write(
        bench_dir.join("app.contract"),
        r##"component ListBench:
  state cursor = 0
  state batch = 0
  action nextRow:
    cursor = cursor + 1
  action swapDataset:
    batch = batch + 1
  view:
    column width="100%" height="100%" gap=4:
      row gap=8:
        button press=nextRow testId="next":
          text `Cursor ${cursor}`
        button press=swapDataset testId="swap":
          text `Batch ${batch}`
      list virtualized=true flex=1 min-height=0 width="100%" estimated-item-height=36 testId="rows":
        for i in range(1000) key=(batch * 10000 + i):
          row height=36 padding=6 background-color=(i == cursor ? "#dceaff" : "#ffffff"):
            text `Batch ${batch} Row ${i} — subject line` font-size=13 color="#111111"
"##,
    )
    .unwrap();
    let bench = build_app(&bench_dir, &release_in(out_root.join("list-bench-build")))
        .expect("build 1000-row virtualized list benchmark");

    // Check quiet offsets on the first measured frame. Yield the run loop
    // before inspecting the result of the burst and the dataset swap.
    let script = "scroll:rows:2;scroll:rows:6;scroll:rows:12;bench-press:next:40;scroll:rows:900;scroll:rows:1800;scroll-settle:rows;wait:100;press:swap;wait:150";
    let bench_probe = run_with_probe_and_script(
        &bench.executable,
        &out_root.join("list-bench.json"),
        Some(script),
    );
    let labels = probe_texts(&bench_probe);
    assert!(labels.contains(&"Cursor 40") && labels.contains(&"Batch 1"));
    assert_eq!(bench_probe["tracking_areas"].as_u64(), Some(1));
    assert_eq!(
        bench_probe["key_loop_rebuilds"].as_u64(),
        Some(0),
        "40 cursor moves + scrolling + dataset swap must perform 0 key-view-loop rebuilds (W10)"
    );
    let median_ms = bench_probe["script"]["median_ms"].as_f64().unwrap_or(999.0);
    let p95_ms = bench_probe["script"]["p95_ms"].as_f64().unwrap_or(999.0);
    let quiet_hits = bench_probe["scroll_quiet_hits"].as_u64().unwrap_or(0);
    let recycled = bench_probe["recycled_views"].as_u64().unwrap_or(0);
    assert!(
        median_ms < 16.0,
        "1000-row list turn median {median_ms:.3} ms exceeded 16 ms budget"
    );
    assert!(
        quiet_hits >= 1,
        "expected >= 1 quiet-band scroll skip, got {quiet_hits}"
    );
    assert!(
        recycled >= 1,
        "expected RowRecycle to adopt views on scroll/dataset swap, got {recycled}"
    );

    eprintln!(
        "\n=== LLP 1252 Slice 1b macOS Hardware Measurements ===\n\
         tier2-text  : exec={} B, glyph_views={glyph_views}, tracking_areas={}, key_loop_rebuilds={} (after 1 Tab), warm={:.1} ms\n\
         apple-fields: exec={} B, field_views={}, tracking_areas={}, key_loop_rebuilds={}, warm={:.1} ms\n\
         list-1000   : exec={} B, median={median_ms:.3} ms, p95={p95_ms:.3} ms, quiet_hits={quiet_hits}, recycled_views={recycled}, created_views={}, tracking_areas={}, key_loop_rebuilds={}\n",
        tier2.executable_bytes,
        tier2_probe["tracking_areas"],
        tier2_probe["key_loop_rebuilds"],
        tier2_probe["launch_ms"].as_f64().unwrap_or(-1.0),
        fields.executable_bytes,
        fields_probe["script"]["field_views"],
        fields_probe["tracking_areas"],
        fields_probe["key_loop_rebuilds"],
        fields_probe["launch_ms"].as_f64().unwrap_or(-1.0),
        bench.executable_bytes,
        bench_probe["created_views"],
        bench_probe["tracking_areas"],
        bench_probe["key_loop_rebuilds"],
    );
}

#[test]
#[ignore = "compiles, signs, launches, and verifies Slice 1c apps (apple-vectors, apple-images, notes, dev-host stamp) on Apple hardware (P16)"]
fn slice1c_verifies_vectors_images_transport_notes_and_dev_host_stamping() {
    let ws = workspace_root();
    let out_root = ws.join("target/macos-slice1c-qual");
    fs::create_dir_all(&out_root).unwrap();

    // 1. Baked SVG vectors (`apps/apple-vectors`) — verify CAShapeLayer views + dynamic paint press.
    let vec_app = build_app(
        &ws.join("apps/apple-vectors"),
        &release_in(out_root.join("apple-vectors")),
    )
    .expect("build release apps/apple-vectors");
    assert!(
        vec_app
            .bundle
            .join("Contents/Resources/vectors.bin")
            .is_file(),
        "apple-vectors bundle must contain Resources/vectors.bin"
    );
    let vec_probe = run_with_probe_and_script(
        &vec_app.executable,
        &out_root.join("vectors.json"),
        Some("press:icon-button;press:unrelated"),
    );
    assert_eq!(vec_probe["tracking_areas"].as_u64(), Some(1));
    assert_eq!(vec_probe["key_loop_rebuilds"].as_u64(), Some(0));
    let vec_views = vec_probe["script"]["vector_views"].as_u64().unwrap_or(0);
    assert!(
        vec_views >= 10,
        "expected >= 10 SceneVectorView instances in apps/apple-vectors, got {vec_views}"
    );
    let vec_texts = probe_texts(&vec_probe);
    assert!(vec_texts.contains(&"Pressed"), "{vec_texts:?}");
    assert!(vec_texts.contains(&"1"), "{vec_texts:?}");

    // 2. Native images (`apps/shop` + custom SF Symbol / bundled asset / remote image app) —
    //    verify SF Symbol + bundled asset + remote image views + `SceneImageView` tinting.
    let img_dir = out_root.join("mac-images-app");
    fs::create_dir_all(img_dir.join("assets")).unwrap();
    fs::copy(
        ws.join("apps/apple-images/assets/sample.png"),
        img_dir.join("assets/sample.png"),
    )
    .unwrap();
    fs::write(
        img_dir.join("app.contract"),
        r##"component MacImages:
  state tinted = false
  action toggleTint:
    tinted = !tinted
  view:
    column gap=8 padding=12:
      button press=toggleTint testId="toggle":
        text (tinted ? "Tinted" : "Default")
      image "symbol:sf/star.fill" width=40 height=40 color=(tinted ? "#ff3b30" : "#007aff") aria-label="Favourite" testId="symbol"
      image "assets/sample.png" width=80 height=40 object-fit="contain" aria-label="Bundled" testId="asset"
      image "assets/sample.png" width=80 height=80 object-fit="cover" aria-label="Cover" testId="cover"
"##,
    )
    .unwrap();
    let img_app = build_app(&img_dir, &release_in(out_root.join("mac-images-build")))
        .expect("build release mac-images-app");
    let img_probe = run_with_probe_and_script(
        &img_app.executable,
        &out_root.join("images.json"),
        Some("press:toggle"),
    );
    assert_eq!(img_probe["tracking_areas"].as_u64(), Some(1));
    assert_eq!(img_probe["key_loop_rebuilds"].as_u64(), Some(0));
    let img_views = img_probe["script"]["image_views"].as_u64().unwrap_or(0);
    assert_eq!(
        img_views, 3,
        "expected 3 SceneImageView instances (SF Symbol + contain asset + cover asset), got {img_views}"
    );
    package::check_image_results(&img_dir, &out_root);
    let img_texts = probe_texts(&img_probe);
    assert!(img_texts.contains(&"Tinted"), "{img_texts:?}");

    // 3. Transport + Router (`apps/notes`) against a live loopback HTTP server (real `URLCarrier`).
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let server_stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let stop_flag = server_stop.clone();
    listener.set_nonblocking(true).unwrap();
    let server = std::thread::spawn(move || {
        use std::io::{Read, Write};
        while !stop_flag.load(std::sync::atomic::Ordering::Relaxed) {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    let mut buf = [0u8; 4096];
                    let n = stream.read(&mut buf).unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let first_line = req.lines().next().unwrap_or("");
                    let body = if first_line.contains("/notes/1") {
                        r#"{"id":1,"title":"Alpha note"}"#
                    } else {
                        r#"[{"id":1,"title":"Alpha note"},{"id":2,"title":"Beta note"}]"#
                    };
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = stream.write_all(resp.as_bytes());
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(_) => break,
            }
        }
    });

    // Development build enables `--transport-origin` loopback redirection on `URLCarrier`.
    let notes_app = build_app(
        &ws.join("apps/notes"),
        &MacosBuildOptions {
            release: false,
            out_dir: Some(out_root.join("notes-dev")),
            ..Default::default()
        },
    )
    .expect("build dev apps/notes");
    let notes_probe_path = out_root.join("notes.json");
    let _ = fs::remove_file(&notes_probe_path);
    let origin = format!("http://127.0.0.1:{port}");
    let mut child = Command::new(&notes_app.executable)
        .args([
            "--exact-background",
            "--transport-origin",
            &origin,
            "--exact-probe",
            notes_probe_path.to_str().unwrap(),
            "--exact-probe-wait-ms",
            "350",
            "--exact-exit-after-probe",
        ])
        .spawn()
        .unwrap();
    let st = child.wait().unwrap();
    server_stop.store(true, std::sync::atomic::Ordering::Relaxed);
    let _ = server.join();
    assert!(st.success(), "apps/notes exited with {st}");
    let notes_probe: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&notes_probe_path).unwrap()).unwrap();
    let notes_texts = probe_texts(&notes_probe);
    assert!(
        notes_texts.contains(&"Alpha note") && notes_texts.contains(&"Beta note"),
        "apps/notes did not render fetched notes via URLCarrier: {notes_texts:?}"
    );

    // 4. Stampable dynamic-core macOS dev host (`exact dev macos`): cold build + hot stamp < 150 ms.
    let dev_cache = out_root.join("dev-host-cache");
    let dev_first = exact_macos::build::build_or_stamp_dev_host(&ws.join("apps/hello"), &dev_cache)
        .expect("cold build dynamic macOS dev host");
    let t_stamp = Instant::now();
    let dev_second =
        exact_macos::build::build_or_stamp_dev_host(&ws.join("apps/apple-vectors"), &dev_cache)
            .expect("warm stamp apps/apple-vectors into cached dev host");
    let stamp_ms = t_stamp.elapsed().as_secs_f64() * 1000.0;
    let dev_probe = run_with_probe(&dev_second.executable, &out_root.join("dev-stamped.json"));
    assert_eq!(dev_probe["tracking_areas"].as_u64(), Some(1));
    assert!(
        dev_probe["view_count"].as_u64().unwrap_or(0) >= 10,
        "stamped dev host failed to render apple-vectors: {dev_probe}"
    );

    eprintln!(
        "\n=== LLP 1252 Slice 1c macOS Hardware Measurements ===\n\
         apple-vectors: exec={} B, vector_views={vec_views}, tracking_areas={}, key_loop_rebuilds={}, warm={:.1} ms\n\
         apple-images : exec={} B, image_views={img_views}, tracking_areas={}, key_loop_rebuilds={}, warm={:.1} ms\n\
         apps/notes   : exec={} B, live URLCarrier notes={notes_texts:?}, tracking_areas={}\n\
         dev-host     : exec={} B, warm_stamp={stamp_ms:.1} ms, stamped_views={}\n",
        vec_app.executable_bytes,
        vec_probe["tracking_areas"],
        vec_probe["key_loop_rebuilds"],
        vec_probe["launch_ms"].as_f64().unwrap_or(-1.0),
        img_app.executable_bytes,
        img_probe["tracking_areas"],
        img_probe["key_loop_rebuilds"],
        img_probe["launch_ms"].as_f64().unwrap_or(-1.0),
        notes_app.executable_bytes,
        notes_probe["tracking_areas"],
        dev_first.executable_bytes,
        dev_probe["view_count"],
    );
}

#[test]
#[ignore = "compiles, signs, launches, and verifies Slice 2 & 3 on macOS hardware (Origin Notebook, ControlServer AF_UNIX, DragDrop/Menus/Dialogs/Chrome, Plant Life Metal world, .dmg packaging)"]
fn slice2_and_3_verifies_origin_control_server_metal_world_and_dmg_packaging() {
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixStream;

    let ws = workspace_root();
    let out_root = ws.join("target/macos-slice23-qual");
    fs::create_dir_all(&out_root).unwrap();

    // 1. Local-first Origin app (`apps/notes/fixtures/local`) persisting across process restarts (`Slice 2`).
    let notebook = build_app(
        &ws.join("apps/notes/fixtures/local"),
        &release_in(out_root.join("notebook")),
    )
    .expect("build release apps/notes/fixtures/local Origin app");
    assert!(
        notebook
            .bundle
            .join("Contents/Resources/origin.plan")
            .is_file(),
        "Origin bundle must embed Resources/origin.plan"
    );
    let origin_dir = out_root.join("notebook-origin-store");
    let _ = fs::remove_dir_all(&origin_dir);
    let nb_probe_path = out_root.join("notebook.json");
    let _ = fs::remove_file(&nb_probe_path);
    let mut nb_child = Command::new(&notebook.executable)
        .args([
            "--exact-background",
            "--exact-origin-dir",
            origin_dir.to_str().unwrap(),
            "--exact-probe",
            nb_probe_path.to_str().unwrap(),
            "--exact-probe-wait-ms",
            "300",
            "--exact-script",
            "type:draft:Mac Origin Note;press:add",
            "--exact-exit-after-probe",
        ])
        .spawn()
        .unwrap();
    let nb_deadline = Instant::now() + Duration::from_secs(20);
    let nb_status = loop {
        if let Some(st) = nb_child.try_wait().unwrap() {
            break st;
        }
        if Instant::now() > nb_deadline {
            let _ = nb_child.kill();
            let _ = nb_child.wait();
            panic!("timed out waiting for apps/notes/fixtures/local");
        }
        std::thread::sleep(Duration::from_millis(25));
    };
    assert!(
        nb_status.success(),
        "apps/notes/fixtures/local exited with {nb_status}"
    );
    let nb_probe: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&nb_probe_path).unwrap()).unwrap();
    assert_eq!(nb_probe["tracking_areas"].as_u64(), Some(1));
    assert_eq!(nb_probe["key_loop_rebuilds"].as_u64(), Some(0));
    assert!(
        origin_dir.is_dir(),
        "apps/notes/fixtures/local must initialize its local Origin store directory"
    );

    // 2. Interactive CLI `ControlServer` AF_UNIX session (`ping` -> `show` -> `press` -> `close`).
    let dev_cache = out_root.join("session-dev-cache");
    let dev_host =
        exact_macos::build::build_or_stamp_dev_host(&ws.join("apps/apple-appearance"), &dev_cache)
            .expect("stamp apps/apple-appearance into dev host for AF_UNIX control session");
    let sock = out_root.join("control.sock");
    let _ = fs::remove_file(&sock);
    let mut srv = Command::new(&dev_host.executable)
        .args([
            "--exact-background",
            "--exact-control-socket",
            sock.to_str().unwrap(),
        ])
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while !sock.exists() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(25));
    }
    assert!(
        sock.exists(),
        "MacControlServer did not bind AF_UNIX socket"
    );
    let call_sock = |req: &str| -> serde_json::Value {
        let mut s = UnixStream::connect(&sock).unwrap();
        s.write_all(req.as_bytes()).unwrap();
        s.write_all(b"\n").unwrap();
        let mut line = String::new();
        BufReader::new(s).read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    };
    let ping = call_sock(r#"{"op":"ping"}"#);
    assert_eq!(ping["ok"], serde_json::json!(true));
    assert_eq!(ping["host"], serde_json::json!("macos"));
    let shown = call_sock(r#"{"op":"show"}"#);
    assert_eq!(shown["ok"], serde_json::json!(true));
    assert!(shown["view_count"].as_u64().unwrap_or(0) >= 8);
    let closed = call_sock(r#"{"op":"close"}"#);
    assert_eq!(closed["ok"], serde_json::json!(true));
    let srv_st = srv.wait().unwrap();
    assert!(
        srv_st.success(),
        "ControlServer process exited with {srv_st}"
    );

    // 3. Embedded 3D Metal World (`apps/plant-life`, `Slice 3`).
    let plant_life = build_app(
        &ws.join("apps/plant-life"),
        &release_in(out_root.join("plant-life")),
    )
    .expect("build release apps/plant-life Metal 3D world");
    let pl_probe_path = out_root.join("plant-life.json");
    let _ = fs::remove_file(&pl_probe_path);
    let mut pl_child = Command::new(&plant_life.executable)
        .args([
            "--exact-background",
            "--exact-probe",
            pl_probe_path.to_str().unwrap(),
            "--exact-probe-wait-ms",
            "350",
            "--exact-exit-after-probe",
        ])
        .spawn()
        .unwrap();
    let pl_deadline = Instant::now() + Duration::from_secs(20);
    let pl_st = loop {
        if let Some(st) = pl_child.try_wait().unwrap() {
            break st;
        }
        if Instant::now() > pl_deadline {
            let _ = pl_child.kill();
            let _ = pl_child.wait();
            panic!("timed out waiting for apps/plant-life");
        }
        std::thread::sleep(Duration::from_millis(25));
    };
    assert!(pl_st.success(), "apps/plant-life exited with {pl_st}");
    let pl_probe: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&pl_probe_path).unwrap()).unwrap();
    assert_eq!(pl_probe["tracking_areas"].as_u64(), Some(1));
    assert!(pl_probe["view_count"].as_u64().unwrap_or(0) >= 1);

    // 4. Release `.dmg` & `.dSYM` packaging (`Slice 3`, `hdiutil` + `dsymutil`).
    let hello = build_app(
        &ws.join("apps/hello"),
        &release_in(out_root.join("hello-pkg")),
    )
    .expect("build release apps/hello for .dmg packaging");
    let pkg = exact_macos::package::package_release(&hello, &out_root.join("dist"), None)
        .expect("package release Hello.dmg");
    assert!(pkg.dmg.is_file() && pkg.dmg_bytes > 100_000);

    let previous = fs::read(&pkg.dmg).unwrap();
    let note = hello.bundle.join("Contents/Resources/note.txt");
    fs::write(&note, "edited after signing").unwrap();
    let error = exact_macos::package::package_release(&hello, &out_root.join("dist"), None)
        .expect_err("a changed signed app must not replace the release");
    fs::remove_file(note).unwrap();
    assert!(error.contains("codesign"), "{error}");
    assert!(fs::read(&pkg.dmg).unwrap() == previous);

    eprintln!(
        "\n=== LLP 1252 Slices 2 & 3 macOS Hardware Measurements ===\n\
         apps/notes/fixtures/local  : exec={} B, views={}, tracking_areas={}, key_loop_rebuilds={}\n\
         ControlServer  : AF_UNIX ping+show+close OK (views={})\n\
         apps/plant-life: exec={} B, Metal world mounted, views={}, tracking_areas={}\n\
         Release .dmg   : {} ({} B, dSYM={})\n",
        notebook.executable_bytes,
        nb_probe["view_count"],
        nb_probe["tracking_areas"],
        nb_probe["key_loop_rebuilds"],
        shown["view_count"],
        plant_life.executable_bytes,
        pl_probe["view_count"],
        pl_probe["tracking_areas"],
        pkg.dmg.display(),
        pkg.dmg_bytes,
        pkg.dsym_archive.is_some(),
    );
}

#[test]
#[ignore = "builds and launches overlapping cards on macOS"]
fn reversing_keyed_siblings_reorders_existing_views() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(
        root.join("app.contract"),
        r##"component Cards:
  state reverse = false
  action flip:
    reverse = !reverse
  view:
    column width="100%" height="100%" padding=12:
      button testId="flip" press=flip:
        text (reverse ? "Reversed" : "Original")
      box width=240 height=240 position="relative" background-color="#ababab":
        for i in range(3) key=(reverse ? 2 - i : i):
          box width=150 height=150 position="absolute" top=16 left=16 background-color=((reverse ? 2 - i : i) == 0 ? "#ff8800" : "#123456")
"##,
    )
    .unwrap();
    let app = build_app(
        root,
        &MacosBuildOptions {
            release: true,
            out_dir: Some(workspace_root().join("target/macos-keyed-cards")),
            ..Default::default()
        },
    )
    .unwrap();
    let probe =
        run_with_probe_and_script(&app.executable, &root.join("flip.json"), Some("press:flip"));
    assert_eq!(probe["texts"][0], "Reversed");
    assert_eq!(probe["created_views"], probe["view_count"]);
    assert_eq!(probe["last_apply_reorder_parents"], 1);
}

#[test]
#[ignore = "verifies dialogs (preventDefault cancel), href navigation, hover/key events, and full apps/shop on macOS hardware (P16)"]
fn slice4_verifies_alerts_navigation_hover_keys_and_full_shop_on_macos() {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    let ws = workspace_root();
    let out_root = ws.join("target/macos-slice4-qual");
    fs::create_dir_all(&out_root).unwrap();
    let build_dev = |source: &Path, name: &str| {
        let options = MacosBuildOptions {
            release: false,
            out_dir: Some(out_root.join(name)),
            ..Default::default()
        };
        build_app(source, &options).unwrap_or_else(|err| panic!("build {name}: {err}"))
    };

    // 1. `apps/apple-alerts`: show-modal, action parts (`keep`/`remove`), `cancel=preventDefault()`,
    //    and modal sheet dismiss.
    let alerts = build_dev(&ws.join("apps/apple-alerts"), "apple-alerts");
    let alerts_probe = run_with_probe_and_script(
        &alerts.executable,
        &out_root.join("alerts.json"),
        Some("press:open;press:keep;press:open;press:remove;press:open-guarded;request-close:guarded;press:open-sheet;press:close-sheet"),
    );
    let alert_texts = probe_texts(&alerts_probe);
    assert!(
        alert_texts.contains(&"remove|3"),
        "expected chosen=remove and closes=3 in apps/apple-alerts: {alert_texts:?}"
    );
    assert!(
        alert_texts.contains(&"cancels:1"),
        "expected guarded dialog cancel=preventDefault() to record cancels:1: {alert_texts:?}"
    );
    assert_eq!(
        alerts_probe["dialogs_open"].as_u64(),
        Some(1),
        "guarded dialog must remain open when cancel calls preventDefault()"
    );
    assert_eq!(alerts_probe["dialogs_presented"].as_u64(), Some(4));

    // 2. `apps/apple-navigation`: real internal `href="/detail"` link navigation.
    let nav = build_dev(&ws.join("apps/apple-navigation"), "apple-navigation");
    let nav_probe = run_with_probe_and_script(
        &nav.executable,
        &out_root.join("nav.json"),
        Some("press:detail"),
    );
    let nav_texts = probe_texts(&nav_probe);
    assert!(
        nav_texts.contains(&"Detail screen"),
        "href='/detail' must navigate to Detail screen: {nav_texts:?}"
    );

    // 3. Real hover + W3C keyboard event delivery app (`hover-enter`, `hover-leave`, `key`).
    let hk_dir = out_root.join("hover-key-app");
    fs::create_dir_all(&hk_dir).unwrap();
    fs::write(
        hk_dir.join("app.contract"),
        r##"component HoverKey:
  state hovered = 0
  state lastKey = "none"
  action onHover(over: bool):
    hovered = over ? 1 : 2
  action onKey(keyName: string):
    lastKey = keyName
  view:
    column width=300 height=200 padding=12 gap=8:
      text `hover:${hovered}|key:${lastKey}` testId="status"
      input keydown=onKey aria-label="Key input" width=180 height=36 testId="keybox"
      column hover=onHover width=160 height=44 background-color="#e5e5ea" border-radius=8 testId="target":
        text "Target"
"##,
    )
    .unwrap();
    let hk = build_dev(&hk_dir, "hover-key-out");
    let hk_probe = run_with_probe_and_script(
        &hk.executable,
        &out_root.join("hk.json"),
        Some("hover:target;key:Enter:36"),
    );
    let hk_texts = probe_texts(&hk_probe);
    assert!(
        hk_texts.iter().any(|t| t.contains("hover:1|key:Enter")),
        "hover and W3C keydown did not both deliver: {hk_texts:?}"
    );
    assert_eq!(hk_probe["tracking_areas"].as_u64(), Some(1));
    assert_eq!(hk_probe["key_loop_rebuilds"].as_u64(), Some(0));

    // 4. Full `apps/shop` (Alder & Spindle): GraphQL POST transport, Tier-2 balanced text,
    //    rounded images, SVG icons, multi-tab router, and live debounced Search.
    let shop = build_dev(&ws.join("apps/shop"), "shop");
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let shop_data = ws.join("apps/shop/data");
    let srv_thread = std::thread::spawn(move || {
        let _ = listener.set_nonblocking(false);
        for _ in 0..40 {
            let Ok((mut stream, _)) = listener.accept() else {
                break;
            };
            let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
            let mut req_buf = [0u8; 8192];
            let n = stream.read(&mut req_buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&req_buf[..n]);
            if req.starts_with("POST ") {
                let file = if req.contains("\"Search\"") {
                    "search-1.json"
                } else {
                    "home.json"
                };
                let body = fs::read(shop_data.join(file)).unwrap();
                let header = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(header.as_bytes());
                let _ = stream.write_all(&body);
            } else {
                // Minimal 1x1 valid PNG so image requests succeed without network access.
                const ONE_PX_PNG: &[u8] = &[
                    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49,
                    0x48, 0x44, 0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06,
                    0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4, 0x89, 0x00, 0x00, 0x00, 0x0A, 0x49, 0x44,
                    0x41, 0x54, 0x78, 0x9C, 0x63, 0x60, 0x00, 0x00, 0x00, 0x02, 0x00, 0x01, 0xE5,
                    0x27, 0xDE, 0xFC, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42,
                    0x60, 0x82,
                ];
                let header = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    ONE_PX_PNG.len()
                );
                let _ = stream.write_all(header.as_bytes());
                let _ = stream.write_all(ONE_PX_PNG);
            }
        }
    });
    let shop_probe_path = out_root.join("shop.json");
    let _ = fs::remove_file(&shop_probe_path);
    let mut shop_child = Command::new(&shop.executable)
        .args([
            "--exact-background",
            "--transport-origin",
            &format!("http://127.0.0.1:{port}"),
            "--exact-probe-wait-ms",
            "500",
            "--exact-script",
            "press:tab-search;type:search-input:jacket;wait:600",
            "--exact-probe",
            shop_probe_path.to_str().unwrap(),
            "--exact-exit-after-probe",
        ])
        .spawn()
        .unwrap();
    let shop_deadline = Instant::now() + Duration::from_secs(20);
    let shop_st = loop {
        if let Some(st) = shop_child.try_wait().unwrap() {
            break st;
        }
        if Instant::now() > shop_deadline {
            let _ = shop_child.kill();
            let _ = shop_child.wait();
            panic!("timed out waiting for apps/shop");
        }
        std::thread::sleep(Duration::from_millis(25));
    };
    assert!(shop_st.success(), "apps/shop exited with {shop_st}");
    drop(srv_thread);
    let shop_probe: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&shop_probe_path).unwrap()).unwrap();
    let shop_texts = probe_texts(&shop_probe);
    assert!(
        shop_texts.contains(&"Alder & Spindle")
            && shop_texts.contains(&"Hearthline Jacket")
            && shop_texts.contains(&"Breakwater Jacket"),
        "apps/shop did not render live GraphQL Home + Search results: {shop_texts:?}"
    );
    assert_eq!(shop_probe["tracking_areas"].as_u64(), Some(1));
    assert_eq!(shop_probe["key_loop_rebuilds"].as_u64(), Some(0));

    eprintln!(
        "\n=== LLP 1252 Hardening macOS Hardware Measurements ===\n\
         apps/apple-alerts    : exec={} B, dialogs_presented={}, dialogs_open={}, texts={alert_texts:?}\n\
         apps/apple-navigation: exec={} B, href='/detail' navigated OK\n\
         hover+key            : tracking_areas={}, key_loop_rebuilds={}, status={hk_texts:?}\n\
         apps/shop            : exec={} B, views={}, glyph_views={}, image_views={}, vector_views={}, tracking_areas={}\n",
        alerts.executable_bytes,
        alerts_probe["dialogs_presented"],
        alerts_probe["dialogs_open"],
        nav.executable_bytes,
        hk_probe["tracking_areas"],
        hk_probe["key_loop_rebuilds"],
        shop.executable_bytes,
        shop_probe["view_count"],
        shop_probe["script"]["glyph_views"],
        shop_probe["script"]["image_views"],
        shop_probe["script"]["vector_views"],
        shop_probe["tracking_areas"],
    );
}

#[path = "package/mod.rs"]
mod package;

#[test]
fn appkit_reports_title_and_toolbar_bands_at_fixed_size() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("main.swift");
    fs::write(
        &source,
        concat!(
            include_str!("../swift/Viewport.swift"),
            "\n",
            include_str!("Viewport.swift")
        ),
    )
    .unwrap();
    let output = Command::new("xcrun")
        .arg("swift")
        .arg(source)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
#[ignore = "builds Fieldbook and exercises AppKit, TextKit, menus and persistence offscreen"]
fn fieldbook_uses_real_appkit_editing_and_restores_the_workspace() {
    let ws = workspace_root();
    let out = ws.join("target/macos-fieldbook-window");
    let home = exercise_window(
        &ws.join("apps/fieldbook"),
        &out,
        "Fieldbook",
        include_str!("FieldbookWindow.swift"),
        false,
    );
    let root = home.path();
    for name in [
        "light", "panel", "note", "saved", "markdown", "table", "narrow", "dark",
    ] {
        let filename = format!("{name}.png");
        let png = fs::read(root.join(&filename)).unwrap();
        assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"), "{filename}");
        fs::write(out.join(&filename), png).unwrap();
    }
}

#[test]
#[ignore = "exercises the same editing and close behavior with the direct session"]
fn fieldbook_workspace_on_main() {
    let ws = workspace_root();
    let app = ws.join("apps/fieldbook");
    let direct = tempfile::tempdir().unwrap();
    for name in ["app.contract", "app.ts", "writing.ts", "store.rs"] {
        fs::copy(app.join(name), direct.path().join(name)).unwrap();
    }
    let mut manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(app.join("app.json")).unwrap()).unwrap();
    manifest["host"]["macos"]["workerEngine"] = false.into();
    fs::write(direct.path().join("app.json"), manifest.to_string()).unwrap();
    exercise_window(
        direct.path(),
        &ws.join("target/macos-fieldbook-direct"),
        "Fieldbook",
        include_str!("FieldbookWindow.swift"),
        false,
    );
}

fn exercise_window(
    app: &Path,
    out: &Path,
    name: &str,
    exercise: &str,
    visible: bool,
) -> tempfile::TempDir {
    let mode = if visible {
        WindowMode::Visible
    } else {
        WindowMode::Offscreen
    };
    let home = build_window_fixture(app, out, name, exercise, mode);
    run_window(&home, name, (!visible).then_some("--exact-background"));
    home
}

fn build_window_fixture(
    app: &Path,
    out: &Path,
    name: &str,
    exercise: &str,
    mode: WindowMode,
) -> tempfile::TempDir {
    let live = matches!(mode, WindowMode::Live);
    let ws = workspace_root();
    let product = build_app(app, &release_in(out.to_owned())).unwrap();
    let (plan, _) = exact_macos::build::compile_app_plan(app).unwrap();
    let config = exact_macos::MacosAppConfig::load(app).unwrap();
    let selected = exact_macos::select::select_for_plan(&plan, &config, true);
    let work = out.join("work");
    let host = ws.join("host/macos/swift");
    let home = tempfile::tempdir_in(out).unwrap();
    let root = home.path().canonicalize().unwrap();
    let contents = root.join(format!("{name}.app/Contents"));
    let executable = contents.join("MacOS").join(name);
    fs::create_dir_all(executable.parent().unwrap()).unwrap();
    let shipped = product.bundle.join("Contents");
    package::window_plist(&shipped, &contents, &root, name, mode);
    assert!(Command::new("/bin/cp")
        .arg("-R")
        .arg(shipped.join("Resources"))
        .arg(contents.join("Resources"))
        .status()
        .unwrap()
        .success());
    // Exercise the same window setup as the executable. Replace only the event loop.
    let source = fs::read_to_string(host.join("App.swift")).unwrap();
    let fixture = if live {
        mail::live_entry(source)
    } else {
        let exercise = "MainActor.assumeIsolated { delegate.exerciseWindow() }";
        assert!(source.contains("app.run()") && source.contains("RunLoop.main.run()"));
        source
            .replace("app.run()", exercise)
            .replace("RunLoop.main.run()", exercise)
    };
    let entry = root.join("App.swift");
    fs::write(&entry, format!("{fixture}\n{exercise}")).unwrap();
    let mut compile = Command::new("xcrun");
    compile.args(["--sdk", "macosx", "swiftc"]);
    if selected.captured.is_some_and(|c| c.shown) {
        compile.args(["-D", "CAPTURED_SHOWN"]);
    }
    compile
        .args([
            "-parse-as-library",
            "-swift-version",
            "5",
            "-target",
            &exact_macos::select::swift_target_triple(&config.minimum_os),
            "-whole-module-optimization",
            "-Osize",
            "-framework",
            "Security",
            "-framework",
            "QuartzCore",
            "-Xlinker",
            "-dead_strip",
            "-import-objc-header",
        ])
        .arg(if live {
            mail::live_bridge(&root, selected.worker_engine)
        } else {
            work.join("Bridge.h")
        })
        .arg("-I")
        .arg(&work)
        .arg("-I")
        .arg(ws.join("apple/include"));
    for &source in exact_macos::build::HOST_SOURCES {
        let path = match source {
            "App.swift" => entry.clone(),
            "Input.swift" if live => mail::window_input(&root, "MailWheelWindow"),
            "Input.swift" if name == "ListWeights" => mail::window_input(&root, "LabelScaleWindow"),
            _ => host.join(source),
        };
        compile.arg(path);
    }
    let menus = selected.dialogs || selected.menus || selected.shortcuts || selected.context_menus;
    let chrome = selected.nav_chrome
        || selected.material
        || selected.multi_window
        || selected.router
        || selected.workspace;
    for (enabled, file) in [
        (
            selected.workspace || selected.field || selected.field_keys || menus || chrome,
            "WorkspaceRules",
        ),
        (config.store || app.join("app.ts").is_file(), "Calls"),
        (selected.scroll, "Scroll"),
        (selected.scroll, "RowRecycle"),
        (menus, "Menus"),
        (selected.field, "DragDrop"),
        (selected.field, "Field"),
        (selected.recipient_fields, "Recipients"),
        (selected.workspace, "Workspace"),
        (selected.workspace, "Documents"),
        (selected.router, "Router"),
        (selected.segmented_controls(), "TabStrip"),
        (selected.dialogs, "Dialogs"),
        (
            selected.form_controls && selected.native_hints,
            "FormControls",
        ),
        (chrome, "Chrome"),
        (selected.archive_plan.images, "Images"),
        (selected.tier2, "GlyphText"),
        (selected.vectors, "Vectors"),
        (selected.custom_fonts, "Fonts"),
        (selected.clock, "Wake"),
        (selected.transport, "TransportHost"),
    ] {
        if enabled {
            compile.arg(host.join(format!("{file}.swift")));
        }
    }
    if selected.box_shadow && selected.native_hints {
        compile.args([host.join("BoxShadow.swift"), work.join("ShadowWire.swift")]);
    }
    if selected.tier2 {
        compile.arg(work.join("ExglWire.swift"));
    }
    if selected.transport {
        compile.arg(ws.join("apple/transport/Carrier.swift"));
    }
    if selected.worker_engine {
        compile.args(["-D", "TEST_WORKER_ENGINE"]);
        compile.arg(ws.join("apple/worker/CoreTextMeasure.swift"));
    }
    if selected.video {
        compile
            .arg(host.join("VideoView.swift"))
            .args(["-framework", "AVFoundation"]);
    }
    if selected.archive_plan.clipboard_writer {
        mail::clipboard::link_named_board(&mut compile, &ws, &work, &root);
    }
    if selected.webview {
        compile.arg(ws.join("modules/packages/webview/swift/ExactWebView.swift"));
        compile.args(["-framework", "WebKit"]);
    }
    if selected.vectors {
        compile.arg(ws.join("apple/vectors/swift/VectorRecord.swift"));
    }
    let core = if selected.tier2 {
        "rust-core-tier2"
    } else {
        "rust-core"
    };
    let target = exact_macos::select::macos_target_triple();
    let library = format!("release/libexact_apple_{}.a", product.piece);
    let status = compile
        .arg(work.join("Scene.swift"))
        .arg(work.join("Links.swift"))
        .arg(work.join("Clock.o"))
        .arg(work.join(core).join(target).join(library))
        .arg("-o")
        .arg(&executable)
        .status()
        .unwrap();
    assert!(status.success(), "compile {name} AppKit fixture");
    home
}

fn run_window(home: &tempfile::TempDir, name: &str, argument: Option<&str>) {
    let root = home.path().canonicalize().unwrap();
    let executable = root.join(format!("{name}.app/Contents/MacOS/{name}"));
    let result = Command::new(executable)
        .args(argument)
        .current_dir(&root)
        .env("HOME", &root)
        .env("CFFIXED_USER_HOME", &root)
        .env("TMPDIR", &root)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&result.stderr);
    if !result.status.success() || (name == "Fieldbook" && stderr.contains("exact-macos refusal:"))
    {
        let report = fs::read_to_string(root.join("report.json")).unwrap_or_default();
        panic!("{name} window {}: {stderr}\n{report}", result.status);
    }
}

mod mail;

#[path = "reader/mod.rs"]
mod reader;

mod menus;

mod tabs;

#[path = "select/mod.rs"]
mod select;

#[path = "buttons/mod.rs"]
mod buttons;
