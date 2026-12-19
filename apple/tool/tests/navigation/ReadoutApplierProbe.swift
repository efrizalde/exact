import Foundation
import UIKit

enum SceneTier: UInt32 {
  case nothing = 0
  case layer = 1
  case view = 2
}
enum SceneTable: UInt32 {
  case node = 0
  case chrome = 1
  case chromeitem = 2
  case covered = 3
  case paint = 4
  case text = 5
  case entry = 6
  case label = 7
  case authored = 8
  case nativeviewdata = 9
}
enum SceneKind: UInt32 {
  case box = 0
  case text = 1
  case button = 2
  case field = 3
  case image = 4
  case progress = 5
  case `switch` = 6
  case nativeview = 7
  case video = 8
  case canvas = 9
  case file = 10
  case date = 11
  case time = 12
  case select = 13
}
struct RoleAccess {
  var element: Bool = true
  var container: UIAccessibilityContainerType = .none
  var traits: UIAccessibilityTraits = []
  var modal: Bool = false
  var named: Bool = false
  var percent: Bool = false
}
enum SceneRole: UInt32 {
  case none = 0
  case text = 1
  case status = 2
  case list = 3
  case listitem = 4
  case alert = 5
  case separator = 6
  case button = 7
  case group = 8
  case image = 9
  var control: Bool { self == .button }
  var traits: UIAccessibilityTraits {
    switch self {
    case .text, .status: return .staticText
    case .button: return .button
    default: return []
    }
  }
  func traits(for _: UInt32?) -> UIAccessibilityTraits { traits }
  var access: RoleAccess? { nil }
}
enum SceneFlag {
  static let pressable: UInt32 = 1 << 0
  static let disabled: UInt32 = 1 << 1
  static let editable: UInt32 = 1 << 2
  static let scrolls: UInt32 = 1 << 3
  static let fieldMultiline: UInt32 = 1 << 4
  static let authoredInert: UInt32 = 1 << 5
  static let layoutRtl: UInt32 = 1 << 6
  static let stickyTopHeader: UInt32 = 1 << 30
}
enum SceneState {
  static let hidden: UInt32 = 1 << 0
  static let valued: UInt32 = 1 << 1
  static let livePolite: UInt32 = 1 << 2
  static let liveAssertive: UInt32 = 1 << 3
  static let liveOff: UInt32 = 1 << 4
  static let displayNone: UInt32 = 1 << 5
  static let vertical: UInt32 = 1 << 6
  static let selected: UInt32 = 1 << 7
}
func stateTraits(_ state: UInt32) -> UIAccessibilityTraits {
  state & SceneState.selected != 0 ? .selected : []
}
func argument(_ name: String) -> String? { name == "--observe-status" ? "probe" : nil }

