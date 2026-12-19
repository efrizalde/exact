// AppKit regression suite covering layer-cache pixel parity, Light/Dark transitions,
// key-listener projection parity, focus retention across toggles/reparenting/reorders,
// memoized placement accuracy, and incremental scroll-extent invalidation.

enum SceneTable: UInt32 {
  case node = 1
  case paint = 2
  case cliprect = 3
  case paintorder = 4
  case scrollextent = 5
  // A direct reference to SceneTable.dialog must fail to compile in the shared applier.
  case sheet = 6
  case entry = 7
  case text = 8
  case textstyle = 9
  case textcolour = 10
  case heading = 11
  case authored = 12
  case label = 13
  case slop = 14
  case site = 16
  case transform = 17
  case boxshadow = 18
}

enum SceneKind: UInt32 {
  case box = 0
  case text = 1
  case pressable = 2
  case button = 3
  case field = 4
  case scroll = 5
  case progress = 6
  case select = 7
}

enum SceneTier: UInt32 {
  case nothing = 0
  case view = 1
}

enum SceneRole: UInt32 {
  case none = 0
  case button, heading, text, textbox, searchbox, list, listbox, listitem, row
  case treeitem, tree, table, grid, cell, gridcell, columnheader, rowheader
  case checkbox, radio, link, slider, meter, toolbar, region, group, dialog
  case main, navigation, complementary, search, article, note, tooltip, application, code, tab,
    option
}

enum SceneFlag {
  static let disabled: UInt32 = 1 << 0
  static let focusable: UInt32 = 1 << 1
  static let pressable: UInt32 = 1 << 2
  static let nativeHover: UInt32 = 1 << 3
  static let fieldKey: UInt32 = 1 << 4
  static let fieldMultiline: UInt32 = 1 << 5
  static let scrolls: UInt32 = 1 << 6
  static let authoredInert: UInt32 = 1 << 7
  static let stickyTopHeader: UInt32 = 1 << 8
  static let autofocus: UInt32 = 1 << 9
  static let fieldPolicy: UInt32 = 1 << 10
  static let fieldReadonly: UInt32 = 1 << 11
  static let fieldEditable: UInt32 = 1 << 12
  static let fieldInput: UInt32 = 1 << 13
  static let fieldChange: UInt32 = 1 << 14
  static let scrollCompletion: UInt32 = 1 << 15
  static let suppressFocusRing: UInt32 = 1 << 27
}

struct ExactSceneHeader {
  var revision: UInt64 = 1
  var session: UInt64 = 1
  var generation: UInt32 = 1
  var whole: UInt32 = 1
  var roots: UInt32 = 0
}

struct ExactSceneNode {
  var node: UInt32
  var generation: UInt32 = 1
  var kind: UInt32 = SceneKind.box.rawValue
  var flags: UInt32 = 0
  var x: Float = 0
  var y: Float = 0
  var width: Float = 0
  var height: Float = 0
  var children_offset: UInt32 = 0
  var children_count: UInt32 = 0
  var frame: CGRect {
    CGRect(x: CGFloat(x), y: CGFloat(y), width: CGFloat(width), height: CGFloat(height))
  }
}

struct ExactScenePaint {
  var background_light: UInt32 = 0
  var background_dark: UInt32 = 0
  var top: Float = 0
  var right: Float = 0
  var bottom: Float = 0
  var left: Float = 0
  var top_light: UInt32 = 0
  var right_light: UInt32 = 0
  var bottom_light: UInt32 = 0
  var left_light: UInt32 = 0
  var top_dark: UInt32 = 0
  var right_dark: UInt32 = 0
  var bottom_dark: UInt32 = 0
  var left_dark: UInt32 = 0
  var top_left_x: Float = 0
  var top_left_y: Float = 0
  var top_right_x: Float = 0
  var top_right_y: Float = 0
  var bottom_right_x: Float = 0
  var bottom_right_y: Float = 0
  var bottom_left_x: Float = 0
  var bottom_left_y: Float = 0
}

struct ExactSceneClipRect {
  var node: UInt32 = 0
  var x: Float = 0
  var y: Float = 0
  var width: Float = 0
  var height: Float = 0
}

struct ExactScenePaintOrder {
  var node: UInt32 = 0
  var rank: UInt32 = 0
  var isolated: UInt32 = 0
}

struct ExactSceneScrollExtent {
  var node: UInt32 = 0
  var width: Float = 0
  var height: Float = 0
}

struct ExactSceneDialog {
  var node: UInt32 = 0
  var commanded: UInt32 = 0
}

struct ExactSceneRemoval {
  var table: UInt32
  var key: UInt64
}

struct ExactSceneTarget {
  var revision: UInt64
  var node: UInt32
  var generation: UInt32
}

struct ExactSceneTextColour {
  var light: UInt32 = 0
  var dark: UInt32 = 0
}

struct ExactSceneTextStyle {
  var alignment: UInt32 = 0
  var weight: UInt32 = 0
}

struct ExactSceneHeading {
  var size: Float = 13
  var weight: UInt32 = 0
}

struct ExactSceneAuthored {
  var state: UInt32 = 0
  var value: Int64 = 0
}

struct ExactSceneLabel {}
struct ExactSceneSlop {
  var top: Float = 0
  var left: Float = 0
  var bottom: Float = 0
  var right: Float = 0
}

struct ExactSceneEffect {
  var opacity: Float = 1
  var interactive: UInt32 = 1
}

struct ExactSceneSite {
  var grouped_edges: UInt32 = 0
}

struct MacTextStyleExtra {
  var clamp: UInt32 = 0
  var overflow: UInt32 = 0
  var decoration: UInt32 = 0
  var numeric: UInt32 = 0
  var spacing: Float = 0
  var lineHeightSet: UInt32 = 0
  var lineHeight: Float = 0
  var slant: UInt32 = 0
  var whitespace: UInt32 = 0
  var family: UInt32 = 0
}

final class Revision {
  var entries: [ExactSceneEntry] = []
  var transforms: [ExactSceneTransform] = []
  var header = ExactSceneHeader()
  var nodes: [ExactSceneNode] = []
  var children: [UInt32] = []
  var removals: [ExactSceneRemoval] = []
  var paints: [UInt32: ExactScenePaint] = [:]
  var clips: [ExactSceneClipRect] = []
  var scroll_extents: [ExactSceneScrollExtent] = []
  var dialogs: [ExactSceneDialog] = []
  var paintorders: [UInt32: ExactScenePaintOrder] = [:]
  var presented: [UInt32] = []
  var raising: [UInt32] = []
  var roles: [ExactSceneAuthored] = []
}

final class Snapshot {
  let raw = 0
  var entries: [ExactSceneEntry] = []
  var transforms: [UInt32: ExactSceneTransform] = [:]
  var shadows = Set<UInt32>()
  var header = ExactSceneHeader()
  var nodes: [UInt32: ExactSceneNode] = [:]
  var childMap: [UInt32: [UInt32]] = [:]
  var parentMap: [UInt32: Int64] = [:]
  var roots: [UInt32] = []
  var paints: [UInt32: ExactScenePaint] = [:]
  var clips: [UInt32: ExactSceneClipRect] = [:]
  var scrollExtents: [UInt32: ExactSceneScrollExtent] = [:]
  var dialogs: [UInt32: ExactSceneDialog] = [:]
  var paintorders: [UInt32: ExactScenePaintOrder] = [:]
  var inertSet: Set<UInt32> = []
  var authored: [UInt32: ExactSceneAuthored] = [:]
  var all: [UInt32] = []
  var hiddenRoots = Set<UInt32>()
  var hasHiddenRoots: Bool { !hiddenRoots.isEmpty }
  var scrollExtentCallCount = 0
  var childrenCallCount = 0

  func node(_ id: UInt32) -> ExactSceneNode? { nodes[id] }
  func parent(_ id: UInt32) -> Int64 { parentMap[id] ?? -1 }
  func children(_ id: UInt32) -> [UInt32] {
    childrenCallCount += 1
    return childMap[id] ?? []
  }
  func childCount(_ id: UInt32) -> Int { childMap[id]?.count ?? 0 }
  func firstChild(_ id: UInt32, only: Bool = false) -> UInt32? {
    guard !only || childMap[id]?.count == 1 else { return nil }
    return childMap[id]?.first
  }
  func inert(_ id: UInt32) -> Bool {
    var cur = Int64(id)
    while cur >= 0 {
      if inertSet.contains(UInt32(cur)) { return true }
      cur = parentMap[UInt32(cur)] ?? -1
    }
    return false
  }
  func hiddenByAuthor(_ id: UInt32) -> Bool { false }
  func isAccessibilityHidden(_ id: UInt32) -> Bool { inert(id) }
  func role(_ id: UInt32) -> SceneRole { .none }
  func name(_ id: UInt32) -> String { "" }
  func text(_ id: UInt32) -> String { "" }
  func font(_ id: UInt32) -> Float? { nil }
  func place(_ id: UInt32) -> Int? { all.firstIndex(of: id) }

  func tier(_ node: ExactSceneNode) -> SceneTier {
    if node.kind != SceneKind.box.rawValue { return .view }
    if paints[node.node] != nil || clips[node.node] != nil || paintorders[node.node] != nil {
      return .view
    }
    if (node.flags & (SceneFlag.pressable | SceneFlag.focusable | SceneFlag.nativeHover)) != 0 {
      return .view
    }
    return .nothing
  }

