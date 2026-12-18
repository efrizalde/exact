import Foundation
import UIKit

enum SceneTable: UInt32 {
  case chrome = 1
  case chromeitem = 2
  case covered = 3
  case paint = 4
}
enum SceneKind: UInt32 { case button, field, box, image, text }
enum SceneFlag { static let disabled: UInt32 = 1 << 1 }
enum SceneRole: UInt32 {
  case none = 0
  case group = 37
}
enum ScenePresentation: UInt32 {
  case stack = 0
  case sheet = 1
  case fullscreen = 2
  case form = 3
  case popover = 4
  case inspector = 5
}

struct ExactSceneHeader {
  var revision: UInt64 = 1
  var whole: UInt32 = 0
}
struct ExactSceneEntry {
  var visit: UInt64
  var node: UInt32
  var outlet: UInt32
  var presentation: UInt32 = 0
  var route: UInt32 = 0
  var modal_group: UInt32 = 0
  var presented_stack: UInt32 = 1
  var back_guarded: UInt32 = 0
  var column: UInt32 = 0
  var stackOrder: UInt32 = 0
  var backGuarded: Bool { back_guarded != 0 }
}
struct ExactSceneChrome {
  var node: UInt32
  var bar: UInt32 = 1
  var mode: UInt32 = 0
  var large: UInt32 = 0
  var scroll: UInt32 = 0
  var header: UInt32 = 0
  var back: UInt32 = 0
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
struct ExactSceneNode {
  var kind = SceneKind.button.rawValue
  var node: UInt32
  var generation: UInt32 = 1
  var flags: UInt32 = 0
}

@MainActor func barMenu(_ host: SessionView, _ id: UInt32, _ item: UIBarButtonItem) -> UIMenu? {
  nil
}
@MainActor func projectChromeBadge(_ host: SessionView, _ id: UInt32, _ item: UIBarButtonItem) {}
@MainActor func allowZeroScrollSeed() -> Bool { false }
@MainActor func sceneContentDidLayoutHook(_ view: SessionView, _ content: UIView) {}
@MainActor func scheduleModalBoundsSyncHook(_ view: SessionView) {}
@MainActor func shouldAnimateTransition(
  _ animated: Bool, in view: UIView?, wholeOrInitial: Bool = false
) -> Bool { animated && !wholeOrInitial }
let modalRetryLimit = 40
let modalRetryDelay: TimeInterval = 0.05
@MainActor func withAnimationsEnabled(_ enabled: Bool = true, _ body: () -> Void) { body() }
@MainActor func waitForTransitionRetry(
  coordinator: UIViewControllerTransitionCoordinator?,
  attemptsLeft: Int,
  exhaustedMessage: @autoclosure () -> String,
  onExhausted: @MainActor () -> Void,
  retry: @escaping @MainActor (Bool) -> Void
) { onExhausted() }
@MainActor func layoutSearchPanes(_ view: SessionView) {}
@MainActor func searchSidebar(_ view: SessionView, _ outlet: UInt32, _ frame: CGRect) -> CGRect {
  frame
}
func exact_session_set_modal_bounds(
  _ session: UnsafeMutableRawPointer?, _ group: UInt32, _ width: Float, _ height: Float
) -> Int32 { 0 }
func exact_session_dismiss_modal(
  _ session: UnsafeMutableRawPointer?, _ visit: UInt64, _ group: UInt32
) -> Bool { true }
func exact_session_back(_ session: UnsafeMutableRawPointer?) -> Bool { true }
func exact_snapshot_entries(
  _ raw: UnsafeMutableRawPointer?, _ count: UnsafeMutablePointer<Int>
) -> UnsafePointer<ExactSceneEntry>? {
  count.pointee = 0
  return nil
}

final class FakeSideTextStore {
  var texts: [UInt64: String] = [:]
}
func stringBytes(_ read: (UnsafeMutablePointer<Int>) -> UnsafePointer<UInt8>?) -> String {
  var count = 0
  guard let ptr = read(&count), count > 0 else { return "" }
  return String(decoding: UnsafeBufferPointer(start: ptr, count: count), as: UTF8.self)
}
func exact_snapshot_side_text(
  _ raw: UnsafeMutableRawPointer?, _ table: UInt32, _ key: UInt64, _ len: UnsafeMutablePointer<Int>
) -> UnsafePointer<UInt8>? {
  guard let raw else {
    len.pointee = 0
    return nil
  }
  let store = Unmanaged<FakeSideTextStore>.fromOpaque(raw).takeUnretainedValue()
  let bytes = Array((store.texts[key] ?? "").utf8)
  len.pointee = bytes.count
  let buf = UnsafeMutablePointer<UInt8>.allocate(capacity: max(1, bytes.count))
  if !bytes.isEmpty { buf.initialize(from: bytes, count: bytes.count) }
  return UnsafePointer(buf)
}

final class SceneContent: UIView { weak var host: SessionView? }

final class Snapshot {
  let sideTexts = FakeSideTextStore()
  var raw: UnsafeMutableRawPointer? { Unmanaged.passUnretained(sideTexts).toOpaque() }
  var header = ExactSceneHeader()
  var all: [UInt32] = []
  var entries: [ExactSceneEntry] = []
  var chromes: [UInt32: ExactSceneChrome] = [:]
  var chromeItems: [UInt32: ExactSceneChromeItem] = [:]
  var nodes: [UInt32: ExactSceneNode] = [:]
  var kids: [UInt32: [UInt32]] = [:]
  var names: [UInt32: String] = [:]
  func node(_ id: UInt32) -> ExactSceneNode? { nodes[id] }
  func children(_ id: UInt32) -> [UInt32] { kids[id] ?? [] }
  func name(_ id: UInt32) -> String { names[id] ?? "" }
  func text(_ id: UInt32) -> String { "" }
  func acceptsTarget(_ id: UInt32, generation: UInt32) -> Bool { true }
  func role(_ id: UInt32) -> SceneRole { .none }
  func place(_ id: UInt32) -> Int? { all.firstIndex(of: id) }
  func row<T>(_ id: UInt32, _ table: SceneTable) -> T? {
    switch table {
    case .chrome: return chromes[id] as? T
    case .chromeitem: return chromeItems[id] as? T
    default: return nil
    }
  }
}

final class SessionView: UIView {
  var session: UnsafeMutableRawPointer?
  var snapshot: Snapshot?
  var views: [UInt32: UIView] = [:]
  var navigation: [UInt32: UINavigationController] = [:]
  var controllers: [UInt64: UIViewController] = [:]
  let modals = ModalChain()
  var routeDetents: [UInt32: [UISheetPresentationController.Detent]] = [:]
  var entryByNode: [UInt32: ExactSceneEntry] = [:]
  var installing = false
  var departingLayers: Set<CALayer> = []
  var pendingPops: [UInt32: UIViewController] = [:]
  var pendingModalPops: Set<UInt32> = []
  var pendingBarHidden: [UInt32: Bool] = [:]
  var pendingModalBarHidden: [UInt32: Bool] = [:]
  var interactiveReconcileOutlets: [UInt32: ObjectIdentifier] = [:]
  var interactiveReconcileModals: [UInt32: ObjectIdentifier] = [:]
  var interactiveDivergedNavs: [ObjectIdentifier: ObjectIdentifier] = [:]
  var interactiveChromeCoords: [ObjectIdentifier: ObjectIdentifier] = [:]

