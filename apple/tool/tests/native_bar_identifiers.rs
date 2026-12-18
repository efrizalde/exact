#![cfg(target_os = "macos")]

//! Native bar identifiers and search editors (LLP 1172.007 E7, LLP 1172.015 E9).

use exact_apple_tool::build::{self, Options};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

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
}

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
            let device_type = dev
                .get("deviceTypeIdentifier")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            if state == "Booted" {
                return Some(SimulatorLease {
                    udid: udid.to_owned(),
                    booted_by_us: false,
                });
            }
            if fallback_iphone.is_none()
                && (name.contains("iPhone") || device_type.contains("iPhone"))
            {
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
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    let mut ready = false;
    while std::time::Instant::now() < deadline {
        if Command::new("xcrun")
            .args(["simctl", "getenv", &udid, "HOME"])
            .output()
            .is_ok_and(|o| o.status.success())
        {
            ready = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    if !ready {
        let _ = Command::new("xcrun")
            .args(["simctl", "shutdown", &udid])
            .output();
        return None;
    }
    Some(SimulatorLease {
        udid,
        booted_by_us: true,
    })
}

fn sim_sdk_and_target() -> (String, String) {
    let sdk = Command::new("xcrun")
        .args(["--sdk", "iphonesimulator", "--show-sdk-path"])
        .output()
        .expect("xcrun iphonesimulator sdk");
    assert!(sdk.status.success(), "missing iphonesimulator SDK");
    let sdk_path = String::from_utf8(sdk.stdout).unwrap().trim().to_owned();
    let arch = if cfg!(target_arch = "aarch64") {
        "arm64"
    } else {
        "x86_64"
    };
    (sdk_path, format!("{arch}-apple-ios17.0-simulator"))
}

fn compile_swift(sources: &[&Path], defines: &[&str], out: &Path) {
    let (sdk, target) = sim_sdk_and_target();
    let mut cmd = Command::new("xcrun");
    cmd.args([
        "--sdk",
        "iphonesimulator",
        "swiftc",
        "-parse-as-library",
        "-swift-version",
        "5",
        "-sdk",
        &sdk,
        "-target",
        &target,
        "-framework",
        "UIKit",
        "-framework",
        "Foundation",
    ]);
    for def in defines {
        cmd.args(["-D", def]);
    }
    for src in sources {
        cmd.arg(src);
    }
    cmd.args(["-o", out.to_str().unwrap()]);
    let output = cmd.output().expect("swiftc");
    assert!(
        output.status.success(),
        "swiftc failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn run_on_sim(sim: &SimulatorLease, bin: &Path) -> std::process::Output {
    Command::new("xcrun")
        .args(["simctl", "spawn", &sim.udid, bin.to_str().unwrap()])
        .output()
        .expect("simctl spawn")
}

#[test]
fn search_font_survives_editor_changes_and_style_removal() {
    let root = repo_root();
    let probe = root.join("apple/tool/tests/navigation/SearchFontProbe.swift");
    let source = root.join("apple/swift/SearchFont.swift");
    let text = fs::read_to_string(&source).unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let bin = tmp.path().join("search_font");
    compile_swift(&[&source, &probe], &[], &bin);
    let Some(sim) = acquire_simulator() else {
        eprintln!("no simulator runtime, verified compilation only");
        return;
    };
    let run = run_on_sim(&sim, &bin);
    assert!(
        run.status.success()
            && String::from_utf8_lossy(&run.stdout).contains("Search fonts passed"),
        "{run:?}"
    );

    let seed = tmp.path().join("SearchFontSeed.swift");
    for (old, new, failure) in [
        ("return true\n}", "return false\n}", "native default"),
        ("guard let editor = field as? UISearchTextField else { return false }", "guard let editor = field as? UISearchTextField else { return true }", "ordinary field"),
        ("$0.weight != 0", "$0.alignment != 0", "alignment alone"),
        ("$0.family != 0", "false", "authored face"),
        ("if previous == nil {", "if true {", "restore first"),
        ("editor.font = previous.font", "editor.font = nil", "restore first"),
        ("editor.adjustsFontForContentSizeCategory = false", "", "restore current size"),
        ("editor.adjustsFontForContentSizeCategory = previous.scales", "editor.adjustsFontForContentSizeCategory = true", "restore replacement"),
        ("objc_setAssociatedObject(editor, SearchFont.key, nil, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)", "_ = previous", "live change"),
    ] {
        let changed = text.replacen(old, new, 1);
        assert_ne!(changed, text, "missing mutation for {failure}");
        fs::write(&seed, changed).unwrap();
        compile_swift(&[&seed, &probe], &[], &bin);
        let run = run_on_sim(&sim, &bin);
        assert!(!run.status.success() && String::from_utf8_lossy(&run.stdout).contains(failure), "{failure}: {run:?}");
    }
}

const HARNESS_SWIFT: &str = r#"
import Foundation
import UIKit

enum SceneTable: UInt32 {
  case chrome = 1
  case chromeitem = 2
  case covered = 3
  case tabbar = 4
  case tabbaritem = 5
}

enum SceneRole: UInt32 { case none = 0, button = 1, list, listitem, group }
enum SceneKind: UInt32 { case button, field }

struct ExactSceneEntry {
  var visit: UInt64
  var node: UInt32
  var outlet: UInt32
  var column: UInt32
}

@MainActor func barMenu(_ host: SessionView, _ id: UInt32, _ item: UIBarButtonItem) -> UIMenu? { nil }

struct ExactSceneChrome {
  var node: UInt32
  var bar: UInt32
  var mode: UInt32
  var large: UInt32
  var scroll: UInt32
  var header: UInt32
  var back: UInt32
  var title_weight: UInt32 = 0
  var subtitle: UInt32 = 0
}

struct ExactSceneChromeItem {
  var node: UInt32
  var route: UInt32
  var header: UInt32
  var ordinal: UInt32
  var flags: UInt32
}

struct ExactSceneCovered {
  var node: UInt32
  var whole: UInt32
}

struct ExactSceneTabBar {
  var node: UInt32
  var outlet: UInt32
  var accessory: UInt32
  var hidden: UInt32
  var selected_index: UInt32
  var minimize: UInt32 = 0
  var count: UInt32
}

struct ExactSceneTabBarItem {
  var node: UInt32
  var bar: UInt32
  var ordinal: UInt32
  var flags: UInt32
}

enum SceneFlag { static let disabled: UInt32 = 2 }
struct ExactSceneNode {
  var flags: UInt32 = 0
  var kind = SceneKind.button.rawValue
  var node: UInt32
  var generation: UInt32
}

typealias ExactIdentifierReceive = @convention(c) (
  UnsafeMutableRawPointer?, UInt32, UInt32, UnsafePointer<UInt8>?, Int
) -> Void

func exact_session_identifiers(
  _ session: UnsafeMutableRawPointer?,
  _ cursor: OpaquePointer?,
  _ context: UnsafeMutableRawPointer?,
  _ receive: ExactIdentifierReceive
) -> OpaquePointer? {
  receive(context, 70, 70, nil, 0)
  return cursor
}

final class TextStore {
  var texts: [UInt64: String] = [:]
  var buffer: [UInt8] = []
}

func exact_snapshot_side_text(
  _ raw: UnsafeMutableRawPointer, _ table: UInt32, _ key: UInt64,
  _ count: UnsafeMutablePointer<Int>
) -> UnsafePointer<UInt8>? {
  let store = Unmanaged<TextStore>.fromOpaque(raw).takeUnretainedValue()
  let combined = (UInt64(table) << 32) | key
  guard let s = store.texts[combined] else {
    count.pointee = 0
    return nil
  }
  store.buffer = Array(s.utf8)
  count.pointee = store.buffer.count
  return store.buffer.withUnsafeBufferPointer { $0.baseAddress }
}

func stringBytes(_ read: (UnsafeMutablePointer<Int>) -> UnsafePointer<UInt8>?) -> String {
  var count = 0
  guard let ptr = read(&count), count > 0 else { return "" }
  return String(decoding: UnsafeBufferPointer(start: ptr, count: count), as: UTF8.self)
}

final class Snapshot {
  func text(_ id: UInt32) -> String { "" }
  let store = TextStore()
  var raw: UnsafeMutableRawPointer { Unmanaged.passUnretained(store).toOpaque() }
  var chromes: [UInt32: ExactSceneChrome] = [:]
  var chromeItems: [UInt32: ExactSceneChromeItem] = [:]
  var covered: [UInt32: ExactSceneCovered] = [:]
  var tabBars: [UInt32: ExactSceneTabBar] = [:]
  var tabBarItems: [UInt32: ExactSceneTabBarItem] = [:]
  var kids: [UInt32: [UInt32]] = [:]
  var nodes: [UInt32: ExactSceneNode] = [:]
  var all: [UInt32] { Array(nodes.keys).sorted() }

  func row<T>(_ id: UInt32, _ table: SceneTable) -> T? {
    switch table {
    case .chrome: return chromes[id] as? T
    case .chromeitem: return chromeItems[id] as? T
    case .covered: return covered[id] as? T
    case .tabbar: return tabBars[id] as? T
    case .tabbaritem: return tabBarItems[id] as? T
    }
  }
  func children(_ id: UInt32) -> [UInt32] { kids[id] ?? [] }
  func node(_ id: UInt32) -> ExactSceneNode? { nodes[id] }
  func parent(_ id: UInt32) -> Int32 { -1 }
  func role(_ id: UInt32) -> SceneRole { .button }
  func acceptsTarget(_ node: UInt32, generation: UInt32) -> Bool { true }
}

@MainActor
final class SessionView: UIView {
  var snapshot: Snapshot?
  var testIdentifiers = TestIdentifiers()
  private var stack: [UInt64: UIViewController] = [:]
  var stackReads = 0
  var controllers: [UInt64: UIViewController] {
    get {
      stackReads += 1
      return stack
    }
    set { stack = newValue }
  }
  var navigation: [UInt32: UINavigationController] = [:]
  var views: [UInt32: UIView] = [:]
  var groups: [UInt32: [ExactSceneEntry]] = [:]
  var pressed: [(UInt32, UInt32)] = []
  weak var ownerVC: UIViewController?

  struct ModalState { var navigation: [UInt32: UINavigationController] = [:] }
  struct ModalGroup { let group: UInt32; let entries: [ExactSceneEntry] }
  var modals = ModalState()

  var viewportOutlet: UInt32? { 1 }
  func symbolImage(_ key: String, points: CGFloat) -> UIImage? {
    key.isEmpty ? nil : UIImage(systemName: key)
  }
  func entryGroups() -> [UInt32: [ExactSceneEntry]] {
    stackReads += 1
    return groups
  }
  func modalEntryGroups() -> [ModalGroup] { [] }
  func splitColumnNav(_ outlet: UInt32, _ col: UInt32) -> UINavigationController? { nil }
  func splitColumnCount(_ outlet: UInt32) -> Int { 1 }
  func splitColumnNavs() -> [UINavigationController] { [] }
  func splitColumnOwner(_ nav: UINavigationController) -> (outlet: UInt32, column: UInt32)? { nil }
  func layoutSplitColumns(_ outlet: UInt32) {}
  func layoutEntries() {}
  func placement(_ id: UInt32) -> (UIView, CGRect)? { (self, bounds) }
  func mount(_ id: UInt32, ordering: Bool, framing: Bool) {}
  func frameView(_ view: UIView, _ frame: CGRect) { view.frame = frame }
  func hostViewController() -> UIViewController? { ownerVC }
  func worked(_ name: String, _ id: UInt32) {}
  func allowZeroScrollSeed() -> Bool { false }
  func dispatchPress(_ node: UInt32, generation: UInt32, snapshot: Snapshot) {
    pressed.append((node, generation))
  }
}

// The identifier fixture has no painted boxes. Match the generated fallback.
@MainActor
func projectChromeBadge(_ host: SessionView, _ id: UInt32, _ item: UIBarButtonItem) {}

@MainActor
func updateTabBarTestIdentifierHook(_ view: SessionView, _ id: UInt32, _ identifier: String?) {
  view.updateTabBarTestIdentifier(id, identifier)
}

func check(_ cond: Bool, _ msg: String) {
  if !cond {
    fputs("FAIL: \(msg)\n", stderr)
    exit(2)
  }
}

@main
enum Main {
  @MainActor
  static func main() async {
    let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 390, height: 844))
    let rootVC = UIViewController()
    let session = SessionView(frame: window.bounds)
    session.ownerVC = rootVC
    rootVC.view.addSubview(session)
    window.rootViewController = rootVC
    window.makeKeyAndVisible()

    let snap = Snapshot()
    session.snapshot = snap

    if #available(iOS 17.0, *) {
      snap.nodes[70] = ExactSceneNode(node: 70, generation: 1)
      session.testIdentifiers.names[70] = (70, "page")
      session.testIdentifiers.slots[70] = 70
      func page() -> UIAccessibilityElement? {
        session.identifiedContainer(70, forAutomation: true, children: { [] })?.first
          as? UIAccessibilityElement
      }
      let first = page()
      check(first != nil && first === page(), "page must keep its element between reads")
      snap.nodes[70]?.generation = 2
      weak var second = page()
      check(second != nil && second !== first, "a new generation must replace the page element")
      session.views[70] = UIView()
      check(page() == nil && second == nil, "a mounted view must retire the page element")
      session.views[70] = nil
      weak var restored = page()
      check(restored != nil, "a viewless page must regain its element")
      session.syncTestIdentifiers(Unmanaged.passUnretained(session).toOpaque())
      check(restored == nil && page() == nil, "clearing an identifier must release its element")
      snap.nodes[70] = nil
    }

    let homeVC = UIViewController()
    let detailVC = UIViewController()
    let nav = UINavigationController(rootViewController: homeVC)
    nav.pushViewController(detailVC, animated: false)
    var backActionHits = 0
    detailVC.navigationItem.backAction = UIAction { _ in backActionHits += 1 }
    session.navigation[1] = nav
    session.controllers[100] = homeVC
    session.controllers[200] = detailVC
    session.groups[1] = [
      ExactSceneEntry(visit: 100, node: 10, outlet: 1, column: 0),
      ExactSceneEntry(visit: 200, node: 20, outlet: 1, column: 0),
    ]

    // Authored back button (node 30) and native tab bar (node 40, tabs 41 & 42).
    let backBtn = UIButton(type: .system)
    backBtn.accessibilityIdentifier = "authored-back"
    session.views[30] = backBtn
    snap.nodes[10] = ExactSceneNode(node: 10, generation: 1)
    snap.nodes[20] = ExactSceneNode(node: 20, generation: 1)
    snap.nodes[30] = ExactSceneNode(node: 30, generation: 1)
    snap.nodes[40] = ExactSceneNode(node: 40, generation: 1)
    snap.nodes[41] = ExactSceneNode(node: 41, generation: 2)
    snap.nodes[42] = ExactSceneNode(node: 42, generation: 3)
    snap.chromes[10] = ExactSceneChrome(node: 10, bar: 2, mode: 1, large: 0, scroll: 0, header: 0, back: 0)
    snap.chromes[20] = ExactSceneChrome(node: 20, bar: 0, mode: 0, large: 0, scroll: 0, header: 0, back: 30)
    snap.tabBars[40] = ExactSceneTabBar(node: 40, outlet: 1, accessory: 0, hidden: 0, selected_index: 0, count: 2)
    snap.kids[40] = [41, 42]
    snap.tabBarItems[41] = ExactSceneTabBarItem(node: 41, bar: 40, ordinal: 0, flags: 1)
    snap.tabBarItems[42] = ExactSceneTabBarItem(node: 42, bar: 40, ordinal: 1, flags: 0)
    snap.store.texts[(UInt64(SceneTable.tabbaritem.rawValue) << 32) | 41] = "8:Home tab4:book0:"
    snap.store.texts[(UInt64(SceneTable.tabbaritem.rawValue) << 32) | 42] = "9:Other tab6:layers0:"

    // 1. Apply Chrome + TabBar BEFORE syncTestIdentifiers (matching real ApplierApply -> ApplierTake order).
    session.applyNavigationChrome(changed: true, coverage: [])
    session.syncTabBarHost()
    nav.view.layoutIfNeeded()

    // 2. Deliver initial test identifiers as syncTestIdentifiers does.
    session.testIdentifiers.names[30] = (slot: 1, value: "authored-back")
    session.updateTestIdentifier(30)
    session.testIdentifiers.names[41] = (slot: 2, value: "home-tab")
    session.updateTestIdentifier(41)
    nav.view.layoutIfNeeded()

    check(
      detailVC.navigationItem.hidesBackButton,
      "bound native Back must hide the stock Back button"
    )
    check(
      !detailVC.navigationItem.leftItemsSupplementBackButton,
      "bound native Back must not supplement the stock Back button"
    )
    let initialBackItem = detailVC.navigationItem.leftBarButtonItems?.first
    check(
      initialBackItem?.accessibilityIdentifier == "authored-back",
      "native Back item must bind authored-back; got \(String(describing: initialBackItem?.accessibilityIdentifier))"
    )
    check(
      initialBackItem?.accessibilityLabel == "Back",
      "native Back item must preserve Back label; got \(String(describing: initialBackItem?.accessibilityLabel))"
    )
    check(initialBackItem?.image != nil, "guarded Back must show its chevron")
    check(detailVC.navigationItem.backAction == nil, "a second UIKit Back action must not synthesize a duplicate")
    initialBackItem?.primaryAction?.performWithSender(nil, target: nil)
    check(
      backActionHits == 1,
      "tapping bound native Back item must invoke backAction; got \(backActionHits)"
    )
    check(
      backBtn.accessibilityIdentifier == nil,
      "body back button must not duplicate authored-back while native Back owns it; got \(String(describing: backBtn.accessibilityIdentifier))"
    )

    // Verify TabBarHost exposed home-tab on UITab / UITabBarItem.
    let initialTbc = rootVC.children.compactMap { $0 as? UITabBarController }.first
    check(initialTbc != nil, "UITabBarController must be attached")
    if #available(iOS 26.0, *), let tabs = initialTbc {
      check(tabs.tabBarMinimizeBehavior == .automatic, "omitted policy uses UIKit default")
      let policies: [UITabBarController.MinimizeBehavior] = [.automatic, .never, .onScrollDown, .onScrollUp]
      for index in [1, 2, 3, 0] {
        snap.tabBars[40]?.minimize = UInt32(index)
        session.syncTabBarHost()
        check(tabs.tabBarMinimizeBehavior == policies[index], "tab minimization must follow state")
      }
      tabs.tabBarMinimizeBehavior = .never
      session.syncTabBarHost()
      check(tabs.tabBarMinimizeBehavior == .never, "unchanged policy must preserve native override")
    }
    // UIKit may put Back and tabs in a shared strip outside the selected page.
    let container = initialTbc!.view!
    let strip = UIToolbar()
    let hiddenStrip = UIToolbar()
    hiddenStrip.isHidden = true
    container.addSubview(strip)
    container.addSubview(hiddenStrip)
    let initialTabBar = initialTbc?.tabBar
    let roots = session.tabBarAccessibleViews()
    check(roots.filter { initialTabBar!.isDescendant(of: $0) }.count == 1,
      "TabBarHost must expose the visible tab bar once")
    check(roots.filter { strip.isDescendant(of: $0) }.count == 1,
      "publish the tab controller's separate strip exactly once")
    check(!roots.contains { hiddenStrip.isDescendant(of: $0) || nav.view.isDescendant(of: $0) },
      "leave hidden controls and the separately published page out of the strip")
    strip.removeFromSuperview()
    hiddenStrip.removeFromSuperview()
    if #available(iOS 18.0, *) {
      check(
        initialTbc!.tabs[0].accessibilityIdentifier == "home-tab",
        "UITab[0] must bind home-tab; got \(String(describing: initialTbc!.tabs[0].accessibilityIdentifier))"
      )
    }
    check(
      initialTabBar!.items?[0].accessibilityIdentifier == "home-tab",
      "UITabBarItem[0] must bind home-tab; got \(String(describing: initialTabBar!.items?[0].accessibilityIdentifier))"
    )

    // 3. Live rename on retained back control and retained tab control.
    session.testIdentifiers.names[30] = (slot: 1, value: "renamed-back")
    session.updateTestIdentifier(30)
    session.testIdentifiers.names[41] = (slot: 2, value: "renamed-home-tab")
    session.updateTestIdentifier(41)
    nav.view.layoutIfNeeded()

    let renamedBackItem = detailVC.navigationItem.leftBarButtonItems?.first
    check(
      renamedBackItem?.accessibilityIdentifier == "renamed-back",
      "native Back item must live-rename to renamed-back; got \(String(describing: renamedBackItem?.accessibilityIdentifier))"
    )
    initialBackItem?.primaryAction?.performWithSender(nil, target: nil)
    check(backActionHits == 1, "a stale Back item must not pop the active route")
    let renamedTbc = rootVC.children.compactMap { $0 as? UITabBarController }.first
    check(renamedTbc != nil, "UITabBarController must remain attached after live rename")
    if #available(iOS 18.0, *) {
      check(
        renamedTbc !== initialTbc,
        "live tab testId update on iOS 18+ must rebuild UITabBarController before mounting"
      )
      check(
        renamedTbc!.tabs[0].accessibilityIdentifier == "renamed-home-tab",
        "UITab[0] must live-rename to renamed-home-tab; got \(String(describing: renamedTbc!.tabs[0].accessibilityIdentifier))"
      )
      check(
        nav.parent === renamedTbc!.selectedTab?.viewController && nav.topViewController === detailVC,
        "rebuilding UITabBarController must preserve adopted navigation stack"
      )
    }

    // 4. Live removal on retained back control and retained tab control.
    session.testIdentifiers.names[30] = nil
    session.updateTestIdentifier(30)
    session.testIdentifiers.names[41] = nil
    session.updateTestIdentifier(41)
    nav.view.layoutIfNeeded()

    check(
      !detailVC.navigationItem.hidesBackButton && detailVC.navigationItem.leftBarButtonItems == nil,
      "clearing Back testId must restore the stock untagged Back button"
    )
    check(detailVC.navigationItem.backAction != nil, "clearing the identifier must restore the guard")
    session.stackReads = 0
    snap.nodes[30]?.flags = SceneFlag.disabled
    session.applyNavigationChrome(changed: false, coverage: [], gates: [30])
    check(session.stackReads == 0, "a flag change must use the retained Back binding")
    let disabledItem = detailVC.navigationItem.leftBarButtonItem
    check(disabledItem?.image != nil, "disabled Back must show its chevron")
    check(disabledItem?.isEnabled == false, "a disabled Back control must disable the bar item")
    check(detailVC.navigationItem.backAction == nil, "disabled Back must have no second action")
    disabledItem?.primaryAction?.performWithSender(nil, target: nil)
    check(backActionHits == 1, "disabled Back must ignore direct activation")
    snap.nodes[30]?.flags = 0
    session.applyNavigationChrome(changed: false, coverage: [], gates: [30])
    check(detailVC.navigationItem.leftBarButtonItem == nil, "reenabling untagged Back must use the platform item")
    detailVC.navigationItem.backAction?.performWithSender(nil, target: nil)
    check(backActionHits == 2, "restoring platform Back must preserve its guard")
    let clearedTbc = rootVC.children.compactMap { $0 as? UITabBarController }.first
    check(clearedTbc != nil, "UITabBarController must remain attached after live clear")
    if #available(iOS 18.0, *) {
      check(
        clearedTbc !== renamedTbc,
        "live tab testId clear on iOS 18+ must rebuild UITabBarController"
      )
      check(
        clearedTbc!.tabs[0].accessibilityIdentifier == nil,
        "clearing Tab testId must clear UITab[0].accessibilityIdentifier; got \(String(describing: clearedTbc!.tabs[0].accessibilityIdentifier))"
      )
    }

    // Untagged tab item still dispatches press on authored tab node 41.
    if #available(iOS 18.0, *) {
      _ = TabBarHost.attached(to: session)!.tabBarController(
        clearedTbc!, shouldSelectTab: clearedTbc!.tabs[0])
      check(
        session.pressed.last?.0 == 41 && session.pressed.last?.1 == 2,
        "untagged tab selection must still dispatch press on node 41; got \(session.pressed)"
      )
    }

    if #available(iOS 26.0, *), let controller = clearedTbc {
      let host = TabBarHost.attached(to: session)!
      let count = session.pressed.count
      let allowed = host.tabBarController(controller, shouldSelectTab: controller.tabs[1])
      check(allowed == !UIAccessibility.isReduceMotionEnabled,
            "a glass tap must continue the native animation when motion is enabled")
      check(session.pressed.count == count + 1 && session.pressed.last?.0 == 42,
            "a tab tap must send one press to the authored control")
      // Simulate UIKit accepting the tap, but no engine revision following the press.
      if allowed { controller.selectedTab = controller.tabs[1] }
      await withCheckedContinuation { done in
        DispatchQueue.main.async { done.resume() }
      }
      check(controller.selectedIndex == 0 && nav.view.window === window,
            "a refused press must restore the original tab and its content")

      // A later programmatic change must still animate.
      var animated: Bool?
      let selection = controller.observe(\.selectedTab, options: [.prior]) { _, change in
        if change.isPrior { animated = UIView.areAnimationsEnabled }
      }
      snap.tabBars[40]?.selected_index = 1
      snap.tabBarItems[41]?.flags = 0
      snap.tabBarItems[42]?.flags = 1
      session.syncTabBarHost()
      selection.invalidate()
      guard let target = controller.selectedViewController else { fatalError("missing tab") }
      check(controller.selectedIndex == 1 && nav.parent === target && nav.view.superview === target.view,
            "the committed tab must immediately own the navigation stack")
      if nav.view.window !== window {
        // UIKit can start the transition before it attaches the destination.
        guard let transition = controller.transitionCoordinator, transition.isAnimated,
          transition.viewController(forKey: .to) === target,
          let source = transition.viewController(forKey: .from)?.viewIfLoaded,
          source.window === window
        else { fatalError("detached stack without a native tab transition") }
        let frames = source.subviews.filter { view in
          view.frame == source.bounds && !view.isHidden && view.alpha == 1
            && !view.isUserInteractionEnabled && view.accessibilityElementsHidden
        }
        check(frames.count == 1, "the visible tab needs one preview during the handoff")
        let children = source.subviews
        session.syncTabBarHost()
        check(source.subviews == children, "an unchanged sync replaced the outgoing preview")
      }
      check(animated == !UIAccessibility.isReduceMotionEnabled,
            "a visible tab change must respect the system motion preference")
    }

    // 5. Hiding navigation bar restores authored identifier onto body button.
    session.testIdentifiers.names[30] = (slot: 1, value: "authored-back")
    session.updateTestIdentifier(30)
    check(backBtn.accessibilityIdentifier == nil, "owned Back still suppresses duplicate body id")
    snap.chromes[20] = ExactSceneChrome(node: 20, bar: 2, mode: 1, large: 0, scroll: 0, header: 0, back: 30)
    session.applyNavigationChrome(changed: true, coverage: [])
    check(
      backBtn.accessibilityIdentifier == "authored-back",
      "hiding navigation bar must restore authored-back onto body button; got \(String(describing: backBtn.accessibilityIdentifier))"
    )
    check(
      !detailVC.navigationItem.hidesBackButton && detailVC.navigationItem.leftBarButtonItems == nil,
      "hidden bar must clear custom Back bar button item"
    )

    snap.chromes[20]?.bar = 0
    session.applyNavigationChrome(changed: true, coverage: [])
    check(session.chromeOwnsBackTestIdentifier(30), "restored bar must own the identifier")
    snap.nodes[30] = nil
    session.applyNavigationChrome(changed: false, coverage: [], nodesRemoved: true)
    check(!session.chromeOwnsBackTestIdentifier(30), "removed controls must release their Back binding")

    if #available(iOS 18.0, *) {
      session.testIdentifiers.names[45] = (slot: 1, value: "overflow")
      snap.tabBars[40]?.count = 7
      for id: UInt32 in 43...47 {
        snap.nodes[id] = ExactSceneNode(node: id, generation: 1)
        snap.kids[40]?.append(id)
        snap.tabBarItems[id] = ExactSceneTabBarItem(node: id, bar: 40, ordinal: id - 41, flags: 0)
        snap.store.texts[(UInt64(SceneTable.tabbaritem.rawValue) << 32) | UInt64(id)] = "5:Extra4:book0:"
      }
      session.syncTabBarHost()
      guard let c = rootVC.children.compactMap({ $0 as? UITabBarController }).first,
        c.tabs.count == 7
      else { fatalError("missing overflow tabs") }
      c.view.layoutIfNeeded()
      let more = c.moreNavigationController
      if c.tabBar.items?.last === more.tabBarItem {
        check(more.tabBarItem.accessibilityIdentifier != "overflow", "More took a tab identifier")
        c.selectedViewController = more
        c.view.layoutIfNeeded()
        check(session.tabBarAccessibleViews().contains(c.view), "More must expose the list of tabs")
        let before = session.pressed.count
        func list(in view: UIView) -> UITableView? {
          if let table = view as? UITableView { return table }
          for child in view.subviews {
            if let table = list(in: child) { return table }
          }
          return nil
        }
        guard let table = list(in: more.view) else { fatalError("missing More list") }
        let path = IndexPath(row: 0, section: 0)
        table.selectRow(at: path, animated: false, scrollPosition: .none)
        UIView.performWithoutAnimation {
          table.delegate?.tableView?(table, didSelectRowAt: path)
          more.view.layoutIfNeeded()
        }
        await withCheckedContinuation { done in
          DispatchQueue.main.async { done.resume() }
        }
        check(session.pressed.count == before + 1 && session.pressed.last?.0 == 45,
              "a More row must dispatch one press to its own tab")
        snap.tabBars[40]?.selected_index = 4
        snap.tabBarItems[42]?.flags = 0
        snap.tabBarItems[45]?.flags = 1
        session.syncTabBarHost()
        check(nav.parent === more.topViewController && session.pressed.count == before + 1,
              "commit must adopt the visible slot without another press")
        check(more.isNavigationBarHidden, "the detail must have a single Back control")
        nav.popViewController(animated: false)
        session.layoutTabBarHost()
        check(!more.isNavigationBarHidden, "the root must restore the way back to More")
      }
    }

    print("NATIVE_BAR_IDENTIFIERS_SIM_PASSED")
    exit(0)
  }
}
"#;

