import Foundation
import QuartzCore
import UIKit

enum SceneTier: UInt32 {
  case nothing = 0
  case layer = 1
  case view = 2
}
enum SceneTable: UInt32 {
  case node = 0
  case paint = 4
  case text = 5
  case entry = 6
  case label = 7
  case authored = 8
  case scrollextent = 9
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
enum SceneRole: UInt32 {
  case none = 0
  case text = 1
  case list = 2
  case listitem = 3
  func traits(for _: UInt32?) -> UIAccessibilityTraits { [] }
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
struct ExactSceneEntry { var node: UInt32 = 0 }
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
struct ExactSceneRemoval {
  var table: UInt32
  var key: UInt64
}
struct ExactSceneScrollExtent {
  var node: UInt32
  var width: Float
  var height: Float
  var keyboard_dismissal: UInt32 = 0
}
struct ExactSceneText { var node: UInt32 }
struct ExactScenePaint { var node: UInt32 = 0 }

typealias Revision = SceneRevision
final class SceneRevision {
  var header = ExactSceneHeader()
  var nodes: [ExactSceneNode] = []
  var children: [UInt32] = []
  var entries: [ExactSceneEntry] = []
  var labels: [UInt32: String] = [:]
  var presented: [UInt32] { Array(labels.keys) }
  var glyphNodes: [UInt32] = []
  var removals: [ExactSceneRemoval] = []
  var texts: [ExactSceneText] = []
  var scroll_extents: [ExactSceneScrollExtent] = []
  var paints: [ExactScenePaint] = []
}

func exact_snapshot_row(
  _ raw: UnsafeMutableRawPointer?, _ table: UInt32, _ key: UInt64
) -> UnsafeRawPointer? { nil }
func exact_snapshot_text(
  _ raw: UnsafeMutableRawPointer?, _ id: UInt32, _ len: UnsafeMutablePointer<Int>
) -> UnsafePointer<UInt8>? {
  len.pointee = 0
  return nil
}

final class Snapshot {
  var raw: UnsafeMutableRawPointer? { nil }
  var header = ExactSceneHeader()
  var entries: [ExactSceneEntry] = []
  var all: [UInt32] = []
  var order: [UInt32] { all }
  var labels: [UInt32: String] = [:]
  var glyphNodes = Set<UInt32>()
  var nodes: [UInt32: ExactSceneNode] = [:]
  var kids: [UInt32: [UInt32]] = [:]
  var parents: [UInt32: Int64] = [:]
  func node(_ id: UInt32) -> ExactSceneNode? { nodes[id] }
  func node(_ id: Int64) -> ExactSceneNode? { id >= 0 ? nodes[UInt32(id)] : nil }
  func children(_ id: UInt32) -> [UInt32] { kids[id] ?? [] }
  var parentReads = 0
  func parent(_ id: UInt32) -> Int64 {
    parentReads += 1
    return parents[id] ?? -1
  }
  func parent(_ id: Int64) -> Int64 { id >= 0 ? (parents[UInt32(id)] ?? -1) : -1 }
  func text(_ id: UInt32) -> String { role(id) == .text ? "Row \(id)" : "" }
  func name(_ id: UInt32) -> String { labels[id] ?? text(id) }
  func scrollExtent(_ id: UInt32) -> CGSize {
    let bottom = children(id).compactMap { nodes[$0]?.frame.maxY }.max() ?? 0
    return CGSize(width: nodes[id]?.frame.width ?? 0, height: bottom)
  }
  func font(_ id: UInt32) -> Float? { nil }
  func role(_ id: UInt32) -> SceneRole {
    nodes[id]?.kind == SceneKind.text.rawValue ? .text : .none
  }
  func place(_ id: UInt32) -> Int? { all.firstIndex(of: id) }
  func pixelRect(_ box: CGRect, in parent: Int64) -> CGRect { box }
  func inert(_ id: UInt32) -> Bool { false }
  var extent: ExactSceneScrollExtent?
  func row<T>(_ id: UInt32, _ table: SceneTable) -> T? {
    table == .scrollextent && extent?.node == id ? extent as? T : nil
  }
  func subtree(_ roots: [UInt32]) -> [UInt32] {
    var out: [UInt32] = []
    var stack = Array(roots.reversed())
    while let id = stack.popLast() {
      out.append(id)
      stack.append(contentsOf: children(id).reversed())
    }
    return out
  }
  func apply(_ rev: SceneRevision) throws {
    header = rev.header
    if rev.header.whole != 0 {
      labels.removeAll()
      glyphNodes.removeAll()
      nodes.removeAll()
      kids.removeAll()
      parents.removeAll()
    }
    labels.merge(rev.labels) { _, next in next }
    for r in rev.removals where r.table == SceneTable.label.rawValue {
      labels.removeValue(forKey: UInt32(r.key))
    }
    glyphNodes.formUnion(rev.glyphNodes)
    for r in rev.removals where r.table == SceneTable.node.rawValue {
      let id = UInt32(truncatingIfNeeded: r.key)
      labels.removeValue(forKey: id)
      nodes.removeValue(forKey: id)
      kids.removeValue(forKey: id)
      parents.removeValue(forKey: id)
    }
    for n in rev.nodes {
      nodes[n.node] = n
      let offset = Int(n.children_offset)
      let ch = Array(rev.children[offset..<(offset + Int(n.children_count))])
      kids[n.node] = ch
      for c in ch { parents[c] = Int64(n.node) }
    }
    for r in rev.children.prefix(Int(rev.header.roots)) { parents[r] = -1 }
    all = subtree(Array(rev.children.prefix(Int(rev.header.roots))))
  }
  func updateGrid(_ rev: SceneRevision, _ scale: CGFloat, _ geometry: inout [UInt32]) {}
}

final class PlatformBox: UIView {}
class PlainTypographyLabel: UILabel {}
final class PlatformLabel: PlainTypographyLabel {}
final class GlyphLabel: PlainTypographyLabel {}
final class PlatformControl: UIButton {
  override init(frame: CGRect) {
    super.init(frame: frame)
    var cfg = UIButton.Configuration.filled()
    cfg.title = "Action"
    cfg.image = UIImage(systemName: "lock.fill")
    cfg.imagePlacement = .top
    configuration = cfg
  }
  @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }
}
final class PlatformScroll: UIScrollView {}
final class SceneProgressView: UIProgressView {}
final class SceneActivityIndicator: UIActivityIndicatorView {}
typealias RowRecyclePlan = [(old: UInt32, new: UInt32)]
typealias RecycledViews = [(new: UInt32, view: UIView?, layer: CALayer?)]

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
func appliedScrollMarginWidth(_: SessionView, _: UInt32) -> CGFloat { 0 }
func hasRefreshControl(_: SessionView, _: UIScrollView) -> Bool { false }
@MainActor func applyScrollIndicators(_ view: UIView, _ node: ExactSceneNode) {}
@MainActor func applyTextAreaGate(
  _ host: SessionView, _ view: UIView, enabled: Bool, node: ExactSceneNode
) {}
@MainActor func applyTextSelection(
  _ host: SessionView, _ id: UInt32, _ view: UIView, _ enabled: Bool
) {}
@MainActor func refreshFitDetents(_ host: SessionView, _ geometry: [UInt32]) {}
@MainActor func addVectorTouched(_ touched: inout Set<UInt32>, _ rev: Revision, _ snap: Snapshot) {}
@MainActor func addGlyphTextTouched(_ touched: inout Set<UInt32>, _ rev: Revision) {
  touched.formUnion(rev.glyphNodes)
}
@MainActor func bindSpringLink(_ host: SessionView, _ view: UIView, _ node: ExactSceneNode?) {}
@MainActor func bindDragLink(_ host: SessionView, _ view: UIView, _ node: ExactSceneNode?) {}
@MainActor func bindLinkMenu(_ host: SessionView, _ view: UIView, _ node: ExactSceneNode?) {}
@MainActor func detachGestureBridge(_ id: UInt32) {}
@MainActor func openKeyboardMinY(in view: UIView) -> CGFloat? { nil }

extension FoldHost {
  static func divisions(of view: UIView) -> [(frame: CGRect, active: Bool)]? {
    (view as? SessionView)?.probeDivisions
  }
  static func hingeInteraction(_: @escaping (Bool) -> Void) -> UIInteraction? { nil }
  static func verticalBarEdgeRaw(of _: UIView) -> Int { 0 }
}

final class SessionView: UIView {
  var resizing = false
  var session: UnsafeMutableRawPointer?
  var snapshot: Snapshot?
  var views: [UInt32: UIView] = [:]
  var layers: [UInt32: CALayer] = [:]
  var mountedRoots: [UInt32] = []
  var entryByNode: [UInt32: ExactSceneEntry] = [:]
  var failure: UIView?
  var orderIndex: [ObjectIdentifier: [ObjectIdentifier: Int]]?
  var orderKeeps: [ObjectIdentifier: Set<ObjectIdentifier>] = [:]
  var accessCustom: Set<UInt32> = []
  var containerAccess: Set<ObjectIdentifier> = []
  var bodyFont: UIFont?
  var probeDivisions: [(frame: CGRect, active: Bool)] = []
  var objectIDs: [UInt32] { Array(views.keys) }