  func take() {}
  func runPosted() {}
  func sessionError() -> String { "err" }
  func refuse(_ msg: String) {}
  func worked(_ name: String, _ id: UInt32) {}
  var rotatingFrom: CGSize?
  var viewportCover = true
  var placed: (UIView, CGRect)?
  func placement(_ id: UInt32) -> (UIView, CGRect)? { id == 100 ? placed : nil }
  func mountOrder(_ ids: [UInt32]) -> [UInt32] { ids }
  func accessibleContent(_ root: UInt32?) -> [Any] { [] }
  func declaredRouteDetents(_ route: UInt32, visit: UInt64) -> [UISheetPresentationController
    .Detent]?
  { nil }
  func publishWindowActivity() {}
  func drainWindowIntents() {}
  func dispatchPress(_ node: UInt32, generation: UInt32, snapshot: Snapshot) {}
  func symbolImage(_ key: String, points: CGFloat = 17) -> UIImage? { nil }
  func testIdentifier(_ id: UInt32) -> String? { nil }
  func projectBackTestIdentifier(_ id: UInt32, native: Bool) {}
  func syncSplitColumns(
    _ outlet: UInt32, _ entries: [ExactSceneEntry], animatePush _: Bool,
    _ build: (ExactSceneEntry) -> UIViewController,
    _ makeNav: (UInt32) -> UINavigationController
  ) -> Bool { false }
  func splitColumnCount(_ outlet: UInt32) -> Int { 1 }
  func layoutSplitColumns(_ outlet: UInt32) {}
  func splitColumnNavs() -> [UINavigationController] { [] }
  func splitColumnOwner(_ nav: UINavigationController) -> (outlet: UInt32, column: UInt32)? { nil }
  func splitColumnNav(_ outlet: UInt32, _ column: UInt32) -> UINavigationController? { nil }
  func teardownSplitColumns(_ outlet: UInt32) {}
}

func gestureScrollAxes(_: UIScrollView) -> UInt32 { 0 }

private final class SpyNav: UINavigationController {
  var itemsAtPush: Int = -1
  var trailingItemAtPush: UIBarButtonItem?
  var hidesBackAtPush = false
  var leadingDisabledBackAtPush = false
  override func pushViewController(_ viewController: UIViewController, animated: Bool) {
    let item = viewController.navigationItem
    itemsAtPush = item.rightBarButtonItems?.count ?? 0
    trailingItemAtPush = item.rightBarButtonItems?.first
    hidesBackAtPush = item.hidesBackButton
    leadingDisabledBackAtPush = item.leftBarButtonItems?.contains { !$0.isEnabled } ?? false
    super.pushViewController(viewController, animated: animated)
  }
}

@main
@MainActor
struct PrePushAndInsetProbeMain {
  static func main() {
    var failures: [String] = []
    func check(_ ok: Bool, _ msg: String) { if !ok { failures.append(msg) } }

    let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 390, height: 844))
    let rootOwner = UIViewController()
    window.rootViewController = rootOwner
    window.isHidden = false

