#![cfg(target_os = "macos")]

//! Box paint and style changes in the production UIKit reader.
//!
//! The pattern probe checks retained layers offscreen on Mac Catalyst.
//! The simulator probe compiles the production `apple/swift/Style.swift` for `iphonesimulator` and verifies that a
//! borderless `SceneBox` with uniform `border-radius` and no `ClipRect` retains its layer
//! `cornerRadius` and clears it when paint is removed or replaced by a bordered painted layer,
//! paired with a W1 negative-control seed. A third probe dims an accent paint with the tint
//! of its view and refuses the style that never asks the accent reader.

use exact_apple_tool::{
    root,
    simulator::{simctl, Simulator},
};
use std::fs;
use std::path::Path;
use std::process::Command;

fn target(catalyst: bool) -> String {
    let swift_arch = if std::env::consts::ARCH == "aarch64" {
        "arm64"
    } else {
        "x86_64"
    };
    if catalyst {
        format!("{swift_arch}-apple-ios17.0-macabi")
    } else {
        format!("{swift_arch}-apple-ios16.0-simulator")
    }
}

fn compile_swift(files: &[&Path], out: &Path, catalyst: bool) {
    let scene = (exact_scene::C_HEADER, exact_scene::SWIFT);
    compile_scene(files, out, catalyst, scene);
}

fn compile_scene(files: &[&Path], out: &Path, catalyst: bool, catalogue: (&str, &str)) {
    let platform = if catalyst {
        "macosx"
    } else {
        "iphonesimulator"
    };
    let sdk = String::from_utf8(
        Command::new("xcrun")
            .args(["--sdk", platform, "--show-sdk-path"])
            .output()
            .expect("xcrun --show-sdk-path")
            .stdout,
    )
    .unwrap();
    let target = target(catalyst);
    let header = out.with_extension("h");
    let scene = out.with_extension("swift");
    fs::write(&header, catalogue.0).unwrap();
    fs::write(&scene, catalogue.1).unwrap();
    let mut cmd = Command::new("xcrun");
    cmd.args([
        "swiftc",
        "-sdk",
        sdk.trim(),
        "-target",
        &target,
        "-parse-as-library",
        "-o",
        out.to_str().unwrap(),
    ]);
    if catalyst {
        let ios = Path::new(sdk.trim()).join("System/iOSSupport");
        cmd.arg("-Fsystem")
            .arg(ios.join("System/Library/Frameworks"));
        cmd.arg("-L").arg(ios.join("usr/lib"));
    }
    cmd.args(["-DBOX_PAINT", "-import-objc-header"])
        .arg(header)
        .arg(scene)
        .args(files);
    let res = cmd.output().expect("swiftc");
    assert!(
        res.status.success(),
        "swiftc failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&res.stdout),
        String::from_utf8_lossy(&res.stderr)
    );
}

const BOX_HOST: &str = r#"
import Foundation
import UIKit

typealias SceneScrollBase = UIScrollView
typealias SceneControlBase = UIControl
func isSceneScrollSurface(_ view: UIView) -> Bool { view is SceneScroll }
func hasGestureBridge(_ view: UIView) -> Bool { false }

