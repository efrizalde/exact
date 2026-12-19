#![cfg(target_os = "macos")]

//! Automated iOS Simulator regression tests for Wave 1 Apple host fixes (`LLP 1241`):
//! compiles the real production Swift files (`Style.swift`, `App.swift`, `Dialogs.swift`,
//! `Applier.swift`, `ModalPresent.swift`) for `iphonesimulator` and executes them on a real
//! iOS Simulator via `xcrun simctl spawn` to verify:
//! 1. `Style.swift` `sceneHit` respects `layer.zPosition` ordering (descending `zPosition`,
//!    reverse subview tie-breaking, zero-allocation fast path).
//! 2. `App.swift` `ScreenController.fitViewport` applies keyboard avoidance even when
//!    `viewport-fit="cover"` is true while keeping full-bleed geometry when keyboard is closed.
//! 3. `Dialogs.swift` updates open `UIAlertAction.isEnabled` in place when only `disabled`
//!    changes, still refuses structural action-list edits, and retries `DialogHost.show()` when
//!    the presenting controller is mid-transition.
//! 4. `Applier.swift` `SessionView.dispose()` clears held delegates/caches/collections cleanly.

#[path = "navigation/applier_helpers.rs"]
mod applier_helpers;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn repo_root() -> PathBuf {
    let tool = Path::new(env!("CARGO_MANIFEST_DIR"));
    tool.ancestors().nth(2).unwrap().to_owned()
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

const STYLE_HARNESS_SWIFT: &str = r#"
import Foundation
import UIKit

typealias SceneScrollBase = UIScrollView
typealias SceneControlBase = UIControl
extension SceneBox { func refreshScopedPaint(after _: UITraitCollection?) {} }
func isSceneScrollSurface(_ view: UIView) -> Bool { view is SceneScroll }
func hasGestureBridge(_ view: UIView) -> Bool { false }
@MainActor func hasMenuInteraction(_ view: UIView) -> Bool {
  view.interactions.contains { $0 is UIContextMenuInteraction || $0 is UIEditMenuInteraction }
}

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
  func node(_ id: UInt32) -> ExactSceneNode? { nodes[id] }
  var ranks: [UInt32: ExactScenePaintOrder] = [:]
  var parents: [UInt32: Int64] = [:]
  func row<T>(_ id: UInt32, _ table: SceneTable) -> T? {
    table == .paintorder ? ranks[id] as? T : nil
  }
  func parent(_ id: UInt32) -> Int64 { parents[id] ?? -1 }
  func children(_ id: UInt32) -> [UInt32] { parents.keys.filter { parents[$0] == Int64(id) } }
}
@MainActor func outerShadowLayers(_ host: SessionView, _ id: UInt32) -> [CALayer] {
  host.shadows[id] ?? []
}
final class SessionView: UIView {
  var snapshot: Snapshot? = Snapshot()
  var views: [UInt32: UIView] = [:]
  var shadows: [UInt32: [CALayer]] = [:]
  var layers: [UInt32: CALayer] = [:]
  var paintCache: [ObjectIdentifier: LayerPaint] = [:]
  var inkCache: [UInt64: UIColor] = [:]
  var paintOrderNodes = Set<UInt32>()
  func placement(_ id: UInt32) -> (UIView, CGRect)? { nil }
  func takePooledLayer() -> CALayer? { nil }
  func poolRemovedLayer(_ layer: CALayer) {}
  func frameLayer(_ layer: CALayer, _ rect: CGRect) { layer.frame = rect }
  func placeLayer(_ layer: CALayer, below: CALayer, in parent: CALayer) {}
  override func hitTest(_ point: CGPoint, with event: UIEvent?) -> UIView? {
    sceneHit(self, point, event)
  }
}

@main
@MainActor
struct StyleHitTestMain {
  static func check(_ cond: Bool, _ msg: String) {
    if !cond {
      fputs("FAIL: \(msg)\n", stderr)
      exit(2)
    }
  }

  static func main() {
    let host = SessionView(frame: CGRect(x: 0, y: 0, width: 200, height: 200))

    // 1. Sibling with higher layer.zPosition added EARLIER in subviews must win hitTest.
    let elevated = SceneControl(frame: CGRect(x: 20, y: 20, width: 100, height: 100))
    elevated.tag = 1
    elevated.layer.zPosition = 10

    let lower = SceneControl(frame: CGRect(x: 20, y: 20, width: 100, height: 100))
    lower.tag = 2
    lower.layer.zPosition = 0

    host.addSubview(elevated)
    host.addSubview(lower)

    let hit1 = host.hitTest(CGPoint(x: 60, y: 60), with: nil)
    check(hit1 === elevated, "higher zPosition child must win hitTest; got tag=\(hit1?.tag ?? -1)")

    // 2. Negative zPosition behind default (0) loses even when added LATER.
    let negative = SceneControl(frame: CGRect(x: 20, y: 20, width: 100, height: 100))
    negative.tag = 3
    negative.layer.zPosition = -5
    host.addSubview(negative)
    elevated.layer.zPosition = 0
    let hit2 = host.hitTest(CGPoint(x: 60, y: 60), with: nil)
    check(hit2 === lower, "zPosition 0 must beat later sibling with zPosition -5; got tag=\(hit2?.tag ?? -1)")

    // 3. Equal zPosition preserves reverse subview order (later sibling wins).
    negative.layer.zPosition = 5
    elevated.layer.zPosition = 5
    let hit3 = host.hitTest(CGPoint(x: 60, y: 60), with: nil)
    check(hit3 === negative, "equal zPosition must prefer later subview; got tag=\(hit3?.tag ?? -1)")

    // 4. All zPosition == 0 fast path preserves reverse subview order.
    elevated.layer.zPosition = 0
    lower.layer.zPosition = 0
    negative.layer.zPosition = 0
    let hit4 = host.hitTest(CGPoint(x: 60, y: 60), with: nil)
    check(hit4 === negative, "all zero zPosition must prefer later subview; got tag=\(hit4?.tag ?? -1)")

    // Two transparent wrappers have no UIView. The nested input must paint
    // with the positioned wrapper above the earlier sibling and take its tap.
    let scene = host.snapshot!
    scene.nodes[1] = ExactSceneNode(node: 1, flags: 0, frame: elevated.frame)
    scene.nodes[2] = ExactSceneNode(node: 2, flags: 0, frame: lower.frame)
    host.views = [1: elevated, 2: lower]
    scene.parents = [2: 3, 3: 4]
    scene.ranks = [1: .init(node: 1, rank: 1), 4: .init(node: 4, rank: 1)]
    host.paintOrderNodes = [1, 4]
    host.style(1)
    host.style(2)
    check(lower.layer.zPosition == 1, "positioned wrapper lost its paint rank")
    check(host.hitTest(CGPoint(x: 60, y: 60), with: nil) === lower, "nested input lost its tap")
    let backing = CALayer()
    host.layers[2] = backing
    host.applyPaintOrder(2, scene)
    check(backing.zPosition == 1, "backing layer lost its paint rank")
    host.views[3] = UIView()
    host.applyPaintOrder(2, scene)
    check(lower.layer.zPosition == 0 && backing.zPosition == 0, "rank crossed a mounted parent")
    host.views[3] = nil
    scene.ranks[2] = .init(node: 2, rank: -2)
    host.paintOrderNodes.insert(2)
    host.style(2)
    check(lower.layer.zPosition == -2, "explicit child rank changed")
    scene.ranks = [:]
    host.paintOrderNodes.removeAll()
    host.style(2)
    check(lower.layer.zPosition == 0, "removed rank survived")

    if #available(iOS 26.0, *) {
      // A positive sublayer zPosition paints through UIKit's own scroll edge.
      let scroll = SceneScroll(frame: host.bounds)
      host.addSubview(scroll)
      scroll.addSubview(lower)
      scroll.addSubview(elevated)
      host.views[5] = scroll
      host.layers[2] = backing
      scene.parents = [1: 5, 2: 3, 3: 4, 4: 5]
      check(host.applyPaintOrder(1, scene) == 0, "ordinary content changed native edge sampling")
      scene.ranks[4] = .init(node: 4, rank: 1)
      host.paintOrderNodes.insert(4)
      _ = host.preparePaintOrder(scene, changed: nil)
      let plain = host.applyPaintOrder(1, scene)
      let positioned = host.applyPaintOrder(2, scene)
      check(positioned == 0, "positioned content obscures the native scroll edge")
      check(plain < positioned && backing.zPosition == positioned, "scroll order lost a layer")
      scroll.host = host
      scroll.tag = 5
      scroll.layer.insertSublayer(backing, below: lower.layer)
      let shadows = [CALayer(), CALayer()]
      host.shadows[2] = shadows
      for shadow in shadows { scroll.layer.insertSublayer(shadow, below: backing) }
      let edge = CALayer()
      scroll.layer.insertSublayer(edge, at: 0)
      let views = scroll.subviews
      let offset = scroll.contentOffset
      scroll.lowerBarContent()
      let expected = shadows + [backing, lower.layer, elevated.layer, edge]
      check(scroll.layer.sublayers!.filter(expected.contains) == expected, "shadow or edge order changed")
      check(scroll.subviews == views && scroll.contentOffset == offset, "bar layout moved content")
      check(scroll.hitTest(CGPoint(x: 60, y: 60), with: nil) === lower, "scroll content lost its tap")
      scene.ranks[1] = .init(node: 1, rank: -2)
      host.paintOrderNodes.insert(1)
      check(host.applyPaintOrder(1, scene) < plain, "negative scroll rank moved forward")
      scene.ranks[1]?.rank = 200
      _ = host.preparePaintOrder(scene, changed: [5])
      let front = host.applyPaintOrder(1, scene)
      check(front == 0 && host.applyPaintOrder(2, scene) < front, "scroll order did not follow a new maximum")
      check(scroll.hitTest(CGPoint(x: 60, y: 60), with: nil) === elevated, "tap ignored the new maximum")
      host.views[3] = UIView()
      check(host.applyPaintOrder(2, scene) == 0, "scroll rank crossed a mounted parent")
      host.paintOrderNodes.removeAll()
      scene.ranks.removeAll()
      check(host.preparePaintOrder(scene, changed: [5]).contains(5), "unchanged siblings skipped after removal")
      check(host.applyPaintOrder(1, scene) == 0, "removed elevation shifted ordinary content")
      print("STYLE_SCROLL_EDGE_CHECKED")
    }