    let host = SessionView(frame: window.bounds)
    rootOwner.view.addSubview(host)

    let snap = Snapshot()
    let home = ExactSceneEntry(visit: 1, node: 10, outlet: 100)
    let detail = ExactSceneEntry(visit: 2, node: 20, outlet: 100)
    snap.all = [100, 10, 20, 25, 21, 22]
    snap.entries = [home]
    snap.nodes[21] = ExactSceneNode(node: 21)
    snap.nodes[22] = ExactSceneNode(node: 22, flags: SceneFlag.disabled)
    snap.kids[25] = [21]
    snap.chromes[10] = ExactSceneChrome(node: 10)
    snap.chromes[20] = ExactSceneChrome(node: 20, header: 25, back: 22)
    snap.chromeItems[21] = ExactSceneChromeItem(
      node: 21, route: 20, header: 25, ordinal: 0, flags: 1)
    snap.sideTexts.texts[21] = "5:Share0:0:"
    snap.names[10] = "Home"
    snap.names[20] = "Detail"
    host.snapshot = snap

    // 1. pushAnimated projects destination chrome bar items AND disabled Back item before
    //    pushViewController starts, preserving item identity across settled reconciliation (B4).
    let homeVC = host.modalEntryController(home)
    let spyNav = SpyNav(rootViewController: homeVC)
    spyNav.delegate = host
    rootOwner.addChild(spyNav)
    host.addSubview(spyNav.view)
    spyNav.view.frame = host.bounds
    spyNav.didMove(toParent: rootOwner)
    host.navigation[100] = spyNav
    spyNav.view.layoutIfNeeded()