  func row<T>(_ id: UInt32, _ table: SceneTable) -> T? {
    switch table {
    case .transform: return transforms[id] as? T
    case .boxshadow: return shadows.contains(id) ? ExactSceneBoxShadow() as? T : nil
    case .authored: return authored[id] as? T
    case .paint: return paints[id] as? T
    case .cliprect: return clips[id] as? T
    case .paintorder: return paintorders[id] as? T
    case .scrollextent: return scrollExtents[id] as? T
    case .sheet: return dialogs[id] as? T
    default: return nil
    }
  }

  func subtree(_ roots: [UInt32]) -> [UInt32] {
    var out: [UInt32] = []
    var stack = Array(roots.reversed())
    while let id = stack.popLast() {
      out.append(id)
      if let kids = childMap[id] {
        for c in kids.reversed() { stack.append(c) }
      }
    }
    return out
  }

  func scrollExtent(_ scroll: UInt32) -> CGSize {
    scrollExtentCallCount += 1
    func walk(_ ids: [UInt32], _ ox: CGFloat, _ oy: CGFloat) -> (CGFloat, CGFloat, CGFloat, CGFloat)
    {
      var (minX, minY, maxX, maxY) = (CGFloat(0), CGFloat(0), CGFloat(0), CGFloat(0))
      for id in ids {
        guard let item = nodes[id] else { continue }
        if let d = dialogs[id], d.commanded != 0 { continue }
        let x = ox + CGFloat(item.x)
        let y = oy + CGFloat(item.y)
        let w = CGFloat(item.width)
        let h = CGFloat(item.height)
        minX = min(minX, x)
        maxX = max(maxX, x + w)
        minY = min(minY, y)
        maxY = max(maxY, y + h)
        if let kids = childMap[id], !kids.isEmpty,
          (item.flags & SceneFlag.scrolls) == 0, clips[id] == nil
        {
          let (ix0, iy0, ix1, iy1) = walk(kids, x, y)
          minX = min(minX, ix0)
          minY = min(minY, iy0)
          maxX = max(maxX, ix1)
          maxY = max(maxY, iy1)
        }
      }
      return (minX, minY, maxX, maxY)
    }
    let ext = scrollExtents[scroll]
    let ew = CGFloat(ext?.width ?? 0)
    let eh = CGFloat(ext?.height ?? 0)
    if ew > 0 && eh > 0 { return CGSize(width: ew, height: eh) }
    let (x0, y0, x1, y1) = walk(childMap[scroll] ?? [], 0, 0)
    return CGSize(width: ew > 0 ? ew : (x1 - x0), height: eh > 0 ? eh : (y1 - y0))
  }

  func apply(_ rev: Revision) throws -> [UInt32] {
    header = rev.header
    if header.whole != 0 || !rev.entries.isEmpty { entries = rev.entries }
    for row in rev.transforms { transforms[row.node] = row }
    if rev.header.whole != 0 {
      nodes.removeAll(keepingCapacity: true)
      childMap.removeAll(keepingCapacity: true)
      parentMap.removeAll(keepingCapacity: true)
      paints.removeAll(keepingCapacity: true)
      clips.removeAll(keepingCapacity: true)
      scrollExtents.removeAll(keepingCapacity: true)
      dialogs.removeAll(keepingCapacity: true)
      paintorders.removeAll(keepingCapacity: true)
      inertSet.removeAll(keepingCapacity: true)
    } else {
      for r in rev.removals {
        let id = UInt32(truncatingIfNeeded: r.key)
        switch r.table {
        case SceneTable.node.rawValue:
          nodes.removeValue(forKey: id)
          childMap.removeValue(forKey: id)
          parentMap.removeValue(forKey: id)
          paints.removeValue(forKey: id)
          clips.removeValue(forKey: id)
          scrollExtents.removeValue(forKey: id)
          dialogs.removeValue(forKey: id)
          paintorders.removeValue(forKey: id)
          inertSet.remove(id)
        case SceneTable.paint.rawValue: paints.removeValue(forKey: id)
        case SceneTable.cliprect.rawValue: clips.removeValue(forKey: id)
        case SceneTable.paintorder.rawValue: paintorders.removeValue(forKey: id)
        case SceneTable.scrollextent.rawValue: scrollExtents.removeValue(forKey: id)
        case SceneTable.sheet.rawValue: dialogs.removeValue(forKey: id)
        default: break
        }
      }
    }
    roots = Array(rev.children.prefix(Int(rev.header.roots)))
    for r in roots { parentMap[r] = -1 }
    for n in rev.nodes {
      nodes[n.node] = n
      if (n.flags & SceneFlag.authoredInert) != 0 {
        inertSet.insert(n.node)
      } else {
        inertSet.remove(n.node)
      }
      let off = Int(n.children_offset)
      let cnt = Int(n.children_count)
      let kids = cnt > 0 ? Array(rev.children[off..<(off + cnt)]) : []
      childMap[n.node] = kids
      for c in kids { parentMap[c] = Int64(n.node) }
    }
    for (k, v) in rev.paints { paints[k] = v }
    for c in rev.clips { clips[c.node] = c }
    for s in rev.scroll_extents { scrollExtents[s.node] = s }
    for d in rev.dialogs { dialogs[d.node] = d }
    for (k, v) in rev.paintorders { paintorders[k] = v }
    all = subtree(roots)
    return []
  }
}

// Host shims for isolated production Applier/Controls/Borders/Scroll/WorkspaceRules testing.
let macosHasScroll = true
let macosHasRouter = false
let macosHasDialogs = true
func appOpenDialogsCount(_ host: SessionView) -> Int { 0 }
let macosHasTestIdentifiers = false
let macosHasMaterial = false
let macosHasNavChrome = false
let macosHasSceneAdmission = false
let macosHasVisualEffects = false
let macosHasSnap = false
let macCoreOffMain = false
let macHasTabRanks = false
let macGroupedLineInset: CGFloat = 10
let macValuedMask: UInt32 = 1

struct MacBackground {
  var active = false
  var configurations = 0
  mutating func configure(_ s: Snapshot, _ n: ExactSceneNode) { configurations += 1 }
  mutating func reset() { configurations = 0 }
  mutating func detach() {}
  func painted(_ l: CALayer) {}
}

struct MacPointerTarget {
  var listens = false
  var hits = false
}

struct NativeGradient {
  @MainActor static func current(_ v: AnyObject) -> NativeGradient? { nil }
  @MainActor static func configure(_ v: AnyObject, _ s: Snapshot, _ id: UInt32) {}
  @MainActor static func clear(_ v: AnyObject) {}
  @MainActor func paint(_ l: CALayer, dark: Bool) {}
}

struct MacTransitions {
  static func settleScale(_ view: NSView) {}
  static func reset(_ view: NSView) {}
  init(_ h: SessionView, _ s: Snapshot, _ r: Revision) {}
  mutating func placing(_ h: SessionView, _ s: Snapshot, _ id: UInt32) {}
  func apply(_ h: SessionView, _ s: Snapshot) {}
}

struct MacFades {
  func retire(_ h: SessionView, _ s: Snapshot, _ r: [UInt32], _ w: Bool, _ c: (UInt32) -> Bool) {}
  func apply(_ h: SessionView, _ s: Snapshot, _ u: [UInt32]) {}
}

struct ExactSceneEntry {
  var node: UInt32
  var outlet: UInt32 = 1
  var column: UInt32 = 0
  var modal_group: UInt32 = 0
  var presentation: UInt32 = 0
}

struct ExactSceneTransform {
  var node: UInt32
  var scale: Float = 1
  var axis_z: Float = 1
  var angle: Float = 0
  var tx: Float = 0
  var ty: Float = 0
  var tx_pct: Float = 0
  var ty_pct: Float = 0
}

enum ScenePresentation: UInt32 { case fullscreen = 1 }
struct AppRouteSheets {
  let transitioning = false
  func prepare(_ groups: [[ExactSceneEntry]]) -> UInt32? { nil }
}
extension AppRouteRoots {
  @MainActor func update(
    _ host: SessionView, _ snapshot: Snapshot, entriesChanged: Bool, removals: [ExactSceneRemoval]
  ) -> Set<UInt32> {
    removals.withUnsafeBufferPointer {
      update(host, snapshot, entriesChanged: entriesChanged, removals: $0)
    }
  }
}
func entryPresentedStack(_ e: ExactSceneEntry) -> UInt32 { 0 }
func waitingForDialog(_ host: SessionView) -> Bool { false }
func macInputWindow(_ host: SessionView) -> NSWindow? { nil }
func appToolbarBack(_ host: SessionView) -> (id: UInt32, enabled: Bool)? { nil }
func prepareAppBackEdit(_ host: SessionView) -> Bool { false }
func finishAppFieldComposition(_ host: SessionView) -> Bool { false }
func postAppBack(_ session: UnsafeMutableRawPointer) -> Bool { false }

struct ExactSceneBoxShadow {}
func stringBytes(_ body: (Int) -> String) -> String { body(0) }
func exact_snapshot_side_text(_ raw: Int, _ table: UInt32, _ id: UInt64, _ target: Int) -> String {
  shadowWire
}