  func scheduleViewportUpdate() {}
  var updates = Set<UInt32>()
  func worked(_ kind: String, _ id: UInt32) {
    if kind == "updated" { updates.insert(id) }
  }
  func prepareRowRecycle(_ scene: Snapshot, _ rev: SceneRevision, _ removed: [UInt32])
    -> RowRecyclePlan
  { [] }
  func detachRecycledViews(_ plan: RowRecyclePlan) -> RecycledViews { [] }
  func recycledPairedChildren(_ plan: RowRecyclePlan, _ snapshot: Snapshot) -> Set<UInt32> { [] }
  func adoptRecycledViews(_ recycled: RecycledViews) {}
  func poolRemovedView(_ id: UInt32, _ view: UIView) -> Bool { false }
  func takePooledView(_ type: UIView.Type) -> UIView? { nil }
  func isNonInteractiveTextView(_ view: UIView) -> Bool { view is UILabel }
  func applyNativeAppearances(_ touched: Set<UInt32>, _ gates: Set<UInt32>) {}
  func updateDocumentTitle(contextChanged: Bool, revision: SceneRevision) {}
  func mountOrder(_ ids: [UInt32]) -> [UInt32] { ids }
  func syncReorderScene() {}
  func canvasViewType() -> UIView.Type? { nil }
  func tier2TextViewType(_ id: UInt32) -> UIView.Type? {
    snapshot?.glyphNodes.contains(id) == true ? GlyphLabel.self : nil
  }
  func updateHover(_ view: UIView, _ node: ExactSceneNode) {}
  func style(_ id: UInt32) {
    guard id == 10, let node = snapshot?.node(id) else { return }
    let layer =
      layers[10]
      ?? {
        let created = CALayer()
        layers[10] = created
        self.layer.addSublayer(created)
        return created
      }()
    CATransaction.begin()
    CATransaction.setDisableActions(true)
    layer.frame = node.frame
    CATransaction.commit()
  }
  func needsTypographyDraw(_ id: UInt32) -> Bool { id % 4 == 3 }
  func applyLabel(_ label: UILabel, _ id: UInt32) {
    label.text = snapshot?.text(id)
  }
  func viewShapeFlags() -> UInt32 { 0 }
  func placeLayer(_ layer: CALayer, below upper: CALayer, in parent: CALayer) {
    if layer.superlayer !== parent { parent.insertSublayer(layer, below: upper) }
  }
  func controlFace(_ id: UInt32) {}
  func vectorFace(_ id: UInt32) {}
  func hrefFace(_ id: UInt32) {}
  func gestureFace(_ id: UInt32) {}
  func imageFace(_ id: UInt32) {}
  func worldFace(_ id: UInt32) {}
  func glyphTextFace(_ id: UInt32) {}
  func baseAccessibility(_ root: UInt32?, forAutomation: Bool) -> [Any] { [] }
  func headingFont(_ id: UInt32) -> UIFont? { nil }
  func styledFont(_ id: UInt32, _ font: UIFont) -> UIFont { font }
  func clearDepartingLayers() {}
  func presentAccess(_ view: UIView, _ id: UInt32, inert: Bool? = nil) {}
  func announceModal() {}
  func frameView(_ view: UIView, _ frame: CGRect) { view.frame = frame }
  func locateScrollInset(_ id: UInt32, under target: UIView) {}
  @objc func press(_ sender: UIControl) {}
}

@MainActor func resizingWindowOwner(_ host: SessionView) -> Bool {
  host.resizing && UIView.inheritedAnimationDuration > 0
}

@main
@MainActor
struct FoldApplierProbeMain {
  static func main() {
    func fail(_ msg: String) -> Never {
      fputs("FAIL: \(msg)\n", stderr)
      exit(2)
    }
    func check(_ ok: Bool, _ msg: String) { if !ok { fail(msg) } }

    checkFlatRows(check)
    guard #available(iOS 27.1, *) else {
      print("FOLD_APPLIER_SKIPPED_PRE_27_1")
      exit(0)
    }

