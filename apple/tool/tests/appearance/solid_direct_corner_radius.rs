#![cfg(target_os = "macos")]

//! Box paint and style changes in the production UIKit reader.
//!
//! The pattern probe checks retained layers offscreen on Mac Catalyst.
//! The simulator probe compiles the production `apple/swift/Style.swift` for `iphonesimulator` and verifies that a
//! borderless `SceneBox` with uniform `border-radius` and no `ClipRect` retains its layer
//! `cornerRadius` and clears it when paint is removed or replaced by a bordered painted layer,
//! paired with a W1 negative-control seed.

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
    fs::write(&header, exact_scene::C_HEADER).unwrap();
    fs::write(&scene, exact_scene::SWIFT).unwrap();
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
fn native_clip_uses_published_size_before_placement() {
    let temp = tempfile::tempdir().unwrap();
    let harness = temp.path().join("Probe.swift");
    let style = root().join("apple/swift/Style.swift");
    let bin = temp.path().join("native_clip");
    fs::write(
        &harness,
        [
            BOX_HOST,
            r#"
final class NativeContainer: UIView {}
@MainActor func isNativeViewHook(_ host: SessionView, _ view: UIView) -> Bool {
  view is NativeContainer
}
@main @MainActor struct Probe {
  static func main() {
    let host = SessionView()
    let scene = host.snapshot!
    let view = NativeContainer()
    host.views[1] = view
    host.addSubview(view)
    var node = ExactSceneNode()
    node.node = 1
    var paint = ExactScenePaint()
    paint.top_left_x = 15
    paint.top_left_y = 15
    paint.bottom_right_x = 15
    paint.bottom_right_y = 15
    scene.paints[1] = paint
    var clip = ExactSceneClipRect()
    for width in [200, 90] {
      node.width = Float(width)
      node.height = 80
      scene.nodes[1] = node
      clip.width = node.width
      clip.height = node.height
      scene.clips[1] = clip
      let old = view.bounds
      host.style(1)
      let expected = CGRect(origin: old.origin, size: node.frame.size)
      guard let mask = view.layer.mask as? CAShapeLayer, let path = mask.path,
        mask.frame == expected, view.bounds == old,
        !path.contains(CGPoint(x: 1, y: 1)),
        !path.contains(CGPoint(x: expected.width - 1, y: 79)),
        path.contains(CGPoint(x: 20, y: 20))
      else {
        fputs("native clip missed published bounds", stderr)
        exit(2)
      }
      view.bounds = CGRect(x: 3, y: 4, width: width, height: 80)
    }
    scene.clips[1] = nil
    host.style(1)
    precondition(view.layer.mask == nil)
  }
}
"#,
        ]
        .concat(),
    )
    .unwrap();
    compile_swift(&[&style, &harness], &bin, true);
    let run = Command::new(&bin).output().unwrap();
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    let source = fs::read_to_string(style).unwrap();
    let seeded = source.replacen(" || isNativeViewHook(self, view)", "", 1);
    assert_ne!(source, seeded);
    let path = temp.path().join("Stale.swift");
    fs::write(&path, seeded).unwrap();
    compile_swift(&[&path, &harness], &bin, true);
    let run = Command::new(&bin).output().unwrap();
    assert_eq!(run.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&run.stderr).contains("native clip missed published bounds"));
}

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