struct MacRouteOwners {
  var mount: (node: UInt32, pane: NSView)?
  var hasMounts: Bool { mount != nil }
  func pane(_ id: UInt32, _ gen: UInt32) -> NSView? { mount?.node == id ? mount?.pane : nil }
  func retainMounted(_ snapshot: Snapshot) {}
  func localOrigin(_ id: UInt32, _ gen: UInt32, _ o: CGPoint) -> CGPoint { o }
}

struct MacFieldMaterials {
  subscript(_ id: UInt32) -> NSView? { nil }
  func place(_ v: NSView, _ n: ExactSceneNode, _ s: Snapshot) {}
  func remove(_ id: UInt32) {}
}

struct MacInlineRuns {
  static let enabled = false
  var joined: String? = nil
  init() {}
  init(_ h: SessionView, _ s: Snapshot, _ id: UInt32, _ text: String, _ f: inout MacUpdateFonts) {}
}

enum MacImageResults {
  static func reset(_ h: SessionView, id: UInt32) {}
}

enum MacParagraph {
  static func reader(_ view: SceneTextView) -> NSView? { view.subviews.first }
  static func configure(_ t: SceneTextView, _ s: Snapshot, _ id: UInt32, _ e: Bool, _ p: Bool) {}
}

struct MacEditorIdle { mutating func activity() {} }
struct MacScrollGeometry { func schedule(_ h: SessionView, node: UInt32) {} }
final class MacRowImages {}

class MacChoiceBox: SceneBoxView {}
final class AppSceneControl: SceneControlView {}

final class SceneTextView: SceneIdentifiedView, MacAccessibilityLeaf {
  struct Label { var runs = MacInlineRuns() }
  var label: Label?
  var configurations = 0
  var axHidden = false
  var backgroundTransition = MacBackground()
  func configure(
    text: String, font: NSFont, lightInk: UInt32, darkInk: UInt32, hasInk: Bool,
    alignment: NSTextAlignment, decoration: UInt32, spacing: Float, lineHeight: CGFloat?,
    clamp: Int, ellipsis: Bool, whitespace: UInt32, paint: ExactScenePaint?, runs: MacInlineRuns
  ) {
    configurations += 1
  }
  func refreshAppearance(font: NSFont, decoration: UInt32, spacing: Float) {}
  func resetForRecycle() { configurations = 0 }
}

final class SceneLinkTextView: SceneControlView {
  let textView = SceneTextView(frame: .zero)
}

extension NSView {
  func acceptsPointerPress(at point: NSPoint) -> Bool { true }
}

final class SessionView: NSView {
  var geometryObservers: SessionView { self }
  func moved(_ host: SessionView, _ root: UInt32) {}

  override var isFlipped: Bool { true }
  var session: UnsafeMutableRawPointer?
  var snapshot: Snapshot?
  var views: [UInt32: NSView] = [:]
  var hiddenByScene: Set<UInt32> = []
  var hoveredNode: UInt32?
  var fieldFocus: (node: UInt32, generation: UInt32)?
  var placementScale: CGFloat = 2.0
  var textScale: CGFloat = 2.0
  var fades = MacFades()
  let routeRoots = AppRouteRoots()
  let routeSheets = AppRouteSheets()
  let retired = false
  let isDarkAppearance = false
  let shadows = MacBoxShadowHost()
  func activeFocusedMacNodeId() -> UInt32? { nil }
  var routeOwners = MacRouteOwners()
  var fieldMaterials = MacFieldMaterials()
  var identifierCursor: UInt64 = 0
  var testIdSlots: [UInt32: UInt64] = [:]
  var testIds: [UInt32: String] = [:]
  var keyListeners = MacKeyListeners()
  var lastApplyPlacementCount = 0
  var lastApplyReorderParentCount = 0
  var createdViewCount = 0
  var recycledViewCount = 0
  var keyViewLoopDirty = false
  var isWindowKey = false
  var buttonBezels = MacButtonBezels()
  var scrollReportsStorage: AnyObject?
  var deferredWrites = MacDeferredWrites()
  var retiredViews = MacRetiredViews()
  var editorIdle = MacEditorIdle()
  var scrollGeometry = MacScrollGeometry()

  func flushPendingFocusOut() {}
  func performAccessiblePress(_ id: UInt32, mouse: NSEvent? = nil) -> Bool { false }
  func sequentialKeyView(_ id: UInt32, kind: UInt32) -> NSView? { views[id] }
  func focusMacNodeById(_ id: UInt32, notifyEngine: Bool) {}
  func restoreRootResponder() {}
  func presentRefusal(_ msg: String) { preconditionFailure(msg) }
  func refreshPointerTarget() {}
  func take() {}
}

