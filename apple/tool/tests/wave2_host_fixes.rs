#![cfg(target_os = "macos")]

//! Automated iOS Simulator regression tests for Wave 2 Apple host fixes (`LLP 1245`):
//! compiles the real production Swift files for `iphonesimulator` and runs them on a real
//! iOS Simulator via `xcrun simctl spawn`, each paired with a W1 negative control seed:
//! 1. `NativeAppearance.swift`: `cssCanTraverse` and `cssCanReceive` safely return `false`
//!    when a view's node was removed from the snapshot instead of force-unwrapping `s.node(id)!`.
//! 2. `Observation.swift` + `Accessibility.swift`: `rect(_:)` sanitizes `NaN`/`Infinity` so
//!    `JSONSerialization` never raises `NSInvalidArgumentException`, and `statusProjection`
//!    calls `shouldAnnounceLiveText` to debounce rapid streaming live-region updates.
//! 3. `TextMeasurement.swift` + `TextMeasureTypography.swift` + `Typography.swift`:
//!    `MeasurementFont` preserves `family`, `stretch`, `optical`, `ligatures`, `variations`,
//!    and `features`, resolving matching fonts while preserving the tabular-nums ASCII fast path.
//! 4. `Style.swift`: `SceneScroll` and `SceneBox` apply rounded corner clipping when
//!    `border-radius` + clipping (`overflow: hidden`/`scroll`) are present, and clear corner
//!    clipping when paint/radius is removed.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

#[path = "navigation/bar_title_arrangement.rs"]
mod bar_title_arrangement;
#[path = "navigation/readout_bar_seeds.rs"]
mod readout_bar_seeds;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

struct SimulatorLease {
    udid: String,
    booted_by_us: bool,
    _guard: std::sync::MutexGuard<'static, ()>,
}

static SIM_MUTEX: std::sync::Mutex<()> = std::sync::Mutex::new(());

impl Drop for SimulatorLease {
    fn drop(&mut self) {
        if self.booted_by_us {
            let _ = Command::new("xcrun")
                .args(["simctl", "shutdown", &self.udid])
                .output();
        }
    }
}