    // A non-pressable view hosting a UIEditMenuInteraction or UIContextMenuInteraction receives hits.
    final class MenuDelegate: NSObject, UIContextMenuInteractionDelegate {
      func contextMenuInteraction(
        _ interaction: UIContextMenuInteraction, configurationForMenuAtLocation location: CGPoint
      ) -> UIContextMenuConfiguration? { nil }
    }
    let menuHost = SceneBox(frame: CGRect(x: 130, y: 130, width: 50, height: 50))
    menuHost.host = host
    menuHost.tag = 6
    scene.nodes[6] = ExactSceneNode(node: 6, flags: 0, frame: menuHost.frame)
    host.addSubview(menuHost)
    check(
      menuHost.hitTest(CGPoint(x: 20, y: 20), with: nil) == nil,
      "plain non-pressable SceneBox must not intercept hits"
    )
    let editMenu = UIEditMenuInteraction(delegate: nil)
    menuHost.addInteraction(editMenu)
    check(
      menuHost.hitTest(CGPoint(x: 20, y: 20), with: nil) === menuHost
        && host.hitTest(CGPoint(x: 150, y: 150), with: nil) === menuHost,
      "SceneBox with UIEditMenuInteraction must receive hits"
    )
    menuHost.removeInteraction(editMenu)
    let menuDelegate = MenuDelegate()
    let contextMenu = UIContextMenuInteraction(delegate: menuDelegate)
    menuHost.addInteraction(contextMenu)
    check(
      menuHost.hitTest(CGPoint(x: 20, y: 20), with: nil) === menuHost
        && host.hitTest(CGPoint(x: 150, y: 150), with: nil) === menuHost,
      "SceneBox with UIContextMenuInteraction must receive hits"
    )
    menuHost.removeInteraction(contextMenu)
    withExtendedLifetime(menuDelegate) {}

    print("STYLE_ZPOSITION_HITTEST_PASSED")
    exit(0)
  }
}
"#;