    let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 951, height: 669))
    window.isHidden = false
    let hostView = SessionView(frame: window.bounds)
    window.addSubview(hostView)
    window.layoutIfNeeded()
    let foldHost = FoldHost.ensure(on: hostView)
    let snap = Snapshot()
    hostView.snapshot = snap

    let rawSession = UnsafeMutableRawPointer(bitPattern: 0x1)!
    probe_set_sample_result(1)
    let hingeRect = CGRect(x: 455.5, y: 0, width: 40, height: 669)
    func sendFold(active: Bool) {
      hostView.probeDivisions = [(frame: hingeRect, active: active)]
      _ = foldHost.sendSample(
        session: rawSession, view: hostView, size: CGSize(width: 951, height: 669), font: 17,
        insets: ExactSafeAreaInsets(), changed: true)
    }

    // Frame 1 (flat): root 1 -> containers 2 and 3; button 10 (width 240) and button 12 inside 2.
    sendFold(active: false)
    let r1 = SceneRevision()
    r1.header = ExactSceneHeader(revision: 1, whole: 1, roots: 1)
    r1.children = [1, 2, 3, 10, 12]
    r1.nodes = [
      ExactSceneNode(node: 1, children_offset: 1, children_count: 2, width: 951, height: 669),
      ExactSceneNode(node: 2, children_offset: 3, children_count: 2, width: 450, height: 669),
      ExactSceneNode(node: 3, x: 495, width: 456, height: 669),
      ExactSceneNode(
        node: 10, kind: SceneKind.button.rawValue, flags: SceneFlag.pressable, x: 20, y: 40,
        width: 240, height: 76),
      ExactSceneNode(
        node: 12, kind: SceneKind.button.rawValue, flags: SceneFlag.pressable, x: 20, y: 160,
        width: 140, height: 44),
    ]
    _ = try! hostView.apply(r1)
    window.layoutIfNeeded()
    RunLoop.main.run(until: Date().addingTimeInterval(0.03))

    guard let btn10 = hostView.views[10] as? UIButton, let btn12 = hostView.views[12] as? UIButton,
      let paint10 = hostView.layers[10]
    else { fail("Frame 1 missing mounted buttons or paint layer") }
    let custom = CABasicAnimation(keyPath: "position")
    custom.duration = 10
    btn12.layer.add(custom, forKey: "position-preview")

    // Frame 2 (book): shrink btn10 to 180, insert fresh btn11, reparent btn12 into container 3.
    sendFold(active: true)
    let r2 = SceneRevision()
    r2.header = ExactSceneHeader(revision: 2, whole: 0, roots: 1)
    r2.children = [1, 10, 11, 12]
    r2.nodes = [
      ExactSceneNode(node: 2, children_offset: 1, children_count: 2, width: 450, height: 669),
      ExactSceneNode(
        node: 3, children_offset: 3, children_count: 1, x: 495, width: 456, height: 669),
      ExactSceneNode(
        node: 10, kind: SceneKind.button.rawValue, flags: SceneFlag.pressable, x: 20, y: 40,
        width: 180, height: 76),
      ExactSceneNode(
        node: 11, kind: SceneKind.button.rawValue, flags: SceneFlag.pressable, x: 20, y: 260,
        width: 140, height: 44),
      ExactSceneNode(
        node: 12, kind: SceneKind.button.rawValue, flags: SceneFlag.pressable, x: 20, y: 20,
        width: 160, height: 44),
    ]
    _ = try! hostView.apply(r2)

    guard let btn11 = hostView.views[11] as? UIButton else { fail("Frame 2 missing fresh btn11") }
    check(
      btn11.superview === hostView.views[2]
        && btn11.frame == CGRect(x: 20, y: 260, width: 140, height: 44),
      "fresh button landed at wrong parent or frame")
    check(btn11.layer.animationKeys() == nil, "fresh button animated from zero frame")
    check(
      btn12.superview === hostView.views[3]
        && btn12.frame == CGRect(x: 20, y: 20, width: 160, height: 44),
      "reparented button landed at wrong parent or frame")
    check(
      btn12.layer.animation(forKey: "position-preview") != nil,
      "reparented button lost custom position-preview animation")
    check(
      (btn12.layer.animationKeys() ?? []).allSatisfy { $0 == "position-preview" },
      "reparented button animated from foreign container coordinates")

    // Verify displayed forward motion (intermediate presentation width in (182, 232)) and
    // require live title/image presentation layers aligned with the button center.
    var turnWidth: CGFloat?
    var sawForwardParts = false
    for _ in 0..<25 {
      RunLoop.main.run(until: Date().addingTimeInterval(0.015))
      if let p = btn10.layer.presentation() {
        let w = p.bounds.width
        if w > 182 && w < 232 {
          turnWidth = w
          if let t = btn10.titleLabel?.layer.presentation(),
            let im = btn10.imageView?.layer.presentation(),
            let pp = paint10.presentation()
          {
            sawForwardParts = true
            check(
              abs(t.position.x - p.bounds.midX) < 2 && abs(im.position.x - p.bounds.midX) < 2
                && abs(pp.bounds.width - w) < 2,
              "mid-flight button title/image/paint drifted from button bounds")
          }
          break
        }
      }
    }
    guard let turn = turnWidth else {
      fail("button never displayed intermediate presentation width during fold")
    }
    check(sawForwardParts, "missing title/image presentation layers during forward fold")

    // Frame 3 (flat reversal mid-flight): expand btn10 back to 240.
    let r3 = SceneRevision()
    r3.header = ExactSceneHeader(revision: 3, whole: 0, roots: 1)
    r3.children = [1]
    r3.nodes = [
      ExactSceneNode(
        node: 10, kind: SceneKind.button.rawValue, flags: SceneFlag.pressable, x: 20, y: 40,
        width: 240, height: 76)
    ]
    sendFold(active: false)
    _ = try! hostView.apply(r3)
    var sawReverseIncrease = false
    var sawReverseParts = false
    var sawReversePaintAligned = false
    var settledWidth: CGFloat = 0
    var settledPaintWidth: CGFloat = 0
    for _ in 0..<90 {
      RunLoop.main.run(until: Date().addingTimeInterval(0.016))
      if let p = btn10.layer.presentation() {
        let w = p.bounds.width
        settledWidth = w
        let pw = paint10.presentation()?.bounds.width ?? 0
        settledPaintWidth = pw
        if w > turn + 1 && w < 239 {
          sawReverseIncrease = true
          if pw > turn + 1 && pw < 239 && abs(pw - w) < 18 { sawReversePaintAligned = true }
          if let t = btn10.titleLabel?.layer.presentation(),
            let im = btn10.imageView?.layer.presentation()
          {
            sawReverseParts = true
            check(
              abs(t.position.x - p.bounds.midX) < 2 && abs(im.position.x - p.bounds.midX) < 2,
              "reversed button title/image presentation drifted from button center")
          }
        }
        if sawReverseIncrease && sawReversePaintAligned && abs(w - 240) < 1 && abs(pw - 240) < 1 {
          break
        }
      }
    }
    check(
      sawReverseIncrease,
      "button never displayed increasing intermediate width during reversal")
    check(sawReverseParts, "missing title/image presentation layers during reversal")
    check(
      sawReversePaintAligned,
      "paint layer never moved in alignment with button on same reversal tick")
    check(
      abs(settledWidth - 240) < 1 && abs(settledPaintWidth - 240) < 1,
      "reversed presentation never settled at 240 (btn=\(settledWidth), paint=\(settledPaintWidth))"
    )
    check(
      abs(btn10.titleLabel!.center.x - btn10.bounds.midX) < 1
        && abs(btn10.imageView!.center.x - btn10.bounds.midX) < 1,
      "settled reversed button title/image drifted from center")

    FoldHost.detach(from: hostView)
    // A controller resize inherits UIKit's animation only for layout.
    func layoutWidth(_ width: Float, revision: UInt64, resizing: Bool) {
      let change = SceneRevision()
      change.header = ExactSceneHeader(revision: revision, whole: 0, roots: 1)
      change.children = [1]
      change.nodes = [
        ExactSceneNode(
          node: 10, kind: SceneKind.button.rawValue, flags: SceneFlag.pressable, x: 20, y: 40,
          width: width, height: 76)
      ]
      hostView.resizing = resizing
      UIView.animate(withDuration: 0.35) {
        _ = try! hostView.apply(change)
        check(UIView.areAnimationsEnabled, "owner layout disabled the outer animation")
      }
    }
    btn10.layer.removeAllAnimations()
    layoutWidth(260, revision: 4, resizing: false)
    check(btn10.bounds.width == 260, "the ordinary placement did not reach the button")
    check(btn10.layer.animationKeys() == nil, "an ordinary placement inherited a rotation")
    layoutWidth(320, revision: 5, resizing: true)
    check(btn10.bounds.width == 320, "the rotating placement did not reach the button")
    check(btn10.layer.animation(forKey: "bounds.size") != nil, "rotation snapped to final width")

    // The column moves with the title. Its child list travels in the frame record.
    let list = SessionView(frame: window.bounds)
    window.addSubview(list)
    let scene = Snapshot()
    list.snapshot = scene
    let rows = Array(UInt32(100)..<614)
    func moveColumn(_ top: Float, whole: Bool) {
      let change = SceneRevision()
      change.header = ExactSceneHeader(revision: whole ? 1 : 2, whole: whole ? 1 : 0, roots: 1)
      change.children = [2] + rows
      change.nodes = [
        ExactSceneNode(
          node: 1, children_offset: 1, children_count: UInt32(rows.count), y: top,
          width: 390, height: Float(rows.count * 44))
      ]
      if whole {
        change.children.append(1)
        change.nodes.insert(
          ExactSceneNode(
            node: 2, flags: SceneFlag.scrolls,
            children_offset: UInt32(rows.count + 1), children_count: 1, width: 390, height: 669),
          at: 0)
        change.nodes.append(
          ExactSceneNode(
            node: 100, kind: SceneKind.button.rawValue,
            flags: SceneFlag.pressable, width: 390, height: 44))
        for index in 1..<rows.count {
          change.nodes.append(
            ExactSceneNode(node: rows[index], y: Float(index * 44), width: 390, height: 44))
        }
      }
      _ = try! list.apply(change)
    }
    moveColumn(106, whole: true)
    let first = list.views[100]!
    let target = CGPoint(x: 20, y: 102)
    check(list.hitTest(target, with: nil) !== first, "first row started above the column")
    let lastID = rows.last!
    let last = list.views[lastID]!
    let before = last.convert(CGPoint.zero, to: list)
    scene.parentReads = 0
    moveColumn(98, whole: false)
    check(list.hitTest(target, with: nil) === first, "hit target did not follow the column")
    check(scene.parentReads < 10, "moving a column read \(scene.parentReads) parents")
    check(
      list.views[lastID] === last && last.convert(CGPoint.zero, to: list).y == before.y - 8,
      "the column left the last row behind")
    print("FOLD_APPLIER_PASSED")
    exit(0)
  }

  private static func checkFlatRows(_ check: (Bool, String) -> Void) {
    let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 390, height: 669))
    let list = SessionView(frame: window.bounds)
    window.addSubview(list)
    window.isHidden = false
    list.snapshot = Snapshot()
    let rows = Array(UInt32(100)..<614)
    // Insets can translate direct children without changing their content.
    func flatRows(
      _ top: Float, _ rev: UInt64, left: Float = 0, edited: Bool = false, clearLabel: Bool = false,
      narrow: Bool = false
    ) {
      let change = SceneRevision()
      change.header = ExactSceneHeader(revision: rev, whole: rev == 3 ? 1 : 0, roots: 1)
      change.children = [2] + rows
      if rev == 3 {
        change.nodes.append(
          ExactSceneNode(
            node: 2, flags: SceneFlag.scrolls,
            children_offset: 1, children_count: UInt32(rows.count), width: 390, height: 669))
      }
      for (index, id) in rows.enumerated() {
        change.nodes.append(
          ExactSceneNode(
            node: id,
            kind: index.isMultiple(of: 2) ? SceneKind.box.rawValue : SceneKind.text.rawValue,
            x: left, y: top + Float(index * 44), width: narrow && id == 101 ? 222 : 306,
            height: edited && index == 0 ? 48 : 44))
      }
      if edited {
        change.labels[101] = "Selected landmark"
        change.glyphNodes = [103]
      } else if clearLabel {
        change.removals = [ExactSceneRemoval(table: SceneTable.label.rawValue, key: 101)]
      }
      list.updates.removeAll()
      _ = try! list.apply(change)
    }
    flatRows(106, 3)
    let port = list.views[2] as! UIScrollView
    let label = list.views[101] as! UILabel
    check(type(of: label) == PlainTypographyLabel.self, "expected a plain label")
    let styled = list.views[103] as! PlatformLabel
    let original = label.convert(CGPoint.zero, to: list)
    let offset = port.contentOffset
    let hit = port.convert(CGPoint(x: 24, y: 102), to: list)
    check(list.hitTest(hit, with: nil) !== list.views[100], "flat row hit too high")
    flatRows(98, 4)
    check(
      list.views[101] === label && label.convert(CGPoint.zero, to: list).y == original.y - 8,
      "flat label stayed behind")
    check(list.views[103] === styled, "styled label was replaced")
    check(port.contentOffset == offset, "translation changed the native offset")
    check(list.hitTest(hit, with: nil) === list.views[100], "flat row missed moved hit")
    check(port.contentSize.height == 98 + CGFloat(rows.count * 44), "stale document extent")
    check(list.updates.isEmpty, "translation reconfigured \(list.updates.count) direct rows")
    // The side band can switch edges without changing the usable width.
    flatRows(98, 5, left: 84)
    let inside = port.convert(CGPoint(x: 88, y: 102), to: list)
    check(list.hitTest(hit, with: nil) !== list.views[100], "old side still hit the row")
    check(list.hitTest(inside, with: nil) === list.views[100], "shifted row missed the hit")
    check(
      label.convert(CGPoint.zero, to: list).x == original.x + 84,
      "plain label missed the side change")
    check(
      list.views[103] === styled && styled.frame.minX == 84, "styled label missed the side change")
    check(list.updates.isEmpty, "side change reconfigured \(list.updates.count) direct rows")
    port.contentOffset.y = 220
    flatRows(90, 6)
    check(port.contentOffset.y == 220, "diagonal move changed the reading position")
    check(
      list.views[rows.last!]!.frame.origin == CGPoint(x: 0, y: 90 + (rows.count - 1) * 44),
      "last label missed the diagonal move")
    check(list.updates.isEmpty, "diagonal move reconfigured \(list.updates.count) direct rows")
    flatRows(106, 7, left: 84, edited: true)
    check(list.updates == [100, 101, 103], "size, presentation and glyph changes must update")
    check(list.views[100]?.bounds.height == 48, "row resize lost")
    check(list.views[103] is GlyphLabel, "glyph data did not replace the styled label")
    flatRows(98, 8)
    check(list.updates == [100, 103], "resized box and specialized glyph view must update")
    check(label.accessibilityLabel == "Selected landmark", "label override lost while moving")
    flatRows(98, 9, left: 84, clearLabel: true)
    check(
      list.views[101] === label && label.isAccessibilityElement
        && label.text == "Row 101" && label.accessibilityLabel == label.text,
      "clearing a label must restore the same row’s accessible name")
    check(
      list.updates == [101, 103],
      "clearing one label reconfigured \(list.updates.count) direct rows")
    flatRows(98, 10, narrow: true)
    check(label.bounds.width == 222, "the narrower label kept its old width")
    check(list.updates == [101, 103], "the narrower label needs a content update")
    // The strip's height is inferred from its cards. Only the frame is pixel aligned.
    let gallery = SessionView(frame: window.bounds)
    let galleryScene = Snapshot()
    let strip = UIScrollView(frame: CGRect(x: 0, y: 0, width: 669, height: 550.0 / 3))
    gallery.views[7] = strip
    galleryScene.nodes[7] = .init(node: 7, width: 669, height: 183.390625)
    galleryScene.kids[7] = [8]
    for extra: Float in [0, 1] {
      galleryScene.nodes[8] = .init(node: 8, height: 183.390625 + extra)
      galleryScene.extent = .init(node: 7, width: 840, height: 0)
      var ids: Set<UInt32> = [7]
      gallery.syncScrollExtents(&ids, removals: [ExactSceneRemoval](), snapshot: galleryScene) {
        scroll, _, size in scroll.contentSize = size
      }
      let expected = extra == 0 ? strip.bounds.height : 184.390625
      check(strip.contentSize.height == expected, "strip gained travel from pixel alignment")
    }
    print("DIRECT_ROWS_PASSED")
  }
}