extension SceneBox {
  func refreshScopedPaint(after _: UITraitCollection?) {}
}
final class Snapshot {
  var nodes: [UInt32: ExactSceneNode] = [:]
  var clips: [UInt32: ExactSceneClipRect] = [:]
  var paints: [UInt32: ExactScenePaint] = [:]
  var pattern: ExactSceneBorderPattern?
  func node(_ id: UInt32) -> ExactSceneNode? { nodes[id] }
  func row<T>(_ id: UInt32, _ table: SceneTable) -> T? {
    switch table {
    case .cliprect: return clips[id] as? T
    case .paint: return paints[id] as? T
    case .borderpattern: return pattern?.node == id ? pattern as? T : nil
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

"#;

const SOLID_DIRECT_HARNESS: &str = r#"
@main
@MainActor
struct SolidDirectCornerMain {
  static func check(_ cond: Bool, _ msg: String) {
    if !cond {
      fputs("FAIL: \(msg)\n", stderr)
      exit(2)
    }
  }

  static func main() {
    let host = SessionView(frame: CGRect(x: 0, y: 0, width: 300, height: 300))
    let s = host.snapshot!

    let box = SceneBox(frame: CGRect(x: 0, y: 0, width: 120, height: 80))
    box.host = host
    box.tag = 1
    host.views[1] = box
    host.addSubview(box)
    var node = ExactSceneNode()
    node.node = 1
    node.width = 120
    node.height = 80
    s.nodes[1] = node

    var rounded = ExactScenePaint()
    rounded.background_light = 0x153f6aff
    rounded.background_dark = 0x153f6aff
    rounded.top_left_x = 16; rounded.top_left_y = 16
    rounded.top_right_x = 16; rounded.top_right_y = 16
    rounded.bottom_right_x = 16; rounded.bottom_right_y = 16
    rounded.bottom_left_x = 16; rounded.bottom_left_y = 16
    s.paints[1] = rounded
    host.style(1)

    check(
      box.layer.cornerRadius == 16 && box.layer.cornerCurve == .circular,
      "unclipped solidDirect SceneBox must preserve cornerRadius=16; got \(box.layer.cornerRadius)"
    )

    // Transitioning from solidDirect to a bordered painted CALayer clears view.layer.cornerRadius.
    var bordered = rounded
    bordered.top = 1; bordered.right = 1; bordered.bottom = 1; bordered.left = 1
    bordered.top_light = 0x000000ff; bordered.top_dark = 0x000000ff
    bordered.right_light = 0x000000ff; bordered.right_dark = 0x000000ff
    bordered.bottom_light = 0x000000ff; bordered.bottom_dark = 0x000000ff
    bordered.left_light = 0x000000ff; bordered.left_dark = 0x000000ff
    s.paints[1] = bordered
    host.style(1)
    check(
      box.layer.cornerRadius == 0,
      "bordered painted SceneBox without ClipRect must clear view.layer.cornerRadius; got \(box.layer.cornerRadius)"
    )

    // Restoring solidDirect reapplies cornerRadius=16, and removing paint clears it back to 0.
    s.paints[1] = rounded
    host.style(1)
    check(box.layer.cornerRadius == 16, "restored solidDirect SceneBox must have cornerRadius=16")
    s.paints[1] = nil
    host.style(1)
    check(box.layer.cornerRadius == 0, "removing paint must clear SceneBox cornerRadius")

    print("SOLID_DIRECT_CORNER_RADIUS_PASSED")
    exit(0)
  }
}
"#;

#[test]
fn border_patterns_paint_and_reset_on_a_retained_layer() {
    let temp = tempfile::tempdir().unwrap();
    let harness = temp.path().join("Probe.swift");
    let bin = temp.path().join("border_patterns");
    fs::write(
        &harness,
        [BOX_HOST, include_str!("PatternedBorderProbe.swift")].concat(),
    )
    .unwrap();
    compile_swift(
        &[
            &root().join("apple/swift/Style.swift"),
            &root().join("apple/border/BorderPatterns.swift"),
            &harness,
        ],
        &bin,
        true,
    );
    let run = Command::new(bin).output().unwrap();
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
}

#[test]
#[ignore = "runs the production and seeded styles on a dedicated iOS simulator"]
fn solid_direct_borderless_scene_box_preserves_corner_radius_with_w1_seed() {
    let style_src = fs::read_to_string(root().join("apple/swift/Style.swift")).unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let style_path = tmp.path().join("Style.swift");
    let harness_path = tmp.path().join("Harness.swift");
    let bin = tmp.path().join("solid_direct_corner_radius");

    fs::write(&style_path, &style_src).unwrap();
    fs::write(&harness_path, [BOX_HOST, SOLID_DIRECT_HARNESS].concat()).unwrap();
    compile_swift(&[&style_path, &harness_path], &bin, false);

    let seeded_style = style_src.replacen(
        "clipBoxCorners(id, nil, fallbackRadius: r)",
        "clipBoxCorners(id, nil)",
        1,
    );
    assert_ne!(
        seeded_style, style_src,
        "W1 solidDirect cornerRadius anchor must exist"
    );
    let seeded_path = tmp.path().join("StyleSeed.swift");
    let seeded_bin = tmp.path().join("solid_direct_corner_radius_seed");
    fs::write(&seeded_path, &seeded_style).unwrap();
    compile_swift(&[&seeded_path, &harness_path], &seeded_bin, false);

    let sim = Simulator::fresh_named("solid-direct-radius").expect("owned simulator");
    let run = |path: &Path| simctl(&["spawn", &sim.id, path.to_str().unwrap()]);
    let stdout = run(&bin).expect("a solid box keeps its rounded corners");
    assert!(
        stdout.contains("SOLID_DIRECT_CORNER_RADIUS_PASSED"),
        "missing pass marker in {stdout}"
    );
    let failure = run(&seeded_bin)
        .expect_err("the previous style must clear the radius")
        .to_string();
    assert!(
        failure.contains("exit status: 2")
            && failure.contains("unclipped solidDirect SceneBox must preserve cornerRadius=16"),
        "unexpected failure in the seeded style: {failure}"
    );
}

const ACCENT_HARNESS: &str = r#"
@main
@MainActor
struct AccentPaintMain {
  static let bright = [0, 136, 255, 255]

  static func check(_ cond: Bool, _ msg: String) {
    if !cond {
      fputs("FAIL: \(msg)\n", stderr)
      exit(2)
    }
  }

  static func bytes(_ colour: CGColor?) -> [Int] {
    guard let colour else { return [] }
    var (r, g, b, a) = (CGFloat(0), CGFloat(0), CGFloat(0), CGFloat(0))
    guard UIColor(cgColor: colour).getRed(&r, green: &g, blue: &b, alpha: &a) else { return [] }
    return [r, g, b, a].map { Int(($0 * 255).rounded()) }
  }

  // UIKit's dimmed tint has lost the hue of the accent.
  static func dimmed(_ colour: CGColor?) -> Bool {
    let c = bytes(colour)
    return c.count == 4 && c != bright && c[..<3].max()! - c[..<3].min()! <= 64
  }

  static func main() {
    let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 320, height: 480))
    let host = SessionView(frame: window.bounds)
    // A presented sheet has its own hierarchy beside the page that presents it.
    let sheet = UIView(frame: window.bounds)
    window.addSubview(host)
    window.addSubview(sheet)
    let s = host.snapshot!

    var fill = ExactScenePaint()
    fill.background_light = 0x0088ffff
    fill.background_dark = 0x0091ffff
    fill.accent = 1
    // The same pair as a literal: the scene marks no accent.
    var literal = fill
    literal.accent = 0
    var bordered = fill
    bordered.top = 2; bordered.right = 2; bordered.bottom = 2; bordered.left = 2
    bordered.top_light = 0x0088ffff; bordered.top_dark = 0x0091ffff
    bordered.right_light = 0x0088ffff; bordered.right_dark = 0x0091ffff
    bordered.bottom_light = 0x0088ffff; bordered.bottom_dark = 0x0091ffff
    bordered.left_light = 0x0088ffff; bordered.left_dark = 0x0091ffff
    bordered.accent = 0b11111

    var boxes: [UInt32: SceneBox] = [:]
    let rows: [(UInt32, ExactScenePaint, UIView)] = [
      (1, fill, host), (2, bordered, host), (3, literal, host), (4, fill, sheet), (5, fill, host),
    ]
    for (id, paint, parent) in rows {
      let box = SceneBox(frame: CGRect(x: 0, y: CGFloat(id) * 50, width: 120, height: 40))
      box.host = host
      box.tag = Int(id)
      boxes[id] = box
      host.views[id] = box
      parent.addSubview(box)
      var node = ExactSceneNode()
      node.node = id
      node.y = Float(id) * 50
      node.width = 120
      node.height = 40
      s.nodes[id] = node
      s.paints[id] = paint
      host.style(id)
    }
    let direct = { (id: UInt32) in boxes[id]!.layer.backgroundColor }
    check(bytes(direct(1)) == bright, "accent fill must start in its pair; got \(bytes(direct(1)))")
    check(host.layers[2] != nil, "a bordered box paints its sibling layer")
    check(bytes(host.layers[2]?.backgroundColor) == bright, "bordered accent fill must start bright")

    // UIKit sets this mode on the presenting hierarchy and tells each view before the setter
    // returns. The scene and its Paint rows stay as they are, and nothing styles a node again.
    host.tintAdjustmentMode = .dimmed
    check(dimmed(direct(1)), "accent fill kept its bright pair behind a presentation")
    let shown = bytes(direct(1))
    check(dimmed(host.layers[2]?.backgroundColor), "bordered accent fill kept its bright pair")
    check(dimmed(host.layers[2]?.borderColor), "accent border kept its bright pair")
    check(bytes(direct(3)) == bright, "a literal with the accent's pair must stay bright")
    check(bytes(direct(4)) == bright, "an accent fill inside the sheet must stay bright")

    // A scene change behind the sheet keeps the dimmed tint.
    host.style(1)
    check(dimmed(direct(1)), "a restyle behind the presentation restored the bright pair")

    host.tintAdjustmentMode = .automatic
    check(bytes(direct(1)) == bright, "dismissal must restore the accent fill")
    check(bytes(host.layers[2]?.backgroundColor) == bright, "dismissal must restore the layer fill")
    check(bytes(host.layers[2]?.borderColor) == bright, "dismissal must restore the accent border")

    // A node that stops painting the accent leaves no marker and no longer dims.
    s.paints[1] = literal
    host.style(1)
    check(boxes[1]!.subviews.isEmpty, "a literal paint must drop the accent marker")
    host.tintAdjustmentMode = .dimmed
    check(bytes(direct(1)) == bright, "a paint that became literal must stay bright")
    check(dimmed(host.layers[2]?.backgroundColor), "the second presentation must dim again")

    // Glass moves a box's subviews into its effect view, where the marker hears the same tint.
    // Retiring that view takes the marker along, and the next style of the box attaches it again.
    host.tintAdjustmentMode = .automatic
    let glass = UIView(frame: boxes[5]!.bounds)
    boxes[5]!.subviews.forEach { glass.addSubview($0) }
    boxes[5]!.addSubview(glass)
    host.style(5)
    check(glass.subviews.count == 1, "a marker inside the box's effect view must stay there")
    glass.removeFromSuperview()
    host.style(5)
    check(boxes[5]!.subviews.count == 1, "a reused box must attach its accent marker again")
    host.tintAdjustmentMode = .dimmed
    check(dimmed(direct(5)), "a reattached marker missed the presentation")

    // A retained view can lose its paint entirely and later regain it.
    s.paints[5] = nil
    host.style(5)
    check(boxes[5]!.subviews.isEmpty, "a view without paint kept its accent marker")
    check(direct(5) == nil, "a view without paint kept its accent fill")
    s.paints[5] = fill
    host.style(5)
    check(boxes[5]!.subviews.count == 1 && dimmed(direct(5)), "restoring paint missed the tint")
    host.tintAdjustmentMode = .automatic
    check(bytes(direct(5)) == bright, "restored paint missed the return to normal tint")

    print("ACCENT_PAINT_PASSED dimmed \(shown)")
    exit(0)
  }
}
"#;

#[test]
#[ignore = "runs the production and seeded styles on a dedicated iOS simulator"]
fn accent_paint_follows_the_tint_of_its_view_and_refuses_the_seed() {
    let style_src = fs::read_to_string(root().join("apple/swift/Style.swift")).unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let style_path = tmp.path().join("Style.swift");
    let harness_path = tmp.path().join("Harness.swift");
    let reader = root().join("apple/accent/AccentPaint.swift");
    let native = (exact_scene::NATIVE_C_HEADER, exact_scene::NATIVE_SWIFT);
    let bin = tmp.path().join("accent_paint");
    fs::write(&style_path, &style_src).unwrap();
    fs::write(&harness_path, [BOX_HOST, ACCENT_HARNESS].concat()).unwrap();
    compile_scene(&[&style_path, &reader, &harness_path], &bin, false, native);

    let seeded_style = style_src.replacen("    dimAccent(self, id, &p)\n", "", 1);
    assert_ne!(seeded_style, style_src, "W1 accent anchor must exist");
    let seeded_path = tmp.path().join("StyleSeed.swift");
    let seeded_bin = tmp.path().join("accent_paint_seed");
    fs::write(&seeded_path, &seeded_style).unwrap();
    compile_scene(
        &[&seeded_path, &reader, &harness_path],
        &seeded_bin,
        false,
        native,
    );

    let sim = Simulator::fresh_named("accent-paint").expect("owned simulator");
    let run = |path: &Path| simctl(&["spawn", &sim.id, path.to_str().unwrap()]);
    let stdout = run(&bin).expect("an accent paint follows the tint of its view");
    assert!(
        stdout.contains("ACCENT_PAINT_PASSED"),
        "missing pass marker in {stdout}"
    );
    eprintln!("{}", stdout.trim());
    let failure = run(&seeded_bin)
        .expect_err("a style that skips the reader must keep the bright pair")
        .to_string();
    assert!(
        failure.contains("exit status: 2")
            && failure.contains("accent fill kept its bright pair behind a presentation"),
        "unexpected failure in the seeded style: {failure}"
    );
}