#[test]
fn native_back_and_tab_bar_identifiers_bind_rename_clear_with_w1_seeds() {
    let root = repo_root();
    let chrome_src = fs::read_to_string(root.join("apple/swift/Chrome.swift")).unwrap();
    let ids_src = fs::read_to_string(root.join("apple/swift/TestIdentifiers.swift")).unwrap();
    let tabs_src = fs::read_to_string(root.join("apple/tabs/TabBarHost.swift")).unwrap();

    let tmp = tempfile::tempdir().unwrap();
    let chrome_path = tmp.path().join("Chrome.swift");
    let ids_path = tmp.path().join("TestIdentifiers.swift");
    let tabs_path = tmp.path().join("TabBarHost.swift");
    let harness_path = tmp.path().join("Harness.swift");
    fs::write(&chrome_path, &chrome_src).unwrap();
    fs::write(&ids_path, &ids_src).unwrap();
    fs::write(&tabs_path, &tabs_src).unwrap();
    fs::write(&harness_path, HARNESS_SWIFT).unwrap();

    let defines = ["NAVIGATION", "NAV_CHROME", "TEST_IDENTIFIERS"];
    let bin = tmp.path().join("native_bar_ids_sim");
    compile_swift(
        &[&chrome_path, &ids_path, &tabs_path, &harness_path],
        &defines,
        &bin,
    );

    // W1 seed 1: drop back identifier assignment in Chrome.swift -> MUST fail.
    let seed_back_path = tmp.path().join("Chrome_seed.swift");
    let seed_back_bin = tmp.path().join("native_bar_ids_seed_back");
    let back_anchor = "backButton.accessibilityIdentifier = back.testId";
    assert!(chrome_src.contains(back_anchor));
    fs::write(
        &seed_back_path,
        chrome_src.replacen(back_anchor, "_ = back.testId", 1),
    )
    .unwrap();
    compile_swift(
        &[&seed_back_path, &ids_path, &tabs_path, &harness_path],
        &defines,
        &seed_back_bin,
    );

    // W1 seed 2: drop UITab.accessibilityIdentifier in TabBarHost.swift -> MUST fail.
    let seed_tab_path = tmp.path().join("TabBarHost_seed.swift");
    let seed_tab_bin = tmp.path().join("native_bar_ids_seed_tab");
    let tab_anchor = "tab.accessibilityIdentifier = spec.identifier";
    assert!(tabs_src.contains(tab_anchor));
    fs::write(
        &seed_tab_path,
        tabs_src.replacen(tab_anchor, "_ = spec.identifier", 1),
    )
    .unwrap();
    compile_swift(
        &[&chrome_path, &ids_path, &seed_tab_path, &harness_path],
        &defines,
        &seed_tab_bin,
    );

    // W1 seed 3: drop live UITabBarController rebuild in TabBarHost.updateTestIdentifier -> MUST fail.
    let seed_rebuild_path = tmp.path().join("TabBarHost_seed_rebuild.swift");
    let seed_rebuild_bin = tmp.path().join("native_bar_ids_seed_rebuild");
    let rebuild_anchor = "      if let session = sessionView {\n        rebuildTabController(on: session)\n        return\n      }";
    assert!(tabs_src.contains(rebuild_anchor));
    fs::write(
        &seed_rebuild_path,
        tabs_src.replacen(rebuild_anchor, "      let _ = sessionView", 1),
    )
    .unwrap();
    compile_swift(
        &[&chrome_path, &ids_path, &seed_rebuild_path, &harness_path],
        &defines,
        &seed_rebuild_bin,
    );

    let Some(sim) = acquire_simulator() else {
        eprintln!("no iOS Simulator runtime available; verified compilation only");
        return;
    };

    let res = run_on_sim(&sim, &bin);
    let stdout = String::from_utf8_lossy(&res.stdout);
    let stderr = String::from_utf8_lossy(&res.stderr);
    assert!(
        res.status.success() && stdout.contains("NATIVE_BAR_IDENTIFIERS_SIM_PASSED"),
        "native bar identifiers probe failed:\nstatus={:?}\nstdout:\n{stdout}\nstderr:\n{stderr}",
        res.status
    );

    let strip_anchor = "    return chrome\n";
    assert_eq!(tabs_src.matches(strip_anchor).count(), 1);
    let strip_path = tmp.path().join("TabStripMutation.swift");
    let strip_bin = tmp.path().join("mutated_strip");
    fs::write(
        &strip_path,
        tabs_src.replace(strip_anchor, "    return [tbc.tabBar]\n"),
    )
    .unwrap();
    compile_swift(
        &[&chrome_path, &ids_path, &strip_path, &harness_path],
        &defines,
        &strip_bin,
    );
    let result = run_on_sim(&sim, &strip_bin);
    assert!(
        !result.status.success()
            && String::from_utf8_lossy(&result.stderr).contains("separate strip exactly once")
    );

    for (anchor, replacement, failure) in [
        (
            "if changed || nodesRemoved,",
            "if true,",
            "a flag change must use the retained Back binding",
        ),
        (
            "if backAction != nil { backAction = nil }",
            "",
            "a second UIKit Back action",
        ),
        (
            "backButton.isEnabled = !back.disabled",
            "backButton.isEnabled = true",
            "a disabled Back control",
        ),
    ] {
        assert_eq!(chrome_src.matches(anchor).count(), 1);
        let path = tmp.path().join("BackMutation.swift");
        let exe = tmp.path().join("mutated_back");
        fs::write(&path, chrome_src.replacen(anchor, replacement, 1)).unwrap();
        compile_swift(
            &[&path, &ids_path, &tabs_path, &harness_path],
            &defines,
            &exe,
        );
        let result = run_on_sim(&sim, &exe);
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert!(
            !result.status.success() && stderr.contains(failure),
            "{anchor}: {stderr}"
        );
    }

    let r1 = run_on_sim(&sim, &seed_back_bin);
    assert!(
        !r1.status.success(),
        "W1 seed 1 (dropped Back binding) must fail"
    );
    assert!(
        String::from_utf8_lossy(&r1.stderr).contains("native Back item must bind authored-back"),
        "unexpected W1 back seed stderr: {}",
        String::from_utf8_lossy(&r1.stderr)
    );

    let r2 = run_on_sim(&sim, &seed_tab_bin);
    assert!(
        !r2.status.success(),
        "W1 seed 2 (dropped UITab identifier) must fail"
    );
    assert!(
        String::from_utf8_lossy(&r2.stderr).contains("UITab[0] must bind home-tab"),
        "unexpected W1 tab seed stderr: {}",
        String::from_utf8_lossy(&r2.stderr)
    );

    let r3 = run_on_sim(&sim, &seed_rebuild_bin);
    assert!(
        !r3.status.success(),
        "W1 seed 3 (dropped live TabBarController rebuild) must fail"
    );
    assert!(
        String::from_utf8_lossy(&r3.stderr)
            .contains("live tab testId update on iOS 18+ must rebuild UITabBarController"),
        "unexpected W1 rebuild seed stderr: {}",
        String::from_utf8_lossy(&r3.stderr)
    );
}