struct ExactSceneHeader {
  var revision: UInt64 = 1
  var whole: UInt32 = 1
  var roots: UInt32 = 1
  var tables: UInt64 = 0
}
struct ExactSceneNode {
  var node: UInt32
  var generation: UInt32 = 1
  var tier: SceneTier = .view
  var kind: UInt32 = SceneKind.box.rawValue
  var flags: UInt32 = 0
  var children_offset: UInt32 = 0
  var children_count: UInt32 = 0
  var x: Float = 0
  var y: Float = 0
  var width: Float = 0
  var height: Float = 0
  var frame: CGRect {
    CGRect(x: CGFloat(x), y: CGFloat(y), width: CGFloat(width), height: CGFloat(height))
  }
}
enum ScenePresentation: UInt32 { case push = 0 }
struct ExactSceneEntry {
  var visit: UInt64
  var node: UInt32
  var outlet: UInt32
  var route: UInt32 = 0
  var presentation: UInt32 = 0
  var column: UInt32 = 0
}
struct ExactSceneAuthored {
  var node: UInt32
  var role: UInt32 = 0
  var state: UInt32 = 0
  var value: UInt32 = 0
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
struct ExactSceneRemoval {
  var table: UInt32
  var key: UInt64
}
struct ExactScenePaint {
  var node: UInt32 = 0
  var background_light: UInt32 = 0
  var background_dark: UInt32 = 0
  var top_left_x: Float = 0
  var top_left_y: Float = 0
  var top_right_x: Float = 0
  var top_right_y: Float = 0
  var bottom_right_x: Float = 0
  var bottom_right_y: Float = 0
  var bottom_left_x: Float = 0
  var bottom_left_y: Float = 0
}
struct ExactSceneText { var node: UInt32 }

typealias Revision = SceneRevision
final class SceneRevision {
  var header = ExactSceneHeader()
  var nodes: [ExactSceneNode] = []
  var children: [UInt32] = []
  var entries: [ExactSceneEntry] = []
  var roles: [ExactSceneAuthored] = []
  var presented: [UInt32] = []
  var removals: [ExactSceneRemoval] = []
  var chrome: [ExactSceneChrome] = []
  var chrome_items: [ExactSceneChromeItem] = []
  var covered: [ExactSceneCovered] = []
  var texts: [ExactSceneText] = []
  var paints: [ExactScenePaint] = []
  var nodeChildren: [UInt32: [UInt32]] = [:]
  var nextSpec: [UInt32: String] = [:]
  var nextText: [UInt32: String] = [:]
  var nextCoveredRoutes: Set<UInt32>?
  func children(of n: ExactSceneNode) -> [UInt32] { nodeChildren[n.node] ?? [] }
}

final class FakeSideStore {
  var texts: [UInt64: String] = [:]
  var lastData: NSData?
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
  let store = Unmanaged<FakeSideStore>.fromOpaque(raw).takeUnretainedValue()
  let bytes = Array((store.texts[(UInt64(table) << 32) | key] ?? "").utf8)
  len.pointee = bytes.count
  guard !bytes.isEmpty else { return nil }
  let data = NSData(bytes: bytes, length: bytes.count)
  store.lastData = data
  return data.bytes.assumingMemoryBound(to: UInt8.self)
}
func exact_snapshot_text(
  _ raw: UnsafeMutableRawPointer?, _ id: UInt32, _ len: UnsafeMutablePointer<Int>
) -> UnsafePointer<UInt8>? {
  len.pointee = 0
  return nil
}
func exact_snapshot_row(
  _ raw: UnsafeMutableRawPointer?, _ table: UInt32, _ key: UInt64
) -> UnsafeRawPointer? { nil }

final class Snapshot {
  let store = FakeSideStore()
  var raw: UnsafeMutableRawPointer? { Unmanaged.passUnretained(store).toOpaque() }
  var header = ExactSceneHeader()
  var all: [UInt32] = []
  var order: [UInt32] { all }
  var nodes: [UInt32: ExactSceneNode] = [:]
  var kids: [UInt32: [UInt32]] = [:]
  var parents: [UInt32: Int64] = [:]
  var entries: [ExactSceneEntry] = []
  var chromes: [UInt32: ExactSceneChrome] = [:]
  var chromeItems: [UInt32: ExactSceneChromeItem] = [:]
  var covered: [UInt32: ExactSceneCovered] = [:]
  var coveredRoutes: Set<UInt32> = []
  var authoredRows: [UInt32: ExactSceneAuthored] = [:]
  var roleMap: [UInt32: SceneRole] = [:]
  var texts: [UInt32: String] = [:]
  var names: [UInt32: String] = [:]
  var hasModal = false