fn acquire_simulator() -> Option<SimulatorLease> {
    let guard = SIM_MUTEX.lock().unwrap_or_else(|e| e.into_inner());
    let out = Command::new("xcrun")
        .args(["simctl", "list", "devices", "available", "-j"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).ok()?;
    let devices = json.get("devices")?.as_object()?;
    let mut runtimes: Vec<(&String, &serde_json::Value)> = devices
        .iter()
        .filter(|(rt, _)| rt.contains("iOS"))
        .collect();
    // Prefer newest iOS runtime first so booted simulators match the installed SDK.
    runtimes.sort_by(|a, b| b.0.cmp(a.0));
    let mut fallback_iphone: Option<String> = None;
    for (_, list) in runtimes {
        let Some(arr) = list.as_array() else {
            continue;
        };
        for dev in arr {
            if !dev
                .get("isAvailable")
                .and_then(|v| v.as_bool())
                .unwrap_or(false)
            {
                continue;
            }
            let Some(udid) = dev.get("udid").and_then(|v| v.as_str()) else {
                continue;
            };
            let state = dev.get("state").and_then(|v| v.as_str()).unwrap_or("");
            let name = dev.get("name").and_then(|v| v.as_str()).unwrap_or("");
            if state == "Booted" {
                return Some(SimulatorLease {
                    udid: udid.to_owned(),
                    booted_by_us: false,
                    _guard: guard,
                });
            }
            if fallback_iphone.is_none() && name.contains("iPhone") {
                fallback_iphone = Some(udid.to_owned());
            }
        }
    }
    let udid = fallback_iphone?;
    let boot = Command::new("xcrun")
        .args(["simctl", "boot", &udid])
        .output()
        .ok()?;
    if !boot.status.success()
        && !String::from_utf8_lossy(&boot.stderr)
            .contains("Unable to boot device in current state: Booted")
    {
        return None;
    }
    let ready = Command::new("xcrun")
        .args(["simctl", "bootstatus", &udid, "-b"])
        .output()
        .ok()?;
    if !ready.status.success() {
        let _ = Command::new("xcrun")
            .args(["simctl", "shutdown", &udid])
            .output();
        return None;
    }
    Some(SimulatorLease {
        udid,
        booted_by_us: true,
        _guard: guard,
    })
}

fn sim_sdk() -> String {
    let out = Command::new("xcrun")
        .args(["--sdk", "iphonesimulator", "--show-sdk-path"])
        .output()
        .expect("xcrun --sdk iphonesimulator --show-sdk-path");
    assert!(out.status.success());
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

fn sim_target() -> String {
    let arch = std::env::consts::ARCH;
    let swift_arch = if arch == "aarch64" { "arm64" } else { "x86_64" };
    format!("{swift_arch}-apple-ios16.0-simulator")
}

fn run_on_sim(sim: &SimulatorLease, bin: &Path) -> std::process::Output {
    Command::new("xcrun")
        .args(["simctl", "spawn", &sim.udid, bin.to_str().unwrap()])
        .output()
        .expect("simctl spawn")
}

fn compile_swift(files: &[&Path], defines: &[&str], out_bin: &Path) {
    let sdk = sim_sdk();
    let triple = sim_target();
    let mut args = vec![
        "swiftc".to_owned(),
        "-parse-as-library".to_owned(),
        "-sdk".to_owned(),
        sdk,
        "-target".to_owned(),
        triple,
        "-swift-version".to_owned(),
        "5".to_owned(),
    ];
    for def in defines {
        args.push("-D".to_owned());
        args.push((*def).to_owned());
    }
    for file in files {
        args.push(file.to_str().unwrap().to_owned());
    }
    args.push("-o".to_owned());
    args.push(out_bin.to_str().unwrap().to_owned());
    let out = Command::new("xcrun")
        .args(&args)
        .output()
        .expect("run swiftc");
    assert!(
        out.status.success(),
        "swiftc failed:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

// ---------------------------------------------------------------------------
// 1. NativeAppearance.swift: nil snapshot node during hitTest must not trap
// ---------------------------------------------------------------------------

const NATIVE_APPEARANCE_HARNESS: &str = include_str!("appearance/NativeAppearanceProbe.swift");

#[test]
fn native_appearance_respects_header_search_and_removed_nodes() {
    let src = fs::read_to_string(repo_root().join("apple/swift/NativeAppearance.swift")).unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let na_path = tmp.path().join("NativeAppearance.swift");
    let harness_path = tmp.path().join("Harness.swift");
    let bin = tmp.path().join("na_fix");
    fs::write(&na_path, &src).unwrap();
    fs::write(&harness_path, NATIVE_APPEARANCE_HARNESS).unwrap();
    compile_swift(&[&na_path, &harness_path], &[], &bin);

    // W1 negative control: restoring force-unwrap in cssCanTraverse must trap/fail.
    let seeded_traverse = src.replacen(
        "  guard let node = s.node(id) else { return false }\n  let effect: ExactSceneEffect? = s.row(id, .effect)\n  return effect?.interactive == 0 && !s.inert(id) && node.flags & SceneFlag.disabled == 0",
        "  let effect: ExactSceneEffect? = s.row(id, .effect)\n  return effect?.interactive == 0 && !s.inert(id) && s.node(id)!.flags & SceneFlag.disabled == 0",
        1,
    );
    assert_ne!(
        seeded_traverse, src,
        "W1 cssCanTraverse anchor must exist in NativeAppearance.swift"
    );
    let seeded_t_path = tmp.path().join("NativeAppearanceSeedT.swift");
    let seeded_t_bin = tmp.path().join("na_seed_traverse");
    fs::write(&seeded_t_path, &seeded_traverse).unwrap();
    compile_swift(&[&seeded_t_path, &harness_path], &[], &seeded_t_bin);

    // W1 negative control: restoring force-unwrap in cssCanReceive must trap/fail.
    let seeded_receive = src.replacen(
        "guard let node = s.node(id) else { return false }\n  let effect: ExactSceneEffect? = s.row(id, .effect)\n  guard effect?.interactive != 0",
        "let node = s.node(id)!\n  let effect: ExactSceneEffect? = s.row(id, .effect)\n  guard effect?.interactive != 0",
        1,
    );
    assert_ne!(
        seeded_receive, src,
        "W1 cssCanReceive anchor must exist in NativeAppearance.swift"
    );
    let seeded_r_path = tmp.path().join("NativeAppearanceSeedR.swift");
    let seeded_r_bin = tmp.path().join("na_seed_receive");
    fs::write(&seeded_r_path, &seeded_receive).unwrap();
    compile_swift(&[&seeded_r_path, &harness_path], &[], &seeded_r_bin);

    let covered = src.replacen(
        "return s.acceptsTarget(id, generation: node.generation)",
        "return !s.inert(id)",
        1,
    );
    assert_ne!(covered, src);
    let covered_path = tmp.path().join("CoveredSeed.swift");
    let covered_bin = tmp.path().join("na_seed_cover");
    fs::write(&covered_path, covered).unwrap();
    compile_swift(&[&covered_path, &harness_path], &[], &covered_bin);

    let ungated = src.replacen("!nativeSearchField(view) && ", "", 1);
    assert_ne!(ungated, src);
    let search_path = tmp.path().join("SearchSeed.swift");
    let search_bin = tmp.path().join("na_seed_search");
    fs::write(&search_path, ungated).unwrap();
    compile_swift(&[&search_path, &harness_path], &[], &search_bin);

    let Some(sim) = acquire_simulator() else {
        eprintln!("no simulator runtime; verified compilation only");
        return;
    };
    let res = run_on_sim(&sim, &bin);
    let stdout = String::from_utf8_lossy(&res.stdout);
    let stderr = String::from_utf8_lossy(&res.stderr);
    assert!(
        res.status.success() && stdout.contains("NATIVE_APPEARANCE_SAFE_NODE_PASSED"),
        "NativeAppearance nil-node hitTest failed:\nstatus={:?}\nstdout:\n{stdout}\nstderr:\n{stderr}",
        res.status
    );
    let swallowed = run_on_sim(&sim, &covered_bin);
    assert!(!swallowed.status.success());
    assert!(String::from_utf8_lossy(&swallowed.stderr)
        .contains("header cover swallowed the search hit"));
    let missed = run_on_sim(&sim, &search_bin);
    assert!(!missed.status.success());
    assert!(String::from_utf8_lossy(&missed.stderr)
        .contains("header search lost interaction after an edit"));
    let res_t = run_on_sim(&sim, &seeded_t_bin);
    assert!(
        !res_t.status.success(),
        "W1 seeded cssCanTraverse force-unwrap MUST crash/fail"
    );
    let res_r = run_on_sim(&sim, &seeded_r_bin);
    assert!(
        !res_r.status.success(),
        "W1 seeded cssCanReceive force-unwrap MUST crash/fail"
    );
}

// ---------------------------------------------------------------------------
// 2. Observation.swift non-finite rect JSON guard + Accessibility.swift
//    live-region debounce wiring (shouldAnnounceLiveText) & safe frame guard
// ---------------------------------------------------------------------------

const ACCESS_OBS_HARNESS: &str = include_str!("accessibility/LiveRegion.swift");

#[test]
fn nonfinite_rect_json_guard_and_live_region_debounce_pass_with_w1_seeds() {
    let obs_src = fs::read_to_string(repo_root().join("apple/swift/Observation.swift")).unwrap();
    let acc_src = fs::read_to_string(repo_root().join("apple/swift/Accessibility.swift")).unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let obs_path = tmp.path().join("Observation.swift");
    let acc_path = tmp.path().join("Accessibility.swift");
    let harness_path = tmp.path().join("Harness.swift");
    let bin = tmp.path().join("access_obs_fix");
    let separator = repo_root().join("apple/swift/Separator.swift");
    let identifiers = repo_root().join("apple/swift/NoTestIdentifiers.swift");

    fs::write(&obs_path, &obs_src).unwrap();
    fs::write(&acc_path, &acc_src).unwrap();
    fs::write(&harness_path, ACCESS_OBS_HARNESS).unwrap();
    let defines = [
        "ACCESSIBILITY",
        "STATUS_ANNOUNCEMENTS",
        "STATUS_OBSERVATION",
    ];
    let compile = |observation: &Path, access: &Path, output: &Path| {
        compile_swift(
            &[observation, access, &separator, &identifiers, &harness_path],
            &defines,
            output,
        );
    };
    compile(&obs_path, &acc_path, &bin);

    // W1 seed 1: raw Double.init in Observation.swift must fail non-finite rect test.
    let seeded_obs = obs_src.replacen(
        "  guard !r.isNull else { return [0.0, 0.0, 0.0, 0.0] }\n  return [r.minX, r.minY, r.width, r.height].map { $0.isFinite ? Double($0) : 0.0 }",
        "  [r.minX, r.minY, r.width, r.height].map(Double.init)",
        1,
    );
    assert_ne!(
        seeded_obs, obs_src,
        "W1 rect() anchor must exist in Observation.swift"
    );
    let seeded_obs_path = tmp.path().join("ObservationSeed.swift");
    let seeded_obs_bin = tmp.path().join("access_obs_seed_rect");
    fs::write(&seeded_obs_path, &seeded_obs).unwrap();
    compile(&seeded_obs_path, &acc_path, &seeded_obs_bin);

    // W1 seed 2: bypassing shouldAnnounceLiveText in Accessibility.swift must fail debounce test.
    let seeded_acc = acc_src.replacen(
        "self.shouldAnnounceLiveText(",
        "true || self.shouldAnnounceLiveText(",
        1,
    );
    assert_ne!(
        seeded_acc, acc_src,
        "W1 shouldAnnounceLiveText call site anchor must exist in Accessibility.swift"
    );
    let seeded_acc_path = tmp.path().join("AccessibilitySeed.swift");
    let seeded_acc_bin = tmp.path().join("access_obs_seed_live");
    fs::write(&seeded_acc_path, &seeded_acc).unwrap();
    compile(&obs_path, &seeded_acc_path, &seeded_acc_bin);

    let ungrouped = acc_src.replace("return changed + alerts", "return changed");
    assert_ne!(ungrouped, acc_src);
    let ungrouped_path = tmp.path().join("Ungrouped.swift");
    let ungrouped_bin = tmp.path().join("ungrouped");
    fs::write(&ungrouped_path, ungrouped).unwrap();
    compile(&obs_path, &ungrouped_path, &ungrouped_bin);

    let Some(sim) = acquire_simulator() else {
        eprintln!("no simulator runtime; verified compilation only");
        return;
    };
    let res = run_on_sim(&sim, &bin);
    let stdout = String::from_utf8_lossy(&res.stdout);
    let stderr = String::from_utf8_lossy(&res.stderr);
    assert!(
        res.status.success() && stdout.contains("OBSERVATION_AND_LIVE_REGION_PASSED"),
        "Observation + Accessibility test failed:\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );

    let missing = run_on_sim(&sim, &ungrouped_bin);
    assert!(
        !missing.status.success()
            && String::from_utf8_lossy(&missing.stderr)
                .contains("alert lost or duplicated its message"),
        "expected a missing grouped alert, got {missing:?}"
    );
    let res_obs = run_on_sim(&sim, &seeded_obs_bin);
    assert!(
        !res_obs.status.success(),
        "W1 seeded Observation.swift without finite guard MUST fail"
    );
    let res_acc = run_on_sim(&sim, &seeded_acc_bin);
    assert!(
        !res_acc.status.success(),
        "W1 seeded Accessibility.swift bypassing shouldAnnounceLiveText MUST fail"
    );
    assert!(
        String::from_utf8_lossy(&res_acc.stderr)
            .contains("rapid mid-sentence tokens must be debounced"),
        "unexpected live-region seed stderr: {}",
        String::from_utf8_lossy(&res_acc.stderr)
    );
}

// ---------------------------------------------------------------------------
// 3. TextMeasurement.swift: stretch, optical, family, ligatures, variations, features
// ---------------------------------------------------------------------------

const TEXT_MEASURE_HARNESS: &str = r#"
import CoreText
import Foundation
import UIKit

struct ExactSceneMetrics: Equatable {
  var width: Float = 0
  var height: Float = 0
  var baseline: Float = 0
}
struct ExactSceneResolvedStyle {
  var size: Float = 17
  var weight: UInt32 = 400
  var slant: UInt32 = 0
  var stretch: Float = 100
  var optical: UInt32 = 0
  var family: UInt32 = 0
  var line_height_set: UInt32 = 0
  var line_height: Float = 0
  var spacing: Float = 0
  var numeric: UInt32 = 0
  var ligatures: UInt32 = 0
  var bold: UInt32 = 0
  var variations_offset: UInt32 = 0
  var variations_count: UInt32 = 0
  var features_offset: UInt32 = 0
  var features_count: UInt32 = 0
}
struct ExactSceneMeasureRun {
  var style: ExactSceneResolvedStyle = ExactSceneResolvedStyle()
  var text_offset: UInt32 = 0
  var text_count: UInt32 = 0
}
struct ExactSceneMeasureParagraph {
  var strut: ExactSceneResolvedStyle = ExactSceneResolvedStyle()
  var markup: UInt32 = 0
  var direction: UInt32 = 0
  var alignment: UInt32 = 0
  var clamp: UInt32 = 0
  var overflow: UInt32 = 0
  var wrap: UInt32 = 0
  var whitespace: UInt32 = 0
  var wrap_style: UInt32 = 0
  var indent: Float = 0
  var hyphens: UInt32 = 0
  var trim: UInt32 = 0
  var edge: UInt32 = 0
}
enum SceneKernelDirection: UInt32 { case ltr = 0, rtl = 1 }
enum SceneKernelFontStyle: UInt32 { case normal = 0, italic = 1 }
enum SceneKernelFontVariantNumeric: UInt32 { case normal = 0, tabularnums = 1 }
enum SceneKernelHyphens: UInt32 { case none, manual, auto }
enum SceneKernelWhiteSpace: UInt32 { case normal = 0, prewrap = 1, nowrap = 2, preline = 3, pre = 4 }
enum SceneKernelTextOverflow: UInt32 { case clip = 0, ellipsis = 1 }
func textAlignment(_ raw: UInt32) -> NSTextAlignment { .natural }
func textDecoration(_ raw: UInt32) -> [NSAttributedString.Key: Any] { [:] }
func clampBaseline(_ baseline: CGFloat, height: Float) -> Float {
  let b = Float(baseline)
  guard b.isFinite, height.isFinite, height > 0 else { return 0 }
  return min(max(0, b), height)
}
enum SceneTable { case textstyle }
enum SceneKind: UInt32 { case box, text, button, field, select }
struct ExactSceneNode { var kind: UInt32 = 0 }
final class Snapshot {
  func parent(_ id: UInt32) -> Int32 { -1 }
  func parent(_ id: Int32) -> Int32 { -1 }
  func node(_ id: Int32) -> ExactSceneNode? { nil }
  func row<T>(_ id: UInt32, _ table: SceneTable) -> T? { nil }
  func text(_ id: UInt32) -> String { "" }
}
final class SessionView: UIView {
  var snapshot: Snapshot? = Snapshot()
  var views: [UInt32: UIView] = [:]
  var typographyCache: AnyObject?
  func platformFont(_ id: UInt32) -> UIFont { .systemFont(ofSize: 17) }
}
struct ExactSceneTextStyle {
  var hyphens: UInt32 = 1
  var weight: UInt32 = 0; var slant: UInt32 = 0; var numeric: UInt32 = 0
  var alignment: UInt32 = 0; var line_height_set: UInt32 = 0; var line_height: Float = 0
  var whitespace: UInt32 = 0; var clamp: UInt32 = 0; var overflow: UInt32 = 0
  var spacing: Float = 0; var direction: UInt32 = 0; var decoration: UInt32 = 0
}

@main
@MainActor
struct TextMeasureMain {
  static func check(_ cond: Bool, _ msg: String) {
    if !cond {
      fputs("FAIL: \(msg)\n", stderr)
      exit(2)
    }
  }

  static func measureOne(
    _ text: String, _ configure: (inout ExactSceneResolvedStyle, inout [UInt8]) -> Void
  ) -> ExactSceneMetrics {
    var arena = Array(text.utf8)
    var style = ExactSceneResolvedStyle()
    style.size = 24
    style.weight = 400
    configure(&style, &arena)
    var run = ExactSceneMeasureRun(style: style, text_offset: 0, text_count: UInt32(text.utf8.count))
    var p = ExactSceneMeasureParagraph()
    p.strut = style
    var out = ExactSceneMetrics()
    arena.withUnsafeBufferPointer { buf in
      measureStyledText(&run, 1, &p, buf.baseAddress, buf.count, .infinity, &out)
    }
    return out
  }

  static func main() {
    let sample = "iiiii WWW 0123456789"
    // 1. Monospace family (family = 5/6) MUST measure wider than proportional system-ui (family = 0)
    //    for narrow characters like "iiiiiiiii"!
    let narrowText = "iiiiiiiiiiii"
    let propMetrics = measureOne(narrowText) { s, _ in s.family = 0 }
    let monoMetrics = measureOne(narrowText) { s, _ in s.family = 5 }
    check(
      monoMetrics.width > propMetrics.width + 20,
      "monospace family=5 must measure significantly wider than system-ui for 'i's: mono=\(monoMetrics.width) prop=\(propMetrics.width)"
    )

    // 2. Serif family (family = 4) resolves a distinct font descriptor from default sans-serif.
    var serifStyle = ExactSceneResolvedStyle()
    serifStyle.size = 24
    serifStyle.weight = 400
    serifStyle.family = 4
    let emptyBytes: [UInt8] = [0]
    let serifFont = emptyBytes.withUnsafeBufferPointer { MeasurementFont(serifStyle, $0).resolve() }
    var sansStyle = serifStyle
    sansStyle.family = 0
    let sansFont = emptyBytes.withUnsafeBufferPointer { MeasurementFont(sansStyle, $0).resolve() }
    check(
      serifFont.fontName != sansFont.fontName,
      "serif family=4 must resolve a different face from sans-serif: serif=\(serifFont.fontName) sans=\(sansFont.fontName)"
    )

    // 3. font-stretch (50% condensed vs 150% expanded) MUST change measured width on SF Pro!
    let normalStretch = measureOne(sample) { s, _ in s.stretch = 100 }
    let condensed = measureOne(sample) { s, _ in s.stretch = 50 }
    let expanded = measureOne(sample) { s, _ in s.stretch = 150 }
    check(
      condensed.width < normalStretch.width && expanded.width > normalStretch.width,
      "font-stretch must affect measured width: condensed=\(condensed.width) normal=\(normalStretch.width) expanded=\(expanded.width)"
    )

    // 4. font-variation-settings ("wdth" 60 vs "wdth" 140) MUST change measured width.
    let varNarrow = measureOne(sample) { s, arena in
      let v = Array("\"wdth\" 60".utf8)
      s.variations_offset = UInt32(arena.count)
      s.variations_count = UInt32(v.count)
      arena.append(contentsOf: v)
    }
    let varWide = measureOne(sample) { s, arena in
      let v = Array("\"wdth\" 140".utf8)
      s.variations_offset = UInt32(arena.count)
      s.variations_count = UInt32(v.count)
      arena.append(contentsOf: v)
    }
    check(
      varWide.width > varNarrow.width + 10,
      "font-variation-settings wdth must affect measured width: narrow=\(varNarrow.width) wide=\(varWide.width)"
    )

    // 5. font-feature-settings ("tnum" 1 vs "pnum" 1) and ligatures resolve distinct CTFont feature attributes.
    let featBytes = Array("\"tnum\" 1".utf8)
    var featStyle = ExactSceneResolvedStyle()
    featStyle.size = 24
    featStyle.weight = 400
    featStyle.ligatures = 2 // no-common-ligatures
    featStyle.features_offset = 0
    featStyle.features_count = UInt32(featBytes.count)
    let featFont = featBytes.withUnsafeBufferPointer { MeasurementFont(featStyle, $0).resolve() }
    let ctFeatures = CTFontDescriptorCopyAttribute(
      CTFontCopyFontDescriptor(featFont as CTFont), kCTFontFeatureSettingsAttribute
    ) as? [[CFString: Any]] ?? []
    check(
      !ctFeatures.isEmpty,
      "ligatures + font-feature-settings must be attached to resolved CTFont descriptor"
    )

    // 5b. font-optical-sizing: none (optical = 1) disables optical size variation on SF Pro.
    var optStyle = ExactSceneResolvedStyle()
    optStyle.size = 24
    optStyle.weight = 400
    optStyle.optical = 1
    let optFont = emptyBytes.withUnsafeBufferPointer { MeasurementFont(optStyle, $0).resolve() }
    let optAttr = CTFontDescriptorCopyAttribute(
      CTFontCopyFontDescriptor(optFont as CTFont), kCTFontOpticalSizeAttribute
    ) as? String
    check(
      optAttr == "none",
      "optical=1 must set kCTFontOpticalSizeAttribute to \"none\"; got \(String(describing: optAttr))"
    )

    // 6. Plain system tabular-nums ASCII fast path still matches NSString exact width!
    let digits = "$1,234.56"
    let tabMetrics = measureOne(digits) { s, _ in s.numeric = 1 }
    let refFont = typographyFont(UIFont.systemFont(ofSize: 24, weight: .regular), 0, 1)
    let refWidth = Float(ceil((digits as NSString).size(withAttributes: [.font: refFont]).width))
    check(
      tabMetrics.width == refWidth,
      "plain tabular-nums ASCII fast path must match NSString width: got=\(tabMetrics.width) ref=\(refWidth)"
    )

    print("TEXT_MEASUREMENT_FULL_TYPOGRAPHY_PASSED")
    exit(0)
  }
}
"#;

#[test]
fn text_measurement_resolves_family_stretch_optical_variations_and_features() {
    let tm_src = fs::read_to_string(repo_root().join("apple/swift/TextMeasurement.swift")).unwrap();
    let tmt_src =
        fs::read_to_string(repo_root().join("apple/swift/TextMeasureTypography.swift")).unwrap();
    let typo_src = fs::read_to_string(repo_root().join("apple/swift/Typography.swift")).unwrap();
    let ts_src = fs::read_to_string(repo_root().join("apple/swift/TextStyle.swift")).unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let tm_path = tmp.path().join("TextMeasurement.swift");
    let tmt_path = tmp.path().join("TextMeasureTypography.swift");
    let typo_path = tmp.path().join("Typography.swift");
    let ts_path = tmp.path().join("TextStyle.swift");
    let harness_path = tmp.path().join("Harness.swift");
    let bin = tmp.path().join("text_measure_fix");

    fs::write(&tm_path, &tm_src).unwrap();
    fs::write(&tmt_path, &tmt_src).unwrap();
    fs::write(&typo_path, &typo_src).unwrap();
    fs::write(&ts_path, &ts_src).unwrap();
    fs::write(&harness_path, TEXT_MEASURE_HARNESS).unwrap();
    let defines = ["TYPOGRAPHY"];
    compile_swift(
        &[&tm_path, &tmt_path, &typo_path, &ts_path, &harness_path],
        &defines,
        &bin,
    );

    // W1 seed: dropping applyMeasurementTypography + family resolution must fail!
    let seeded_tm = tm_src
        .replacen("switch family {", "switch UInt32(0) {", 1)
        .replacen(
            "guard !key.usesPlainSystemFont else { return base }",
            "guard false else { return base }",
            1,
        );
    assert_ne!(
        seeded_tm, tm_src,
        "W1 TextMeasurement seed anchor must exist"
    );
    let seeded_tm_path = tmp.path().join("TextMeasurementSeed.swift");
    let seeded_bin = tmp.path().join("text_measure_seed");
    fs::write(&seeded_tm_path, &seeded_tm).unwrap();
    compile_swift(
        &[
            &seeded_tm_path,
            &tmt_path,
            &typo_path,
            &ts_path,
            &harness_path,
        ],
        &defines,
        &seeded_bin,
    );

    let Some(sim) = acquire_simulator() else {
        eprintln!("no simulator runtime; verified compilation only");
        return;
    };
    let res = run_on_sim(&sim, &bin);
    let stdout = String::from_utf8_lossy(&res.stdout);
    let stderr = String::from_utf8_lossy(&res.stderr);
    assert!(
        res.status.success() && stdout.contains("TEXT_MEASUREMENT_FULL_TYPOGRAPHY_PASSED"),
        "TextMeasurement test failed:\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    let seeded_res = run_on_sim(&sim, &seeded_bin);
    assert!(
        !seeded_res.status.success(),
        "W1 seeded TextMeasurement dropping family/stretch/variations MUST fail"
    );

    // Also verify TextMeasurement.swift compiles cleanly against TextMeasureLabel.swift
    // (the non-TYPOGRAPHY build configuration used by apps without typography rows).
    let tml_src =
        fs::read_to_string(repo_root().join("apple/swift/TextMeasureLabel.swift")).unwrap();
    let tml_path = tmp.path().join("TextMeasureLabel.swift");
    let label_harness_path = tmp.path().join("LabelHarness.swift");
    let label_bin = tmp.path().join("text_measure_label_check");
    fs::write(&tml_path, &tml_src).unwrap();
    fs::write(
        &label_harness_path,
        r#"
import CoreText
import UIKit
struct ExactSceneMetrics { var width: Float = 0; var height: Float = 0; var baseline: Float = 0 }
struct ExactSceneResolvedStyle {
  var size: Float = 17; var weight: UInt32 = 400; var slant: UInt32 = 0
  var stretch: Float = 100; var optical: UInt32 = 0; var family: UInt32 = 0
  var line_height_set: UInt32 = 0; var line_height: Float = 0; var spacing: Float = 0
  var numeric: UInt32 = 0; var ligatures: UInt32 = 0; var bold: UInt32 = 0
  var variations_offset: UInt32 = 0; var variations_count: UInt32 = 0
  var features_offset: UInt32 = 0; var features_count: UInt32 = 0
}
struct ExactSceneMeasureRun { var style = ExactSceneResolvedStyle(); var text_offset: UInt32 = 0; var text_count: UInt32 = 0 }
struct ExactSceneMeasureParagraph {
  var strut = ExactSceneResolvedStyle(); var markup: UInt32 = 0; var direction: UInt32 = 0
  var alignment: UInt32 = 0; var clamp: UInt32 = 0; var overflow: UInt32 = 0; var wrap: UInt32 = 0
  var whitespace: UInt32 = 0; var wrap_style: UInt32 = 0; var indent: Float = 0
  var hyphens: UInt32 = 0; var trim: UInt32 = 0; var edge: UInt32 = 0
}
enum SceneKernelDirection: UInt32 { case ltr = 0, rtl = 1 }
enum SceneKernelFontStyle: UInt32 { case normal = 0, italic = 1 }
enum SceneTable { case textstyle }
struct ExactSceneTextStyle { var weight: UInt32 = 0; var alignment: UInt32 = 0 }
final class Snapshot {
  func row<T>(_ id: UInt32, _ table: SceneTable) -> T? { nil }
  func text(_ id: UInt32) -> String { "" }
}
final class SessionView: UIView {
  var snapshot: Snapshot? = Snapshot()
  func platformFont(_ id: UInt32) -> UIFont { .systemFont(ofSize: 17) }
}
func textAlignment(_ raw: UInt32) -> NSTextAlignment { .natural }
func clampBaseline(_ baseline: CGFloat, height: Float) -> Float { Float(baseline) }
func measureSingleLineCoreText(_ raw: UnsafeBufferPointer<UInt8>, _ font: UIFont, _ width: Float) -> ExactSceneMetrics? { nil }
@main struct LabelMain { static func main() {} }
"#,
    )
    .unwrap();
    compile_swift(
        &[&tm_path, &tml_path, &ts_path, &label_harness_path],
        &[],
        &label_bin,
    );
}

// ---------------------------------------------------------------------------
// 4. Style.swift: rounded corner clipping on SceneScroll and SceneBox
// ---------------------------------------------------------------------------

const STYLE_CORNER_CLIP_HARNESS: &str = r#"
import Foundation
import UIKit

typealias SceneScrollBase = UIScrollView
extension SceneBox { func refreshScopedPaint(after _: UITraitCollection?) {} }
func isSceneScrollSurface(_ view: UIView) -> Bool { view is SceneScroll }
func hasGestureBridge(_ view: UIView) -> Bool { false }

struct ExactScenePaintOrder { var node: UInt32 = 0; var rank: Int32 = 0 }
struct ExactSceneClipRect { var x: Float = 0; var y: Float = 0; var width: Float = 0; var height: Float = 0 }
struct ExactSceneSlop { var top: Float = 0; var left: Float = 0; var bottom: Float = 0; var right: Float = 0 }
struct ExactSceneTextColour { var light: UInt32 = 0; var dark: UInt32 = 0 }
struct ExactScenePaint {
  var background_light: UInt32 = 0; var background_dark: UInt32 = 0
  var top: Float = 0; var right: Float = 0; var bottom: Float = 0; var left: Float = 0
  var top_light: UInt32 = 0; var top_dark: UInt32 = 0
  var right_light: UInt32 = 0; var right_dark: UInt32 = 0
  var bottom_light: UInt32 = 0; var bottom_dark: UInt32 = 0
  var left_light: UInt32 = 0; var left_dark: UInt32 = 0
  var top_left_x: Float = 0; var top_left_y: Float = 0
  var top_right_x: Float = 0; var top_right_y: Float = 0
  var bottom_right_x: Float = 0; var bottom_right_y: Float = 0
  var bottom_left_x: Float = 0; var bottom_left_y: Float = 0
}
enum SceneTable { case paintorder, cliprect, slop, textcolour, paint }
enum SceneFlag {
  static let pressable: UInt32 = 1 << 0
  static let editable: UInt32 = 1 << 1
  static let stickyTopHeader: UInt32 = 1 << 30
}
struct ExactSceneNode {
  var node: UInt32
  var flags: UInt32
  var frame: CGRect
}
final class Snapshot {
  var nodes: [UInt32: ExactSceneNode] = [:]
  var clips: [UInt32: ExactSceneClipRect] = [:]
  var paints: [UInt32: ExactScenePaint] = [:]
  func node(_ id: UInt32) -> ExactSceneNode? { nodes[id] }
  func row<T>(_ id: UInt32, _ table: SceneTable) -> T? {
    switch table {
    case .cliprect: return clips[id] as? T
    case .paint: return paints[id] as? T
    default: return nil
    }
  }
  func parent(_ id: UInt32) -> Int64 { -1 }
  func children(_ id: UInt32) -> [UInt32] { [] }
}
final class SessionView: UIView {
  var snapshot: Snapshot? = Snapshot()
  var views: [UInt32: UIView] = [:]
  var layers: [UInt32: CALayer] = [:]
  var paintCache: [ObjectIdentifier: LayerPaint] = [:]
  var inkCache: [UInt64: UIColor] = [:]
  var paintOrderNodes = Set<UInt32>()
  func placement(_ id: UInt32) -> (UIView, CGRect)? {
    snapshot?.node(id).map { (self, $0.frame) }
  }
  func takePooledLayer() -> CALayer? { nil }
  func poolRemovedLayer(_ layer: CALayer) { layer.removeFromSuperlayer() }
  func frameLayer(_ layer: CALayer, _ rect: CGRect) { layer.frame = rect }
  func placeLayer(_ layer: CALayer, below: CALayer, in parent: CALayer) {
    parent.insertSublayer(layer, below: below)
  }
}

@main
@MainActor
struct StyleCornerClipMain {
  static func check(_ cond: Bool, _ msg: String) {
    if !cond {
      fputs("FAIL: \(msg)\n", stderr)
      exit(2)
    }
  }

  static func main() {
    let host = SessionView(frame: CGRect(x: 0, y: 0, width: 300, height: 300))
    let s = host.snapshot!

    // 1. SceneScroll with uniform border-radius=20 and full-bounds ClipRect (no border):
    //    uses native cornerRadius=20 + clipsToBounds=true (zero CAShapeLayer mask overhead).
    let scroll = SceneScroll(frame: CGRect(x: 0, y: 0, width: 120, height: 80))
    scroll.host = host
    scroll.tag = 1
    host.views[1] = scroll
    host.addSubview(scroll)
    s.nodes[1] = ExactSceneNode(node: 1, flags: 0, frame: scroll.frame)
    s.clips[1] = ExactSceneClipRect(x: 0, y: 0, width: 120, height: 80)
    var uniformPaint = ExactScenePaint()
    uniformPaint.background_light = 0x153f6aff
    uniformPaint.background_dark = 0x153f6aff
    uniformPaint.top_left_x = 20; uniformPaint.top_left_y = 20
    uniformPaint.top_right_x = 20; uniformPaint.top_right_y = 20
    uniformPaint.bottom_right_x = 20; uniformPaint.bottom_right_y = 20
    uniformPaint.bottom_left_x = 20; uniformPaint.bottom_left_y = 20
    s.paints[1] = uniformPaint
    host.style(1)

    check(scroll.clipsToBounds == true, "rounded SceneScroll must have clipsToBounds=true")
    check(
      scroll.layer.cornerRadius == 20,
      "uniform rounded SceneScroll must apply cornerRadius=20; got \(scroll.layer.cornerRadius)"
    )
    check(scroll.layer.mask == nil, "uniform rounded SceneScroll should use native cornerRadius without CAShapeLayer mask")

    // Removing paint clears cornerRadius back to 0 cleanly!
    s.paints[1] = nil
    host.style(1)
    check(scroll.layer.cornerRadius == 0, "removing paint must clear SceneScroll cornerRadius; got \(scroll.layer.cornerRadius)")

    // 2. SceneScroll with unequal per-corner radii (elliptical 24x12 + 0 on other corners):
    //    applies rounded CAShapeLayer mask whose path excludes the clipped outer corner (1, 1)!
    var elliptical = ExactScenePaint()
    elliptical.background_light = 0x153f6aff
    elliptical.background_dark = 0x153f6aff
    elliptical.top_left_x = 24; elliptical.top_left_y = 16
    s.paints[1] = elliptical
    host.style(1)
    guard let scrollMask = scroll.layer.mask as? CAShapeLayer, let scrollPath = scrollMask.path else {
      check(false, "elliptical rounded SceneScroll must install a CAShapeLayer clip mask")
      return
    }
    check(
      !scrollPath.contains(CGPoint(x: 1, y: 1)),
      "elliptical rounded SceneScroll mask must exclude top-left outer corner (1,1)"
    )
    check(
      scrollPath.contains(CGPoint(x: 60, y: 40)),
      "elliptical rounded SceneScroll mask must include interior center (60,40)"
    )
    check(
      scrollPath.boundingBoxOfPath == CGRect(x: 0, y: 0, width: 120, height: 80),
      "rounded mask boundingBoxOfPath must still match ClipRect for SceneChecks; got \(scrollPath.boundingBoxOfPath)"
    )

    // 3. SceneBox with ClipRect and border-radius=20:
    //    applies rounded CAShapeLayer mask excluding outer corner (1, 1) and rejecting hitTest at corner!
    let box = SceneBox(frame: CGRect(x: 0, y: 100, width: 120, height: 80))
    box.host = host
    box.tag = 2
    host.views[2] = box
    host.addSubview(box)
    let childBtn = SceneControl(frame: CGRect(x: 0, y: 0, width: 120, height: 80))
    childBtn.tag = 3
    box.addSubview(childBtn)
    s.nodes[2] = ExactSceneNode(node: 2, flags: 0, frame: box.frame)
    s.clips[2] = ExactSceneClipRect(x: 0, y: 0, width: 120, height: 80)
    s.paints[2] = uniformPaint
    // The applier styles a box before assigning its first frame.
    let frame = box.frame
    box.frame = .zero
    host.style(2)
    box.frame = frame

    guard let boxMask = box.layer.mask as? CAShapeLayer, let boxPath = boxMask.path else {
      check(false, "rounded clipped SceneBox must install a CAShapeLayer clip mask")
      return
    }
    check(
      !boxPath.contains(CGPoint(x: 1, y: 1)),
      "rounded SceneBox clip mask must exclude clipped corner (1,1)"
    )
    check(
      boxPath.contains(CGPoint(x: 60, y: 40)),
      "rounded SceneBox clip mask must include interior (60,40)"
    )
    check(
      box.hitTest(CGPoint(x: 1, y: 1), with: nil) == nil,
      "hitTest inside clipped rounded corner of SceneBox must return nil"
    )
    check(
      box.hitTest(CGPoint(x: 60, y: 40), with: nil) === childBtn,
      "hitTest inside rounded SceneBox interior must hit child control"
    )

    // A link around an image also receives its clip before its frame.
    host.views[3] = childBtn
    for width: CGFloat in [120, 196] {
      let size = CGSize(width: width, height: 80)
      let rect = CGRect(origin: .zero, size: size)
      s.nodes[3] = ExactSceneNode(node: 3, flags: SceneFlag.pressable, frame: rect)
      s.clips[3] = ExactSceneClipRect(width: Float(width), height: 80)
      s.paints[3] = uniformPaint
      if width == 120 { childBtn.frame = .zero }
      host.style(3)
      childBtn.frame = rect
      let mask = childBtn.layer.mask as? CAShapeLayer
      check(mask?.frame == rect, "control clip retained its previous bounds")
      check(mask?.path?.contains(CGPoint(x: 1, y: 1)) == false, "control lost its corner")
      check(mask?.path?.contains(CGPoint(x: width - 1, y: 40)) == true, "control lost its edge")
    }

    // 4. Plain SceneScroll with ClipRect and NO border-radius keeps zero masks & zero cornerRadius!
    let plainScroll = SceneScroll(frame: CGRect(x: 150, y: 0, width: 100, height: 48))
    plainScroll.host = host
    plainScroll.tag = 4
    host.views[4] = plainScroll
    host.addSubview(plainScroll)
    s.nodes[4] = ExactSceneNode(node: 4, flags: 0, frame: plainScroll.frame)
    s.clips[4] = ExactSceneClipRect(x: 0, y: 0, width: 100, height: 48)
    host.style(4)
    check(
      plainScroll.clipsToBounds && plainScroll.layer.mask == nil && plainScroll.layer.cornerRadius == 0,
      "unrounded SceneScroll must pay zero masks and zero cornerRadius"
    )

    print("STYLE_ROUNDED_CORNER_CLIP_PASSED")
    exit(0)
  }
}
"#;

#[test]
fn style_rounded_corner_clipping_on_scene_scroll_and_box_with_w1_seed() {
    let style_src = fs::read_to_string(repo_root().join("apple/swift/Style.swift")).unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let style_path = tmp.path().join("Style.swift");
    let harness_path = tmp.path().join("Harness.swift");
    let bin = tmp.path().join("style_corner_clip");

    fs::write(&style_path, &style_src).unwrap();
    fs::write(&harness_path, STYLE_CORNER_CLIP_HARNESS).unwrap();
    compile_swift(&[&style_path, &harness_path], &["BOX_PAINT"], &bin);

    // W1 seed: disabling rounded corner clipping in clip() and clipBoxCorners() must fail!
    let seeded_style = style_src
        .replacen(
            "let rounded = painted.map { hasCornerRadii($0) } ?? false",
            "let rounded = false",
            1,
        )
        .replacen("clipBoxCorners(id, layer)", "let _ = layer", 1);
    assert_ne!(
        seeded_style, style_src,
        "W1 Style rounded clip anchor must exist"
    );
    let seeded_path = tmp.path().join("StyleSeed.swift");
    let seeded_bin = tmp.path().join("style_corner_clip_seed");
    fs::write(&seeded_path, &seeded_style).unwrap();
    compile_swift(&[&seeded_path, &harness_path], &["BOX_PAINT"], &seeded_bin);

    let Some(sim) = acquire_simulator() else {
        eprintln!("no simulator runtime; verified compilation only");
        return;
    };
    let res = run_on_sim(&sim, &bin);
    let stdout = String::from_utf8_lossy(&res.stdout);
    let stderr = String::from_utf8_lossy(&res.stderr);
    assert!(
        res.status.success() && stdout.contains("STYLE_ROUNDED_CORNER_CLIP_PASSED"),
        "Style rounded corner clip failed:\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    let seeded_res = run_on_sim(&sim, &seeded_bin);
    assert!(
        !seeded_res.status.success(),
        "W1 seeded Style.swift omitting rounded corner clipping MUST fail"
    );
}

const CHROME_BAR_ITEMS_HARNESS: &str = concat!(
    include_str!("navigation/BarItemScene.swift"),
    include_str!("navigation/BarTitles.swift"),
);

#[test]
fn chrome_projects_header_bar_buttons_and_refuses_drop_seed() {
    let swift = repo_root().join("apple/swift");
    let navigation = fs::read_to_string(swift.join("Navigation.swift")).unwrap();
    let start = navigation.find("  func layoutEntries()").unwrap();
    let end = start + navigation[start..].find("\n  }").unwrap() + 4;
    let chrome_src = format!(
        "{}\nextension SessionView {{\n{}\n}}\n",
        fs::read_to_string(swift.join("Chrome.swift")).unwrap(),
        &navigation[start..end]
    );
    let tmp = tempfile::tempdir().unwrap();
    let chrome_path = tmp.path().join("Chrome.swift");
    fs::write(&chrome_path, &chrome_src).unwrap();
    let harness_path = tmp.path().join("Harness.swift");
    let bin = tmp.path().join("chrome_bar_items");

    fs::write(&harness_path, CHROME_BAR_ITEMS_HARNESS).unwrap();
    let badge_path = repo_root().join("apple/swift/ChromeBadge.swift");
    let arr_bar_path = repo_root().join("apple/swift/ArrangementBar.swift");
    let readout_path = repo_root().join("apple/swift/ChromeReadout.swift");
    let control_path = repo_root().join("apple/swift/Control.swift");
    let identifiers = repo_root().join("apple/swift/NoTestIdentifiers.swift");
    let compile_chrome = |a: &Path, b: &Path, out: &Path| {
        compile_swift(
            &[
                a,
                b,
                &arr_bar_path,
                &readout_path,
                &control_path,
                &identifiers,
                &harness_path,
            ],
            &["TEXT_STYLES", "BUTTON"],
            out,
        );
    };
    compile_chrome(&chrome_path, &badge_path, &bin);

    let seeded_chrome = chrome_src.replacen(
        "applyChromeBarItems(c, routeNode: entry.node, chrome: r, in: s)",
        "let _ = (c, entry.node, r, s)",
        2,
    );
    assert_ne!(seeded_chrome, chrome_src, "missing bar item seed anchor");
    let seed = tmp.path().join("ChromeSeed.swift");
    let mutant = tmp.path().join("chrome_bar_items_seed");
    fs::write(&seed, &seeded_chrome).unwrap();
    compile_chrome(&seed, &badge_path, &mutant);

    let Some(sim) = acquire_simulator() else {
        eprintln!("no simulator runtime; verified compilation only");
        return;
    };
    let res = run_on_sim(&sim, &bin);
    let stdout = String::from_utf8_lossy(&res.stdout);
    let stderr = String::from_utf8_lossy(&res.stderr);
    assert!(
        res.status.success() && stdout.contains("CHROME_BAR_ITEMS_PASSED"),
        "Chrome bar items test failed:\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    let seeded_res = run_on_sim(&sim, &mutant);
    let seeded_err = String::from_utf8_lossy(&seeded_res.stderr);
    assert!(
        !seeded_res.status.success()
            && (seeded_err.contains("leading items must supplement Back button")
                || seeded_err.contains("expected 1 leading item")),
        "expected missing bar items to fail: {seeded_err}"
    );
    let badge_src = fs::read_to_string(&badge_path).unwrap();
    let bar_seeds = [
        (
            "orderParents.contains(ObjectIdentifier(parent))\n        {",
            "true\n        {",
            "navigation raised the document above native scroll chrome",
        ),
        (
            "barButton.applyTint(id, in: s, host: self)",
            "_ = id",
            "symbol item lost its authored foreground",
        ),
        (
            "guard next != foreground else { return }",
            "guard foreground == nil else { return }",
            "foreground change missed or replaced the symbol item",
        ),
        (
            "s.role(id) == .group ? id : group",
            "group",
            "nested toolbar group lost its boundary",
        ),
        (
            "item is ProjectedBarButton ? replacements.next() : item",
            "item is ProjectedBarButton ? replacements.next() : nil",
            "scoped update lost a trailing menu",
        ),
        (
            "replacingProjectedButtons(bar.leftBarButtonItems, with: [])",
            "nil",
            "withdrawing a header must leave module items in place",
        ),
        (
            "bar.rightBarButtonItems, with: sig.trailing.reversed()",
            "nil, with: sig.trailing.reversed()",
            "scoped update lost a trailing menu",
        ),
        (
            "bar.leftBarButtonItems, with: leftItems",
            "nil, with: leftItems",
            "scoped update lost a leading menu",
        ),
        (
            "pending ?? controller.navigationController?.navigationBar",
            "controller.navigationController?.navigationBar",
            "unattached item lost the destination bar",
        ),
        (
            "let next = row?.title_weight ?? 0",
            "let next: UInt32 = 0",
            "inline heading lost its weight",
        ),
        (
            "touched.contains(title.subtitle)",
            "false",
            "subtitle update lost nonbreaking space",
        ),
        (
            "let clear = index >= 2 && transparent",
            "let clear = false",
            "styled edge stopped being transparent",
        ),
        (
            "item.image = face.render()",
            "item.image = nil",
            "a loading badge became a text button",
        ),
        (
            "scene.node(id)?.generation == generation",
            "true",
            "stale image generation reached a badge",
        ),
        (
            "projectChromeBadge(host, button, item)",
            "_ = item",
            "a late photo missed or replaced its items",
        ),
        (
            "cornerRadius: radius).addClip()",
            "cornerRadius: 0).addClip()",
            "photo lost its circle or cover crop",
        ),
        (
            "case .scaleAspectFill: factor = max",
            "case .scaleAspectFill: factor = min",
            "photo lost its circle or cover crop",
        ),
        (
            "let hides = face != nil && !glass",
            "let hides = false",
            "plain badge gained a glass background",
        ),
        (
            "let glass = barHasGlass(host, id)",
            "let glass = false",
            "badge needs its own glass",
        ),
        (
            "item.sharesBackground = !glass",
            "item.sharesBackground = false",
            "removed glass left a separate item",
        ),
        (
            "guard old?.face != face else { return }",
            "guard face.picture != nil || old?.face != face else { return }",
            "unchanged photo redrew",
        ),
        (
            "text = value",
            "text = \"A\"",
            "updated badge initial did not draw",
        ),
        (
            "item.image = old.image",
            "_ = old.image",
            "removed badge retained a stale image",
        ),
    ];
    readout_bar_seeds::run_seeds(
        &bar_seeds,
        &stdout,
        &chrome_src,
        &badge_src,
        &chrome_path,
        &badge_path,
        &seed,
        &mutant,
        compile_chrome,
        |bin| run_on_sim(&sim, bin),
    );
    let sources = [
        chrome_path.as_path(),
        badge_path.as_path(),
        arr_bar_path.as_path(),
        readout_path.as_path(),
        control_path.as_path(),
        identifiers.as_path(),
    ];
    bar_title_arrangement::verify(
        &repo_root(),
        tmp.path(),
        &stdout,
        CHROME_BAR_ITEMS_HARNESS,
        &sources,
        &mutant,
        compile_swift,
        |bin| run_on_sim(&sim, bin),
    );
}

#[test]
fn detail_search_keeps_a_push_visible_across_result_replacement() {
    let root = repo_root();
    let source = root.join("apple/swift/SearchResults.swift");
    let probe = root.join("apple/tool/tests/navigation/DetailSearch.swift");
    let tmp = tempfile::tempdir().unwrap();
    let bin = tmp.path().join("detail_search");
    let header = root.join("apple/swift/HeaderSearch.swift");
    let navigation = fs::read_to_string(root.join("apple/swift/Navigation.swift")).unwrap();
    let start = navigation.find("  func barsMoving()").unwrap();
    let end = start + navigation[start..].find("\n  }").unwrap() + 4;
    let text = format!(
        "{}\nextension SessionView {{\n{}\n}}\n@inline(__always) private func isRefreshControlHook<T: UIView>(_: T, _: UIView) -> Bool {{ false }}\n",
        fs::read_to_string(&source).unwrap(),
        &navigation[start..end]
    );
    let seed = tmp.path().join("SearchResults.swift");
    fs::write(&seed, &text).unwrap();
    compile_swift(&[&seed, &header, &probe], &[], &bin);
    let Some(sim) = acquire_simulator() else {
        eprintln!("no simulator runtime; verified compilation only");
        return;
    };
    let out = run_on_sim(&sim, &bin);
    assert!(
        out.status.success()
            && String::from_utf8_lossy(&out.stdout).contains("Search replacement passed"),
        "{out:?}"
    );
    let defaults = fs::read_to_string(&header).unwrap();
    let changed = tmp.path().join("HeaderSearch.swift");
    for (from, failure) in [
        ("item.flags & 8 == 0", "search replaced the keyboard"),
        ("item.flags & 16 == 0", "search replaced autocorrection"),
    ] {
        assert_eq!(defaults.matches(from).count(), 1);
        fs::write(&changed, defaults.replace(from, "true")).unwrap();
        let mutant = tmp.path().join("forced_defaults");
        compile_swift(&[&seed, &changed, &probe], &[], &mutant);
        let result = run_on_sim(&sim, &mutant);
        let error = String::from_utf8_lossy(&result.stderr);
        assert!(
            !result.status.success() && error.contains(failure),
            "{error}"
        );
    }
    for (from, to, failure) in [
        (
            "return [pane] + pages.dropFirst(index + 1)",
            "return [pane] + pages",
            "Back lost its native search destination",
        ),
        (
            "if base == 0 { return [pane] + pages }",
            "if base == 0 { return pages }",
            "an empty detail became a Back step",
        ),
        (
            "nav.viewControllers.first as? ResultPane\n}",
            "nav.topViewController as? ResultPane\n}",
            "a push lost the large-title root",
        ),
        (
            "return pane.route",
            "return nil",
            "results lost their search route",
        ),
        (
            "navigationItem.largeTitleDisplayMode = .always",
            "navigationItem.largeTitleDisplayMode = .never",
            "missing native results title",
        ),
        (
            "nav.setNavigationBarHidden(priorBar.hidden, animated: false)",
            "nav.setNavigationBarHidden(false, animated: false)",
            "dismissal changed the covered page",
        ),
        (
            "nav.navigationBar.window != nil && ",
            "",
            "detached bar held publication",
        ),
        (
            "nav.navigationBar.window != nil",
            "nav.navigationBar.window == nil",
            "visible bar released publication",
        ),
    ] {
        assert_eq!(text.matches(from).count(), 1, "{from}");
        fs::write(&seed, text.replace(from, to)).unwrap();
        let mutant = tmp.path().join("mutant");
        compile_swift(&[&seed, &header, &probe], &[], &mutant);
        let result = run_on_sim(&sim, &mutant);
        let error = String::from_utf8_lossy(&result.stderr);
        assert!(
            !result.status.success() && error.contains(failure),
            "search seed {from:?} should fail at {failure}: {error}"
        );
    }
}

#[test]
fn spring_link_rechecks_the_window_hit_and_presented_destination() {
    let root = repo_root();
    let source = root.join("apple/swift/SpringLinks.swift");
    let hit = root.join("apple/swift/LinkHit.swift");
    let offer = root.join("apple/swift/LinkOffer.swift");
    let lift = root.join("apple/swift/DragLinks.swift");
    let probe = root.join("apple/tool/tests/navigation/SpringLinkProbe.swift");
    let tmp = tempfile::tempdir().unwrap();
    let bin = tmp.path().join("spring_link");
    let path = root.join("apple/swift/LocalDrop.swift");
    let drop = root.join("apple/swift/DropLinks.swift");
    compile_swift(
        &[&source, &hit, &offer, &lift, &path, &drop, &probe],
        &["REPORTS"],
        &bin,
    );
    let Some(sim) = acquire_simulator() else {
        eprintln!("no simulator runtime, verified compilation only");
        return;
    };
    let out = run_on_sim(&sim, &bin);
    assert!(
        out.status.success() && String::from_utf8_lossy(&out.stdout).contains("Spring link passed"),
        "{out:?}"
    );
}

#[test]
fn grouped_row_lines_follow_the_label_and_card_lifetime() {
    // The image build links the leading-symbol test beside the painter.
    let source = ["swift/GroupedLines", "image-pipeline/GroupedSymbol"]
        .map(|name| fs::read_to_string(repo_root().join(format!("apple/{name}.swift"))).unwrap())
        .concat();
    let tmp = tempfile::tempdir().unwrap();
    let harness = repo_root().join("apple/tool/tests/appearance/GroupedLineProbe.swift");
    let source = source
        + "\n"
        + &fs::read_to_string(repo_root().join("apple/swift/SidebarList.swift")).unwrap();
    let file = tmp.path().join("Lines.swift");
    let sim = acquire_simulator();
    for (name, before, after) in [
        ("positive", "", ""),
        ("direction", "row.flags & SceneFlag.layoutRtl != 0", "false"),
        ("symbol", "?.kind == 2", "?.kind != 0"),
        ("top", "site.grouped_edges & 2 == 0", "true"),
        ("bottom", "site.grouped_edges & 4 == 0", "true"),
        ("retire", "old?.removeFromSuperlayer()", "_ = old"),
        ("offset", "force: descendants", "force: true"),
        ("ambiguous", "matches.count == 1", "!matches.isEmpty"),
        (
            "restore",
            "content?.isOpaque = saved.1",
            "content?.isOpaque = false",
        ),
        ("card", "if sidebarCard(host, card)", "if false"),
    ] {
        let changed = source.replacen(before, after, 1);
        assert_eq!(changed == source, name == "positive", "{name}");
        fs::write(&file, changed).unwrap();
        let binary = tmp.path().join(name);
        compile_swift(&[&file, &harness], &["ACCESSIBILITY"], &binary);
        if let Some(sim) = &sim {
            let result = run_on_sim(sim, &binary);
            let error = String::from_utf8_lossy(&result.stderr);
            if name == "positive" {
                assert!(result.status.success(), "{error}");
                assert!(String::from_utf8_lossy(&result.stdout).contains("grouped rows passed"));
            } else {
                assert!(
                    !result.status.success() && error.contains("Precondition failed"),
                    "{name}: {error}"
                );
            }
        }
    }
}

#[test]
fn arrangement_options_apply_to_the_navigation_item_and_its_own_scrollers() {
    let root = repo_root();
    let source = root.join("apple/swift/ArrangementBar.swift");
    let probe = root.join("apple/tool/tests/navigation/ArrangementChecks.swift");
    let tmp = tempfile::tempdir().unwrap();
    let bin = tmp.path().join("arrangement");
    compile_swift(&[&source, &probe], &[], &bin);
    let Some(sim) = acquire_simulator() else {
        eprintln!("no simulator runtime; verified compilation only");
        return;
    };
    let result = run_on_sim(&sim, &bin);
    let stdout = String::from_utf8_lossy(&result.stdout);
    assert!(result.status.success(), "{result:?}");
    if stdout.contains("Requires iOS 27.1") {
        eprintln!("arrangement controllers require iOS 27.1");
        return;
    }
    assert!(stdout.contains("Arrangement settings passed"), "{result:?}");
    let text = fs::read_to_string(source).unwrap();
    let seed = tmp.path().join("ArrangementBar.swift");
    for (from, to, failure) in [
        (
            "prefersLargeTitles = true",
            "prefersLargeTitles = false",
            "large title",
        ),
        (
            "minimizationBehavior = .onScrollDown",
            "minimizationBehavior = .never",
            "minimization",
        ),
        (
            "safeAreaAdjustment = .disabled",
            "safeAreaAdjustment = .automatic",
            "safe area",
        ),
        ("scroll = secondary", "scroll = primary", "secondary scroll"),
    ] {
        assert_eq!(text.matches(from).count(), 1, "{from}");
        fs::write(&seed, text.replace(from, to)).unwrap();
        let mutant = tmp.path().join("mutant");
        compile_swift(&[&seed, &probe], &[], &mutant);
        let result = run_on_sim(&sim, &mutant);
        assert!(
            !result.status.success() && String::from_utf8_lossy(&result.stderr).contains(failure),
            "{from}: {result:?}"
        );
    }
}

#[test]
fn one_time_code_removes_pad_accessory_on_reused_fields() {
    let root = repo_root();
    let source = fs::read_to_string(root.join("apple/swift/FieldSubmit.swift")).unwrap();
    let start = source.find("  func updateFieldAccessory(").unwrap();
    let end = start + source[start..].find("\n  }").unwrap() + 4;
    let tmp = tempfile::tempdir().unwrap();
    let method = tmp.path().join("Accessory.swift");
    fs::write(
        &method,
        format!(
            "import UIKit\nextension SessionView {{\n{}\n}}\n",
            &source[start..end]
        ),
    )
    .unwrap();
    let probe = root.join("apple/tool/tests/fields/PadAccessory.swift");
    let bin = tmp.path().join("pad-accessory");
    compile_swift(&[&method, &probe], &[], &bin);
    let Some(sim) = acquire_simulator() else {
        eprintln!("no simulator available");
        return;
    };
    let out = run_on_sim(&sim, &bin);
    assert!(
        out.status.success() && String::from_utf8_lossy(&out.stdout).contains("accessory-ok"),
        "{out:?}"
    );

    let original = fs::read_to_string(&method).unwrap();
    let seeded = original.replace("field.textContentType != .oneTimeCode, ", "");
    assert_ne!(original, seeded);
    fs::write(&method, seeded).unwrap();
    compile_swift(&[&method, &probe], &[], &bin);
    let out = run_on_sim(&sim, &bin);
    assert!(
        out.status.success()
            && String::from_utf8_lossy(&out.stdout).contains("unexpected OTP toolbar"),
        "{out:?}"
    );
}