#[test]
fn style_hittest_respects_layer_zposition_and_refuses_unsorted_seed() {
    let sdk = sim_sdk();
    let triple = sim_target();
    let style_src = fs::read_to_string(repo_root().join("apple/swift/Style.swift")).unwrap();

    let compile = |dir: &Path, src: &str, name: &str| -> PathBuf {
        let style_path = dir.join("Style.swift");
        let harness_path = dir.join("Harness.swift");
        let bin_path = dir.join(name);
        fs::write(&style_path, src).unwrap();
        fs::write(&harness_path, STYLE_HARNESS_SWIFT).unwrap();
        let out = Command::new("xcrun")
            .args([
                "swiftc",
                "-parse-as-library",
                "-sdk",
                &sdk,
                "-target",
                &triple,
                "-swift-version",
                "5",
                style_path.to_str().unwrap(),
                harness_path.to_str().unwrap(),
                "-o",
                bin_path.to_str().unwrap(),
            ])
            .output()
            .expect("compile style hitTest harness");
        assert!(
            out.status.success(),
            "swiftc failed:\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
        bin_path
    };

    let tmp = tempfile::tempdir().unwrap();
    let bin = compile(tmp.path(), &style_src, "style_hit");
    let seeded_src = style_src.replacen(
        "if subviews.count > 1 && subviews.contains(where: { $0.layer.zPosition != 0 })",
        "if false",
        1,
    );
    assert_ne!(
        seeded_src, style_src,
        "W1 seed anchor must exist in Style.swift"
    );
    let seeded_bin = compile(tmp.path(), &seeded_src, "style_hit_seeded");
    let lost = style_src.replacen("node = parent", "return 0", 1);
    assert_ne!(lost, style_src);
    let flattened = compile(tmp.path(), &lost, "style_flattened");
    let unbounded = style_src.replacen("return z - scroll.topPaintRank", "return z", 1);
    assert_ne!(unbounded, style_src);
    let over_edge = compile(tmp.path(), &unbounded, "style_over_edge");
    let no_menu = style_src.replacen(
        "!(inside && !clipped && hasMenuInteraction(view)),\n    n.flags",
        "n.flags",
        1,
    );
    assert_ne!(no_menu, style_src, "W1 menuInteractive anchor must exist");
    let no_menu_bin = compile(tmp.path(), &no_menu, "style_no_menu");

    let Some(sim) = acquire_simulator() else {
        eprintln!("no simulator runtime; verified compilation only");
        return;
    };
    let res = run_on_sim(&sim, &bin);
    let stdout = String::from_utf8_lossy(&res.stdout);
    let stderr = String::from_utf8_lossy(&res.stderr);
    assert!(
        res.status.success() && stdout.contains("STYLE_ZPOSITION_HITTEST_PASSED"),
        "style hitTest failed:\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    let expect_failure = |bin: &Path, message: &str| {
        let failure = run_on_sim(&sim, bin);
        let stderr = String::from_utf8_lossy(&failure.stderr);
        assert!(!failure.status.success(), "accepted fault: {message}");
        assert!(stderr.contains(message), "{message}: {stderr}");
    };
    if stdout.contains("STYLE_SCROLL_EDGE_CHECKED") {
        expect_failure(
            &over_edge,
            "positioned content obscures the native scroll edge",
        );
    }
    expect_failure(&flattened, "positioned wrapper lost its paint rank");
    expect_failure(&seeded_bin, "higher zPosition child must win hitTest");
    expect_failure(
        &no_menu_bin,
        "SceneBox with UIEditMenuInteraction must receive hits",
    );
}

const VIEWPORT_KB_HARNESS_SWIFT: &str = r#"
import Foundation
import UIKit

typealias LaunchAppDelegate = UIResponder
typealias LaunchScreen = UIViewController
func prepareAppTransport(_ screen: ScreenController) {}
func installAppTransport(_ screen: ScreenController, _ view: SessionView) {}
func observeLaunchForeground(_ screen: ScreenController) {}

final class FakeKeyboardGuide: UIKeyboardLayoutGuide {
  var overrideFrame: CGRect = .zero
  override var layoutFrame: CGRect { overrideFrame }
}

final class FakeSafeAreaGuide: UILayoutGuide {
  var overrideFrame: CGRect = .zero
  override var layoutFrame: CGRect { overrideFrame }
}

final class FakeRootView: UIView {
  let fakeKeyboard = FakeKeyboardGuide()
  let fakeSafeArea = FakeSafeAreaGuide()
  var overrideSafeAreaInsets = UIEdgeInsets(top: 59, left: 0, bottom: 34, right: 0)
  override var safeAreaInsets: UIEdgeInsets { overrideSafeAreaInsets }
  override var safeAreaLayoutGuide: UILayoutGuide {
    fakeSafeArea.overrideFrame = bounds.inset(by: overrideSafeAreaInsets)
    return fakeSafeArea
  }
  override var keyboardLayoutGuide: UIKeyboardLayoutGuide { fakeKeyboard }
}

final class SessionView: UIView {
  let identity: UInt64
  var viewportCover = true
  var rotatingFrom: CGSize?
  var lastResize: CGRect = .zero
  init(
    frame: CGRect, identity: UInt64, openAtCreation: Bool = true,
    exactApp: UnsafeMutableRawPointer? = nil, isPrimary: Bool = true, rooted: Bool = false
  ) {
    self.identity = identity
    super.init(frame: frame)
  }
  required init?(coder: NSCoder) { fatalError("unused") }
  func resize(_ frame: CGRect) -> Bool {
    lastResize = frame
    self.frame = frame
    return true
  }
  func open(_ location: String, launching: Bool = false) {}
  func dispose() {}
  func exportWindowRestorationActivity() -> NSUserActivity? { nil }
  func restoreWindowActivity(_ activity: NSUserActivity) -> Bool { false }
  func syncWindowAuthFence() {}
  func isWindowAtURL(_ url: String) -> Bool { false }
}

@main
@MainActor
struct ViewportKeyboardMain {
  static func check(_ cond: Bool, _ msg: String) {
    if !cond {
      fputs("FAIL: \(msg)\n", stderr)
      exit(2)
    }
  }

  static func main() {
    let controller = ScreenController()
    let root = FakeRootView(frame: CGRect(x: 0, y: 0, width: 390, height: 844))
    controller.view = root
    let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 390, height: 844))
    window.rootViewController = controller
    window.isHidden = false
    window.layoutIfNeeded()

    let session = SessionView(frame: root.bounds, identity: 1)
    controller.sessions = [session]
    root.addSubview(session)

    // 1. Keyboard closed with realistic iOS 15+ home-indicator safe area (kb rests at bottom 34pt):
    //    cover=true MUST remain full-bleed (0,0,390,844) and NOT clip the bottom 34pt.
    root.fakeKeyboard.overrideFrame = CGRect(x: 0, y: 810, width: 390, height: 34)
    controller.fitViewport(session, cover: true)
    check(
      session.lastResize == CGRect(x: 0, y: 0, width: 390, height: 844),
      "cover=true with keyboard closed (resting on 34pt bottom safe area) must stay full-bleed; got \(session.lastResize)"
    )

    // 2. Keyboard open (height=336, minY=508): cover=true MUST shrink bottom edge to kb.minY
    //    while preserving top=0 (full-bleed top edge!).
    root.fakeKeyboard.overrideFrame = CGRect(x: 0, y: 508, width: 390, height: 336)
    controller.fitViewport(session, cover: true)
    check(
      session.lastResize == CGRect(x: 0, y: 0, width: 390, height: 508),
      "cover=true with keyboard open must adjust height to kb.minY (508); got \(session.lastResize)"
    )

    // 3. Keyboard closes again back onto the 34pt bottom safe area: cover=true restores full-bleed 844.
    root.fakeKeyboard.overrideFrame = CGRect(x: 0, y: 810, width: 390, height: 34)
    controller.fitViewport(session, cover: true)
    check(
      session.lastResize == CGRect(x: 0, y: 0, width: 390, height: 844),
      "cover=true after keyboard dismiss must restore full-bleed (844); got \(session.lastResize)"
    )

    // 4. cover=false with keyboard closed keeps safe-area layoutFrame (59..810, height 751).
    controller.fitViewport(session, cover: false)
    let safe = root.safeAreaLayoutGuide.layoutFrame
    check(
      session.lastResize == safe,
      "cover=false with keyboard closed must match safe area \(safe); got \(session.lastResize)"
    )

    // 5. cover=false with keyboard open adjusts safe-area layoutFrame bottom to kb.minY.
    root.fakeKeyboard.overrideFrame = CGRect(x: 0, y: 508, width: 390, height: 336)
    controller.fitViewport(session, cover: false)
    check(
      session.lastResize == CGRect(x: safe.minX, y: safe.minY, width: safe.width, height: 508 - safe.minY),
      "cover=false with keyboard open must adjust safe area height; got \(session.lastResize)"
    )

    // 6. Hardware keyboard shortcut bar (height=78 > 34pt safe area) shrinks cover=true cleanly.
    root.fakeKeyboard.overrideFrame = CGRect(x: 0, y: 766, width: 390, height: 78)
    controller.fitViewport(session, cover: true)
    check(
      session.lastResize == CGRect(x: 0, y: 0, width: 390, height: 766),
      "cover=true with shortcut bar above safe area must adjust height to 766; got \(session.lastResize)"
    )

    // 7. Non-notched device (safeAreaInsets.bottom == 0): closed height=0 stays full-bleed,
    //    open height=260 adjusts height to 584, non-finite frame stays full-bleed.
    root.overrideSafeAreaInsets = UIEdgeInsets(top: 20, left: 0, bottom: 0, right: 0)
    root.fakeKeyboard.overrideFrame = CGRect(x: 0, y: 844, width: 390, height: 0)
    controller.fitViewport(session, cover: true)
    check(
      session.lastResize == CGRect(x: 0, y: 0, width: 390, height: 844),
      "safeBottom==0 closed keyboard must stay full-bleed; got \(session.lastResize)"
    )
    root.fakeKeyboard.overrideFrame = CGRect(x: 0, y: 584, width: 390, height: 260)
    controller.fitViewport(session, cover: true)
    check(
      session.lastResize == CGRect(x: 0, y: 0, width: 390, height: 584),
      "safeBottom==0 open keyboard must adjust height to 584; got \(session.lastResize)"
    )
    root.fakeKeyboard.overrideFrame = CGRect(x: 0, y: CGFloat.nan, width: 390, height: CGFloat.nan)
    controller.fitViewport(session, cover: true)
    check(
      session.lastResize == CGRect(x: 0, y: 0, width: 390, height: 844),
      "non-finite keyboard frame must leave cover=true full-bleed; got \(session.lastResize)"
    )

    // 8. Non-routed safe-area inset change (e.g. Dynamic Island / home indicator settling after
    //    initial layout) triggers `viewSafeAreaInsetsDidChange()` -> re-layout to updated safe area.
    session.viewportCover = false
    root.overrideSafeAreaInsets = UIEdgeInsets(top: 62, left: 0, bottom: 34, right: 0)
    root.fakeKeyboard.overrideFrame = CGRect(x: 0, y: 810, width: 390, height: 34)
    controller.viewSafeAreaInsetsDidChange()
    controller.view.layoutIfNeeded()
    let settled = CGRect(x: 0, y: 62, width: 390, height: 748)
    check(
      session.lastResize == settled,
      "viewSafeAreaInsetsDidChange must re-fit non-routed cover=false SessionView to \(settled); got \(session.lastResize)"
    )

    // During rotation iOS can move the resting portrait guide to the new bottom
    // before updating its width or height. There is no editing notification.
    root.bounds = CGRect(x: 0, y: 0, width: 844, height: 390)
    root.overrideSafeAreaInsets = UIEdgeInsets(top: 0, left: 47, bottom: 20, right: 47)
    func landscape(_ rect: CGRect, _ height: CGFloat, _ reason: String) {
      root.fakeKeyboard.overrideFrame = rect
      controller.fitViewport(session, cover: true)
      check(session.lastResize.height == height, "\(reason), got \(session.lastResize)")
    }
    landscape(CGRect(x: 0, y: 356, width: 390, height: 34), 390, "stale portrait guide")
    landscape(CGRect(x: 390, y: 178, width: 454, height: 212), 390, "right floating guide")
    landscape(CGRect(x: 0, y: 60, width: 844, height: 210), 390, "undocked guide")
    landscape(CGRect(x: 47, y: 166, width: 750, height: 224), 166, "docked across safe width")
    landscape(CGRect(x: 0, y: 346, width: 844, height: 44), 346, "landscape shortcut bar")

    _ = window
    print("APP_VIEWPORT_COVER_KEYBOARD_PASSED")
    exit(0)
  }
}
"#;