  func node(_ id: UInt32) -> ExactSceneNode? { nodes[id] }
  func node(_ id: Int64) -> ExactSceneNode? { id >= 0 ? nodes[UInt32(id)] : nil }
  func children(_ id: UInt32) -> [UInt32] { kids[id] ?? [] }
  func parent(_ id: UInt32) -> Int64 { parents[id] ?? -1 }
  func parent(_ id: Int64) -> Int64 { id >= 0 ? (parents[UInt32(id)] ?? -1) : -1 }
  func text(_ id: UInt32) -> String { texts[id] ?? "" }
  func name(_ id: UInt32) -> String { names[id] ?? texts[id] ?? "" }
  func font(_ id: UInt32) -> Float? { nil }
  func role(_ id: UInt32) -> SceneRole { roleMap[id] ?? .none }
  func place(_ id: UInt32) -> Int? { all.firstIndex(of: id) }
  func nativeTarget(_ id: UInt32) -> UInt32? { id }
  func acceptsTarget(_ id: UInt32, generation: UInt32) -> Bool { true }
  func pixelRect(_ box: CGRect, in parent: Int64) -> CGRect { box }
  func subtree(_ roots: [UInt32]) -> [UInt32] {
    var out: [UInt32] = []
    var stack = Array(roots.reversed())
    while let id = stack.popLast() {
      out.append(id)
      stack.append(contentsOf: children(id).reversed())
    }
    return out
  }
  func inert(_ id: UInt32) -> Bool {
    var at = Int64(id)
    while at >= 0 {
      let u = UInt32(at)
      if coveredRoutes.contains(u) { return true }
      if let n = nodes[u], n.flags & SceneFlag.authoredInert != 0 { return true }
      if let c = covered[u], c.whole != 0 { return true }
      at = parent(u)
    }
    return false
  }
  func row<T>(_ id: UInt32, _ table: SceneTable) -> T? {
    switch table {
    case .chrome: return chromes[id] as? T
    case .chromeitem: return chromeItems[id] as? T
    case .covered: return covered[id] as? T
    case .authored: return authoredRows[id] as? T
    default: return nil
    }
  }
  func apply(_ rev: SceneRevision) throws {
    header = rev.header
    if rev.header.whole != 0 {
      nodes.removeAll()
      kids.removeAll()
      parents.removeAll()
      chromes.removeAll()
      chromeItems.removeAll()
      covered.removeAll()
      authoredRows.removeAll()
    }
    for r in rev.removals {
      let id = UInt32(truncatingIfNeeded: r.key)
      switch r.table {
      case SceneTable.node.rawValue:
        nodes.removeValue(forKey: id)
        kids.removeValue(forKey: id)
        parents.removeValue(forKey: id)
        chromeItems.removeValue(forKey: id)
        authoredRows.removeValue(forKey: id)
      case SceneTable.entry.rawValue:
        entries.removeAll { $0.visit == r.key }
      case SceneTable.chrome.rawValue: chromes.removeValue(forKey: id)
      case SceneTable.chromeitem.rawValue: chromeItems.removeValue(forKey: id)
      case SceneTable.covered.rawValue: covered.removeValue(forKey: id)
      case SceneTable.authored.rawValue: authoredRows.removeValue(forKey: id)
      default: break
      }
    }
    for e in rev.entries {
      entries.removeAll { $0.visit == e.visit }
      entries.append(e)
    }
    for n in rev.nodes {
      nodes[n.node] = n
      let ch = rev.children(of: n)
      kids[n.node] = ch
      for c in ch { parents[c] = Int64(n.node) }
    }
    for r in rev.children.prefix(Int(rev.header.roots)) { parents[r] = -1 }
    for c in rev.chrome { chromes[c.node] = c }
    for item in rev.chrome_items { chromeItems[item.node] = item }
    for cov in rev.covered { covered[cov.node] = cov }
    for a in rev.roles { authoredRows[a.node] = a }
    if let nextCovered = rev.nextCoveredRoutes { coveredRoutes = nextCovered }
    for (id, spec) in rev.nextSpec {
      store.texts[(UInt64(SceneTable.chromeitem.rawValue) << 32) | UInt64(id)] = spec
    }
    for (id, t) in rev.nextText { texts[id] = t }
    all = subtree(Array(rev.children.prefix(Int(rev.header.roots))))
  }
  func updateGrid(_ rev: SceneRevision, _ scale: CGFloat, _ geometry: inout [UInt32]) {}
}

final class ModalState {
  var navigation: [UInt32: UINavigationController] = [:]
}
final class PlatformBox: UIView {}
final class PlatformLabel: UILabel {}
final class PlatformControl: UIControl {}
final class PlatformScroll: UIScrollView {}
final class SceneProgressView: UIProgressView {}
final class SceneActivityIndicator: UIActivityIndicatorView {}
typealias RowRecyclePlan = [(old: UInt32, new: UInt32)]
typealias RecycledViews = [(new: UInt32, view: UIView?, layer: CALayer?)]

@MainActor func barMenu(_ host: SessionView, _ id: UInt32, _ item: UIBarButtonItem) -> UIMenu? {
  nil
}
@MainActor func resultParent(_ host: SessionView, _ id: UInt32) -> UIView? { nil }
@MainActor func allowZeroScrollSeed() -> Bool { false }
@MainActor func nativeSearchField(_ view: UIView?) -> Bool { false }
@MainActor func applySearchGate(_ view: UIView, _ scene: Snapshot, _ node: ExactSceneNode) {}
@MainActor func prepareHeaderSearch(
  _ host: SessionView, _ scene: Snapshot, _ revision: SceneRevision, _ changed: Bool,
  _ touched: inout Set<UInt32>, _ gates: inout Set<UInt32>, _ geometry: inout [UInt32]
) {}
@MainActor func prepareRowRasterApply(
  _ host: SessionView, _ scene: Snapshot, _ touched: inout Set<UInt32>, _ gates: inout Set<UInt32>,
  _ geometry: inout [UInt32], _ replaced: inout [UInt32], _ reordered: inout [UInt32],
  _ movedChildren: inout [UInt32], _ removed: [UInt32]
) {}
@MainActor func vectorAccessibilitySeed(_ view: UIView) {}
@MainActor func applyScrollIndicators(_ view: UIView, _ node: ExactSceneNode) {}
@MainActor func applyTextAreaGate(
  _ host: SessionView, _ view: UIView, enabled: Bool, node: ExactSceneNode
) {}
@MainActor func applyTextSelection(
  _ host: SessionView, _ id: UInt32, _ view: UIView, _ enabled: Bool
) {}
@MainActor func refreshFitDetents(_ host: SessionView, _ geometry: [UInt32]) {}
@MainActor func addVectorTouched(_ touched: inout Set<UInt32>, _ rev: Revision, _ snap: Snapshot) {}
@MainActor func addGlyphTextTouched(_ touched: inout Set<UInt32>, _ rev: Revision) {}
@MainActor func bindSpringLink(_ host: SessionView, _ view: UIView, _ node: ExactSceneNode?) {}
@MainActor func bindDragLink(_ host: SessionView, _ view: UIView, _ node: ExactSceneNode?) {}
@MainActor func bindLinkMenu(_ host: SessionView, _ view: UIView, _ node: ExactSceneNode?) {}
@MainActor func detachGestureBridge(_ id: UInt32) {}

struct ScrollPositionWrites {
  init(_ revision: Revision, _ snapshot: Snapshot, replacing ids: [UInt32]) {}
  func apply(to host: SessionView) {}
}
@MainActor func settleFoldDisplay(_ host: SessionView) {}

final class SessionView: UIView {
  func viewShapeFlags() -> UInt32 {
    SceneFlag.pressable | SceneFlag.scrolls | SceneFlag.fieldMultiline
  }
  var session: UnsafeMutableRawPointer?
  var snapshot: Snapshot?
  var views: [UInt32: UIView] = [:]
  var controllers: [UInt64: UIViewController] = [:]
  var navigation: [UInt32: UINavigationController] = [:]
  var modals = ModalState()
  var mountedRoots: [UInt32] = []
  var entryByNode: [UInt32: ExactSceneEntry] = [:]
  var accessCustom: Set<UInt32> = []
  var accessObjects: [UInt32: (UInt32, UIAccessibilityElement)] = [:]
  var presentedStates: [UInt32: UInt32] = [:]
  var liveRegionCadence: [UInt32: (TimeInterval, String)] = [:]
  var containerAccess: Set<ObjectIdentifier> = []
  var openModal: UInt32?
  var failure: UIView?
  var bodyFont: UIFont?
  var orderIndex: [ObjectIdentifier: [ObjectIdentifier: Int]]?
  var orderKeeps: [ObjectIdentifier: Set<ObjectIdentifier>] = [:]
  var pooledViews: [UIView] = []
  var announced: [String] = []
  var viewportOutlet: UInt32? = 1