#[test]
fn test_identifiers_fixture_compiles_for_ios_in_development_and_release() {
    let fixture = repo_root().join("apple/tool/tests/test_identifiers/app.contract");
    for development in [false, true] {
        build::compile_app_from(
            Options {
                simulator: true,
                development,
                reference: false,
            },
            "test-identifiers",
            &fixture,
        )
        .unwrap_or_else(|e| panic!("test-identifiers development={development}: {e}"));
    }
}

#[test]
fn link_menu_tracks_the_opening_and_live_submenu() {
    let dir = tempfile::tempdir().unwrap();
    let fixture = dir.path().join("LinkFixture.swift");
    fs::write(
        &fixture,
        r#"
import UIKit

enum SceneTable { case invocation, authored, dialogpart, contextmenu }
enum SceneFlag { static let disabled: UInt32 = 1, authoredInert: UInt32 = 2 }
enum SceneState { static let displayNone: UInt32 = 1, checked: UInt32 = 2 }
enum Event { case activate, contextmenu }
struct ExactSceneAuthored { var state: UInt32 }
struct ExactSceneInvocation {
  let target: UInt32
  let command: UInt32 = 6
}
struct ExactSceneContextMenu { var target: UInt32 }
struct ExactSceneDialogPart { var owner: UInt32, part: UInt32 = 4, style: UInt32 = 0 }
struct ExactSceneNode { var node: UInt32, generation: UInt32 = 1, flags: UInt32 = 0 }
struct ExactSceneEntry { var visit: UInt64 }

final class Snapshot {
  var header = (session: 1, generation: 1, revision: 1)
  var submenu: UInt32? = 4
  var binding: UInt32 = 2
  var covered = false
  var menuInert = false
  var generation: UInt32 = 1
  var menuParent: Int64 = 1
  var groupParent: Int64 = 2
  var destination = "/lake"
  var enabled = true
  var checked = false
  func hrefValue(_ id: UInt32) -> String { destination }
  func node(_ id: UInt32) -> ExactSceneNode? {
    let flags: UInt32 = id == 2 && menuInert ? SceneFlag.authoredInert : 0
    return ExactSceneNode(node: id, generation: id == 3 ? generation : 1,
      flags: id == 3 && !enabled ? SceneFlag.disabled : flags)
  }
  func children(_ id: UInt32) -> [UInt32] { id == 2 ? [3, 4] : [5] }
  func parent(_ id: UInt32) -> Int64 {
    if id == 2 { return menuParent }
    if id == 4 { return groupParent }
    return id == 5 ? 4 : 2
  }
  func name(_ id: UInt32) -> String { id == 3 ? "Collections" : "Trip" }
  func inert(_ id: UInt32) -> Bool { covered }
  func acceptsTarget(_ id: UInt32, generation: UInt32) -> Bool {
    !inert(id) && node(id)?.generation == generation
  }
  func nativeTarget(_ id: UInt32) -> UInt32? { id }
  func row<T>(_ id: UInt32, _ table: SceneTable) -> T? {
    switch table {
    case .invocation:
      if id == 7 { return ExactSceneInvocation(target: binding) as? T }
      if id == 3, let submenu { return ExactSceneInvocation(target: submenu) as? T }
      return nil
    case .contextmenu: return ExactSceneContextMenu(target: 2) as? T
    case .dialogpart: return id == 4 ? nil : ExactSceneDialogPart(owner: id == 3 ? 2 : 4) as? T
    case .authored: return ExactSceneAuthored(state: checked ? 2 : 0) as? T
    }
  }
}
@MainActor
final class SessionView: UIView {
  var snapshot: Snapshot?
  var views: [UInt32: UIView] = [:]
  var acknowledgement: Int?
  var presses: [UInt32] = []
  func nativeInput(_ id: UInt32, _ event: Event) { presses.append(id) }
  var aims: [UInt32] = []
  func postNativeInput(_ id: UInt32, _ event: Event) -> Bool {
    aims.append(id)
    return true
  }
  func runPosted(shown: Bool, completion: @escaping (Bool) -> Void) { completion(true) }
  let item = UIBarButtonItem()
  let nav = UINavigationController()
  let controllers: [UInt64: UIViewController] = [10: UIViewController(), 20: UIViewController()]
  var entries: [ExactSceneEntry] = []
  func popStack(_ nav: UINavigationController) -> (UInt32, [ExactSceneEntry])? {
    nav === self.nav ? (1, entries) : nil
  }
  func sharingBarItem(_ id: UInt32, in window: UIWindow) -> (UIViewController, UIBarButtonItem)? {
    guard let home = controllers[10], nav.topViewController === home else { return nil }
    return (home, item)
  }
}

@MainActor func menuSymbol(_ host: SessionView, _ scene: Snapshot, _ id: UInt32) -> UIImage? { nil }

@main enum Test {
  @MainActor static func checkBarReturn(_ host: SessionView, _ scene: Snapshot) {
    host.nav.setViewControllers([host.controllers[10]!, host.controllers[20]!], animated: false)
    host.nav.popViewController(animated: false)
    let home = ExactSceneEntry(visit: 10)
    let detail = ExactSceneEntry(visit: 20)
    func barChoice() -> UIAction {
      let first = barMenuElements(host, 7, host.item).first!
      return ((first as? UIMenu)?.children.first ?? first) as! UIAction
    }
    func choose(_ action: UIAction) {
      UIButton(primaryAction: action).sendActions(for: .primaryActionTriggered)
    }
    func returningChoice() -> UIAction {
      host.entries = [home, detail]
      scene.covered = true
      let action = barChoice()
      precondition(!action.attributes.contains(.disabled), "first opening captured the departing page")
      return action
    }
    func finishPop() {
      host.entries = [home]
      scene.covered = false
      BarPop.settle(host, true)
    }
    scene.submenu = nil
    scene.covered = true
    host.entries = [home, detail, ExactSceneEntry(visit: 30)]
    precondition(barChoice().attributes.contains(.disabled), "only the previous visit can return")
    host.entries = [home, detail]
    scene.enabled = false
    precondition(barChoice().attributes.contains(.disabled), "explicitly disabled choice")
    scene.enabled = true
    scene.menuInert = true
    precondition(barChoice().attributes.contains(.disabled), "authored inert menu")
    scene.menuInert = false
    choose(returningChoice())
    BarPop.settle(host, true)
    precondition(host.presses.isEmpty, "pressed through the cover")
    finishPop()
    BarPop.settle(host, true)
    precondition(host.presses == [3], "expected one activation on return")
    host.presses = []
    let late = returningChoice()
    finishPop()
    choose(late)
    precondition(host.presses == [3], "the first menu should stay usable after Back")
    host.presses = []
    let duringApply = returningChoice()
    host.entries = [home]
    scene.covered = false
    host.acknowledgement = 1
    choose(duringApply)
    precondition(host.presses.isEmpty, "delivered before acknowledgement")
    host.acknowledgement = nil
    BarPop.settle(host, true)
    precondition(host.presses == [3])
    host.presses = []
    func rejected(_ change: () -> Void) {
      choose(returningChoice())
      change()
      finishPop()
      precondition(host.presses.isEmpty, "stale or refused pop delivered a selection")
    }
    rejected { scene.enabled = false }
    scene.enabled = true
    rejected { scene.generation += 1 }
    rejected { scene.binding = 8 }
    scene.binding = 2
    rejected { scene.header.generation += 1 }
    rejected { host.item.isEnabled = false }
    host.item.isEnabled = true
    rejected { BarPop.settle(host, false) }
    rejected {
      host.entries = [home, ExactSceneEntry(visit: 30)]
      BarPop.settle(host, true)
    }
    scene.submenu = 4
    scene.groupParent = 1
    choose(returningChoice())
    finishPop()
    precondition(host.presses == [5], "the submenu lost its early selection")
    host.presses = []
  }

  @MainActor static func main() {
    let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 360, height: 800))
    let host = SessionView(frame: window.bounds)
    let scene = Snapshot()
    host.snapshot = scene
    window.addSubview(host)
    checkBarReturn(host, scene)
    // Bar groups are sibling popovers. A stale selection must not cross visits.
    let groups = menuElements(host, scene, scene.node(2)!) { _ in true }
    precondition(groups.first is UIMenu, "a sibling popover must open a submenu")
    let group = groups.first as! UIMenu
    let choice = UIButton(primaryAction: group.children.first as! UIAction)
    scene.groupParent = 9
    choice.sendActions(for: .primaryActionTriggered)
    scene.groupParent = 1
    scene.menuParent = 9
    choice.sendActions(for: .primaryActionTriggered)
    precondition(host.presses.isEmpty, "a stale group must not activate another visit")
    scene.menuParent = 1
    choice.sendActions(for: .primaryActionTriggered)
    precondition(host.presses == [5])
    host.presses = []
    scene.groupParent = 2
    func prepare(_ id: UInt32) -> LinkMenu.Provider {
      let control = UIButton(frame: host.bounds)
      host.views[id] = control
      host.addSubview(control)
      bindLinkMenu(host, control, scene.node(id))
      let link = control.interactions.compactMap { $0 as? LinkMenu }.first!
      return link.provider(host)!
    }
    func open(_ id: UInt32) -> UIButton {
      var result: [UIMenuElement]?
      let provider = prepare(id)
      provider { result = $0 }
      let menu = result!.first as! UIMenu
      return UIButton(primaryAction: (menu.children.first as! UIAction))
    }
    func refused(_ provider: LinkMenu.Provider) {
      var result: [UIMenuElement]?
      provider { result = $0 }
      precondition(
        result?.isEmpty == true && host.aims.isEmpty, "obsolete configuration posted context input")
    }
    let replaced = prepare(8)
    scene.destination = "/city"
    refused(replaced)
    scene.destination = "/lake"
    let old = prepare(8)
    let fresh = prepare(9)
    refused(old)
    scene.header.session += 1
    refused(fresh)
    let first = open(1)
    scene.header.revision += 1
    first.sendActions(for: .primaryActionTriggered)
    precondition(host.presses == [5], "unrelated update suppressed selection")
    host.presses = []
    let second = open(6)
    first.sendActions(for: .primaryActionTriggered)
    precondition(host.presses.isEmpty, "earlier opening still dispatched")
    scene.enabled = false
    second.sendActions(for: .primaryActionTriggered)
    scene.enabled = true
    scene.submenu = 7
    second.sendActions(for: .primaryActionTriggered)
    scene.submenu = 4
    scene.destination = "/city"
    second.sendActions(for: .primaryActionTriggered)
    scene.destination = "/lake"
    scene.checked = true
    second.sendActions(for: .primaryActionTriggered)
    precondition(host.presses.isEmpty, "stale submenu still dispatched")
    scene.checked = false
    second.sendActions(for: .primaryActionTriggered)
    precondition(host.presses == [5])
  }
}
"#,
    )
    .unwrap();
    let swift = repo_root().join("apple/swift");
    let bin = dir.path().join("link_menu");
    compile_swift(
        &[
            &swift.join("BarMenu.swift"),
            &swift.join("LinkMenu.swift"),
            &fixture,
        ],
        &[],
        &bin,
    );
    let Some(sim) = acquire_simulator() else {
        return;
    };
    let result = run_on_sim(&sim, &bin);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
}