#[test]
fn viewport_cover_applies_keyboard_avoidance_and_refuses_bypass_seed() {
    let sdk = sim_sdk();
    let triple = sim_target();
    let app_src = include_str!("../../swift/App.swift").replacen("@main\n", "", 1);
    let (rotation, _) = include_str!("../../swift/Viewport.swift")
        .split_once("#if SCROLL && VIEWPORT")
        .unwrap();

    let harness = format!("{rotation}\n{VIEWPORT_KB_HARNESS_SWIFT}");
    let compile = |dir: &Path, src: &str, name: &str| -> PathBuf {
        let app_path = dir.join("App.swift");
        let harness_path = dir.join("Harness.swift");
        let bin_path = dir.join(name);
        fs::write(&app_path, src).unwrap();
        fs::write(&harness_path, &harness).unwrap();
        let out = Command::new("xcrun")
            .args([
                "swiftc",
                "-parse-as-library",
                "-sdk",
                &sdk,
                "-target",
                &triple,
                "-swift-version",
                "5",
                "-D",
                "VIEWPORT",
                "-D",
                "REFERENCE",
                app_path.to_str().unwrap(),
                harness_path.to_str().unwrap(),
                "-o",
                bin_path.to_str().unwrap(),
            ])
            .output()
            .expect("compile viewport keyboard harness");
        assert!(
            out.status.success(),
            "swiftc failed:\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
        bin_path
    };

    let tmp = tempfile::tempdir().unwrap();
    let bin = compile(tmp.path(), &app_src, "viewport_kb");
    let seeded_src = app_src.replacen(
        "let area = keepsViewportHeight(session) ? raw : keyboardAdjustedArea(raw)",
        "let area = cover ? raw : keyboardAdjustedArea(raw)",
        1,
    );
    assert_ne!(
        seeded_src, app_src,
        "W1 seed anchor must exist in App.swift"
    );
    let seeded_bin = compile(tmp.path(), &seeded_src, "viewport_kb_seeded");
    let safe_area_seed_src = app_src.replacen(
        "kb.height > safeBottom + 0.5, kb.minY < safeMaxY - 0.5",
        "kb.height > 0",
        1,
    );
    assert_ne!(
        safe_area_seed_src, app_src,
        "W1 safe-area threshold seed anchor must exist in App.swift"
    );
    let safe_area_seed_bin = compile(tmp.path(), &safe_area_seed_src, "viewport_kb_safe_seed");
    let Some(sim) = acquire_simulator() else {
        eprintln!("no simulator runtime; verified compilation only");
        return;
    };
    let res = run_on_sim(&sim, &bin);
    let stdout = String::from_utf8_lossy(&res.stdout);
    let stderr = String::from_utf8_lossy(&res.stderr);
    assert!(
        res.status.success() && stdout.contains("APP_VIEWPORT_COVER_KEYBOARD_PASSED"),
        "viewport cover keyboard failed:\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    let seeded_res = run_on_sim(&sim, &seeded_bin);
    assert!(
        !seeded_res.status.success(),
        "W1 seeded App.swift bypassing keyboard adjustment for cover=true MUST fail"
    );
    assert!(
        String::from_utf8_lossy(&seeded_res.stderr)
            .contains("cover=true with keyboard open must adjust height"),
        "unexpected seeded stderr: {}",
        String::from_utf8_lossy(&seeded_res.stderr)
    );
    let safe_seed_res = run_on_sim(&sim, &safe_area_seed_bin);
    assert!(
        !safe_seed_res.status.success(),
        "W1 seeded App.swift clipping closed safe-area keyboardLayoutGuide MUST fail"
    );
    assert!(
        String::from_utf8_lossy(&safe_seed_res.stderr).contains("resting on 34pt bottom safe area"),
        "unexpected safe-area seeded stderr: {}",
        String::from_utf8_lossy(&safe_seed_res.stderr)
    );
}

const DIALOGS_HARNESS_SWIFT: &str = include_str!("DialogsHarness.swift");

#[test]
fn dialogs_update_disabled_in_place_and_retry_show_mid_transition() {
    let sdk = sim_sdk();
    let triple = sim_target();
    let applier_src = fs::read_to_string(repo_root().join("apple/swift/Applier.swift")).unwrap();
    let anim_helpers = applier_helpers::extract_applier_animation_helpers(&applier_src);
    let dialogs_src = fs::read_to_string(repo_root().join("apple/swift/Dialogs.swift")).unwrap();

    let compile = |dir: &Path, src: &str, name: &str| -> PathBuf {
        let anim_path = dir.join("AnimHelpers.swift");
        let dialogs_path = dir.join("Dialogs.swift");
        let harness_path = dir.join("Harness.swift");
        let bin_path = dir.join(name);
        fs::write(&anim_path, &anim_helpers).unwrap();
        fs::write(&dialogs_path, src).unwrap();
        fs::write(&harness_path, DIALOGS_HARNESS_SWIFT).unwrap();
        let out = Command::new("xcrun")
            .args([
                "swiftc",
                "-parse-as-library",
                "-sdk",
                &sdk,
                "-target",
                &triple,
                "-swift-version",
                "5",
                "-D",
                "ALERTS",
                anim_path.to_str().unwrap(),
                dialogs_path.to_str().unwrap(),
                harness_path.to_str().unwrap(),
                "-o",
                bin_path.to_str().unwrap(),
            ])
            .output()
            .expect("compile dialogs harness");
        assert!(
            out.status.success(),
            "swiftc failed:\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
        bin_path
    };

    let tmp = tempfile::tempdir().unwrap();
    let bin = compile(tmp.path(), &dialogs_src, "dialogs_fix");
    // W1 seed 1: hashing disabled bit back into shape must fail on dynamic disabled toggle.
    let seeded_disabled = dialogs_src.replacen(
        "let structuralFlags = (s.node($0.node)?.flags ?? 0) & ~SceneFlag.disabled",
        "let structuralFlags = s.node($0.node)?.flags ?? 0",
        1,
    );
    assert_ne!(
        seeded_disabled, dialogs_src,
        "W1 disabled seed anchor must exist in Dialogs.swift"
    );
    let seeded_disabled_bin = compile(tmp.path(), &seeded_disabled, "dialogs_seeded_disabled");
    // W1 seed 2: removing ownerReady retry guard must fail mid-transition presentation check.
    let seeded_retry = dialogs_src.replacen(
        "let ownerReady =\n      owner.viewIfLoaded?.window != nil && !owner.isBeingPresented && !owner.isBeingDismissed\n      && owner.presentedViewController == nil",
        "let ownerReady = true",
        1,
    );
    assert_ne!(
        seeded_retry, dialogs_src,
        "W1 retry seed anchor must exist in Dialogs.swift"
    );
    let seeded_retry_bin = compile(tmp.path(), &seeded_retry, "dialogs_seeded_retry");

    let Some(sim) = acquire_simulator() else {
        eprintln!("no simulator runtime; verified compilation only");
        return;
    };
    let res = run_on_sim(&sim, &bin);
    let stdout = String::from_utf8_lossy(&res.stdout);
    let stderr = String::from_utf8_lossy(&res.stderr);
    assert!(
        res.status.success() && stdout.contains("DIALOGS_DYNAMIC_DISABLED_AND_RETRY_PASSED"),
        "dialogs test failed:\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    let res_dis = run_on_sim(&sim, &seeded_disabled_bin);
    assert!(
        !res_dis.status.success(),
        "W1 seeded Dialogs.swift hashing disabled flag MUST fail"
    );
    assert!(
        String::from_utf8_lossy(&res_dis.stderr)
            .contains("toggling disabled on open alert MUST NOT refuse"),
        "unexpected disabled seed stderr: {}",
        String::from_utf8_lossy(&res_dis.stderr)
    );
    let res_retry = run_on_sim(&sim, &seeded_retry_bin);
    assert!(
        !res_retry.status.success(),
        "W1 seeded Dialogs.swift skipping ownerReady guard MUST fail"
    );
    assert!(
        String::from_utf8_lossy(&res_retry.stderr)
            .contains("should not present while owner is mid-transition"),
        "unexpected retry seed stderr: {}",
        String::from_utf8_lossy(&res_retry.stderr)
    );
}

const DISPOSE_HARNESS_SWIFT: &str = r#"
import Foundation
import UIKit

enum SceneTable: UInt32 { case dialog = 1, dialogpart = 2, invocation = 3 }
enum SceneKind: UInt32 { case box = 1, text = 2, button = 3, field = 4 }
enum SceneFlag { static let disabled: UInt32 = 1 << 0 }
enum SceneNativeEvent: UInt32 { case activate = 1, close = 2, requestclose = 3 }
struct ExactSceneHeader { var session: UInt64 = 1; var revision: UInt64 = 1; var generation: UInt64 = 1 }
struct ExactSceneEntry { var node: UInt32 = 0; var visit: UInt64 = 0; var outlet: UInt32 = 0 }
struct ExactSceneMetrics { var width: Float = 0; var height: Float = 0; var baseline: Float = 0 }
struct ExactSceneTarget { var revision: UInt64 = 1; var node: UInt32 = 1; var generation: UInt32 = 1 }
final class RadioGroups {
  private(set) var disposed = false
  func dispose() { disposed = true }
}
struct NativeTarget { var target: ExactSceneTarget }
struct ExactSceneNode {
  var node: UInt32 = 0; var generation: UInt32 = 1; var kind: UInt32 = 1; var flags: UInt32 = 0
  var width: Float = 0; var height: Float = 0
}
struct ExactSceneDialog { var node: UInt32 = 0; var kind: UInt32 = 0; var commanded: UInt32 = 1; var closedby: UInt32 = 1; var has_detents: UInt32 = 0; var grabber: UInt32 = 0 }
struct ExactSceneDialogPart { var node: UInt32 = 0; var owner: UInt32 = 0; var part: UInt32 = 0; var style: UInt32 = 0 }
struct ExactSceneInvocation { var target: UInt32 = 0; var command: UInt32 = 0 }
struct ExactSceneNativeDecision { var request: UInt64 = 0; var node: UInt32 = 0; var generation: UInt32 = 0; var allowed: UInt32 = 0 }
final class SceneContent: UIView { weak var host: SessionView? }
final class Snapshot {
  let raw = UnsafeMutableRawPointer.allocate(byteCount: 1, alignment: 1)
  deinit { raw.deallocate() }
  var header = ExactSceneHeader()
  var all: [UInt32] = []
  func subtree(_ roots: [UInt32]) -> [UInt32] { [] }
  func parent(_ id: UInt32) -> Int64 { -1 }
  func node(_ id: UInt32) -> ExactSceneNode? { nil }
  func name(_ id: UInt32) -> String { "" }
  func text(_ id: UInt32) -> String { "" }
  func font(_ id: UInt32) -> Float? { nil }
  func inert(_ id: UInt32) -> Bool { false }
  func nativeTarget(_ id: UInt32) -> NativeTarget? { nil }
  func row<T>(_ id: UInt32, _ table: SceneTable) -> T? { nil }
}
final class ScrollReports {
  var cancelled = false
  func cancel() { cancelled = true }
}
final class FieldComposition {}
typealias TextInputView = UITextField
extension UITextField {
  func textInputRetireDelegate() { delegate = nil }
}
func exact_session_free(_ p: UnsafeMutableRawPointer?) {}
func exact_session_error(_ p: UnsafeMutableRawPointer?, _ n: UnsafeMutablePointer<Int>?) -> UnsafePointer<UInt8>? { n?.pointee = 0; return nil }
func exact_session_resize(_ p: UnsafeMutableRawPointer?, _ w: Float, _ h: Float, _ f: Float) -> Bool { true }
func exact_session_open(_ p: UnsafeMutableRawPointer?, _ b: UnsafePointer<UInt8>?, _ n: Int) -> Bool { true }
func exact_snapshot_side_text(_ r: UnsafeRawPointer?, _ t: UInt32, _ k: UInt64, _ n: UnsafeMutablePointer<Int>?) -> UnsafePointer<UInt8>? { n?.pointee = 0; return nil }
func exact_session_native_decision(_ s: UnsafeMutableRawPointer?, _ o: UnsafeMutablePointer<ExactSceneNativeDecision>?) -> Bool { false }
func stringBytes(_ read: (UnsafeMutablePointer<Int>) -> UnsafePointer<UInt8>?) -> String { "" }
func createAppSession(_ b: UnsafePointer<UInt8>?, _ n: Int, _ id: UInt64, _ w: Float, _ h: Float, _ f: Float, _ open: Bool) -> UnsafeMutableRawPointer? { nil }
func createSessionInApp(_ a: UnsafeMutableRawPointer?, _ id: UInt64, _ p: Bool, _ r: Bool, _ w: Float, _ h: Float, _ f: Float, _ open: Bool) -> UnsafeMutableRawPointer? { nil }
func installAppInputs(_ p: UnsafeMutableRawPointer?) -> Bool { true }
func openAppSession(_ v: SessionView, _ s: UnsafeMutableRawPointer, _ location: String, launching: Bool) -> Bool { true }
func pumpAppTransport(_ v: SessionView) {}
func defersAppSession(_ t: SessionView.Type) -> Bool { true }

extension SessionView: UINavigationControllerDelegate, UITextFieldDelegate {
  var viewportOutlet: UInt32? { nil }
  func fieldCompletionAcknowledged(_ accepted: Bool) {}
  func take() {}
  func presentDocumentTitle() {}
  func publishWindowActivity() {}
  func presentWaitingModals() {}
  func headingFont(_ id: UInt32) -> UIFont? { nil }
  func styledFont(_ id: UInt32, _ font: UIFont) -> UIFont { font }
  func controlFace(_ id: UInt32) {}
  func refreshAppearance() {}
  func refreshImages() {}
  func layoutEntries(containersOnly: Bool = false) {}
  func rootAccessibility(_ content: () -> [Any]) -> [Any] { content() }
  func baseAccessibility(_ root: UInt32?, forAutomation: Bool) -> [Any] { [] }
  func runTier2BenchIfNeeded(_ raw: UnsafeMutableRawPointer) {}
  func detachAllGestureBridges() {}
  func disposeSplitHost() {}
  func retireField(_ id: UInt32, _ field: UITextField) {}
  func installField(_ field: UITextField, inPrompt: Bool = false) {}
  func fieldFace(_ id: UInt32) {}
  func updateHover(_ view: UIView, _ node: ExactSceneNode) {}
  func updateTestIdentifier(_ id: UInt32) {}
  func attachStack(_ nav: UINavigationController, to target: UIView, owner: UIViewController? = nil) {}
  @discardableResult func nativeInput(_ t: NativeTarget, _ k: SceneNativeEvent, request: UInt64 = 0, value: String = "", reportError: Bool = true) -> Bool { true }
}
func bindLinkDestination(_: SessionView, _: UIView) {}
extension DialogHost {
  func allowsRetiredAlertHandler() -> Bool { false }
  func auditDialogDetached(_ host: SessionView) {}
  func auditDialogInnerCover(_ content: SceneContent) {}
  func auditDialogFocus(_ phase: String, _ labels: [String]) {}
}

@main
@MainActor
struct DisposeMain {
  static func check(_ cond: Bool, _ msg: String) {
    if !cond {
      fputs("FAIL: \(msg)\n", stderr)
      exit(2)
    }
  }

  static func main() {
    let view = SessionView(frame: CGRect(x: 0, y: 0, width: 300, height: 300), identity: 1)
    let nav = UINavigationController()
    nav.delegate = view
    let field = UITextField()
    field.delegate = view
    let delegateObj = NSObject()
    view.views[1] = field
    view.fieldValues[2] = "orphan"
    view.dirtyFields[2] = "orphan"
    view.composingFields[2] = FieldComposition()
    view.entryByNode[1] = ExactSceneEntry(node: 1, visit: 1, outlet: 1)
    view.orderIndex = [ObjectIdentifier(view): [ObjectIdentifier(field): 0]]
    view.orderKeeps = [ObjectIdentifier(view): [ObjectIdentifier(field)]]
    view.recyclePool = NSObject()
    view.navigation[1] = nav
    view.routeDetents[1] = [.medium()]
    view.windowHost = delegateObj
    view.dialogues.controllers[9] = UIViewController()
    view.dialogues.handlers[9] = { _ in }
    view.dialogues.actionShapes[9] = ["a"]

    view.dispose()

    check(view.radioGroups.disposed, "dispose must release radio groups")
    check(nav.delegate == nil, "dispose must clear nav.delegate")
    check(field.delegate == nil, "dispose must clear field.delegate")
    check(view.windowHost == nil, "dispose must clear windowHost")
    check(view.entryByNode.isEmpty, "dispose must clear entryByNode")
    check(view.orderIndex == nil && view.orderKeeps.isEmpty, "dispose must clear orderIndex/orderKeeps")
    check(view.recyclePool == nil, "dispose must release the view and layer pool")
    check(view.routeDetents.isEmpty, "dispose must clear routeDetents")
    check(view.fieldValues.isEmpty && view.dirtyFields.isEmpty && view.composingFields.isEmpty, "dispose must clear orphaned field maps")
    check(view.dialogues.controllers.isEmpty && view.dialogues.handlers.isEmpty && view.dialogues.actionShapes.isEmpty, "dispose must dispose DialogHost collections")

    print("SESSION_VIEW_DISPOSE_PASSED")
    exit(0)
  }
}
"#;

#[test]
fn session_view_dispose_clears_held_state_and_refuses_leak_seed() {
    let sdk = sim_sdk();
    let triple = sim_target();
    let applier_src = fs::read_to_string(repo_root().join("apple/swift/Applier.swift")).unwrap();
    let dialogs_src = fs::read_to_string(repo_root().join("apple/swift/Dialogs.swift")).unwrap();
    let modal_src = fs::read_to_string(repo_root().join("apple/swift/ModalPresent.swift")).unwrap();

    let compile = |dir: &Path, src: &str, name: &str| -> PathBuf {
        let applier_path = dir.join("Applier.swift");
        let dialogs_path = dir.join("Dialogs.swift");
        let modal_path = dir.join("ModalPresent.swift");
        let harness_path = dir.join("Harness.swift");
        let bin_path = dir.join(name);
        fs::write(&applier_path, src).unwrap();
        fs::write(&dialogs_path, &dialogs_src).unwrap();
        fs::write(&modal_path, &modal_src).unwrap();
        fs::write(&harness_path, DISPOSE_HARNESS_SWIFT).unwrap();
        let out = Command::new("xcrun")
            .args([
                "swiftc",
                "-parse-as-library",
                "-sdk",
                &sdk,
                "-target",
                &triple,
                "-swift-version",
                "5",
                "-D",
                "ALERTS",
                "-D",
                "NAVIGATION",
                "-D",
                "FIELD",
                "-D",
                "REPORTS",
                applier_path.to_str().unwrap(),
                dialogs_path.to_str().unwrap(),
                modal_path.to_str().unwrap(),
                harness_path.to_str().unwrap(),
                "-o",
                bin_path.to_str().unwrap(),
            ])
            .output()
            .expect("compile dispose harness");
        assert!(
            out.status.success(),
            "swiftc failed:\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
        bin_path
    };

    let tmp = tempfile::tempdir().unwrap();
    let bin = compile(tmp.path(), &applier_src, "dispose_fix");
    let seeded_src = applier_src.replacen("dialogues.dispose()", "dialogues.resetRequests()", 1);
    assert_ne!(
        seeded_src, applier_src,
        "W1 dispose seed anchor must exist in Applier.swift"
    );
    let seeded_bin = compile(tmp.path(), &seeded_src, "dispose_seeded");

    let Some(sim) = acquire_simulator() else {
        eprintln!("no simulator runtime; verified compilation only");
        return;
    };
    let res = run_on_sim(&sim, &bin);
    let stdout = String::from_utf8_lossy(&res.stdout);
    let stderr = String::from_utf8_lossy(&res.stderr);
    assert!(
        res.status.success() && stdout.contains("SESSION_VIEW_DISPOSE_PASSED"),
        "dispose test failed:\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    let seeded_res = run_on_sim(&sim, &seeded_bin);
    assert!(
        !seeded_res.status.success(),
        "W1 seeded Applier.swift skipping dialogues.dispose() MUST fail"
    );
    assert!(
        String::from_utf8_lossy(&seeded_res.stderr)
            .contains("dispose must dispose DialogHost collections"),
        "unexpected dispose seed stderr: {}",
        String::from_utf8_lossy(&seeded_res.stderr)
    );
}

const TAB_BAR_ACCENT_HARNESS_SWIFT: &str = r##"
import UIKit

@main
@MainActor
struct TabBarAccentMain {
  static func check(_ cond: Bool, _ msg: String) {
    if !cond {
      fputs("FAIL: \(msg)\n", stderr)
      exit(2)
    }
  }

  static func rgbaComponents(_ color: UIColor?, dark: Bool) -> (CGFloat, CGFloat, CGFloat, CGFloat) {
    guard let color else { return (-1, -1, -1, -1) }
    let traits = UITraitCollection(userInterfaceStyle: dark ? .dark : .light)
    let resolved = color.resolvedColor(with: traits)
    var r: CGFloat = 0, g: CGFloat = 0, b: CGFloat = 0, a: CGFloat = 0
    resolved.getRed(&r, green: &g, blue: &b, alpha: &a)
    return (r, g, b, a)
  }

  static func main() {
    let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 390, height: 844))
    let session = SessionView(frame: window.bounds)
    window.addSubview(session)
    window.isHidden = false

    let snap = Snapshot()
    // Root main (node 1) -> [outlet (node 10), tablist (node 2) -> tabs (nodes 3, 4)]
    snap.all = [1, 10, 2, 3, 4]
    snap.parents = [1: -1, 10: 1, 2: 1, 3: 2, 4: 2]
    snap.kids = [1: [10, 2], 2: [3, 4]]
    snap.tabBarRow = ExactSceneTabBar(node: 2, outlet: 10, selected_index: 0, hidden: 0, accessory: 0)
    snap.itemRows[3] = ExactSceneTabBarItem(node: 3, bar: 2, ordinal: 0, flags: 1)
    snap.itemRows[4] = ExactSceneTabBarItem(node: 4, bar: 2, ordinal: 1, flags: 0)
    snap.sideTexts.texts[3] = "4:Home10:house.fill0:"
    snap.sideTexts.texts[4] = "8:Settings4:gear0:"
    // Root main declares accent-color="#ffffff" and color-scheme="dark".
    snap.scopeRows[1] = ExactSceneColourScope(
      node: 1, scheme: SceneScopeScheme.dark.rawValue, accent: SceneScopeAccent.rgba.rawValue,
      light: 0xFFFF_FFFF, dark: 0xFFFF_FFFF)
    session.snapshot = snap

    // 1. Initial sync propagates white accent-color and dark color-scheme onto UITabBar.
    session.syncTabBarHost()
    let tabBar = session.subviews.compactMap { ($0.next as? UITabBarController)?.tabBar }.first
    check(tabBar != nil, "TabBarHost must create a visible UITabBar")
    let tbcView = tabBar?.superview
    let (r1, g1, b1, a1) = rgbaComponents(tabBar?.tintColor, dark: true)
    check(
      abs(r1 - 1) < 0.01 && abs(g1 - 1) < 0.01 && abs(b1 - 1) < 0.01 && abs(a1 - 1) < 0.01,
      "initial UITabBar.tintColor must match root accent-color #ffffff; got (\(r1),\(g1),\(b1),\(a1))"
    )
    check(
      tabBar?.overrideUserInterfaceStyle == .dark,
      "UITabBar must inherit dark color-scheme from root scope"
    )

    // 2. Switching to tab 1 keeps the authored white accent tint (never reverts to systemBlue).
    snap.tabBarRow = ExactSceneTabBar(node: 2, outlet: 10, selected_index: 1, hidden: 0, accessory: 0)
    snap.itemRows[3] = ExactSceneTabBarItem(node: 3, bar: 2, ordinal: 0, flags: 0)
    snap.itemRows[4] = ExactSceneTabBarItem(node: 4, bar: 2, ordinal: 1, flags: 1)
    session.syncTabBarHost()
    let (r2, g2, b2, a2) = rgbaComponents(tabBar?.tintColor, dark: true)
    check(
      abs(r2 - 1) < 0.01 && abs(g2 - 1) < 0.01 && abs(b2 - 1) < 0.01 && abs(a2 - 1) < 0.01,
      "UITabBar.tintColor after tab switch must remain #ffffff; got (\(r2),\(g2),\(b2),\(a2))"
    )

    // 3. Tablist-local accent-color (light-dark green/red) + light color-scheme overrides only
    //    UITabBar and does NOT bleed into tbc.view (which hosts adopted route content).
    snap.scopeRows[2] = ExactSceneColourScope(
      node: 2, scheme: SceneScopeScheme.light.rawValue, accent: SceneScopeAccent.rgba.rawValue,
      light: 0x00FF_00FF, dark: 0xFF00_00FF)
    session.syncTabBarHost()
    let (r3, g3, b3, _) = rgbaComponents(tabBar?.tintColor, dark: true)
    check(
      r3 < 0.01 && abs(g3 - 1) < 0.01 && b3 < 0.01,
      "tablist-local light-dark accent with light scheme must resolve green on tabBar; got (\(r3),\(g3),\(b3))"
    )
    check(
      tabBar?.overrideUserInterfaceStyle == .light,
      "tablist-local light scheme must apply to UITabBar"
    )
    let (or3, og3, ob3, _) = rgbaComponents(tbcView?.tintColor, dark: true)
    check(
      abs(or3 - 1) < 0.01 && abs(og3 - 1) < 0.01 && abs(ob3 - 1) < 0.01,
      "tablist-local accent must NOT leak into tbc.view (outlet stays #ffffff); got (\(or3),\(og3),\(ob3))"
    )

    // 4. accent-color="auto" resolves window.tintColor.
    window.tintColor = UIColor(red: 0, green: 0, blue: 1, alpha: 1)
    snap.scopeRows[2] = ExactSceneColourScope(
      node: 2, scheme: SceneScopeScheme.inherit.rawValue, accent: SceneScopeAccent.auto.rawValue,
      light: 0, dark: 0)
    session.syncTabBarHost()
    let (ra, ga, ba, _) = rgbaComponents(tabBar?.tintColor, dark: false)
    check(
      ra < 0.01 && ga < 0.01 && abs(ba - 1) < 0.01,
      "accent-color=\"auto\" must resolve window.tintColor; got (\(ra),\(ga),\(ba))"
    )

    // 5. Clearing all ColourScope rows resets overrideUserInterfaceStyle and drops authored tint.
    window.tintColor = nil
    snap.scopeRows.removeAll()
    session.syncTabBarHost()
    check(
      tabBar?.overrideUserInterfaceStyle == .unspecified,
      "clearing ColourScope rows must reset overrideUserInterfaceStyle to .unspecified"
    )

    session.detachTabBarHost()
    _ = window
    print("TAB_BAR_ACCENT_COLOR_PASSED")
    exit(0)
  }
}
"##;

/// Compile `src` as `TabBarHost.swift` with the shared stubs and `harness` for the Simulator.
fn compile_tab_bar_host(
    dir: &Path,
    src: &str,
    harness: &str,
    name: &str,
    defines: &[&str],
) -> PathBuf {
    let tab_path = dir.join(format!("{name}-TabBarHost.swift"));
    let harness_path = dir.join(format!("{name}-Harness.swift"));
    let stubs = repo_root().join("apple/tool/tests/navigation/TabBarHostStubs.swift");
    let bin_path = dir.join(name);
    fs::write(&tab_path, src).unwrap();
    fs::write(&harness_path, harness).unwrap();
    let (sdk, triple) = (sim_sdk(), sim_target());
    let mut args = vec![
        "swiftc",
        "-parse-as-library",
        "-sdk",
        &sdk,
        "-target",
        &triple,
        "-swift-version",
        "5",
    ];
    for define in defines {
        args.extend(["-D", define]);
    }
    args.extend([
        tab_path.to_str().unwrap(),
        stubs.to_str().unwrap(),
        harness_path.to_str().unwrap(),
        "-o",
        bin_path.to_str().unwrap(),
    ]);
    let out = Command::new("xcrun")
        .args(&args)
        .output()
        .expect("compile a TabBarHost harness");
    assert!(
        out.status.success(),
        "swiftc {name} {defines:?} failed:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    bin_path
}

#[test]
fn tab_bar_host_propagates_accent_color_and_refuses_seed() {
    let tab_src = fs::read_to_string(repo_root().join("apple/tabs/TabBarHost.swift")).unwrap();
    let compile = |dir: &Path, src: &str, name: &str, colour_scopes: bool| -> PathBuf {
        let defines: &[&str] = if colour_scopes {
            &["COLOUR_SCOPES"]
        } else {
            &[]
        };
        compile_tab_bar_host(dir, src, TAB_BAR_ACCENT_HARNESS_SWIFT, name, defines)
    };

    let tmp = tempfile::tempdir().unwrap();
    // P9: TabBarHost must also compile cleanly without -D COLOUR_SCOPES.
    let _no_scopes_bin = compile(tmp.path(), &tab_src, "tab_bar_no_scopes", false);
    let bin = compile(tmp.path(), &tab_src, "tab_bar_accent", true);
    let seeded_src = tab_src.replacen(
        "syncTabBarScope(\n      barNode: bar.node, outletNode: bar.outlet, snapshot: snapshot, tbc: tbc, on: session)",
        "let _ = (bar.node, bar.outlet, snapshot, tbc, session)",
        1,
    );
    assert_ne!(
        seeded_src, tab_src,
        "W1 seed anchor `syncTabBarScope(...)` must exist in TabBarHost.swift"
    );
    let seeded_bin = compile(tmp.path(), &seeded_src, "tab_bar_accent_seeded", true);

    let Some(sim) = acquire_simulator() else {
        eprintln!("no simulator runtime; verified compilation only");
        return;
    };
    let res = run_on_sim(&sim, &bin);
    let stdout = String::from_utf8_lossy(&res.stdout);
    let stderr = String::from_utf8_lossy(&res.stderr);
    assert!(
        res.status.success() && stdout.contains("TAB_BAR_ACCENT_COLOR_PASSED"),
        "TabBarHost accent test failed:\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    let seeded_res = run_on_sim(&sim, &seeded_bin);
    assert!(
        !seeded_res.status.success(),
        "W1 seeded TabBarHost dropping tabBar.tintColor MUST fail"
    );
    assert!(
        String::from_utf8_lossy(&seeded_res.stderr).contains("initial UITabBar.tintColor"),
        "unexpected TabBarHost accent seed stderr: {}",
        String::from_utf8_lossy(&seeded_res.stderr)
    );
}

const TAB_SWITCH_PROBE_SWIFT: &str = include_str!("navigation/TabSwitchProbe.swift");

/// Edits to `TabBarHost.swift` that bring back a tab bar glitch, with the failure the probe gives.
const TAB_SWITCH_SEEDS: &[(&str, &str, &str, &str)] = &[
    (
        // A stack entering a route that hides the bar shows it for the iPhone Duo fix.
        "shows-hidden-bar",
        "    if entered, bar.hidden == 0, #available(iOS 18.0, *)",
        "    if entered, #available(iOS 18.0, *)",
        "entry: a hidden tab bar was shown",
    ),
    (
        // UIKit shows the selected slot while the stack is still in the previous one.
        "selects-empty-slot",
        "    let entered = adoptOutletNav(",
        "    selectTab(tbc: tbc, index: selectedTabIndex, animate: false)\n    let entered = adoptOutletNav(",
        "switch: UIKit selected a tab before its slot held the navigation controller",
    ),
    (
        "animates-selection",
        "    UIView.performWithoutAnimation(select)",
        "    select()",
        "hidden switch: unexpected tab selection animation",
    ),
    (
        "drops-duo-show",
        "      tbc.setTabBarHidden(true, animated: false)\n      tbc.setTabBarHidden(false, animated: false)\n    }\n    syncHidden",
        "    }\n    syncHidden",
        "re-entry: a stack entering a shown bar did not hide and show it",
    ),
];

#[test]
fn a_tab_switch_shows_its_stack_and_a_hidden_bar_stays_hidden() {
    let tab_src = fs::read_to_string(repo_root().join("apple/tabs/TabBarHost.swift")).unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let compile = |src: &str, name: &str| {
        compile_tab_bar_host(
            tmp.path(),
            src,
            TAB_SWITCH_PROBE_SWIFT,
            name,
            &["NAVIGATION"],
        )
    };
    let bin = compile(&tab_src, "tab_switch");
    let seeded: Vec<_> = TAB_SWITCH_SEEDS
        .iter()
        .map(|(name, old, new, failure)| {
            let src = tab_src.replacen(old, new, 1);
            assert_ne!(
                src, tab_src,
                "seed {name}: its anchor is not in TabBarHost.swift"
            );
            (name, compile(&src, &format!("tab_switch_{name}")), failure)
        })
        .collect();
    let Some(sim) = acquire_simulator() else {
        eprintln!("no simulator runtime; verified compilation only");
        return;
    };
    let res = run_on_sim(&sim, &bin);
    let stdout = String::from_utf8_lossy(&res.stdout);
    if stdout.contains("TAB_SWITCH_SKIPPED") {
        eprintln!("{stdout}");
        return;
    }
    assert!(
        res.status.success() && stdout.contains("TAB_SWITCH_PASSED"),
        "tab switch probe failed:\n{stdout}\n{}",
        String::from_utf8_lossy(&res.stderr)
    );
    for (name, bin, failure) in seeded {
        let res = run_on_sim(&sim, &bin);
        let stderr = String::from_utf8_lossy(&res.stderr);
        assert!(
            !res.status.success() && stderr.contains(failure),
            "seed {name} should fail with {failure:?}:\n{stderr}"
        );
    }
}

#[path = "navigation/tab_stacks.rs"]
mod tab_stacks;

#[test]
fn reorder_viewport_tracks_the_native_row_during_inset_changes() {
    let src = fs::read_to_string(repo_root().join("apple/swift/GestureBridge.swift")).unwrap();
    let geometry = src
        .split_once("private let gestureSessionAssocKey")
        .unwrap()
        .0;
    let probe = include_str!("gestures/ReorderViewport.swift");
    let recognizer = src
        .split_once("final class ExactReorderRecognizer:")
        .unwrap()
        .1;
    let reset = &recognizer[recognizer.find("override func reset()").unwrap()
        ..recognizer.find("  func gestureRecognizer(").unwrap()];
    let probe = probe.replace("// Recognizer reset implementation", reset);
    check_gesture_probe(geometry, &probe, "reorder geometry passed");
}

#[test]
fn pan_reports_incremental_window_points_and_one_release() {
    let src = include_str!("../../transform/TransformHost.swift");
    let start = src.find("class ScrollPolicyPan:").unwrap();
    let end = src.find("private final class PresentationPolicy").unwrap();
    let gate = src[start..end].trim_end().trim_end_matches("@MainActor");
    let layout = include_str!("../../transform/LayoutPan.swift");
    check_gesture_probe(
        &format!("@MainActor {gate}\n{layout}"),
        include_str!("gestures/Pan.swift"),
        "incremental pan passed",
    );
}

#[test]
fn outgoing_video_pauses_without_losing_its_frame() {
    let (view, _) = include_str!("../../video/VideoView.swift")
        .split_once("extension SessionView {")
        .unwrap();
    let clip = include_bytes!("../../../host/macos/tests/mail/clip.mp4");
    let probe = include_str!("VideoRetirement.swift").replace("CLIP_BYTES", &format!("{clip:?}"));
    check_simulator_probe(&format!("{view}\n{probe}"), "video retirement passed");
}

#[path = "wave1_host_fixes/scroll_position.rs"]
mod scroll_position;

fn check_gesture_probe(source: &str, probe: &str, success: &str) {
    let scroll = include_str!("../../swift/GestureScroll.swift");
    check_simulator_probe(&format!("{scroll}\n{source}\n{probe}"), success);
}

fn check_simulator_probe(source: &str, success: &str) {
    let tmp = tempfile::tempdir().unwrap();
    let harness = tmp.path().join("Probe.swift");
    let bin = tmp.path().join("probe");
    fs::write(&harness, source).unwrap();
    let out = Command::new("xcrun")
        .args([
            "swiftc",
            "-parse-as-library",
            "-sdk",
            &sim_sdk(),
            "-target",
            &sim_target(),
        ])
        .arg(&harness)
        .arg("-o")
        .arg(&bin)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let Some(sim) = acquire_simulator() else {
        eprintln!("no simulator runtime; verified compilation only");
        return;
    };
    let result = run_on_sim(&sim, &bin);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(String::from_utf8_lossy(&result.stdout).contains(success));
}

#[path = "audio/playback.rs"]
mod playback;