  func observeStatusProjection(_ observation: String) {}
  func observeStatusArgument(
    _ observation: String?, _ text: String, _ attributes: [NSAttributedString.Key: Any]
  ) -> NSAttributedString {
    announced.append(text)
    return NSAttributedString(string: text, attributes: attributes)
  }

  var objectIDs: [UInt32] { Array(views.keys) }
  func entryGroups() -> [UInt32: [ExactSceneEntry]] { [1: snapshot?.entries ?? []] }
  func modalEntryGroups() -> [(group: UInt32, entries: [ExactSceneEntry])] { [] }
  func splitColumnNav(_ outlet: UInt32, _ column: UInt32) -> UINavigationController? { nil }
  func entryContent(_ entry: ExactSceneEntry) -> CGRect { .zero }
  func finishPendingPops() {}
  func retireNavigationView(_ view: UIView) -> Bool { false }
  func presentEntries(animatePush: Bool) throws {}
  func layoutEntries() {}
  func retainDepartingLayers(
    _ removed: Set<UInt64>, replacing: [ExactSceneEntry], with: Snapshot, animated: Bool
  ) {}
  func worked(_ kind: String, _ id: UInt32) {}
  func dispatchPress(_ node: UInt32, generation: UInt32, snapshot: Snapshot) {}
  func symbolImage(_ key: String, points: CGFloat = 17) -> UIImage? { nil }
  func packedColour(_ light: UInt32, _ dark: UInt32) -> UIColor { .clear }
  func clearDepartingLayers() {}
  func prepareRowRecycle(_ scene: Snapshot, _ rev: SceneRevision, _ removed: [UInt32])
    -> RowRecyclePlan
  { [] }
  func detachRecycledViews(_ plan: RowRecyclePlan) -> RecycledViews { [] }
  func recycledPairedChildren(_ plan: RowRecyclePlan, _ snapshot: Snapshot) -> Set<UInt32> { [] }
  func adoptRecycledViews(_ recycled: RecycledViews) {}
  func poolRemovedView(_ id: UInt32, _ view: UIView) -> Bool {
    pooledViews.append(view)
    view.removeFromSuperview()
    return true
  }
  func takePooledView(_ type: UIView.Type) -> UIView? { nil }
  func isNonInteractiveTextView(_ view: UIView) -> Bool { view is UILabel }
  func applyNativeAppearances(_ touched: Set<UInt32>, _ gates: Set<UInt32>) {}
  func updateDocumentTitle(contextChanged: Bool, revision: SceneRevision) {}
  func headingFont(_ id: UInt32) -> UIFont? { nil }
  func styledFont(_ id: UInt32, _ font: UIFont) -> UIFont { font }
  func mountOrder(_ ids: [UInt32]) -> [UInt32] { ids }
  func syncReorderScene() {}
  func baseAccessibility(_ root: UInt32?, forAutomation: Bool) -> [Any] { [] }
  func canvasViewType() -> UIView.Type? { nil }
  func tier2TextViewType(_ id: UInt32) -> UIView.Type? { nil }
  func updateHover(_ view: UIView, _ node: ExactSceneNode) {}
  func style(_ id: UInt32) {}
  func applyLabel(_ label: UILabel, _ id: UInt32) { label.text = snapshot?.text(id) }
  func controlFace(_ id: UInt32) {}
  func vectorFace(_ id: UInt32) {}
  func hrefFace(_ id: UInt32) {}
  func gestureFace(_ id: UInt32) {}
  func imageFace(_ id: UInt32) {}
  func worldFace(_ id: UInt32) {}
  func glyphTextFace(_ id: UInt32) {}
  func frameView(_ view: UIView, _ frame: CGRect) { view.frame = frame }
  func locateScrollInset(_ id: UInt32, under target: UIView) {}
  @objc func press(_ sender: UIControl) {}
}

@MainActor @inline(__always) private func chromeOwnsReadoutView<T: UIView>(
  _: T, _: UInt32, _: UIView
) -> Bool { false }

@main
@MainActor
struct ReadoutApplierProbeMain {
  static func main() {
    var failures: [String] = []
    func check(_ ok: Bool, _ msg: String) { if !ok { failures.append(msg) } }

    let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 390, height: 844))
    let host = SessionView(frame: window.bounds)
    window.addSubview(host)
    window.isHidden = false