func macTabRank(_ s: Snapshot, _ id: UInt32) -> Int? { nil }
func macRetainsFocus(_ s: Snapshot, _ id: UInt32) -> Bool { false }
func forwardBoxWheelToScrollOwner(_ v: NSView, _ e: NSEvent) -> Bool { false }
func removeAppMaterialFromBox(_ box: SceneBoxView, savingFor host: SessionView? = nil) {}
func macGlassContent(_ v: NSView) -> NSView? { nil }
func macGlassOwner(_ v: NSView) -> UInt32? { nil }
func appContextClick(_ box: SceneBoxView) -> Bool { false }
func isLocalDropHit(_ box: SceneBoxView) -> Bool { false }
func paintMacChoice(_ view: SceneControlView, _ layer: CALayer, _ pressed: Bool) {
  guard view.choiceSelected else { return }
  layer.backgroundColor = packedCGColor(pressed ? 0x1E64_F052 : 0x1E64_F029)
  layer.borderColor = packedCGColor(0x1E64_F0FF)
  layer.borderWidth = 2
}
func macReturnPresses(_ control: SceneControlView) -> Bool { false }
func bindDragLink(_ view: SceneControlView, _ node: ExactSceneNode?, _ snapshot: Snapshot?) {}
func bindSpringLink(_ view: SceneControlView, _ node: ExactSceneNode, _ snapshot: Snapshot) {}
func syncMacChoice(_ view: SceneControlView, _ snapshot: Snapshot) {}
func isAppBackdropSubview(_ v: NSView) -> Bool { false }
func isFormControlSceneKind(_ kind: UInt32) -> Bool { false }
func macHeaderCovered(_ s: Snapshot, _ id: UInt32) -> Bool { false }
func macTabContainer(_ s: Snapshot, _ id: UInt32) -> Bool { false }
func prepareAppRowRecycle(_ h: SessionView, _ s: Snapshot, _ r: Revision, _ rm: [UInt32]) -> Int {
  0
}
func appRowRecycleContainsOld(_ plan: Int, _ id: UInt32) -> Bool { false }
func detachAppRecycledViews(_ h: SessionView, _ plan: Int) -> Int { 0 }
func adoptAppRecycledViews(_ h: SessionView, _ d: Int) {}
func postAppNativeEvent(
  _ s: UnsafeMutableRawPointer, _ t: ExactSceneTarget, _ k: Int32, _ m: String, _ snap: Snapshot
) -> Bool { false }
func macTabRanksChanged(_ r: Revision) -> Bool { false }
func restoreMacCovers(_ h: SessionView, _ s: Snapshot, _ r: Revision, _ i: inout [UInt32]) {}
func refreshShownAuthority(_ s: UnsafeMutableRawPointer, _ snap: Snapshot) {}
func syncAppDialogs(_ h: SessionView, _ s: Snapshot, _ r: Revision) {}
func collectTestIdentifiers(
  _ s: UnsafeMutableRawPointer, _ c: inout UInt64, _ sl: inout [UInt32: UInt64],
  _ ids: inout [UInt32: String]
) {}
func revisitAppScrollOrder(_ h: SessionView, _ p: inout [ObjectIdentifier: NSView]) {}
@MainActor func retireAppBoxShadow(_ h: SessionView, _ id: UInt32) { h.shadows.retire(id) }
func addGlyphTextTouched(_ set: inout Set<UInt32>, _ r: Revision) {}
func addVectorTouched(_ set: inout Set<UInt32>, _ r: Revision, _ s: Snapshot) {}
func isAppToolbarChromeNode(_ s: Snapshot, _ id: UInt32) -> Bool { false }
func syncMacFocusRing(_ v: NSView, _ flags: UInt32) {}
func macHasTitle(_ s: Snapshot, _ id: UInt32) -> Bool { false }
func applyMacTitle(_ v: NSView, _ s: Snapshot, _ id: UInt32) {}
func macHasPointerTarget(_ s: Snapshot, _ id: UInt32) -> Bool { false }
func applyMacPointerTarget(_ v: NSView, _ s: Snapshot, _ id: UInt32) {}
func appDialogRowsChanged(_ r: Revision) -> Bool { !r.dialogs.isEmpty }
func appRemovesDialog(_ row: ExactSceneRemoval) -> Bool { row.table == SceneTable.sheet.rawValue }
func isExternallyHostedAppDialog(_ h: SessionView, _ id: UInt32) -> Bool { false }
func placeNewMacNativeView(_ v: NSView, _ f: CGRect, _ id: UInt32, _ s: Snapshot) -> Bool { false }
@MainActor func applyAppBoxShadow(_ b: SceneBoxView, _ id: UInt32, _ s: Snapshot, _ h: SessionView)
{
  h.shadows.sync(b, id, s, h)
}
@MainActor func macScrollDocumentContainer(_ v: NSView) -> NSView? {
  (v as? SceneScrollView)?.flippedDoc
}
@MainActor func macScrollDocumentNode(_ v: NSView) -> UInt32? {
  (v as? FlippedDocumentView)?.scrollOwner?.nodeId
}
func syncAppMenuCommands(
  _ h: SessionView, _ s: Snapshot, _ r: Revision, whole: Bool, changed: Set<UInt32>,
  removed: [UInt32], reordered: Bool
) {}
func syncAppToolbarChrome(
  _ h: SessionView, _ s: Snapshot, _ r: Revision, whole: Bool, changed: Set<UInt32>,
  removed: [UInt32], reordered: Bool
) {}
func applyAppColourScopes(
  _ h: SessionView, _ s: Snapshot, _ r: Revision, whole: Bool, changed: Set<UInt32>,
  removed: [UInt32]
) {}
func syncAppCaretRevision(_ h: SessionView, _ r: Revision, _ t: Bool) {}
func syncAppCaret(_ h: SessionView) {}
func syncMacTabs(_ h: SessionView, _ s: Snapshot, _ p: [UInt32]) {}
func syncMacWorkspace(
  _ h: SessionView, _ s: Snapshot, _ w: Bool, _ t: Set<UInt32>, _ rm: [UInt32], _ r: Revision
) {}
struct MacDeferredWrites {
  func remove(_ view: NSView) {}
  func resume(_ view: NSView) {}
}
struct ScrollPositionWrites {
  init(_ revision: Revision, _ snapshot: Snapshot) {}
  func apply(_ host: SessionView, _ revision: Revision, _ touched: Set<UInt32>) {}
}
func drainMacWorldCommands(_ h: SessionView) {}
func snapshotDocumentTitle(_ h: SessionView, _ s: Snapshot) -> String { "" }
func retireMacNativeView(_ v: NSView) {}
func retireMacVideo(_ v: NSView) {}
func isImageSceneKind(_ k: UInt32) -> Bool { false }
func isMacImageView(_ v: NSView) -> Bool { false }
func makeMacImageView(_ id: UInt32) -> NSView { NSView() }
func isSvgSceneKind(_ k: UInt32) -> Bool { false }
func isMacVectorView(_ v: NSView) -> Bool { false }
func makeMacVectorView(_ id: UInt32) -> NSView { NSView() }
func macReaderView(_ k: UInt32, _ v: NSView?) -> NSView? { nil }
func macNativeView(_ k: UInt32, _ v: NSView?) -> NSView? { nil }
func isVideoSceneKind(_ k: UInt32) -> Bool { false }
func isMacVideoView(_ v: NSView) -> Bool { false }
func makeMacVideoView(_ id: UInt32) -> NSView { NSView() }
func isWorldSceneKind(_ k: UInt32) -> Bool { false }
func isMacWorldView(_ v: NSView) -> Bool { false }
func makeMacWorldView() -> NSView { NSView() }
func macFormControlView(_ kind: UInt32, _ old: NSView?, _ id: UInt32) -> NSView? { nil }
func hasGlyphLinesRow(_ s: Snapshot, _ id: UInt32) -> Bool { false }
func isMacGlyphTextView(_ v: NSView) -> Bool { false }
func makeMacGlyphTextView() -> NSView { NSView() }
func resetRecycledMacGlyphText(_ v: NSView, _ s: Snapshot?, _ id: UInt32) {}
func snapshotFieldHints(_ s: Snapshot, _ id: UInt32) -> Int? { nil }
func matchesMacFieldView(_ v: NSView, multiline: Bool, hints: Int?) -> Bool { false }
func makeMacFieldView(_ id: UInt32, multiline: Bool, hints: Int?, host: SessionView) -> (
  NSView, Bool
) { (NSView(), false) }
@MainActor func isMacScrollView(_ v: NSView) -> Bool { v is SceneScrollView }
@MainActor func makeMacScrollView(_ id: UInt32, host: SessionView) -> NSView {
  let s = SceneScrollView(nodeId: id, frame: .zero)
  s.host = host
  return s
}
func isClosedAppDialog(_ h: SessionView, _ id: UInt32, _ s: Snapshot) -> Bool {
  s.dialogs[id]?.commanded == 1
}
func snapshotEffectRow(_ s: Snapshot, _ id: UInt32) -> ExactSceneEffect? { nil }
func configureMacGlyphTextView(
  _ v: NSView, _ id: UInt32, _ s: Snapshot, _ h: SessionView, _ i: String?
) -> Bool { false }
func configureMacImageView(
  _ v: NSView, _ id: UInt32, _ n: ExactSceneNode, _ s: Snapshot, _ h: SessionView, _ i: String?
) -> Bool { false }
func configureMacVectorView(
  _ v: NSView, _ id: UInt32, _ s: Snapshot, _ h: SessionView, _ i: String?
) -> Bool { false }
func configureMacNativeView(_ v: NSView, _ h: SessionView, _ n: ExactSceneNode, _ d: Bool) throws
  -> Bool
{ false }
func configureMacReader(
  _ v: NSView, _ id: UInt32, _ n: ExactSceneNode, _ s: Snapshot, _ h: SessionView, _ i: String?
) -> Bool { false }
func configureMacVideoView(
  _ v: NSView, _ host: SessionView, _ id: UInt32, _ s: Snapshot, _ i: String?, _ disabled: Bool,
  _ pointerNone: Bool
) -> Bool { false }
func configureMacWorldView(
  _ v: NSView, _ id: UInt32, _ s: Snapshot, _ h: SessionView, _ i: String?
) -> Bool { false }
func configureMacFieldView(
  _ v: NSView, _ id: UInt32, _ n: ExactSceneNode, _ s: Snapshot, _ h: SessionView,
  _ d: Bool, _ i: Bool, _ idStr: String?, _ f: inout MacUpdateFonts
) -> Bool { false }
func configureMacFormControlView(
  _ v: NSView, _ id: UInt32, _ n: ExactSceneNode, _ s: Snapshot, _ h: SessionView,
  _ d: Bool, _ i: Bool, _ idStr: String?
) -> Bool { false }
func macFocusTargetView(_ v: NSView) -> NSView { v }
func snapshotTextStyleExtra(_ r: ExactSceneTextStyle) -> MacTextStyleExtra { MacTextStyleExtra() }
func macWhitespaceIsNowrap(_ w: UInt32) -> Bool { false }
@MainActor func configureMacScrollView(
  _ v: NSView, _ id: UInt32, _ s: Snapshot, _ h: SessionView, _ i: String?, _ axHidden: Bool
) -> Bool { v is SceneScrollView }
func appContextTarget(_ s: Snapshot, _ n: ExactSceneNode) -> Bool { false }
func macHasMaterial(_ snapshot: Snapshot, _ id: UInt32) -> Bool { false }
func applyAppMaterialOnBox(
  _ b: SceneBoxView, _ id: UInt32, _ s: Snapshot, _ h: SessionView, closed: Bool
) {}
func configureMacButtonSymbol(
  _ f: MacButtonFace, _ sym: UInt32?, leading: Bool, _ s: Snapshot, _ h: SessionView
) {}
@MainActor func appOuterShadowCarriers(_ h: SessionView, _ id: UInt32) -> [NSView] {
  h.shadows.outerCarriers(for: id)
}
func deferAppScrollOrder(_ p: NSView, _ desired: [NSView]) -> Bool { false }
func refreshAppMaterialAppearance(_ b: SceneBoxView, _ ap: NSAppearance?) {}
func textAlignment(_ raw: UInt32) -> NSTextAlignment { .natural }
func resolveMacCustomFont(
  _ h: SessionView, _ f: UInt32, _ s: CGFloat, _ w: UInt32, _ sl: UInt32, _ n: UInt32
) -> NSFont? { nil }
func resolveMacFont(
  _ size: CGFloat, _ weight: UInt32, _ slant: UInt32, _ numeric: UInt32, _ family: UInt32
) -> NSFont { NSFont.systemFont(ofSize: size) }
func macClippedRowImage(_ v: NSView) -> Bool { false }
func appListPlacement(
  _ s: UnsafeMutableRawPointer, _ id: UInt32, _ shift: UnsafeMutablePointer<Double>?,
  _ slack: UnsafeMutablePointer<Double>?
) -> Int { 0 }
func snapMacScrollTarget(_ h: SessionView, _ id: UInt32, _ sc: SceneScrollView, _ p: CGPoint)
  -> CGPoint
{ p }
func queryAppScrollQuiet(
  _ s: UnsafeMutableRawPointer, _ id: UInt32, _ lo: UnsafeMutablePointer<Double>,
  _ hi: UnsafeMutablePointer<Double>
) -> Bool { false }
func setAppScrollInteractive(_ s: UnsafeMutableRawPointer, _ i: Bool) {}
func postAppScrolled(
  _ s: UnsafeMutableRawPointer, _ sid: UInt64, _ gen: UInt32,
  _ target: UnsafeMutablePointer<ExactSceneTarget>, _ offset: Double, _ max: Double, _ done: Bool
) -> Bool { false }