    snap.header.revision = 2
    snap.entries = [home, detail]
    try! host.presentEntries(animatePush: true)
    check(
      spyNav.itemsAtPush == 1,
      "pushAnimated must install destination bar items before pushViewController (got \(spyNav.itemsAtPush))"
    )
    check(
      spyNav.hidesBackAtPush && spyNav.leadingDisabledBackAtPush,
      "pushAnimated must install disabled Back item before pushViewController"
    )
    host.applyNavigationChrome(changed: true, coverage: [])
    let detailVC = host.controllers[2]!
    check(
      detailVC.navigationItem.rightBarButtonItems?.first === spyNav.trailingItemAtPush,
      "settled chrome reconciliation must preserve pre-push trailing bar button identity"
    )

    // 2. switchPrimaryNavigation clears interactiveDivergedNavs and interactiveChromeCoords.
    let token = ObjectIdentifier(NSObject())
    let navId = ObjectIdentifier(spyNav)
    host.interactiveDivergedNavs[navId] = token
    host.interactiveChromeCoords[navId] = token
    let altNav = host.makePrimaryNavigationController(outlet: 100)
    host.switchPrimaryNavigation(outlet: 100, to: altNav)
    check(
      host.interactiveDivergedNavs[navId] == nil,
      "switchPrimaryNavigation must clear interactiveDivergedNavs")
    check(
      host.interactiveChromeCoords[navId] == nil,
      "switchPrimaryNavigation must clear interactiveChromeCoords")

    // 3. updateBackGuard resolves inactive realized tab against controller.navigationController.
    let tab0Nav = host.makePrimaryNavigationController(outlet: 100)
    let tab0Root = UIViewController()
    tab0Nav.setViewControllers([tab0Root], animated: false)
    let tab1Root = UIViewController()
    altNav.setViewControllers([tab1Root], animated: false)
    host.controllers[10] = tab0Root
    host.controllers[20] = tab1Root
    host.navigation[100] = altNav
    host.updateBackGuard(ExactSceneEntry(visit: 10, node: 101, outlet: 100, back_guarded: 1))
    check(
      tab0Root.navigationItem.routeBackAction == nil,
      "inactive tab root must not gain routeBackAction")

    // 4. layoutEntries(containersOnly: true) leaves fixed-bounds outlet nav frame untouched,
    //    while layoutEntries(containersOnly: false) resizes it to session bounds.
    let sentinel = CGRect(x: 11, y: 22, width: 33, height: 44)
    altNav.view.frame = sentinel
    host.addSubview(altNav.view)
    host.layoutEntries(containersOnly: true)
    check(
      altNav.view.frame == sentinel,
      "containersOnly layout must skip non-container outlet relayout")
    host.layoutEntries(containersOnly: false)
    check(
      altNav.view.frame == host.bounds,
      "full layoutEntries must still resize outlet nav to bounds")

    // UIKit has the new bounds before the scene receives the window sample.
    let portrait = CGRect(x: 0, y: 0, width: 390, height: 844)
    let landscape = CGRect(x: 0, y: 0, width: 844, height: 390)
    for (old, next) in [(portrait, landscape), (landscape, portrait)] {
      host.rotatingFrom = old.size
      host.placed = (host, old)
      host.frame = next
      host.layoutEntries()
      // A status bar update can lay out the old placement again.
      host.layoutEntries()
      check(altNav.view.frame == next, "rotation combined two different window sizes")
      check(tab1Root.view.bounds.size == next.size, "rotation delivered an intermediate page")

      // Only the root that filled both old axes follows the window.
      let partial = CGRect(x: 0, y: 0, width: old.width, height: 160)
      host.placed = (host, partial)
      host.layoutEntries()
      check(altNav.view.frame == partial.intersection(next), "rotation expanded a partial outlet")

      host.rotatingFrom = nil
      host.placed = (host, old)
      host.layoutEntries()
      check(altNav.view.frame == old.intersection(next), "new placement lost to the window")
    }

    if failures.isEmpty {
      print("PRE_PUSH_AND_INSET_PASSED")
      exit(0)
    }
    for f in failures { fputs("FAIL: \(f)\n", stderr) }
    exit(2)
  }
}
