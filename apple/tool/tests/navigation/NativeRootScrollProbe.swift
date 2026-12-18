import Foundation
import UIKit

enum SceneTable: UInt32 {
  case chrome = 1
  case chromeitem = 2
  case covered = 3
  case paint = 4
  case nativeviewdata = 5
  case cliprect = 6
}
enum SceneKind: UInt32 { case button, field, box, image, text }
enum SceneRole: UInt32 {
  case none = 0
  case group = 37
}
enum SceneNativeEvent: UInt32 {
  case activate = 1
  case controlchange, hoverenter, hoverleave, focus, blur, key, submit, load, message,
    intrinsicsize
}
struct NativeTarget { var target: ExactSceneNode }
struct ExactSceneEntry {
  var visit: UInt64
  var node: UInt32
  var outlet: UInt32
  var column: UInt32 = 0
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
struct ExactSceneClipRect { var node: UInt32 }
struct ExactSceneNode {
  var kind = SceneKind.box.rawValue
  var node: UInt32
  var generation: UInt32 = 1
}

@MainActor func barMenu(_ host: SessionView, _ id: UInt32, _ item: UIBarButtonItem) -> UIMenu? {
  nil
}
@MainActor func projectChromeBadge(_ host: SessionView, _ id: UInt32, _ item: UIBarButtonItem) {}
@MainActor func allowZeroScrollSeed() -> Bool { false }
func stringBytes(_ read: (UnsafeMutablePointer<Int>) -> UnsafePointer<UInt8>?) -> String { "" }
func exact_snapshot_side_text(
  _ raw: UnsafeMutableRawPointer?, _ table: UInt32, _ key: UInt64, _ len: UnsafeMutablePointer<Int>
) -> UnsafePointer<UInt8>? {
  len.pointee = 0
  return nil
}

final class Snapshot {
  var raw: UnsafeMutableRawPointer? = nil
  var entries: [ExactSceneEntry] = []
  var chromes: [UInt32: ExactSceneChrome] = [:]
  var nodes: [UInt32: ExactSceneNode] = [:]
  func node(_ id: UInt32) -> ExactSceneNode? { nodes[id] }
  func children(_ id: UInt32) -> [UInt32] { [] }
  func name(_ id: UInt32) -> String { "" }
  func text(_ id: UInt32) -> String { "" }
  func acceptsTarget(_ id: UInt32, generation: UInt32) -> Bool { true }
  func role(_ id: UInt32) -> SceneRole { .none }
  func nativeTarget(_ id: UInt32) -> NativeTarget? { nil }
  func row<T>(_ id: UInt32, _ table: SceneTable) -> T? {
    table == .chrome ? chromes[id] as? T : nil
  }
}

final class ModalState {
  var navigation: [UInt32: UINavigationController] = [:]
}

final class SessionView: UIView {
  var snapshot: Snapshot?
  var views: [UInt32: UIView] = [:]
  var controllers: [UInt64: UIViewController] = [:]
  var navigation: [UInt32: UINavigationController] = [:]
  var modals = ModalState()
  var viewportOutlet: UInt32? = 1
  var modalGroups: [(group: UInt32, entries: [ExactSceneEntry])] = []
  func entryGroups() -> [UInt32: [ExactSceneEntry]] {
    [1: [ExactSceneEntry(visit: 1, node: 10, outlet: 1)]]
  }
  func modalEntryGroups() -> [(group: UInt32, entries: [ExactSceneEntry])] { modalGroups }
  func splitColumnNav(_ outlet: UInt32, _ column: UInt32) -> UINavigationController? { nil }
  func worked(_ kind: String, _ id: UInt32) {}
  func dispatchPress(_ node: UInt32, generation: UInt32, snapshot: Snapshot) {}
  func symbolImage(_ key: String, points: CGFloat = 17) -> UIImage? { nil }
  func testIdentifier(_ id: UInt32) -> String? { nil }
  @discardableResult
  func nativeInput(
    _ target: NativeTarget, _ kind: SceneNativeEvent, value: String, reportError: Bool = true
  ) -> Bool { true }
  func reportNativeIntrinsicSize(_ id: UInt32, _ size: CGSize) {}
  func scheduleDeferredNativeMount(_ id: UInt32, _ container: SceneNativeViewContainer) {}
  func refuse(_ message: String) {
    fputs("REFUSE: \(message)\n", stderr)
    exit(2)
  }
}

private final class ScrollListInstance: ExactNativeInstance {
  let scroll = UIScrollView()
  override var view: ExactNativeView { scroll }
}

private final class PlainBoxInstance: ExactNativeInstance {
  let box = UIView()
  override var view: ExactNativeView { box }
}

private final class ListTestModule: ExactModule {
  override class var views: [String: ExactNativeFactory] {
    [
      "list": ExactNativeFactory(for: ListTestModule.self) { _, _, events in
        ScrollListInstance(events: events)
      },
      "plain": ExactNativeFactory(for: ListTestModule.self) { _, _, events in
        PlainBoxInstance(events: events)
      },
    ]
  }
}

func exactAppModule(_ tag: String) -> (ExactModule.Type, String)? {
  guard let dot = tag.firstIndex(of: "."), String(tag[..<dot]) == "listtest" else { return nil }
  return (ListTestModule.self, String(tag[tag.index(after: dot)...]))
}

// A controller can change the adjusted inset synchronously at nomination.
private final class BarScroll: UIScrollView {
  var band: CGFloat = 13
  var fingerDown = false
  override var isTracking: Bool { fingerDown }
  override var adjustedContentInset: UIEdgeInsets {
    UIEdgeInsets(top: band, left: 0, bottom: 0, right: 0)
  }
}

private final class SpyScrollVC: UIViewController {
  var onSelection: ((BarScroll) -> Void)?
  var topSetCalls: [UIScrollView?] = []
  override func setContentScrollView(_ scrollView: UIScrollView?, for edge: NSDirectionalRectEdge) {
    if edge.contains(.top) { topSetCalls.append(scrollView) }
    super.setContentScrollView(scrollView, for: edge)
    if let scroll = scrollView as? BarScroll { onSelection?(scroll) }
  }
}

@main
@MainActor
struct NativeRootScrollProbeMain {
  static func main() {
    var failures: [String] = []
    func check(_ ok: Bool, _ msg: String) { if !ok { failures.append(msg) } }

    let host = SessionView(frame: CGRect(x: 0, y: 0, width: 390, height: 844))
    let snap = Snapshot()
    snap.nodes[10] = ExactSceneNode(node: 10)
    snap.nodes[20] = ExactSceneNode(node: 20)
    snap.chromes[10] = ExactSceneChrome(node: 10)
    snap.chromes[20] = ExactSceneChrome(node: 20)
    host.snapshot = snap

    let routeVC = SpyScrollVC()
    let routeRoot = UIView(frame: host.bounds)
    routeVC.view = routeRoot
    let nav = UINavigationController(rootViewController: routeVC)
    host.controllers[1] = routeVC
    host.navigation[1] = nav
    // Leave host.views[10] == nil to cover standard viewless route roots (mounted onto c.view).

    let modalVC = SpyScrollVC()
    let modalRoot = UIView(frame: host.bounds)
    modalVC.view = modalRoot
    let modalNav = UINavigationController(rootViewController: modalVC)
    host.controllers[2] = modalVC
    host.modals.navigation[9] = modalNav
    host.modalGroups = [(group: 9, entries: [ExactSceneEntry(visit: 2, node: 20, outlet: 1)])]
    host.views[20] = modalRoot

    // 1. No native scroll container -> nil.
    host.applyNavigationChrome(changed: true, coverage: [])
    check(routeVC.contentScrollView(for: .top) == nil, "empty route must not set contentScrollView")

    // 2. Single native scroll container + non-scroll container -> nominates the lone native scroll
    //    for both primary navigation and modal panel chrome.
    let c1 = SceneNativeViewContainer()
    routeRoot.addSubview(c1)
    try! c1.configure(nodeId: 101, payload: "listtest.list\0{}", sessionView: host, accepted: true)
    let cPlain = SceneNativeViewContainer()
    routeRoot.addSubview(cPlain)
    try! cPlain.configure(
      nodeId: 102, payload: "listtest.plain\0{}", sessionView: host, accepted: true)
    let cm = SceneNativeViewContainer()
    modalRoot.addSubview(cm)
    try! cm.configure(nodeId: 103, payload: "listtest.list\0{}", sessionView: host, accepted: true)

    host.applyNavigationChrome(changed: true, coverage: [])
    let s1 = c1.instance?.view as? UIScrollView
    let sm = cm.instance?.view as? UIScrollView
    check(
      s1 != nil && routeVC.contentScrollView(for: .top) === s1,
      "primary chrome missed lone native root scroll")
    check(
      sm != nil && modalVC.contentScrollView(for: .top) === sm,
      "modal chrome missed lone native root scroll")

    // 3. Explicit chrome.scroll wins over nativeRootScrollView.
    let explicit = BarScroll()
    explicit.contentSize = CGSize(width: 800, height: 1200)
    explicit.contentOffset = CGPoint(x: 24, y: -explicit.adjustedContentInset.top)
    routeVC.onSelection = { $0.band = 91 }
    host.views[50] = explicit
    snap.chromes[10]?.scroll = 50
    host.applyNavigationChrome(changed: true, coverage: [])
    check(
      routeVC.contentScrollView(for: .top) === explicit,
      "explicit navigationScroll must override nativeRootScrollView")

    check(
      explicit.contentOffset == CGPoint(x: 24, y: -91),
      "nomination lost the top edge when the adjusted inset grew")
    explicit.contentOffset.y = 76
    routeVC.onSelection = { $0.band = 55 }
    host.applyNavigationChrome(changed: true, coverage: [])
    check(explicit.contentOffset.y == 76, "nomination moved an interior reader")
    explicit.contentOffset.y = -55
    routeVC.onSelection = {
      $0.band = 88
      $0.contentOffset.y = 12
    }
    host.applyNavigationChrome(changed: true, coverage: [])
    check(explicit.contentOffset.y == 12, "nomination overwrote a controller scroll")
    explicit.contentOffset.y = -88
    explicit.fingerDown = true
    routeVC.onSelection = { $0.band = 42 }
    host.applyNavigationChrome(changed: true, coverage: [])
    check(explicit.contentOffset.y == -88, "nomination interrupted tracking")
    explicit.fingerDown = false
    explicit.frame = CGRect(x: 0, y: 0, width: 402, height: 874)
    explicit.contentSize.height = 776
    explicit.contentOffset = CGPoint(x: 24, y: -42)
    routeVC.onSelection = {
      $0.band = 150
      $0.contentOffset.y = -120
    }
    host.applyNavigationChrome(changed: true, coverage: [])
    check(explicit.contentOffset.y == -120, "nomination overwrote a controller scroll")
    explicit.band = 42
    explicit.contentOffset.y = -42
    routeVC.onSelection = {
      $0.band = 150
      $0.contentOffset.y = -98
    }
    host.applyNavigationChrome(changed: true, coverage: [])
    check(
      explicit.contentOffset == CGPoint(x: 24, y: -150),
      "nomination pinned a previously fitting document to its end")
    routeVC.onSelection = nil

    // 4. Two native scroll containers -> ambiguous, returns nil.
    snap.chromes[10]?.scroll = 0
    let c2 = SceneNativeViewContainer()
    routeRoot.addSubview(c2)
    try! c2.configure(nodeId: 104, payload: "listtest.list\0{}", sessionView: host, accepted: true)
    host.applyNavigationChrome(changed: true, coverage: [])
    check(
      routeVC.contentScrollView(for: .top) == nil,
      "ambiguous native scroll siblings must return nil")

    // 4b. Ordinary UIScrollView sibling delta transitions (nested -> direct -> nested,
    //     direct -> removed) for both primary and modal routes, gated by affectsNativeRootScroll
    //     so omitting ordinary UIScrollView from chrome invalidation fails loudly.
    c2.removeFromSuperview()
    host.applyNavigationChrome(changed: true, coverage: [])
    check(routeVC.topSetCalls.last ?? nil === s1, "removing second native list must restore s1")

    let wrapper = UIView()
    let ordinaryScroll = UIScrollView()
    wrapper.addSubview(ordinaryScroll)
    routeRoot.addSubview(wrapper)
    host.applyNavigationChrome(changed: affectsNativeRootScroll(host, wrapper), coverage: [])
    check(
      routeVC.topSetCalls.last ?? nil === s1,
      "nested ordinary scroll inside wrapper must preserve lone native scroll s1")

    // Move ordinary scroll directly beside native list on primary route.
    let beforePrimary = ordinaryScroll.superview
    routeRoot.addSubview(ordinaryScroll)
    let primaryReparentChanged =
      affectsNativeRootScroll(host, ordinaryScroll) && ordinaryScroll.superview !== beforePrimary
    routeVC.topSetCalls.removeAll()
    host.applyNavigationChrome(changed: primaryReparentChanged, coverage: [])
    check(
      routeVC.topSetCalls.count == 1 && routeVC.topSetCalls.last! == nil,
      "reparenting ordinary scroll beside native list must explicitly clear primary top scroll")

    // Move ordinary scroll back into wrapper on primary route.
    let beforeNested = ordinaryScroll.superview
    wrapper.addSubview(ordinaryScroll)
    let nestedReparentChanged =
      affectsNativeRootScroll(host, ordinaryScroll) && ordinaryScroll.superview !== beforeNested
    routeVC.topSetCalls.removeAll()
    host.applyNavigationChrome(changed: nestedReparentChanged, coverage: [])
    check(
      routeVC.topSetCalls.count == 1 && routeVC.topSetCalls.last! === s1,
      "reparenting ordinary scroll back into wrapper must restore primary s1")

    // Direct sibling on modal route, then removal.
    let modalScroll = UIScrollView()
    let beforeModal = modalScroll.superview
    modalRoot.addSubview(modalScroll)
    let modalAddChanged =
      affectsNativeRootScroll(host, modalScroll) && modalScroll.superview !== beforeModal
    modalVC.topSetCalls.removeAll()
    host.applyNavigationChrome(changed: modalAddChanged, coverage: [])
    check(
      modalVC.topSetCalls.count == 1 && modalVC.topSetCalls.last! == nil,
      "direct ordinary scroll beside modal native list must explicitly clear modal top scroll")
    let modalRemoveChanged = affectsNativeRootScroll(host, modalScroll)
    modalScroll.removeFromSuperview()
    modalVC.topSetCalls.removeAll()
    host.applyNavigationChrome(changed: modalRemoveChanged, coverage: [])
    check(
      modalVC.topSetCalls.count == 1 && modalVC.topSetCalls.last! === sm,
      "removing direct ordinary scroll sibling must restore modal native scroll sm")
    wrapper.removeFromSuperview()

    // 5. Direct SceneNativeViewContainer route root (views[10] is the container itself).
    let direct = SceneNativeViewContainer()
    try! direct.configure(
      nodeId: 105, payload: "listtest.list\0{}", sessionView: host, accepted: true)
    host.views[10] = direct
    host.applyNavigationChrome(changed: true, coverage: [])
    let sDirect = direct.instance?.view as? UIScrollView
    check(
      sDirect != nil && routeVC.contentScrollView(for: .top) === sDirect,
      "direct native scroll route root must be nominated")

    host.disposeAllNativeViews()
    if failures.isEmpty {
      print("NATIVE_ROOT_SCROLL_PASSED")
      exit(0)
    }
    for f in failures { fputs("FAIL: \(f)\n", stderr) }
    exit(2)
  }
}