@MainActor
private func captureRGBA(_ view: NSView) -> [UInt8] {
  view.window?.layoutIfNeeded()
  view.window?.displayIfNeeded()
  CATransaction.flush()
  guard let rep = view.bitmapImageRepForCachingDisplay(in: view.bounds) else {
    preconditionFailure("bitmapImageRepForCachingDisplay returned nil")
  }
  view.cacheDisplay(in: view.bounds, to: rep)
  let count = rep.bytesPerRow * rep.pixelsHigh
  guard let ptr = rep.bitmapData else { preconditionFailure("missing bitmapData") }
  return Array(UnsafeBufferPointer(start: ptr, count: count))
}

@MainActor
private func makeRevision(
  _ revNum: inout UInt64, whole: Bool, roots: [UInt32],
  build: (Revision, (UInt32, SceneKind, UInt32, Float, Float, Float, Float, [UInt32]) -> Void) ->
    Void
) -> Revision {
  revNum += 1
  let rev = Revision()
  rev.header = ExactSceneHeader(
    revision: revNum, session: 1, generation: 1, whole: whole ? 1 : 0, roots: UInt32(roots.count))
  rev.children = roots
  let addNode: (UInt32, SceneKind, UInt32, Float, Float, Float, Float, [UInt32]) -> Void = {
    id, kind, flags, x, y, w, h, kids in
    let off = UInt32(rev.children.count)
    rev.children.append(contentsOf: kids)
    rev.nodes.append(
      ExactSceneNode(
        node: id, generation: 1, kind: kind.rawValue, flags: flags,
        x: x, y: y, width: w, height: h,
        children_offset: off, children_count: UInt32(kids.count)))
  }
  build(rev, addNode)
  return rev
}

@MainActor
private func checkBoxLayerPixelParity() {
  let win = NSWindow(
    contentRect: NSRect(x: 0, y: 0, width: 400, height: 200),
    styleMask: [.titled], backing: .buffered, defer: false)
  win.appearance = NSAppearance(named: .aqua)
  let root = NSView(frame: NSRect(x: 0, y: 0, width: 400, height: 200))
  root.wantsLayer = true
  win.contentView = root

  func assertMatchesFresh(
    _ box: SceneBoxView, paint: ExactScenePaint?, clip: ExactSceneClipRect?,
    overrideDark: Bool? = nil, label: String
  ) {
    let actual = captureRGBA(box)
    let fresh = SceneBoxView(nodeId: 999, frame: box.frame)
    fresh.appearance =
      overrideDark.map { NSAppearance(named: $0 ? .darkAqua : .aqua) } ?? box.appearance
    fresh.paint = paint
    root.addSubview(fresh)
    fresh.applyClip(clip)
    fresh.needsDisplay = true
    let expected = captureRGBA(fresh)
    fresh.removeFromSuperview()
    precondition(actual == expected, "pixel mismatch for \(label)")
  }

  // 1. Uniform direct layer (radius 0), 2. Unclipped rounded (fillLayer), 3. Square per-side
  // border (reused borderLayers), 4. Rounded heterogeneous border (CAShapeLayer ring).
  let uniformDirect = ExactScenePaint(
    background_light: 0xF5F7_FAFF, background_dark: 0x1E22_2BFF,
    top: 1, right: 1, bottom: 1, left: 1,
    top_light: 0xCBD5_E1FF, right_light: 0xCBD5_E1FF,
    bottom_light: 0xCBD5_E1FF, left_light: 0xCBD5_E1FF,
    top_dark: 0x4755_69FF, right_dark: 0x4755_69FF,
    bottom_dark: 0x4755_69FF, left_dark: 0x4755_69FF)
  let uniformRounded = ExactScenePaint(
    background_light: 0xE8F0_FEFF, background_dark: 0x1A2A_44FF,
    top: 1, right: 1, bottom: 1, left: 1,
    top_light: 0x3B82_F6FF, right_light: 0x3B82_F6FF,
    bottom_light: 0x3B82_F6FF, left_light: 0x3B82_F6FF,
    top_dark: 0x60A5_FAFF, right_dark: 0x60A5_FAFF,
    bottom_dark: 0x60A5_FAFF, left_dark: 0x60A5_FAFF,
    top_left_x: 8, top_left_y: 8, top_right_x: 8, top_right_y: 8,
    bottom_right_x: 8, bottom_right_y: 8, bottom_left_x: 8, bottom_left_y: 8)
  let squareBottom = ExactScenePaint(
    background_light: 0xFFFF_FFFF, background_dark: 0x1118_27FF,
    bottom: 2, left: 3,
    bottom_light: 0xE5E7_EBFF, left_light: 0x2563_EBFF,
    bottom_dark: 0x3741_51FF, left_dark: 0x60A5_FAFF)
  let roundedMulti = ExactScenePaint(
    background_light: 0xFEF3_C7FF, background_dark: 0x451A_03FF,
    top: 2, right: 1, bottom: 3, left: 2,
    top_light: 0xD977_06FF, right_light: 0xB453_09FF,
    bottom_light: 0x9240_0EFF, left_light: 0xF59E_0BFF,
    top_dark: 0xFBBF_24FF, right_dark: 0xF59E_0BFF,
    bottom_dark: 0xD977_06FF, left_dark: 0xFDE6_8AFF,
    top_left_x: 10, top_left_y: 10, top_right_x: 4, top_right_y: 4,
    bottom_right_x: 10, bottom_right_y: 10, bottom_left_x: 4, bottom_left_y: 4)

  let styles: [(String, ExactScenePaint)] = [
    ("uniform-direct", uniformDirect),
    ("uniform-rounded", uniformRounded),
    ("square-per-side", squareBottom),
    ("rounded-heterogeneous", roundedMulti),
  ]

  for (name, p) in styles {
    let box = SceneBoxView(nodeId: 1, frame: NSRect(x: 10, y: 10, width: 80, height: 32))
    box.paint = p
    root.addSubview(box)
    box.needsDisplay = true
    let lightInitial = captureRGBA(box)
    assertMatchesFresh(box, paint: p, clip: nil, label: "\(name) initial light")

    // Capture layer identities to verify in-place reuse on resize.
    let sublayersBefore = (box.layer?.sublayers ?? []).map { ObjectIdentifier($0) }

    // Unchanged redraw must remain pixel-identical.
    box.needsDisplay = true
    assertMatchesFresh(box, paint: p, clip: nil, label: "\(name) unchanged redraw")

    // Width resize: unclipped uniform rounded reuses fillLayer; square per-side reuses edges.
    box.frame = NSRect(x: 10, y: 10, width: 160, height: 32)
    assertMatchesFresh(box, paint: p, clip: nil, label: "\(name) width resize 80->160")
    if name == "uniform-rounded" || name == "square-per-side" {
      let sublayersAfter = (box.layer?.sublayers ?? []).map { ObjectIdentifier($0) }
      precondition(
        sublayersBefore == sublayersAfter && !sublayersAfter.isEmpty,
        "\(name) must reuse CALayer sublayers across width resize")
    }

    // Height shrink below 2 * radius (clamps radius 8 -> 4), then restore.
    box.frame = NSRect(x: 10, y: 10, width: 160, height: 8)
    assertMatchesFresh(box, paint: p, clip: nil, label: "\(name) clamped-radius shrink")
    box.frame = NSRect(x: 10, y: 10, width: 80, height: 32)
    assertMatchesFresh(box, paint: p, clip: nil, label: "\(name) restore 80x32")

    // Clip toggle switches unclipped uniform rounded between fillLayer and direct backing layer.
    let clip = ExactSceneClipRect(node: 1, x: 0, y: 0, width: 80, height: 32)
    box.applyClip(clip)
    box.needsDisplay = true
    assertMatchesFresh(box, paint: p, clip: clip, label: "\(name) clipped light")
    box.applyClip(nil)
    box.needsDisplay = true
    assertMatchesFresh(box, paint: p, clip: nil, label: "\(name) unclipped light")

    // Window appearance Light -> Dark -> Light transition.
    win.appearance = NSAppearance(named: .darkAqua)
    let darkPixels = captureRGBA(box)
    precondition(darkPixels != lightInitial, "\(name) dark appearance must repaint")
    assertMatchesFresh(box, paint: p, clip: nil, label: "\(name) dark appearance")

    win.appearance = NSAppearance(named: .aqua)
    let restoredLight = captureRGBA(box)
    precondition(restoredLight == lightInitial, "\(name) light restore must match initial")
    assertMatchesFresh(box, paint: p, clip: nil, label: "\(name) restored light")

    // Per-view appearance override.
    box.appearance = NSAppearance(named: .darkAqua)
    assertMatchesFresh(box, paint: p, clip: nil, overrideDark: true, label: "\(name) view dark")
    box.appearance = nil
    assertMatchesFresh(box, paint: p, clip: nil, label: "\(name) view inherited light")

    // Transition to paintless and back.
    box.paint = nil
    box.needsDisplay = true
    assertMatchesFresh(box, paint: nil, clip: nil, label: "\(name) cleared paint")
    box.paint = p
    box.needsDisplay = true
    assertMatchesFresh(box, paint: p, clip: nil, label: "\(name) re-painted")

    box.removeFromSuperview()
  }

  // SceneControlView selected bezel toggle must invalidate cached paintless layer.
  let control = SceneControlView(nodeId: 2, frame: NSRect(x: 10, y: 10, width: 100, height: 28))
  root.addSubview(control)
  control.needsDisplay = true
  let plainBezel = captureRGBA(control)
  control.setAccessibilitySelected(true)
  let face = control.applyNativeButton(
    title: "Select", font: .systemFont(ofSize: 13), ink: nil, drawBezel: true,
    bezels: MacButtonBezels())
  control.needsDisplay = true
  let selectedPixels = captureRGBA(control)
  precondition(selectedPixels != plainBezel, "selected bezel must paint")
  func pixels() -> CGImage {
    face.updateLayer()
    guard let image = face.layer?.contents else { fatalError("missing button bitmap") }
    return image as! CGImage
  }
  let first = pixels()
  face.needsDisplay = true
  precondition(pixels() === first, "unchanged caption repainted")
  _ = control.applyNativeButton(
    title: "Remove", font: .systemFont(ofSize: 13), ink: nil, drawBezel: true,
    bezels: MacButtonBezels())
  let renamed = pixels()
  precondition(renamed !== first, "reused the previous title")
  control.setPressed(true)
  control.updateLayer()
  let down = pixels()
  precondition(down !== renamed, "reused the released button")
  control.setPressed(false)
  control.updateLayer()
  precondition(pixels() !== down, "button stayed pressed")
  face.appearance = NSAppearance(named: .darkAqua)
  let dark = pixels()
  face.appearance = NSAppearance(named: .aqua)
  precondition(pixels() !== dark, "reused a dark caption")
  face.setFrameSize(NSSize(width: 140, height: 28))
  let resized = pixels()
  precondition(resized.width > first.width, "old bitmap stretched after resize")
  root.scaleUnitSquare(to: NSSize(width: 2, height: 2))
  precondition(pixels().width == 2 * resized.width, "button ignored page zoom")
  root.scaleUnitSquare(to: NSSize(width: 0.5, height: 0.5))
  control.setAccessibilitySelected(false)
  control.clearNativeButton()
  control.needsDisplay = true
  let clearedBezel = captureRGBA(control)
  precondition(clearedBezel == plainBezel, "clearing selected bezel must restore paintless layer")
  control.removeFromSuperview()
}