    let snap = Snapshot()
    snap.entries = [ExactSceneEntry(visit: 1, node: 20, outlet: 1)]
    snap.roleMap = [27: .status, 28: .status, 23: .button]
    host.snapshot = snap
    let vc = UIViewController()
    let nav = UINavigationController(rootViewController: vc)
    host.controllers[1] = vc
    host.navigation[1] = nav
    window.rootViewController = nav

    // Frame 1: route 20 -> header 21 (Covered) -> trailing progress readout 27, leading text readout 28, button 23.
    let r1 = SceneRevision()
    r1.header = ExactSceneHeader(revision: 1, whole: 1, roots: 1)
    r1.children = [20]
    r1.entries = [ExactSceneEntry(visit: 1, node: 20, outlet: 1)]
    r1.nodes = [
      ExactSceneNode(node: 20, kind: SceneKind.box.rawValue, width: 390, height: 844),
      ExactSceneNode(node: 21, kind: SceneKind.box.rawValue, width: 390, height: 44),
      ExactSceneNode(node: 27, kind: SceneKind.progress.rawValue, width: 0, height: 0),
      ExactSceneNode(node: 28, kind: SceneKind.text.rawValue, width: 0, height: 0),
      ExactSceneNode(
        node: 23, kind: SceneKind.button.rawValue, flags: SceneFlag.pressable, width: 0, height: 0),
    ]
    r1.nodeChildren = [20: [21], 21: [28, 27, 23]]
    r1.chrome = [ExactSceneChrome(node: 20, bar: 1, header: 21)]
    r1.covered = [ExactSceneCovered(node: 21, whole: 1)]
    r1.chrome_items = [
      ExactSceneChromeItem(node: 28, route: 20, header: 21, ordinal: 0, flags: chromeReadoutFlag),
      ExactSceneChromeItem(
        node: 27, route: 20, header: 21, ordinal: 0, flags: 1 | chromeReadoutFlag),
      ExactSceneChromeItem(node: 23, route: 20, header: 21, ordinal: 1, flags: 1),
    ]
    r1.nextSpec = [27: "0:0:7:Loading", 28: "4:Live0:0:", 23: "4:Done0:0:"]
    r1.nextText = [28: "Live"]
    _ = try! host.apply(r1)
    window.layoutIfNeeded()
    nav.view.layoutIfNeeded()
    nav.navigationBar.layoutIfNeeded()

    func checkPresentedInBar(_ view: UIView, _ label: String) {
      nav.view.layoutIfNeeded()
      nav.navigationBar.layoutIfNeeded()
      let inBar = nav.navigationBar.convert(view.bounds, from: view)
      check(
        view.window === window && view.isDescendant(of: nav.navigationBar) && !view.isHidden
          && view.bounds.width > 0 && view.bounds.height > 0
          && !nav.navigationBar.bounds.intersection(inBar).isEmpty,
        "\(label) must be visible with non-empty bounds inside navigation bar")
    }

    guard let headerView = host.views[21], let spinner = host.views[27] as? UIActivityIndicatorView,
      let statusLabel = host.views[28] as? PlatformLabel
    else {
      fputs("FAIL: Frame 1 did not create header and readout views\n", stderr)
      exit(2)
    }
    let bar = vc.navigationItem
    let barSpinner = bar.rightBarButtonItems?.first { $0.customView === spinner }
    let barLabel = bar.leftBarButtonItems?.first { $0.customView === statusLabel }
    check(barSpinner != nil, "Frame 1 must mount readout spinner into navigation bar")
    check(barLabel != nil, "Frame 1 must mount readout label into navigation bar")
    checkPresentedInBar(spinner, "Frame 1 spinner")
    checkPresentedInBar(statusLabel, "Frame 1 statusLabel")
    check(!spinner.isUserInteractionEnabled, "passive readout must not be user-interactive")
    check(
      !spinner.accessibilityElementsHidden && !statusLabel.accessibilityElementsHidden,
      "mounted passive readout stayed accessibilityElementsHidden under covered header")
    #if STATUS_ANNOUNCEMENTS
      check(
        host.announced == ["Live"],
        "Frame 1 must announce visible header status readout once (got \(host.announced))")
    #endif
    if #available(iOS 26, *) {
      check(
        barSpinner?.hidesSharedBackground == true,
        "refreshChromeBadges must preserve hidesSharedBackground after apply")
    }

    // Frame 2: geometry change on 27 + text-only update on 28 (exercises presentAccess on 28 without gates).
    if let prev = host.liveRegionCadence[28] { host.liveRegionCadence[28] = (0, prev.1) }
    let r2 = SceneRevision()
    r2.header = ExactSceneHeader(revision: 2, whole: 0, roots: 1)
    r2.children = [20]
    r2.nodes = [
      ExactSceneNode(node: 27, kind: SceneKind.progress.rawValue, x: 4, width: 20, height: 20),
      ExactSceneNode(node: 28, kind: SceneKind.text.rawValue, width: 0, height: 0),
    ]
    r2.nodeChildren = [27: [], 28: []]
    r2.texts = [ExactSceneText(node: 28)]
    r2.nextText = [28: "Synced"]
    _ = try! host.apply(r2)
    check(
      spinner.superview !== headerView && chromeOwnsReadoutView(host, 27, spinner),
      "subsequent mount reparented bar-owned readout into header")
    check(
      statusLabel.text == "Synced" && bar.leftBarButtonItems?.first === barLabel,
      "text update must keep same bar item with updated text")
    checkPresentedInBar(statusLabel, "Frame 2 updated statusLabel")
    check(
      !statusLabel.accessibilityElementsHidden,
      "presentAccess on readout text update must keep accessibilityElementsHidden false")
    #if STATUS_ANNOUNCEMENTS
      check(
        host.announced == ["Live", "Synced"],
        "status readout text change must post announcement (got \(host.announced))")
      // Repeat same text -> no duplicate announcement.
      let r2dup = SceneRevision()
      r2dup.header = ExactSceneHeader(revision: 20, whole: 0, roots: 1)
      r2dup.children = [20]
      r2dup.texts = [ExactSceneText(node: 28)]
      r2dup.nextText = [28: "Synced"]
      _ = try! host.apply(r2dup)
      check(
        host.announced == ["Live", "Synced"],
        "repeated status text must not re-announce (got \(host.announced))")
    #endif

    // Frame 3: in-place view class replacement (UIActivityIndicatorView -> UIProgressView) without
    // ChromeItem change must re-project the bar item and NOT pool the old bar-owned view.
    host.pooledViews.removeAll()
    let r3 = SceneRevision()
    r3.header = ExactSceneHeader(revision: 3, whole: 0, roots: 1)
    r3.children = [20]
    r3.nodes = [
      ExactSceneNode(node: 27, kind: SceneKind.progress.rawValue, width: 0, height: 0)
    ]
    r3.roles = [
      ExactSceneAuthored(node: 27, role: SceneRole.status.rawValue, state: SceneState.valued)
    ]
    r3.nodeChildren = [27: []]
    _ = try! host.apply(r3)
    guard let progressView = host.views[27] as? UIProgressView else {
      fputs("FAIL: Frame 3 did not replace spinner with progress view\n", stderr)
      exit(2)
    }
    check(
      bar.rightBarButtonItems?.contains(where: { $0.customView === progressView }) == true,
      "in-place readout view replacement did not re-project bar item")
    checkPresentedInBar(progressView, "Frame 3 progressView")
    check(
      !progressView.accessibilityElementsHidden,
      "replaced readout view must stay accessible under covered header")
    check(
      !host.pooledViews.contains(where: { $0 === spinner }),
      "replaced bar-owned readout view was pooled")

    // Frame 4: synthetic Snapshot route coverage (without presenting a covering controller).
    if let prev = host.liveRegionCadence[28] { host.liveRegionCadence[28] = (0, prev.1) }
    let r4a = SceneRevision()
    r4a.header = ExactSceneHeader(revision: 4, whole: 0, roots: 1)
    r4a.children = [20]
    r4a.entries = [ExactSceneEntry(visit: 2, node: 30, outlet: 1)]
    r4a.texts = [ExactSceneText(node: 28)]
    r4a.nextText = [28: "HiddenWhileCovered."]
    r4a.nextCoveredRoutes = [20]
    _ = try! host.apply(r4a)
    check(
      progressView.accessibilityElementsHidden && statusLabel.accessibilityElementsHidden,
      "covered route must mark passive readout accessibilityElementsHidden")
    #if STATUS_ANNOUNCEMENTS
      check(
        host.announced == ["Live", "Synced"],
        "covered route must suppress status readout announcement (got \(host.announced))")
    #endif
    let r4b = SceneRevision()
    r4b.header = ExactSceneHeader(revision: 5, whole: 0, roots: 1)
    r4b.children = [20]
    r4b.removals = [ExactSceneRemoval(table: SceneTable.entry.rawValue, key: 2)]
    r4b.nextCoveredRoutes = []
    _ = try! host.apply(r4b)
    check(
      !progressView.accessibilityElementsHidden && !statusLabel.accessibilityElementsHidden,
      "uncovering route must restore passive readout accessibility")
    #if STATUS_ANNOUNCEMENTS
      check(
        host.announced == ["Live", "Synced", "HiddenWhileCovered."],
        "uncovering route must announce revealed status readout once (got \(host.announced))")
      // Authored inert and liveOff must suppress announcements even when bar-owned.
      let beforeSupp = host.announced.count
      if let prev = host.liveRegionCadence[28] { host.liveRegionCadence[28] = (0, prev.1) }
      let r4c = SceneRevision()
      r4c.header = ExactSceneHeader(revision: 51, whole: 0, roots: 1)
      r4c.children = [20]
      r4c.nodes = [
        ExactSceneNode(
          node: 28, kind: SceneKind.text.rawValue, flags: SceneFlag.authoredInert, width: 0,
          height: 0)
      ]
      r4c.nodeChildren = [28: []]
      r4c.texts = [ExactSceneText(node: 28)]
      r4c.nextText = [28: "AuthoredInert."]
      _ = try! host.apply(r4c)
      check(
        host.announced.count == beforeSupp,
        "authored inert status readout must not announce (got \(host.announced))")
      if let prev = host.liveRegionCadence[28] { host.liveRegionCadence[28] = (0, prev.1) }
      let r4d = SceneRevision()
      r4d.header = ExactSceneHeader(revision: 52, whole: 0, roots: 1)
      r4d.children = [20]
      r4d.nodes = [ExactSceneNode(node: 28, kind: SceneKind.text.rawValue, width: 0, height: 0)]
      r4d.nodeChildren = [28: []]
      r4d.roles = [
        ExactSceneAuthored(node: 28, role: SceneRole.status.rawValue, state: SceneState.liveOff)
      ]
      r4d.texts = [ExactSceneText(node: 28)]
      r4d.nextText = [28: "LiveOff."]
      _ = try! host.apply(r4d)
      check(
        host.announced.count == beforeSupp,
        "aria-live=off status readout must not announce (got \(host.announced))")
      let r4e = SceneRevision()
      r4e.header = ExactSceneHeader(revision: 53, whole: 0, roots: 1)
      r4e.children = [20]
      r4e.roles = [ExactSceneAuthored(node: 28, role: SceneRole.status.rawValue, state: 0)]
      r4e.texts = [ExactSceneText(node: 28)]
      r4e.nextText = [28: "Synced"]
      _ = try! host.apply(r4e)
    #endif

    // Frame 5: drop ChromeItem for 27 while header 21 remains covered -> removed from bar, remounted, and hidden.
    let r5 = SceneRevision()
    r5.header = ExactSceneHeader(revision: 6, whole: 0, roots: 1)
    r5.children = [20]
    r5.removals = [ExactSceneRemoval(table: SceneTable.chromeitem.rawValue, key: 27)]
    _ = try! host.apply(r5)
    check(
      bar.rightBarButtonItems?.contains(where: { $0.customView === progressView }) != true,
      "dropping readout ChromeItem must remove customView from navigation bar")
    check(
      progressView.superview === headerView && progressView.accessibilityElementsHidden,
      "dropping readout ChromeItem under covered header must hide and remount view")

    // Frame 6: uncover header (navigationBar="auto" -> "none") must remount live statusLabel into headerView with new frame.
    let r6 = SceneRevision()
    r6.header = ExactSceneHeader(revision: 7, whole: 0, roots: 1)
    r6.children = [20]
    r6.nodes = [
      ExactSceneNode(node: 28, kind: SceneKind.text.rawValue, x: 16, y: 10, width: 60, height: 24)
    ]
    r6.nodeChildren = [28: []]
    r6.chrome = [ExactSceneChrome(node: 20, bar: 2, header: 0)]
    r6.removals = [
      ExactSceneRemoval(table: SceneTable.covered.rawValue, key: 21),
      ExactSceneRemoval(table: SceneTable.chromeitem.rawValue, key: 28),
      ExactSceneRemoval(table: SceneTable.chromeitem.rawValue, key: 23),
    ]
    _ = try! host.apply(r6)
    nav.view.layoutIfNeeded()
    check(
      !headerView.isHidden && statusLabel.superview === headerView
        && statusLabel.frame == CGRect(x: 16, y: 10, width: 60, height: 24),
      "uncovering header must remount live readout into headerView at its scene frame")
    check(
      !statusLabel.accessibilityElementsHidden,
      "uncovered header readout must remain accessible in headerView")

    // Frame 7: re-cover header, remount readout in bar, then node-only removal removes bar item without pooling.
    let r7a = SceneRevision()
    r7a.header = ExactSceneHeader(revision: 8, whole: 0, roots: 1)
    r7a.children = [20]
    r7a.chrome = [ExactSceneChrome(node: 20, bar: 1, header: 21)]
    r7a.covered = [ExactSceneCovered(node: 21, whole: 1)]
    r7a.chrome_items = [
      ExactSceneChromeItem(node: 28, route: 20, header: 21, ordinal: 0, flags: chromeReadoutFlag),
      ExactSceneChromeItem(node: 23, route: 20, header: 21, ordinal: 1, flags: 1),
    ]
    _ = try! host.apply(r7a)
    check(
      bar.leftBarButtonItems?.contains(where: { $0.customView === statusLabel }) == true,
      "re-covering header must mount readout back into bar")
    host.pooledViews.removeAll()
    let r7b = SceneRevision()
    r7b.header = ExactSceneHeader(revision: 9, whole: 0, roots: 1)
    r7b.children = [20]
    r7b.nodes = [ExactSceneNode(node: 21, kind: SceneKind.box.rawValue, width: 390, height: 44)]
    r7b.nodeChildren = [21: [27, 23]]
    r7b.removals = [ExactSceneRemoval(table: SceneTable.node.rawValue, key: 28)]
    _ = try! host.apply(r7b)
    check(
      bar.leftBarButtonItems?.contains(where: { $0.customView === statusLabel }) != true,
      "node-only removal left stale readout in navigation bar")
    check(
      !host.pooledViews.contains(where: { $0 === statusLabel }),
      "removed bar-owned readout view was pooled")

    // Frame 8: controller pruning must enqueue evicted readouts so a surviving view with
    // unchanged geometry remounts into its scene parent, while a replacement controller claiming
    // the same view keeps it in the bar.
    let r8setup = SceneRevision()
    r8setup.header = ExactSceneHeader(revision: 10, whole: 0, roots: 1)
    r8setup.children = [20]
    r8setup.nodes = [
      ExactSceneNode(
        node: 27, kind: SceneKind.progress.rawValue, x: 12, y: 8, width: 24, height: 16)
    ]
    r8setup.nodeChildren = [27: []]
    r8setup.chrome_items = [
      ExactSceneChromeItem(
        node: 27, route: 20, header: 21, ordinal: 0, flags: 1 | chromeReadoutFlag)
    ]
    r8setup.nextSpec = [27: "0:0:7:Loading"]
    _ = try! host.apply(r8setup)
    checkPresentedInBar(progressView, "Frame 8 setup progressView")
    check(
      chromeOwnsReadoutView(host, 27, progressView) && progressView.superview !== headerView,
      "Frame 8 setup must attach progressView to vc bar")

    // 8a: retire visit 1 controller with NO frame change for 27 and no replacement controller.
    host.controllers.removeValue(forKey: 1)
    let r8a = SceneRevision()
    r8a.header = ExactSceneHeader(revision: 11, whole: 0, roots: 1)
    r8a.children = [20]
    r8a.removals = [
      ExactSceneRemoval(table: SceneTable.entry.rawValue, key: 1),
      ExactSceneRemoval(table: SceneTable.covered.rawValue, key: 21),
    ]
    r8a.chrome = [ExactSceneChrome(node: 20, bar: 2, header: 0)]
    _ = try! host.apply(r8a)
    check(
      progressView.superview === headerView
        && progressView.frame.origin == CGPoint(x: 12, y: 8)
        && progressView.frame.width == 24,
      "controller pruning must remount surviving readout into headerView at its scene frame (superview=\(String(describing: progressView.superview)) frame=\(progressView.frame))"
    )

    // 8b: mount on vc2, then replace vc2 with vc3 claiming the same node 27 -> stays in vc3 bar.
    let vc2 = UIViewController()
    let vc3 = UIViewController()
    host.controllers[2] = vc2
    nav.setViewControllers([vc2], animated: false)
    let r8b1 = SceneRevision()
    r8b1.header = ExactSceneHeader(revision: 12, whole: 0, roots: 1)
    r8b1.children = [20]
    r8b1.entries = [ExactSceneEntry(visit: 2, node: 20, outlet: 1)]
    r8b1.chrome = [ExactSceneChrome(node: 20, bar: 1, header: 21)]
    r8b1.covered = [ExactSceneCovered(node: 21, whole: 1)]
    r8b1.chrome_items = [
      ExactSceneChromeItem(
        node: 27, route: 20, header: 21, ordinal: 0, flags: 1 | chromeReadoutFlag)
    ]
    _ = try! host.apply(r8b1)
    check(
      vc2.navigationItem.rightBarButtonItems?.contains(where: { $0.customView === progressView })
        == true,
      "Frame 8b setup must attach progressView to vc2 bar")
    host.controllers.removeValue(forKey: 2)
    host.controllers[3] = vc3
    nav.setViewControllers([vc3], animated: false)
    let r8b2 = SceneRevision()
    r8b2.header = ExactSceneHeader(revision: 13, whole: 0, roots: 1)
    r8b2.children = [20]
    r8b2.removals = [ExactSceneRemoval(table: SceneTable.entry.rawValue, key: 2)]
    r8b2.entries = [ExactSceneEntry(visit: 3, node: 20, outlet: 1)]
    _ = try! host.apply(r8b2)
    check(
      vc3.navigationItem.rightBarButtonItems?.contains(where: { $0.customView === progressView })
        == true && progressView.superview !== headerView,
      "replacement controller claiming surviving readout must keep it in the bar")

    if failures.isEmpty {
      print("READOUT_APPLIER_PASSED")
      exit(0)
    }
    for f in failures { fputs("FAIL: \(f)\n", stderr) }
    exit(2)
  }
}