@MainActor
private func checkKeyListenersFocusPlacementAndScrollExtent() {
  let win = NSWindow(
    contentRect: NSRect(x: 0, y: 0, width: 800, height: 600),
    styleMask: [.titled], backing: .buffered, defer: false)
  win.appearance = NSAppearance(named: .aqua)
  let host = SessionView(frame: NSRect(x: 0, y: 0, width: 800, height: 600))
  host.wantsLayer = true
  win.contentView = host
  var dummySession = 1
  host.session = withUnsafeMutablePointer(to: &dummySession) { UnsafeMutableRawPointer($0) }

  var revNum: UInt64 = 0
  let cardPaint = ExactScenePaint(background_light: 0xF1F5_F9FF, background_dark: 0x1E29_3BFF)
  let hoverPaint = ExactScenePaint(background_light: 0xE2E8_F0FF, background_dark: 0x3341_55FF)

  // Build initial tree:
  // 1 (root, fieldKey) -> [10 (left pane), 20 (right pane)]
  //   10 (box) -> [11 (focusable control, fieldKey), 12 (sibling box)]
  //   20 (box) -> [21 (control, fieldKey), 30 (scrollA), 40 (scrollB)]
  //     30 (scrollA) -> [31 (wrapper)] -> [100, 101, 102] (rows, height 50 each -> 150)
  //     40 (scrollB) -> [200] (row, height 40 -> 40)
  try! host.apply(
    makeRevision(&revNum, whole: true, roots: [1]) { rev, add in
      add(1, .box, SceneFlag.fieldKey, 0, 0, 800, 600, [10, 20])
      rev.paints[1] = cardPaint
      add(10, .box, 0, 0, 0, 240, 600, [11, 12])
      rev.paints[10] = cardPaint
      rev.paintorders[10] = ExactScenePaintOrder(node: 10, rank: 1)
      add(
        11, .pressable, SceneFlag.pressable | SceneFlag.focusable | SceneFlag.fieldKey, 8, 8, 224,
        32, [])
      rev.paints[11] = cardPaint
      add(12, .box, 0, 8, 48, 224, 32, [])
      rev.paints[12] = cardPaint
      add(20, .box, 0, 240, 0, 560, 600, [21, 30, 40])
      rev.paints[20] = cardPaint
      add(21, .pressable, SceneFlag.pressable | SceneFlag.fieldKey, 8, 8, 120, 28, [])
      rev.paints[21] = cardPaint
      add(30, .scroll, SceneFlag.scrolls, 8, 44, 544, 240, [31])
      add(31, .box, 0, 0, 0, 544, 150, [100, 101, 102])
      for (i, id) in [UInt32(100), 101, 102].enumerated() {
        add(id, .box, SceneFlag.nativeHover, 0, Float(i * 50), 544, 50, [])
        rev.paints[id] = cardPaint
      }
      add(40, .scroll, SceneFlag.scrolls, 8, 300, 544, 200, [200])
      add(200, .box, 0, 0, 0, 544, 40, [])
      rev.paints[200] = cardPaint
    })

  let snap = host.snapshot!
  let scrollA = host.views[30] as! SceneScrollView
  let scrollB = host.views[40] as! SceneScrollView
  precondition(host.keyListeners.order == [1, 11, 21], "initial key listener order")
  precondition(scrollA.flippedDoc.frame.size == CGSize(width: 544, height: 150))
  precondition(scrollB.flippedDoc.frame.size == CGSize(width: 544, height: 40))
  let panes = host.views[1]!
  precondition(panes.subviews == [host.views[20]!, host.views[10]!], "initial z order")
  try! host.apply(
    makeRevision(&revNum, whole: false, roots: [1]) { rev, _ in
      rev.removals.append(ExactSceneRemoval(table: SceneTable.paintorder.rawValue, key: 10))
    })
  precondition(panes.subviews == [host.views[10]!, host.views[20]!], "restored document order")

  // Verify memoized placement matches uncached placement for every mounted view.
  func verifyPlacementParity(_ label: String) {
    for id in snap.all {
      guard let view = host.views[id] else { continue }
      let (expectedParent, rawFrame, absOrigin, _) = host.placement(id, in: snap)
      let expectedFrame = PixelGrid(scale: host.textScale).snapRect(
        rawFrame, origin: absOrigin, in: expectedParent)
      precondition(view.superview === expectedParent, "\(label): wrong superview for \(id)")
      precondition(view.frame == expectedFrame, "\(label): wrong frame for \(id)")
    }
  }
  verifyPlacementParity("initial")

  // Make control 11 the window's firstResponder.
  let focused = host.views[11]!
  precondition(win.makeFirstResponder(focused) && win.firstResponder === focused)

  // 1. Paint/hover-only update inside scrollA: scrollExtent MUST be skipped, focus retained.
  snap.scrollExtentCallCount = 0
  try! host.apply(
    makeRevision(&revNum, whole: false, roots: [1]) { rev, add in
      add(101, .box, SceneFlag.nativeHover, 0, 50, 544, 50, [])
      rev.paints[101] = hoverPaint
    })
  precondition(snap.scrollExtentCallCount == 0, "hover-only repaint must skip scrollExtent")
  precondition(scrollA.flippedDoc.frame.size == CGSize(width: 544, height: 150))
  precondition(win.firstResponder === focused, "hover repaint lost focus")

  // 2. Pure sibling swap inside scrollA (non-fork container 31):
  //    scrollExtent skipped, keyListeners order intact, subviews reordered.
  snap.scrollExtentCallCount = 0
  try! host.apply(
    makeRevision(&revNum, whole: false, roots: [1]) { rev, add in
      add(31, .box, 0, 0, 0, 544, 150, [101, 100, 102])
    })
  precondition(snap.scrollExtentCallCount == 0, "pure sibling swap must skip scrollExtent")
  precondition(host.keyListeners.order == [1, 11, 21])
  precondition(
    scrollA.flippedDoc.subviews.map { ObjectIdentifier($0) }
      == [host.views[101]!, host.views[100]!, host.views[102]!].map { ObjectIdentifier($0) },
    "sibling swap must reorder scroll document subviews")
  precondition(win.firstResponder === focused)

  // 3. Row height grows inside scrollA -> scrollExtent MUST recompute immediately.
  snap.scrollExtentCallCount = 0
  try! host.apply(
    makeRevision(&revNum, whole: false, roots: [1]) { rev, add in
      add(102, .box, SceneFlag.nativeHover, 0, 100, 544, 110, [])
      rev.paints[102] = cardPaint
    })
  precondition(snap.scrollExtentCallCount == 1, "child height growth must recompute scrollExtent")
  precondition(scrollA.flippedDoc.frame.size == CGSize(width: 544, height: 210))

  // 4. Reparent row 102 directly from wrapper 31 (inside scrollA) into scrollB:
  //    BOTH scrollA (shrinks) and scrollB (grows) MUST recompute their extents!
  snap.scrollExtentCallCount = 0
  try! host.apply(
    makeRevision(&revNum, whole: false, roots: [1]) { rev, add in
      add(31, .box, 0, 0, 0, 544, 100, [101, 100])
      add(40, .scroll, SceneFlag.scrolls, 8, 300, 544, 200, [200, 102])
      add(102, .box, SceneFlag.nativeHover, 0, 40, 544, 110, [])
    })
  precondition(snap.scrollExtentCallCount == 2, "reparent across scrolls must update both")
  precondition(scrollA.flippedDoc.frame.size == CGSize(width: 544, height: 100))
  precondition(scrollB.flippedDoc.frame.size == CGSize(width: 544, height: 150))
  verifyPlacementParity("after-reparent")

  // 5. Remove row 100 from scrollA -> scrollA recomputes and shrinks (100 -> 50? 101 is at y=50, h=50 -> 100;
  //    remove 101 at y=50 so remaining 100 is at y=0, h=50 -> 50).
  snap.scrollExtentCallCount = 0
  try! host.apply(
    makeRevision(&revNum, whole: false, roots: [1]) { rev, add in
      add(31, .box, 0, 0, 0, 544, 50, [100])
      rev.removals.append(ExactSceneRemoval(table: SceneTable.node.rawValue, key: 101))
    })
  precondition(snap.scrollExtentCallCount == 1, "removing row must recompute scrollExtent")
  precondition(scrollA.flippedDoc.frame.size == CGSize(width: 544, height: 50))

  // 6. ClipRect added then removed on wrapper 31 (height 50, child 100 grows to 120):
  //    With ClipRect on 31, walk stops at 31 (extent 50); removing ClipRect exposes child (120).
  try! host.apply(
    makeRevision(&revNum, whole: false, roots: [1]) { rev, add in
      add(100, .box, SceneFlag.nativeHover, 0, 0, 544, 120, [])
      rev.clips.append(ExactSceneClipRect(node: 31, x: 0, y: 0, width: 544, height: 50))
    })
  precondition(scrollA.flippedDoc.frame.size == CGSize(width: 544, height: 50))
  snap.scrollExtentCallCount = 0
  try! host.apply(
    makeRevision(&revNum, whole: false, roots: [1]) { rev, _ in
      rev.removals.append(ExactSceneRemoval(table: SceneTable.cliprect.rawValue, key: 31))
    })
  precondition(snap.scrollExtentCallCount == 1, "removing ClipRect must recompute scrollExtent")
  precondition(scrollA.flippedDoc.frame.size == CGSize(width: 544, height: 120))

  // 7. Explicit ScrollExtent added then removed on scrollA.
  snap.scrollExtentCallCount = 0
  try! host.apply(
    makeRevision(&revNum, whole: false, roots: [1]) { rev, _ in
      rev.presented.append(30)
      rev.scroll_extents.append(ExactSceneScrollExtent(node: 30, width: 544, height: 500))
    })
  precondition(snap.scrollExtentCallCount == 1, "adding ScrollExtent must recompute")
  precondition(
    scrollA.flippedDoc.frame.size == CGSize(width: 544, height: 500), "ScrollExtent add size")
  snap.scrollExtentCallCount = 0
  try! host.apply(
    makeRevision(&revNum, whole: false, roots: [1]) { rev, _ in
      rev.removals.append(ExactSceneRemoval(table: SceneTable.scrollextent.rawValue, key: 30))
    })
  precondition(snap.scrollExtentCallCount == 1, "removing ScrollExtent must recompute")
  precondition(
    scrollA.flippedDoc.frame.size == CGSize(width: 544, height: 120), "ScrollExtent remove size")

  // 8. Dialog row added & removed on child 102 inside scrollB triggers extent recompute.
  snap.scrollExtentCallCount = 0
  try! host.apply(
    makeRevision(&revNum, whole: false, roots: [1]) { rev, _ in
      rev.presented.append(102)
      rev.dialogs.append(ExactSceneDialog(node: 102, commanded: 1))
    })
  precondition(snap.scrollExtentCallCount >= 1, "adding Dialog must recompute")
  precondition(scrollB.flippedDoc.frame.size == CGSize(width: 544, height: 40), "Dialog add size")
  snap.scrollExtentCallCount = 0
  try! host.apply(
    makeRevision(&revNum, whole: false, roots: [1]) { rev, _ in
      rev.removals.append(ExactSceneRemoval(table: SceneTable.sheet.rawValue, key: 102))
    })
  precondition(snap.scrollExtentCallCount >= 1, "removing Dialog must recompute")
  precondition(
    scrollB.flippedDoc.frame.size == CGSize(width: 544, height: 150), "Dialog remove size")

  // 9. Promote row 102 from scrollB to scene roots -> scrollB MUST recompute and shrink.
  snap.scrollExtentCallCount = 0
  try! host.apply(
    makeRevision(&revNum, whole: false, roots: [1, 102]) { rev, add in
      add(40, .scroll, SceneFlag.scrolls, 8, 300, 544, 200, [200])
    })
  precondition(snap.scrollExtentCallCount == 1, "promoting child to root must update old scroll")
  precondition(scrollB.flippedDoc.frame.size == CGSize(width: 544, height: 40))

  // 10. Focus retention across toggle (append/remove overlay) + #5885 attach-before-detach
  //     container swap + sibling reorder around focused control 11.
  // Toggle overlay 900 on and off.
  try! host.apply(
    makeRevision(&revNum, whole: false, roots: [1]) { rev, add in
      add(1, .box, SceneFlag.fieldKey, 0, 0, 800, 600, [10, 20, 900])
      add(900, .box, SceneFlag.fieldKey, 200, 100, 400, 300, [])
      rev.paints[900] = cardPaint
      rev.removals.append(ExactSceneRemoval(table: SceneTable.node.rawValue, key: 102))
    })
  precondition(host.keyListeners.order == [1, 11, 21, 900], "adding key listener")
  precondition(win.firstResponder === focused, "opening overlay lost focus")

  try! host.apply(
    makeRevision(&revNum, whole: false, roots: [1]) { rev, add in
      add(1, .box, SceneFlag.fieldKey, 0, 0, 800, 600, [10, 20])
      rev.removals.append(ExactSceneRemoval(table: SceneTable.node.rawValue, key: 900))
    })
  precondition(host.keyListeners.order == [1, 11, 21], "removing key listener")
  precondition(win.firstResponder === focused, "closing overlay lost focus")

  // Attach-before-detach (#5885): demote painted container 10 to layout-only (remove paint) while
  // mounting brand-new painted container 15 wrapping focused control 11 and sibling 12.
  try! host.apply(
    makeRevision(&revNum, whole: false, roots: [1]) { rev, add in
      add(10, .box, 0, 0, 0, 240, 600, [15])
      rev.removals.append(ExactSceneRemoval(table: SceneTable.paint.rawValue, key: 10))
      add(15, .box, 0, 4, 4, 232, 592, [11, 12])
      rev.paints[15] = cardPaint
    })
  precondition(host.views[10] == nil && host.views[15] != nil)
  precondition(focused.superview === host.views[15], "focused control must attach to new container")
  precondition(win.firstResponder === focused, "attach-before-detach container swap lost focus")
  verifyPlacementParity("after-container-swap")

  // Sibling swap around focused control 11 inside container 15 must retain firstResponder.
  try! host.apply(
    makeRevision(&revNum, whole: false, roots: [1]) { rev, add in
      add(15, .box, 0, 4, 4, 232, 592, [12, 11])
    })
  let box15 = host.views[15]!
  precondition(
    box15.subviews.map { ObjectIdentifier($0) }
      == [host.views[12]!, focused].map { ObjectIdentifier($0) },
    "sibling swap around focused control must reorder subviews")
  precondition(win.firstResponder === focused, "sortMacSubviews sibling swap lost focus")

  // 11. Key listener flag toggle (update) + fork branch swap.
  try! host.apply(
    makeRevision(&revNum, whole: false, roots: [1]) { rev, add in
      add(11, .pressable, SceneFlag.pressable | SceneFlag.focusable, 8, 8, 224, 32, [])
    })
  precondition(host.keyListeners.order == [1, 21], "clearing fieldKey must drop listener")
  try! host.apply(
    makeRevision(&revNum, whole: false, roots: [1]) { rev, add in
      add(
        11, .pressable, SceneFlag.pressable | SceneFlag.focusable | SceneFlag.fieldKey, 8, 8, 224,
        32, [])
    })
  precondition(host.keyListeners.order == [1, 11, 21], "restoring fieldKey must re-add listener")
  try! host.apply(
    makeRevision(&revNum, whole: false, roots: [1]) { rev, add in
      add(1, .box, SceneFlag.fieldKey, 0, 0, 800, 600, [20, 10])
    })
  precondition(host.keyListeners.order == [1, 21, 11], "fork swap must reorder key listeners")
  precondition(win.firstResponder === focused, "branch swap lost focus")
  verifyPlacementParity("final")

  // Direct rows keep their frames in the document while its bounds move.
  func moveRows(_ top: Float, whole: Bool = false, height: Float = 44, left: Float = 0) {
    try! host.apply(
      makeRevision(&revNum, whole: whole, roots: [40]) { rev, add in
        if whole {
          add(40, .scroll, SceneFlag.scrolls, 0, 0, 320, 200, [201, 202])
          rev.scroll_extents = [ExactSceneScrollExtent(node: 40, width: 404)]
        }
        add(201, .pressable, SceneFlag.pressable, left, top, 120, height, [])
        add(202, .box, SceneFlag.nativeHover, left, top + height, 320, 500, [])
      })
  }
  moveRows(106, whole: true)
  let list = host.views[40] as! SceneScrollView
  let button = host.views[201]!
  let row = host.views[202]!
  let local = button.frame
  list.contentView.scroll(to: CGPoint(x: 0, y: 40))
  let screen = button.accessibilityFrame()
  precondition(!screen.isEmpty)
  moveRows(98)
  precondition(button.frame == local && host.lastApplyPlacementCount == 1)
  precondition(list.contentView.bounds.minY == 40)
  precondition(list.flippedDoc.frame.height == 642)
  precondition(button.accessibilityFrame() == screen.offsetBy(dx: 0, dy: 8))
  precondition(button.convert(button.bounds, to: list).minY == 58)
  verifyPlacementParity("translated document")
  host.resnapDescendants(40, in: snap)
  precondition(button.frame == local, "resnapping lost the document translation")
  moveRows(98, height: 60)
  precondition(button.frame.height == 60 && row.convert(row.bounds, to: list).minY == 118)
  moveRows(106, height: 60)
  precondition(list.flippedDoc.bounds.origin == .zero)
  precondition(row.convert(row.bounds, to: list).minY == 126)

  // A partial move or two different deltas must leave the document alone.
  try! host.apply(
    makeRevision(&revNum, whole: false, roots: [40]) { _, add in
      add(202, .box, SceneFlag.nativeHover, 0, 170, 320, 500, [])
    })
  precondition(button.convert(button.bounds, to: list).minY == 66)
  moveRows(98, height: 60)
  precondition(list.flippedDoc.bounds.origin == .zero)
  precondition(button.convert(button.bounds, to: list).minY == 58)
  precondition(row.convert(row.bounds, to: list).minY == 118)

  // Move an 84-point margin between edges while reading below the start.
  list.contentView.scroll(to: CGPoint(x: 16, y: 40))
  let original = button.accessibilityFrame()
  let position = list.contentView.bounds.origin
  precondition(position == CGPoint(x: 16, y: 40))
  let resting = button.frame
  func hitsButton(_ x: CGFloat) -> Bool {
    list.hitTest(list.convert(CGPoint(x: x, y: 80), to: list.superview)) === button
  }
  precondition(hitsButton(24) && !hitsButton(144))
  moveRows(98, height: 60, left: 84)
  precondition(host.lastApplyPlacementCount == 1, "side clearance placed individual rows")
  precondition(button.frame == resting && list.contentView.bounds.origin == position)
  precondition(button.accessibilityFrame() == original.offsetBy(dx: 84, dy: 0))
  precondition(!hitsButton(24) && hitsButton(144))
  verifyPlacementParity("side clearance")
  moveRows(106, height: 60, left: 84)
  precondition(button.accessibilityFrame() == original.offsetBy(dx: 84, dy: -8))
  moveRows(98, height: 60)
  precondition(host.lastApplyPlacementCount == 1 && list.flippedDoc.bounds.origin == .zero)
  precondition(
    button.accessibilityFrame() == original && list.contentView.bounds.origin == position)
  precondition(hitsButton(24) && !hitsButton(144))

  // Two rows moving different distances still need their own placements.
  try! host.apply(
    makeRevision(&revNum, whole: false, roots: [40]) { _, add in
      add(201, .pressable, SceneFlag.pressable, 84, 106, 120, 60, [])
      add(202, .box, SceneFlag.nativeHover, 42, 166, 320, 500, [])
    })
  precondition(list.flippedDoc.bounds.origin == .zero)
  precondition(button.accessibilityFrame() == original.offsetBy(dx: 84, dy: -8))
  precondition(row.convert(row.bounds, to: list).minX == 26)

  // Half a sheet pixel is a whole pixel in the zoomed window.
  let priorScale = host.textScale
  let sheet = NSWindow(
    contentRect: win.frame, styleMask: [.titled], backing: .buffered, defer: false)
  let scale = sheet.backingScaleFactor
  host.textScale = 2 * scale
  host.routeOwners.mount = (40, sheet.contentView!)
  moveRows(106, whole: true)
  moveRows(106 + Float(0.5 / scale))
  precondition(list.flippedDoc.bounds.minY == 0, "fractional sheet shift moved the document")
  precondition(button.frame.minY == 106 + 1 / scale)
  moveRows(98 + Float(0.5 / scale))
  precondition(list.flippedDoc.bounds.minY == 8 && host.lastApplyPlacementCount == 1)
  precondition(button.frame.minY == 106 + 1 / scale)
  host.routeOwners.mount = nil
  host.textScale = priorScale

  // The tick and both labels move. Only one label also changes its paint.
  func labels(_ offset: Float, whole: Bool = false, paint: ExactScenePaint? = nil) {
    try! host.apply(
      makeRevision(&revNum, whole: whole, roots: [1]) { rev, add in
        if whole {
          add(1, .box, 0, 0, 0, 240, 100, [2, 3, 4])
          rev.paints[4] = cardPaint
        }
        add(2, .text, 0, offset, 0, 40, 20, [])
        add(3, .text, 0, 60, offset, 40, 20, [])
        add(4, .box, 0, offset, 24, 1, 10, [])
        if let paint {
          rev.paints[3] = paint
          rev.presented = [3]
          rev.raising = [3]
        } else if !whole && snap.paints[3] != nil {
          rev.removals.append(ExactSceneRemoval(table: SceneTable.paint.rawValue, key: 3))
        }
      })
  }
  labels(0, whole: true)
  let horizontal = host.views[2] as! SceneTextView
  let vertical = host.views[3] as! SceneTextView
  let tick = host.views[4] as! SceneBoxView
  labels(1)
  precondition(horizontal.frame.minX == 1 && vertical.frame.minY == 1)
  precondition(
    horizontal.configurations == 1 && vertical.configurations == 1,
    "moving a label configured its text again")
  labels(2, paint: cardPaint)
  labels(3)
  precondition(horizontal.frame.minX == 3 && vertical.frame.minY == 3)
  precondition(horizontal.configurations == 1 && vertical.configurations == 3)
  precondition(
    tick.frame.minX == 3 && tick.backgroundTransition.configurations == 1,
    "tick at \(tick.frame.minX) configured \(tick.backgroundTransition.configurations) times")

  try! host.apply(
    makeRevision(&revNum, whole: false, roots: [1]) { rev, _ in
      rev.transforms = [.init(node: 2)]
      rev.raising = [2]
    })
  precondition(host.lastApplyPlacementCount == 1 && horizontal.configurations == 1)
  try! host.apply(
    makeRevision(&revNum, whole: false, roots: [1]) { _, add in
      add(1, .box, SceneFlag.authoredInert, 0, 0, 240, 100, [2, 3, 4])
      add(2, .text, 0, 4, 0, 40, 20, [])
    })
  precondition(horizontal.frame.minX == 4 && horizontal.axHidden && vertical.axHidden)
  precondition(vertical.configurations == 3, "inertness reconfigured a stationary label")
  try! host.apply(
    makeRevision(&revNum, whole: true, roots: [1]) { _, add in
      add(1, .box, 0, 0, 0, 240, 100, [2])
      add(2, .box, 0, 0, 0, 240, 100, [3])
      add(3, .scroll, SceneFlag.scrolls, 0, 0, 240, 100, [4, 5])
      add(4, .text, 0, 0, 0, 40, 20, [])
      add(5, .pressable, SceneFlag.pressable, 0, 30, 80, 30, [])
    })
  let scroller = host.views[3] as! SceneScrollView
  let label = host.views[4] as! SceneTextView
  let action = host.views[5] as! SceneBoxView
  precondition(host.views[2] == nil)
  for (blocked, reader) in [(true, false), (false, false), (true, true)] {
    if reader { label.addSubview(NSView()) }
    try! host.apply(
      makeRevision(&revNum, whole: false, roots: [1]) { _, add in
        add(1, .box, blocked ? SceneFlag.authoredInert : 0, 0, 0, 240, 100, [2])
      })
    precondition(
      scroller.isAccessibilityElement() != blocked && label.axHidden == blocked,
      "scroll or text visibility did not follow inertness")
    precondition(
      action.isDisabled == blocked && action.isAccessibilityEnabled() != blocked,
      "button enablement did not follow inertness")
    let placements = reader ? 1 : 0
    precondition(
      label.configurations == 1 + placements && host.lastApplyPlacementCount == placements,
      "inherited state caused \(host.lastApplyPlacementCount) placements")
  }
}

MainActor.assumeIsolated {
  let app = NSApplication.shared
  app.setActivationPolicy(.prohibited)
  checkDisplayNoneOwnership()
  checkHiddenContainer()
  checkRouteVisibility()
  checkBoxLayerPixelParity()
  checkKeyListenersFocusPlacementAndScrollExtent()
}
