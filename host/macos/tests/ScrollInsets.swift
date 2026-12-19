let macosHasSnap = true

let macosHasVisualEffects = false
final class MacRowImages { var active = false }
final class SceneTextView: NSView {}
struct MacPointerTarget {
  let listens = false
}
func macClippedRowImage(_ view: NSView) -> Bool { false }
final class SceneBoxView: NSView {
  var visits = 0
  override func hitTest(_ point: NSPoint) -> NSView? {
    visits += 1
    return super.hitTest(point)
  }
  var headerFace = MacHeaderFace()
  let isPressable = false, isFocusableNode = false, listensKey = false
  let pointerTarget = MacPointerTarget()
  let hitSlop = NSEdgeInsets()
}
let macCoreOffMain = true
typealias ExactSceneNode = (
  flags: UInt32, generation: UInt32, frame: CGRect, x: CGFloat, y: CGFloat
)
struct ExactScenePaint { var background_light: UInt32 = 0, background_dark: UInt32 = 0 }
enum SceneTable { case paint, scrollplacement, chrome }
struct ExactSceneScrollPlacement {
  var node, sequence, input_epoch, kind, run: UInt32
  var total: Float
}
func packedNSColor(_ rgba: UInt32) -> NSColor { .clear }
struct PixelGrid {
  func snap(_ v: CGFloat) -> CGFloat { v.rounded() }
}
func appOuterShadowCarriers(_ host: SessionView, _ id: UInt32) -> [NSView] {
  host.shadows[id] ?? []
}
enum SceneFlag {
  static let stickyTopHeader: UInt32 = 1 << 30
  static let nativeHover: UInt32 = 1, disabled: UInt32 = 2, scrollCompletion: UInt32 = 4
}
struct ExactSceneTarget {
  let revision: UInt64, node: UInt32, generation: UInt32
}
final class Snapshot {
  var entries: [InspectorEntry] = []
  var header = (revision: UInt64(1), session: UInt64(1), generation: UInt32(1))
  var generation: UInt32 = 1
  var frames: [UInt32: CGRect] = [:]
  var parents: [UInt32: Int] = [:]
  var childIds: [UInt32: [UInt32]] = [:]
  func children(_ id: UInt32) -> [UInt32] { childIds[id] ?? [] }
  func firstChild(_ id: UInt32) -> UInt32? { children(id).first }
  func parent(_ id: UInt32) -> Int { parents[id] ?? -1 }
  /// Each row belongs to the node generation that published it: a new mount has its own planner.
  var placements: [UInt32: (generation: UInt32, row: ExactSceneScrollPlacement)] = [:]
  func row<T>(_ id: UInt32, _ table: SceneTable) -> T? {
    if table == .chrome { return ExactSceneChrome(scroll: 8) as? T }
    guard table == .scrollplacement, let held = placements[id], held.generation == generation
    else { return nil }
    return held.row as? T
  }
  func node(_ id: UInt32) -> ExactSceneNode? {
    let rect = frames[id] ?? .zero
    if id == 34 { return (SceneFlag.nativeHover, generation, rect, rect.minX, rect.minY) }
    return (
      id == 23 ? SceneFlag.stickyTopHeader : (id == 5 || id == 8 ? 0 : SceneFlag.scrollCompletion),
      generation, rect, rect.minX, rect.minY
    )
  }
  func place(_ id: UInt32) -> Int? { Int(id) }
  func inert(_ id: UInt32) -> Bool { false }
}
func appListPlacementRow(_ snapshot: Snapshot?, _ id: UInt32) -> ExactSceneScrollPlacement? {
  snapshot?.row(id, .scrollplacement)
}
func appListRows(
  _ raw: UnsafeMutableRawPointer, _ id: UInt32, _ endSlack: UnsafeMutablePointer<Double>?
) -> Int {
  let host = Unmanaged<SessionView>.fromOpaque(raw).takeUnretainedValue()
  endSlack?.pointee = host.endSlack
  return host.rowCount
}
func postAppNativeEvent(
  _ raw: UnsafeMutableRawPointer, _ target: ExactSceneTarget,
  _ kind: UInt32, _ value: String, _ snapshot: Snapshot
) -> Bool { false }
struct AppEditorIdle {
  var inputs = 0
  mutating func activity() { inputs += 1 }
}
final class SessionView {
  var scrollActivity: [Bool] = []
  var reportInteractive = false
  var reportModes: [Bool] = []
  let routeOwners = TestRouteOwners()
  var full = false
  var rowCount = 0
  var endSlack = 0.0
  /// Core's keyed displacement of list 8, published as its placement request. Each node
  /// generation starts a run from the shift at its first edit.
  var anchorShift = 0.0 {
    didSet {
      if shiftGeneration != snapshot?.generation {
        (shiftGeneration, shiftBase, run) = (snapshot?.generation, oldValue, run + 1)
      }
      publish(8, kind: 1, total: anchorShift - shiftBase)
    }
  }
  var shiftGeneration: UInt32?
  var shiftBase = 0.0
  var run: UInt32 = 0
  var sequence: UInt32 = 0
  var placed: [MacPlaced] = []
  /// The worker queue has no slot for a placement answer or notice.
  var placedFull = false
  /// Answers and reports in the order the session received them.
  var wire: [String] = []
  /// Publish a placement request for `node`, as core's scene table carries it. Without an
  /// epoch it follows every gesture the host began.
  func publish(_ node: UInt32, kind: UInt32, total: Double = 0, epoch: UInt32 = .max) {
    guard let snapshot else { return }
    sequence += 1
    let row = ExactSceneScrollPlacement(
      node: node, sequence: sequence, input_epoch: epoch, kind: kind, run: kind == 1 ? run : 0,
      total: Float(total))
    snapshot.placements[node] = (snapshot.generation, row)
  }
  var editorIdle = AppEditorIdle()
  var rowRecycleAllowed = false
  var scrollReportsStorage: AnyObject?
  var deferredWrites = MacDeferredWrites()
  var scrollGeometry: SessionView { self }
  func schedule(_ host: SessionView, node: UInt32) {}
  var hoveredNode: UInt32?
  var snapshot: Snapshot? = Snapshot()
  var window: NSWindow?
  var session: UnsafeMutableRawPointer? { Unmanaged.passUnretained(self).toOpaque() }
  var views: [UInt32: NSView] = [:]
  var shadows: [UInt32: [NSView]] = [:]
  func placement(_ id: UInt32, in snapshot: Snapshot) -> (NSView, CGRect, CGPoint, PixelGrid) {
    (views[id]!, snapshot.frames[id] ?? .zero, .zero, PixelGrid())
  }
  var ends: [Double] = []
  var changes: [Double] = []
  var lastStrip: (Double, Double)?
  static func sortMacSubviews(_ parent: NSView, _ desired: [NSView]) {}
  func take() {}
  func refreshPointerTarget() {}
}

func macInputWindow(_ host: SessionView) -> NSWindow? { host.window }

func snapMacScrollTarget(_ host: SessionView, _ id: UInt32, _ view: NSView, _ point: CGPoint)
  -> CGPoint
{
  CGPoint(x: 0, y: 100)
}

@MainActor private func checkMovingRowHits() {
  let host = SessionView()
  host.rowRecycleAllowed = true
  let scroll = SceneScrollView(nodeId: 2, frame: NSMakeRect(0, 0, 200, 160))
  scroll.host = host
  let doc = scroll.flippedDoc
  for count in [32, 256] {
    doc.subviews = []
    let rows = (0..<count).map { index in
      SceneBoxView(frame: NSMakeRect(0, CGFloat(index * 32), 160, 30))
    }
    doc.setFrameSize(NSSize(width: 200, height: count * 32))
    for row in rows.reversed() {
      row.wantsLayer = true
      doc.addSubview(row)
    }
    let index = count - 3
    let y = rows[index].frame.minY
    scroll.contentView.scroll(to: NSPoint(x: 0, y: y - 65))
    let points = [
      NSPoint(x: 10, y: y - 1), NSPoint(x: 10, y: y), NSPoint(x: 10, y: y + 29.5),
      NSPoint(x: 10, y: y + 30), NSPoint(x: 180, y: y), NSPoint(x: -1, y: y),
    ].map { doc.convert($0, to: doc.superview) }
    let expected = points.map { doc.hitTest($0) }
    precondition(expected[1] === rows[index] && expected[2] === rows[index])
    scroll.isLiveScrolling = true
    rows[0].headerFace.pinned = true
    precondition(!doc.deferOrder(rows), "a pinned heading can move during a gesture")
    rows[0].headerFace.pinned = false
    precondition(doc.deferOrder(rows))
    for (point, target) in zip(points, expected) {
      for row in rows { row.visits = 0 }
      precondition(doc.hitTest(point) === target, "changed native row hit")
      let visits = rows.reduce(0) { $0 + $1.visits }
      precondition(visits <= 1, "walked \(visits) of \(count) rows during a live scroll")
    }
    var dirty = [ObjectIdentifier: NSView]()
    host.scrollReports.revisitOrder(&dirty)
    let original = rows[0].frame
    rows[0].frame = rows[index].frame
    precondition(doc.hitTest(points[1]) === rows[0], "stale order during a revision")
    rows[0].frame = original
    precondition(doc.deferOrder(rows))
    scroll.isLiveScrolling = false
    rows[0].frame = rows[index].frame
    precondition(doc.hitTest(points[1]) === rows[0], "stale order after settlement")
  }
}

@MainActor func checkHeaderTransfer() {
  let host = SessionView()
  let scene = host.snapshot!
  let a = SceneScrollView(nodeId: 20, frame: NSMakeRect(0, 0, 320, 200))
  let b = SceneScrollView(nodeId: 21, frame: a.frame)
  for list in [a, b] {
    list.updateExtent(CGSize(width: 320, height: 900))
    host.views[list.nodeId] = list
  }
  let section = SceneBoxView(frame: NSMakeRect(0, 50, 320, 500))
  let heading = SceneBoxView(frame: NSMakeRect(0, 0, 320, 32))
  let shadow = NSView(frame: heading.frame.insetBy(dx: -4, dy: -4))
  a.flippedDoc.addSubview(section)
  section.addSubview(shadow)
  section.addSubview(heading)
  host.views[22] = section
  host.views[23] = heading
  host.shadows[23] = [shadow]
  scene.frames = [22: section.frame, 23: heading.frame]
  scene.childIds = [20: [22], 22: [23]]
  scene.parents = [22: 20, 23: 22]
  applyMacSectionHeaders(host, scene, [20, 22, 23], changed: nil)
  a.contentView.scrollToPosition(CGPoint(x: 0, y: 110))
  precondition(heading.frame.minY == 60 && shadow.frame.minY == 56)
  scene.childIds = [21: [22], 22: [23]]
  scene.parents[22] = 21
  b.flippedDoc.addSubview(section)
  applyMacSectionHeaders(host, scene, [20, 21, 22], changed: [20, 21])
  b.contentView.scrollToPosition(CGPoint(x: 0, y: 160))
  a.contentView.scrollToPosition(CGPoint(x: 0, y: 210))
  precondition(
    heading.frame.minY == 110 && shadow.frame.minY == 106,
    "transfer failed at \(heading.frame.minY)")
}

@MainActor private func checkRoundedScrollClip(_ root: NSView) {
  let scroll = SceneScrollView(nodeId: 101)
  let border = NSEdgeInsets(top: 2, left: 3, bottom: 4, right: 5)
  scroll.applyRoundedClip(radius: 16, border: border)
  root.addSubview(scroll)
  defer { scroll.removeFromSuperview() }
  func hit(_ x: CGFloat, _ y: CGFloat) -> Bool {
    scroll.hitTest(scroll.convert(CGPoint(x: x, y: y), to: root)) != nil
  }
  guard let mask = scroll.layer?.mask as? CAShapeLayer else { fatalError("missing scroll clip") }
  for size in [NSMakeSize(180, 120), NSMakeSize(300, 180), NSMakeSize(94, 72)] {
    scroll.frame = NSRect(origin: CGPoint(x: 31, y: 26), size: size)
    root.layoutSubtreeIfNeeded()
    let inset = NSMakeRect(3, 2, size.width - 8, size.height - 6)
    guard mask.frame == scroll.bounds, let path = mask.path, path.boundingBox == inset else {
      fatalError("scroll clip missed placement at \(size)")
    }
    precondition(mask.contentsScale == root.window!.backingScaleFactor)
    precondition(hit(size.width / 2, size.height / 2))
    guard !hit(4, 3), !hit(1, 32) else { fatalError("clipped scroll area captured a hit") }
    scroll.updateExtent(NSMakeSize(size.width, 800))
    scroll.contentView.scrollToPosition(NSMakePoint(0, 64))
    scroll.applyRoundedClip(radius: 16, border: border)
    scroll.needsLayout = true
    root.layoutSubtreeIfNeeded()
    precondition(mask.path === path, "stationary clip rebuilt while scrolling")
  }
  scroll.applyRoundedClip(radius: 1, border: border)
  precondition(hit(4, 3) && !hit(1, 32))
  scroll.applyRoundedClip(radius: 2, border: NSEdgeInsets())
  precondition(hit(1, 32))
  scroll.resetForRecycle(oldId: 101, newId: 102, host: nil)
  precondition(scroll.layer?.mask == nil && hit(1, 1))
}

@MainActor private func checkNestedWheels(in root: NSView) {
  final class CountingClip: NSClipView {
    var rangeReads = 0
    override var documentRect: NSRect {
      rangeReads += 1
      return super.documentRect
    }
  }
  let bounds = NSRect(x: 0, y: 0, width: 200, height: 100)
  let first = SceneScrollView(nodeId: 30, frame: bounds)
  let second = SceneScrollView(nodeId: 31, frame: bounds)
  let strip = SceneScrollView(nodeId: 32, frame: bounds)
  let clip = CountingClip(frame: bounds)
  strip.contentView = clip
  strip.documentView = strip.flippedDoc
  for list in [first, second] {
    root.addSubview(list)
    list.updateExtent(CGSize(width: 200, height: 600))
  }
  defer {
    first.removeFromSuperview()
    second.removeFromSuperview()
  }
  first.flippedDoc.addSubview(strip)
  strip.updateExtent(CGSize(width: 600, height: 100))
  root.layoutSubtreeIfNeeded()

  func wheel(
    _ phase: CGScrollPhase?, x: Int32 = 0, y: Int32 = 0, momentum: CGMomentumScrollPhase = .none
  ) {
    let raw = CGEvent(
      scrollWheelEvent2Source: nil, units: .pixel, wheelCount: 2,
      wheel1: y, wheel2: x, wheel3: 0)!
    raw.setIntegerValueField(.scrollWheelEventScrollPhase, value: Int64(phase?.rawValue ?? 0))
    raw.setIntegerValueField(.scrollWheelEventMomentumPhase, value: Int64(momentum.rawValue))
    strip.scrollWheel(with: NSEvent(cgEvent: raw)!)
  }

  wheel(.began)
  wheel(.changed)
  precondition(strip.wheelState.pendingBeganDecision)
  precondition(first.wheels.isEmpty && strip.wheels.isEmpty)
  wheel(.changed, y: -12)
  precondition(first.wheelState.latchedToSelf && strip.wheelState.momentumChained)
  clip.rangeReads = 0
  wheel(.changed, x: -30)
  precondition(clip.rangeReads == 0, "a latched drag measured the strip again")
  second.flippedDoc.addSubview(strip)
  wheel(.ended)
  precondition(!first.wheelState.latchedToSelf, "scroll end missed the original list")
  precondition(!second.wheelState.momentumChained, "scroll end moved to the new list")
  clip.rangeReads = 0
  wheel(nil, x: -12, momentum: .begin)
  // Core Graphics uses 2 for kCGMomentumScrollPhaseContinue.
  let continuing = CGMomentumScrollPhase(rawValue: 2)!
  for _ in 0..<32 { wheel(nil, x: -8, momentum: continuing) }
  wheel(nil, momentum: .end)
  precondition(clip.rangeReads == 0 && !strip.wheelState.momentumChained)
  precondition(first.wheels.prefix(4).map(\.phase) == [.began, .changed, .changed, .ended])
  precondition(first.wheels[1].scrollingDeltaY == -12 && first.wheels[2].scrollingDeltaX == -30)
  precondition(first.wheels.count == 38 && first.wheels[4].momentumPhase == .began)
  precondition(first.wheels[5...36].allSatisfy { $0.momentumPhase == .changed })
  precondition(first.wheels.last?.momentumPhase == .ended)
  precondition(second.wheels.isEmpty && strip.wheels.isEmpty)

  wheel(.began)
  wheel(nil, y: -10)
  precondition(strip.wheelState.pendingBeganDecision, "wheel input discarded the held start")
  wheel(.changed, x: -20)
  precondition(strip.wheelState.latchedToSelf, "horizontal movement escaped the strip")
  precondition(strip.wheels.map(\.phase) == [.began, .changed])
  precondition(second.wheels.count == 1 && second.wheels[0].phase.isEmpty)
  wheel(.ended)
  wheel(.began, y: -12)
  precondition(second.wheelState.latchedToSelf)
  wheel(.ended)
  wheel(nil, x: -10)
  precondition(strip.wheelState.momentumChained, "wheel input broke momentum routing")
  wheel(nil, y: -10, momentum: .begin)
  wheel(nil, momentum: .end)
  precondition(!strip.wheelState.momentumChained)

  wheel(.began, y: -12)
  let beforeReuse = second.wheels.count
  second.resetForRecycle(oldId: 31, newId: 33, host: nil)
  wheel(.changed, y: -12)
  precondition(
    !second.wheelState.latchedToSelf && !second.wheelState.momentumChained,
    "gesture reached a recycled list")
  wheel(.ended)
  wheel(nil, y: -12, momentum: .begin)
  wheel(nil, momentum: .end)
  precondition(second.wheels.count == beforeReuse, "momentum reached a recycled list")
  wheel(.began)
  wheel(.cancelled)
  precondition(!strip.wheelState.pendingBeganDecision && !strip.wheelState.momentumChained)

  // A release need not have a momentum tail. After a move between lists,
  // the next drag can reach the strip without a start.
  wheel(.began, y: -14)
  wheel(.ended)
  let released = second.wheels.count
  first.flippedDoc.addSubview(strip)
  let local = strip.wheels.count
  wheel(.changed, x: -12)
  guard strip.wheels.count == local + 1 && second.wheels.count == released else {
    fatalError("a horizontal drag went to the previous list after release")
  }
  wheel(.ended)
  wheel(.began, y: -14)
  wheel(.ended)
  let former = first.wheels.count
  second.flippedDoc.addSubview(strip)
  wheel(.changed)
  wheel(.changed, y: -16)
  guard second.wheels.count == released + 1 && first.wheels.count == former else {
    fatalError("a vertical drag missed the new enclosing list after release")
  }
  wheel(.cancelled)

  wheel(.began, y: -12)
  wheel(.ended)
  let afterRelease = second.wheels.count
  wheel(.cancelled)
  precondition(
    !strip.wheelState.momentumChained && second.wheels.count == afterRelease,
    "a cancelled new gesture kept the previous destination")

  // A view that starts receiving events mid-gesture has no saved start.
  wheel(.changed, y: -12)
  precondition(second.wheelState.latchedToSelf, "first movement missed the enclosing list")
  wheel(.cancelled)
  precondition(!second.wheelState.latchedToSelf && !strip.wheelState.momentumChained)
  wheel(.began, x: -20)
  precondition(strip.wheelState.latchedToSelf)
  wheel(.changed, y: -14)
  precondition(strip.wheelState.latchedToSelf && !second.wheelState.latchedToSelf)
  wheel(.cancelled)
  precondition(!strip.wheelState.latchedToSelf)
}

@MainActor func checkPrimaryListPadding(_ root: NSView, _ bar: CGFloat) {
  let host = SessionView()
  let list = SceneScrollView(nodeId: 8, frame: root.bounds)
  host.views[8] = list
  list.host = host
  host.rowCount = 60
  host.snapshot?.childIds[8] = [111]
  root.addSubview(list)
  defer { list.removeFromSuperview() }
  func padding(_ gap: CGFloat, credit: CGFloat? = nil, height: CGFloat = 2800, left: CGFloat = 0) {
    let paid = credit ?? bar
    let top = paid + gap
    host.snapshot?.frames[111] = NSMakeRect(0, top, 320, 40)
    list.updateExtent(CGSize(width: root.bounds.width, height: height))
    list.setNavigationInsets(
      primary: true, creditLimit: NSEdgeInsets(top: paid, left: 0, bottom: 0, right: 0),
      padding: NSEdgeInsets(top: top, left: left, bottom: 0, right: 0))
    root.layoutSubtreeIfNeeded()
  }
  padding(24)
  precondition(list.scrollerInsets.top == bar && list.contentInsets.top == 0)
  list.contentView.scrollToPosition(CGPoint(x: 0, y: 12))
  padding(44)
  precondition(list.mainAxis().offset == 12, "primary list moved inside top padding")
  padding(24)
  list.snapAxis = 2
  NotificationCenter.default.post(name: NSScrollView.willStartLiveScrollNotification, object: list)
  padding(4)
  padding(24)
  NotificationCenter.default.post(name: NSScrollView.didEndLiveScrollNotification, object: list)
  precondition(list.mainAxis().offset == 12, "a temporary row exposure moved the gap")
  list.snapAxis = 0
  list.contentView.scrollToPosition(CGPoint(x: 0, y: 32))
  list.isLiveScrolling = true
  padding(44)
  precondition(list.mainAxis().offset == 32, "navigation interrupted the gesture")
  list.finishScrollSettle()
  precondition(list.mainAxis().offset == 52, "toolbar clearance hid the reading row")
  list.isLiveScrolling = true
  padding(64)
  padding(44)
  list.finishScrollSettle()
  precondition(list.mainAxis().offset == 52, "reversed padding left a pending movement")
  list.isLiveScrolling = true
  padding(64)
  list.contentView.scrollToPosition(CGPoint(x: 0, y: 12))
  list.finishScrollSettle()
  precondition(list.mainAxis().offset == 12, "release pulled the reader out of the gap")

  // Keep the clip under the finger while the toolbar credit changes.
  padding(24)
  list.isLiveScrolling = true
  padding(104, credit: 16)
  list.contentView.scroll(to: CGPoint(x: 0, y: 12))
  precondition(list.visibleDocumentTop == bar + 12)
  list.finishScrollSettle()
  precondition(list.contentView.bounds.minY == 12, "release used the old toolbar credit")
  padding(24)
  list.contentView.scrollToPosition(CGPoint(x: 0, y: 12))

  // Trading toolbar credit can move the first visible row without
  // changing the first child's document coordinate.
  list.contentView.scrollToPosition(CGPoint(x: 0, y: 120))
  list.snapAxis = 2
  NotificationCenter.default.post(name: NSScrollView.willStartLiveScrollNotification, object: list)
  padding(bar + 8, credit: 16)
  padding(bar + 28, credit: 16)
  padding(24)
  NotificationCenter.default.post(name: NSScrollView.didEndLiveScrollNotification, object: list)
  precondition(list.mainAxis().offset == 120, "credit change lost the original gap")
  list.snapAxis = 0
  list.contentView.scrollToPosition(CGPoint(x: 0, y: 12))

  list.contentView.scrollToPosition(CGPoint(x: 0, y: 120))
  list.isLiveScrolling = true
  host.snapshot?.generation += 1
  padding(44, credit: 16)
  list.finishScrollSettle()
  precondition(list.mainAxis().offset == 120, "replacement inherited toolbar clearance")
  padding(24)
  list.contentView.scrollToPosition(CGPoint(x: 0, y: 32))
  host.anchorShift -= 20
  padding(bar + 8, credit: 16)
  precondition(list.mainAxis().offset == 12 + bar - 16, "credit change lost keyed movement")
  host.anchorShift += 20
  padding(24)
  list.contentView.scrollToPosition(CGPoint(x: 0, y: 12))

  // Let AppKit pay part of the toolbar and the document pay the rest.
  for paid in [CGFloat(16), bar, 16] {
    padding(24, credit: paid)
    precondition(list.contentView.contentInsets.top == bar - paid)
    precondition(list.mainAxis().offset == 12, "toolbar credit moved the gap")
  }
  for extra: CGFloat in [12, 0] {
    root.additionalSafeAreaInsets = NSEdgeInsets(top: extra, left: 0, bottom: 0, right: 0)
    root.layoutSubtreeIfNeeded()
    precondition(list.contentView.contentInsets.top == bar + extra - 16)
    precondition(list.mainAxis().offset == 12, "safe area moved the gap")
  }
  for offset: CGFloat in [12, 32, 120] {
    list.contentView.scrollToPosition(CGPoint(x: 0, y: offset))
    for paid in [bar, 16] {
      list.isLiveScrolling = true
      padding(24, credit: paid)
      list.finishScrollSettle()
      precondition(list.mainAxis().offset == offset, "release counted AppKit's movement twice")
    }
  }
  list.contentView.scrollToPosition(CGPoint(x: 0, y: 32))
  let anchor = list.flippedDoc.convert(CGPoint(x: 0, y: 80), to: nil)
  padding(44, credit: 16)
  precondition(list.flippedDoc.convert(CGPoint(x: 0, y: 100), to: nil) == anchor)
  list.isLiveScrolling = true
  padding(64, credit: 16)
  host.snapshot?.generation += 1
  padding(84, credit: 16)
  list.finishScrollSettle()
  precondition(list.mainAxis().offset == 52, "replacement inherited deferred padding")
  list.contentView.scrollToPosition(CGPoint(x: 0, y: 140))
  list.isLiveScrolling = true
  padding(24, credit: 16)
  let end = list.mainAxis().maximum
  list.contentView.scrollToPosition(CGPoint(x: 0, y: end))
  list.finishScrollSettle()
  precondition(list.mainAxis().offset == end, "release detached the end of the list")

  list.contentView.scrollToPosition(CGPoint(x: 0, y: 140))
  list.snapAxis = 2
  NotificationCenter.default.post(name: NSScrollView.willStartLiveScrollNotification, object: list)
  host.anchorShift += 20
  padding(4, credit: 16)
  NotificationCenter.default.post(name: NSScrollView.didEndLiveScrollNotification, object: list)
  precondition(list.mainAxis().offset == 140, "opposite padding and row shifts triggered a snap")
  padding(4, credit: 16)
  precondition(list.mainAxis().offset == 140, "canceled movement survived release")
  list.snapAxis = 0

  // Classify the reader before either change can move it into the gap.
  padding(24)
  list.contentView.scrollToPosition(CGPoint(x: 0, y: 32))
  for change: CGFloat in [20, 60] {
    host.anchorShift -= change
    padding(24 + change)
    precondition(list.mainAxis().offset == 32, "row shift changed the padding decision")
    host.anchorShift += change
    padding(24)
    precondition(list.mainAxis().offset == 32, "restoring the row moved the reader")
  }
  padding(44)
  list.snapAxis = 2
  for position in [CGFloat(32), list.contentView.scrollRange.height] {
    list.contentView.scrollToPosition(CGPoint(x: 0, y: position))
    NotificationCenter.default.post(
      name: NSScrollView.willStartLiveScrollNotification, object: list)
    host.anchorShift += position == 32 ? 20 : -20
    padding(position == 32 ? 24 : 44)
    NotificationCenter.default.post(name: NSScrollView.didEndLiveScrollNotification, object: list)
    precondition(list.mainAxis().offset == position, "row shift moved the gap or detached the end")
  }
  var gap: CGFloat = 44
  var height: CGFloat = 2800
  for shift: Double in [0, 20, -20] {
    let pinned = list.mainAxis().maximum
    list.contentView.scrollToPosition(CGPoint(x: 0, y: pinned))
    list.snapAxis = 2
    NotificationCenter.default.post(
      name: NSScrollView.willStartLiveScrollNotification, object: list)
    gap += 20
    height += 20
    host.anchorShift += shift
    padding(gap, height: height)
    precondition(list.mainAxis().offset == pinned)
    NotificationCenter.default.post(name: NSScrollView.didEndLiveScrollNotification, object: list)
    precondition(list.mainAxis().offset == pinned + 20, "release missed the new end after \(shift)")
    list.snapAxis = 0
    list.contentView.scrollToPosition(CGPoint(x: 0, y: 140))
    list.finishScrollSettle()
    precondition(list.mainAxis().offset == 140, "settlement replayed the pinned end")
  }
  let endBeforeEdit = list.mainAxis().maximum
  list.contentView.scrollToPosition(CGPoint(x: 0, y: endBeforeEdit))
  NotificationCenter.default.post(name: NSScrollView.willStartLiveScrollNotification, object: list)
  host.anchorShift += 20
  padding(gap + 20, height: height + 20)
  list.contentView.scrollToPosition(CGPoint(x: 0, y: endBeforeEdit - 60))
  NotificationCenter.default.post(name: NSScrollView.didEndLiveScrollNotification, object: list)
  precondition(list.mainAxis().offset == endBeforeEdit - 60, "edit overrode a reversal")

  // A toolbar change can arrive after the extent grows, even when the
  // first child's document coordinate stays fixed.
  enum Clearance { case unchanged, changed, restored }
  for clearance in [Clearance.unchanged, .changed, .restored] {
    padding(24, height: height)
    let oldEnd = list.mainAxis().maximum
    list.contentView.scrollToPosition(CGPoint(x: 0, y: oldEnd))
    NotificationCenter.default.post(
      name: NSScrollView.willStartLiveScrollNotification, object: list)
    host.anchorShift += 20
    height += 100
    let paid: CGFloat = clearance == .unchanged ? bar : 16
    padding(24 + bar - paid, credit: paid, height: height)
    if clearance == .restored { padding(24, height: height) }
    NotificationCenter.default.post(name: NSScrollView.didEndLiveScrollNotification, object: list)
    let expected = clearance == .changed ? list.mainAxis().maximum : oldEnd + 20
    precondition(
      list.mainAxis().offset == expected, "wrong end after keyed growth with clearance \(clearance)"
    )
  }

  // Horizontal padding must leave vertical placement to the list.
  for position in [12.0, 120.0, Double.infinity] {
    let y = min(position, list.mainAxis().maximum)
    list.contentView.scrollToPosition(CGPoint(x: 0, y: y))
    host.anchorShift += 20
    height += 100
    padding(24, height: height, left: 16)
    precondition(
      list.mainAxis().offset == y + 20, "horizontal inset changed vertical placement at \(y)")
    padding(24, height: height)
  }

  // AppKit can extend the range without changing the document height.
  enum EndChange { case inset, padding, reverse, append, replacement }
  for change in [EndChange.inset, .padding, .reverse, .append, .replacement] {
    padding(24, height: height)
    let oldEnd = list.mainAxis().maximum
    list.contentView.scrollToPosition(CGPoint(x: 0, y: oldEnd))
    NotificationCenter.default.post(
      name: NSScrollView.willStartLiveScrollNotification, object: list)
    if change == .append { host.rowCount += 1 }
    if change == .replacement { host.snapshot?.generation += 1 }
    padding(change == .padding ? 24 : 24 + bar - 16, credit: 16, height: height)
    precondition(list.mainAxis().maximum == oldEnd + bar - 16)
    precondition(list.mainAxis().offset == oldEnd, "inset moved a live clip")
    if change == .reverse {
      list.contentView.scrollToPosition(CGPoint(x: 0, y: oldEnd - 40))
    }
    NotificationCenter.default.post(name: NSScrollView.didEndLiveScrollNotification, object: list)
    let expected: Double
    switch change {
    case .inset, .padding: expected = list.mainAxis().maximum
    case .reverse: expected = oldEnd - 40
    case .append, .replacement: expected = oldEnd
    }
    precondition(list.mainAxis().offset == expected, "wrong end after inset change with \(change)")
  }
}

@MainActor func checkMeasuredListEnd() {
  let host = SessionView()
  let list = SceneScrollView(nodeId: 8, frame: NSMakeRect(0, 0, 320, 200))
  list.host = host
  host.views[8] = list
  func grow(_ height: CGFloat) { list.updateExtent(CGSize(width: 320, height: height)) }
  func move(_ offset: CGFloat) { list.contentView.scrollToPosition(CGPoint(x: 0, y: offset)) }
  host.rowCount = 80
  grow(800)
  move(600)
  grow(950)
  precondition(list.mainAxis().offset == 750, "jump stopped at the estimated end")
  host.rowCount += 10
  grow(1100)
  precondition(list.mainAxis().offset == 750, "appending rows moved the reader")
  grow(1200)
  precondition(list.mainAxis().offset == 750, "late measurement overrode a reversal")
  host.rowCount = 60
  grow(1200)
  move(1000)
  grow(1300)
  precondition(list.mainAxis().offset == 1100, "equal-height replacement lost the measured end")
  list.isLiveScrolling = true
  grow(1400)
  host.rowCount = 50
  grow(1400)
  host.rowCount = 60
  grow(1400)
  list.finishScrollSettle()
  precondition(list.mainAxis().offset == 1100, "returning to the old count revived a canceled jump")
  enum Change { case none, reverse, append, replace }
  for change in [Change.none, .reverse, .append, .replace] {
    let start = list.mainAxis().maximum
    list.isLiveScrolling = true
    move(start)
    grow(start + 400)
    precondition(list.mainAxis().offset == start, "measurement moved a live clip")
    let expected: CGFloat
    switch change {
    case .none:
      expected = start + 200
    case .reverse:
      move(start - 10)
      expected = start - 10
    case .append:
      host.rowCount += 10
      grow(start + 600)
      expected = start
    case .replace:
      host.snapshot?.generation += 1
      expected = start
    }
    list.finishScrollSettle()
    precondition(list.mainAxis().offset == expected, "wrong position after \(change)")
  }
  grow(2480)
  move(300)
  list.isLiveScrolling = true
  host.anchorShift = 120
  grow(2600)
  grow(2600)
  precondition(list.mainAxis().offset == 300, "a keyed edit interrupted a gesture")
  move(280)
  host.anchorShift += 40
  grow(2640)
  list.finishScrollSettle()
  precondition(list.mainAxis().offset == 440, "lost live motion or counted a placement twice")
  host.anchorShift -= 80
  grow(2640)
  precondition(list.mainAxis().offset == 360, "a trim at constant height lost the reading row")
  host.snapshot?.parents[11] = 8
  host.snapshot?.frames[11] = NSMakeRect(0, 340, 320, 40)
  var reveal = MacReveal()
  list.isLiveScrolling = true
  move(440)
  host.anchorShift -= 80
  grow(2640)
  reveal.apply(host, 11, Float(20).bitPattern ^ Float.infinity.bitPattern)
  list.finishScrollSettle()
  precondition(list.mainAxis().offset == 360, "settlement repeated the keyed restore")
  list.isLiveScrolling = true
  host.anchorShift += 80
  grow(2800)
  host.snapshot?.generation += 1
  list.finishScrollSettle()
  precondition(list.mainAxis().offset == 360, "a replacement inherited the old correction")
  host.snapshot?.childIds[8] = [111]
  func padding(_ top: CGFloat) {
    host.snapshot?.frames[111] = NSMakeRect(0, top, 320, 40)
    grow(2800)
  }
  padding(24)
  padding(48)
  precondition(list.mainAxis().offset == 384, "equal extent hid a change in top padding")
  list.isLiveScrolling = true
  padding(68)
  move(354)
  host.anchorShift += 80
  padding(88)
  precondition(list.mainAxis().offset == 354, "padding interrupted a gesture")
  list.finishScrollSettle()
  precondition(list.mainAxis().offset == 474, "lost padding or keyed movement at release")
  move(12)
  padding(104)
  precondition(list.mainAxis().offset == 12, "scrolling within the padding selected a row")
  move(list.mainAxis().maximum)
  padding(124)
  precondition(list.mainAxis().offset == list.mainAxis().maximum, "moved a pinned end")
  move(300)
  func primaryPadding(_ top: CGFloat) {
    list.setNavigationInsets(
      primary: true, creditLimit: NSEdgeInsets(),
      padding: NSEdgeInsets(top: top, left: 0, bottom: 0, right: 0))
  }
  primaryPadding(124)
  padding(144)
  primaryPadding(144)
  precondition(list.mainAxis().offset == 320, "navigation counted list padding twice")
}

@MainActor private func checkShortDocuments(_ root: NSView, _ bar: CGFloat) {
  // Compare the reachable range with an ordinary AppKit clip. The document
  // can be shorter than the pane even when a toolbar reduces its visible area.

  let pane = SceneScrollView(nodeId: 33, frame: root.bounds)
  let reference = NSScrollView(frame: root.bounds)
  reference.borderType = .noBorder
  reference.scrollerStyle = .overlay
  reference.documentView = FlippedDocumentView(frame: .zero)
  root.addSubview(reference)
  root.addSubview(pane)
  pane.setNavigationInsets(primary: true, creditLimit: NSEdgeInsets())
  func check(_ size: CGSize) {
    pane.updateExtent(size)
    reference.documentView?.frame.size = size
    root.layoutSubtreeIfNeeded()
    let clip = reference.contentView
    let actual = pane.contentView.scrollRange
    let low = clip.constrainBoundsRect(clip.bounds.offsetBy(dx: -2000, dy: -2000))
    let high = clip.constrainBoundsRect(clip.bounds.offsetBy(dx: 2000, dy: 2000))
    precondition(actual.origin == low.origin, "wrong start of \(actual) for \(size)")
    precondition(actual.maxX == high.minX && actual.maxY == high.minY, "wrong end for \(size)")
  }
  check(CGSize(width: 500, height: 300))
  let owner = SessionView()
  owner.rowRecycleAllowed = true
  owner.views[33] = pane
  pane.host = owner
  let row = SceneBoxView(frame: NSMakeRect(0, 268, 500, 32))
  row.wantsLayer = true
  pane.flippedDoc.addSubview(row)
  let edge = pane.flippedDoc.convert(CGPoint(x: 499.5, y: 299.5), to: root)
  let blank = pane.flippedDoc.convert(CGPoint(x: 510, y: 310), to: root)
  func hits() {
    precondition(pane.hitTest(edge) === row, "short document lost the last row edge")
    let hit = pane.hitTest(blank)
    precondition(hit === pane.contentView || hit === pane, "spare space did not reach the clip")
  }
  hits()
  pane.isLiveScrolling = true
  precondition(pane.flippedDoc.deferOrder([row]))
  hits()
  pane.isLiveScrolling = false
  owner.enqueueMacScroll(pane, allowQuiet: false, interactive: false)
  owner.flushMacScrollReports()
  owner.views[34] = row
  owner.hoveredNode = 34
  check(CGSize(width: 500, height: 500))
  owner.flushMacScrollReports()
  precondition(owner.lastStrip?.1 == 100 + bar)
  precondition(owner.hoveredNode == 34, "growing below the pointer sent hover-leave")
  pane.contentView.scrollToPosition(CGPoint(x: 0, y: 10))
  precondition(owner.hoveredNode == nil, "scrolling left stale hover")
  pane.contentView.scrollToPosition(.zero)
  owner.views[34] = nil
  row.removeFromSuperview()
  // Only core's request moves a following list to its end, including its first overflow.
  for (slack, requested) in [(0.0, false), (1.0, false), (1.0, true)] {
    owner.endSlack = slack
    owner.rowCount = 10
    check(CGSize(width: 600, height: 400 - bar))
    owner.rowCount = 11
    if requested { owner.publish(33, kind: 0) }
    check(CGSize(width: 600, height: 400 - bar + 12))
    precondition(pane.mainAxis().offset == (requested ? 12 : 0), "wrong first overflow")
  }
  owner.endSlack = 0
  owner.rowCount = 0
  check(CGSize(width: 600, height: 800))
  pane.contentView.scrollToPosition(CGPoint(x: 0, y: pane.mainAxis().maximum))
  for height: CGFloat in [340, 400] {
    pane.frame.size.height = height
    reference.frame.size.height = height
    check(CGSize(width: 600, height: 800))
    precondition(pane.contentView.bounds.maxY <= 800, "resize left the origin past the end")
  }
  check(.zero)
  root.additionalSafeAreaInsets = NSEdgeInsets(top: 0, left: 20, bottom: 8, right: 64)
  check(CGSize(width: 500, height: 250))
  check(CGSize(width: 516, height: 392 - bar))
  check(CGSize(width: 545, height: 120))
  pane.contentView.scrollToPosition(CGPoint(x: 29, y: 0))
  let side = pane.mainAxis()
  precondition(
    side.across && side.maximum == 29 && side.offset == 29,
    "only the horizontal axis can move: \(side)")
  owner.flushMacScrollReports()
  precondition(owner.lastStrip?.0 == 29 && owner.lastStrip?.1 == 29, "lost horizontal report")
  owner.ends.removeAll()
  func checkReport(_ width: CGFloat, _ height: CGFloat, _ across: Bool) {
    check(CGSize(width: width, height: height))
    owner.flushMacScrollReports()
    let axis = pane.mainAxis()
    precondition(axis.across == across, "wrong axis after resizing the document")
    precondition(
      owner.lastStrip?.0 == axis.offset && owner.lastStrip?.1 == axis.maximum,
      "stale scroll report \(String(describing: owner.lastStrip)), now \(axis)")
  }
  let savedInsets = root.additionalSafeAreaInsets
  root.additionalSafeAreaInsets.bottom = 260
  checkReport(545, 120, false)
  root.additionalSafeAreaInsets = savedInsets
  checkReport(545, 120, true)
  // An outstanding jump may share a delivery with a change of axis.
  // Only its own revision can accept the completion.
  func coalesce(jump: CGFloat? = nil, revised: Bool = false, blocked: Bool = false) {
    let beforeResize = owner.scrollReports.postedCount
    if let jump {
      pane.contentView.scrollToPosition(CGPoint(x: jump, y: 0))
      precondition(owner.scrollReports.pending[33]?.completed == true)
    }
    check(CGSize(width: 545, height: 360))
    check(CGSize(width: 545, height: 400))
    if blocked {
      owner.full = true
      owner.flushMacScrollReports()
      owner.full = false
      precondition(owner.scrollReports.pending[33] != nil, "lost the range with a refused jump")
    }
    if revised { owner.snapshot?.header.revision += 1 }
    owner.flushMacScrollReports()
    let axis = pane.mainAxis()
    precondition(
      !axis.across && owner.lastStrip?.0 == axis.offset && owner.lastStrip?.1 == axis.maximum,
      "stale range after two resizes")
    precondition(owner.scrollReports.postedCount == beforeResize + 1, "sent intermediate range")
    precondition(
      owner.ends.count == (jump != nil && !revised && !blocked ? 1 : 0),
      "wrong completion after resize")
    owner.ends.removeAll()
    checkReport(545, 120, true)
  }
  coalesce()
  coalesce(revised: true)
  coalesce(revised: true, blocked: true)
  coalesce(jump: 1)
  coalesce(jump: 2, revised: true)
  coalesce(jump: 3, revised: true, blocked: true)
  coalesce(jump: 4, blocked: true)
  for revised in [true, false] {
    let beforeDrag = owner.scrollReports.postedCount
    pane.isLiveScrolling = true
    let x: CGFloat = revised ? 10 : 12
    pane.contentView.scrollToPosition(CGPoint(x: x, y: 0))
    owner.enqueueMacScroll(pane, allowQuiet: false, interactive: true)
    check(CGSize(width: 545, height: 360))
    check(CGSize(width: 566, height: 120))
    if revised {
      owner.snapshot?.header.revision += 1
    } else {
      // The origin is still negative inside the leading inset.
      check(CGSize(width: 586, height: 120))
    }
    owner.flushMacScrollReports()
    precondition(
      owner.lastStrip?.0 == x && owner.lastStrip?.1 == (revised ? 50 : 70),
      "lost drag across resizes")
    precondition(owner.scrollReports.postedCount == beforeDrag + 1 && owner.ends.isEmpty)
    if revised {
      checkReport(586, 120, true)
      root.additionalSafeAreaInsets.right += 5
      checkReport(586, 120, true)
      root.additionalSafeAreaInsets.right -= 5
      checkReport(586, 120, true)
      precondition(owner.scrollReports.postedCount == beforeDrag + 4 && owner.ends.isEmpty)
    }
    pane.finishScrollSettle()
    precondition(owner.ends == [x], "live drag failed to settle once")
    owner.ends.removeAll()
  }
  owner.rowCount = 6
  checkReport(545, 120, false)
  check(CGSize(width: 720, height: 120))
  precondition(!pane.mainAxis().across, "wide content changed a virtual list’s keyed axis")
  owner.rowCount = 0
  checkReport(720, 120, true)
  precondition(owner.ends.isEmpty, "changing axes settled a user scroll")
  let count = owner.scrollReports.postedCount
  pane.needsLayout = true
  checkReport(720, 120, true)
  precondition(owner.scrollReports.postedCount == count, "an unchanged layout repeated a report")
  check(.zero)
  precondition(owner.scrollReports.pending[33] != nil, "missing final axis change")
  owner.views[33] = SceneScrollView(nodeId: 33, frame: root.bounds)
  owner.snapshot?.header.revision += 1
  owner.flushMacScrollReports()
  precondition(owner.scrollReports.postedCount == count, "a replacement inherited the old report")
  root.additionalSafeAreaInsets = NSEdgeInsets()
  pane.removeFromSuperview()
  reference.removeFromSuperview()
  root.layoutSubtreeIfNeeded()
}

MainActor.assumeIsolated {
  NSApplication.shared.setActivationPolicy(.accessory)
  checkMovingRowHits()
  checkMeasuredListEnd()
  let frame = NSMakeRect(100, 100, 600, 400)
  let window = NSWindow(
    contentRect: frame, styleMask: [.titled, .resizable, .fullSizeContentView],
    backing: .buffered, defer: false)
  let root = NSView(frame: frame)
  window.contentView = root
  window.setFrame(window.frameRect(forContentRect: frame), display: false)
  checkRoundedScrollClip(root)
  let scroll = SceneScrollView(nodeId: 3, frame: root.bounds)
  let host = SessionView()
  scroll.host = host
  host.views[3] = scroll
  root.addSubview(scroll)
  scroll.updateExtent(CGSize(width: 600, height: 1000))
  root.layoutSubtreeIfNeeded()
  precondition(scroll.contentInsets.top == 0)
  scroll.setNavigationInsets(primary: true, creditLimit: NSEdgeInsets())
  root.layoutSubtreeIfNeeded()
  let title = root.safeAreaInsets.top
  precondition(title > 0 && scroll.automaticallyAdjustsContentInsets)
  precondition(scroll.contentView.bounds.minY == -title)
  precondition(scroll.mainAxis().offset == 0)
  window.toolbar = NSToolbar(identifier: "test")
  root.layoutSubtreeIfNeeded()
  let bar = root.safeAreaInsets.top
  precondition(bar > title && scroll.contentView.bounds.minY == -bar)
  checkShortDocuments(root, bar)
  checkPrimaryListPadding(root, bar)
  scroll.updateExtent(CGSize(width: 600, height: 1200))
  scroll.setNavigationInsets(primary: true, creditLimit: NSEdgeInsets())
  precondition(scroll.contentView.bounds.minY == -bar)
  host.window = window
  let heading = SceneBoxView(frame: NSMakeRect(0, 20, 400, 32))
  scroll.flippedDoc.addSubview(heading)
  let snapshot = host.snapshot!
  snapshot.frames[22] = NSMakeRect(0, 20, 400, 232)
  snapshot.frames[23] = NSMakeRect(0, 0, 400, 32)
  snapshot.childIds = [3: [22], 22: [23]]
  snapshot.parents = [22: 3, 23: 22]
  host.views[23] = heading
  applyMacSectionHeaders(host, snapshot, [3, 22, 23], changed: nil)
  precondition(heading.frame.minY == 20)
  snapshot.parents[11] = 3
  var reveal = MacReveal()
  @MainActor func revealRow(
    _ y: CGFloat, _ align: UInt32, file: StaticString = #file, line: UInt = #line
  ) {
    let row = CGRect(x: 0, y: 700, width: 70, height: 32)
    snapshot.frames[11] = row
    reveal.apply(host, 11, 48)
    reveal.apply(host, 5 * 64, 49)
    reveal.apply(host, 7 * 64, 51)
    reveal.apply(host, 3, 48)
    reveal.apply(host, 9 * 64, 49)
    reveal.apply(host, 11 * 64, 51)
    reveal.apply(host, 11, 12 | align)
    let top = row.minY - scroll.contentView.bounds.minY
    precondition(abs(top - y) < 0.01, "row top \(top), expected \(y)", file: file, line: line)
  }
  let bottomAligned = scroll.contentView.bounds.height - 32 - 7 - 11
  revealRow(bottomAligned, 3)
  revealRow(bottomAligned, 2)
  revealRow(bar + 5 + 9, 0)
  revealRow((bar + 5 + 9 + bottomAligned) / 2, 1)
  revealRow((bar + 5 + 9 + bottomAligned) / 2, 3)
  scroll.contentView.scroll(to: CGPoint(x: 0, y: 180 - bar))
  precondition(scroll.mainAxis().offset == 180 && heading.frame.minY == 180)
  func checkIndicators(hidden: Bool, thin: Bool) {
    let bounds = scroll.contentView.bounds
    let indicators = scroll.scrollerInsets
    scroll.scrollerStyle = .legacy
    scroll.setIndicators(hidden: hidden, thin: thin)
    root.layoutSubtreeIfNeeded()
    precondition(scroll.hasVerticalScroller == !hidden && scroll.hasHorizontalScroller == !hidden)
    precondition(scroll.automaticallyAdjustsContentInsets && scroll.contentInsets.top == bar)
    precondition(NSEdgeInsetsEqual(scroll.scrollerInsets, indicators))
    precondition(scroll.contentView.bounds == bounds && scroll.contentView.scrollRange.width == 0)
    for scroller in [scroll.verticalScroller, scroll.horizontalScroller] where !hidden {
      precondition(scroller?.controlSize == (thin ? .small : .regular))
    }
  }
  checkIndicators(hidden: false, thin: true)
  for hidden in [false, true] {
    checkIndicators(hidden: hidden, thin: false)
    let offset = scroll.mainAxis().offset
    let target = NSRect(x: 0, y: offset + 500, width: 1, height: 30)
    precondition(scroll.flippedDoc.scrollToVisible(target))
    precondition(scroll.mainAxis().offset > offset && heading.frame.minY == 220)
  }
  checkIndicators(hidden: false, thin: false)
  scroll.contentView.scroll(to: CGPoint(x: 0, y: 180 - bar))
  window.toolbar = nil
  root.layoutSubtreeIfNeeded()
  precondition(scroll.mainAxis().offset == 180)
  revealRow((title + 5 + 9 + bottomAligned) / 2, 1)
  scroll.snapAxis = 2
  scroll.finishScrollSettle()
  precondition(scroll.contentView.bounds.minY == 100 - title)
  scroll.setNavigationInsets(
    primary: true, creditLimit: NSEdgeInsets(top: 12, left: 0, bottom: 0, right: 0),
    padding: NSEdgeInsets(top: 12, left: 0, bottom: 0, right: 0))
  precondition(heading.frame.minY == 112, "stale heading before layout")
  root.layoutSubtreeIfNeeded()
  precondition(scroll.contentInsets.top == title - 12 && scroll.scrollerInsets.top == 12)
  precondition(scroll.contentView.bounds.minY == 100 - title + 12)
  precondition(heading.frame.minY == 112, "header at \(heading.frame.minY) lost credited padding")
  window.toolbar = NSToolbar(identifier: "again")
  root.layoutSubtreeIfNeeded()
  precondition(scroll.contentInsets.top == bar - 12)
  precondition(heading.frame.minY == scroll.contentView.bounds.minY + bar)
  revealRow(bar + 5 + 9, 0)
  revealRow(bottomAligned, 2)

  // The outer clip must see the row where AppKit actually placed it in the inner one.
  let inner = SceneScrollView(nodeId: 12, frame: CGRect(x: 32, y: 650, width: 320, height: 200))
  scroll.flippedDoc.addSubview(inner)
  host.views[12] = inner
  inner.contentInsets = NSEdgeInsets(top: 26, left: 18, bottom: 14, right: 22)
  inner.updateExtent(CGSize(width: 960, height: 800))
  root.layoutSubtreeIfNeeded()
  snapshot.frames[12] = inner.frame
  snapshot.parents[12] = 3
  let cell = CGRect(x: 510, y: 350, width: 80, height: 32)
  snapshot.frames[13] = cell
  snapshot.parents[13] = 12
  reveal.apply(host, 13, 10)
  let clip = inner.contentView
  precondition(cell.maxX - clip.bounds.minX == clip.bounds.width - 22)
  precondition(cell.maxY - clip.bounds.minY == clip.bounds.height - 14)
  let visible = scroll.contentView.convert(cell, from: inner.flippedDoc)
  precondition(visible.maxY == scroll.contentView.bounds.maxY, "inner inset lost on outer reveal")
  reveal.apply(host, 13, 0)
  precondition(cell.minX - clip.bounds.minX == 18)
  precondition(cell.minY - clip.bounds.minY == 26)
  let leading = scroll.contentView.convert(cell, from: inner.flippedDoc)
  precondition(leading.minY - scroll.contentView.bounds.minY == bar)
  inner.removeFromSuperview()
  host.views.removeValue(forKey: 12)

  scroll.setNavigationInsets(primary: true, creditLimit: NSEdgeInsets())
  scroll.setNavigationInsets(
    primary: true, creditLimit: NSEdgeInsets(),
    padding: NSEdgeInsets(top: 32, left: 0, bottom: 0, right: 0))
  scroll.contentView.scrollToPosition(CGPoint(x: 0, y: 500))
  host.flushMacScrollReports()
  host.ends.removeAll()
  let original = scroll.contentView.bounds.minY
  for amount: CGFloat in [32, 0, 32, 0] {
    scroll.setNavigationInsets(
      primary: true, creditLimit: NSEdgeInsets(top: amount, left: 0, bottom: 0, right: 0),
      padding: NSEdgeInsets(top: 32, left: 0, bottom: 0, right: 0))
    root.layoutSubtreeIfNeeded()
    precondition(scroll.contentView.bounds.minY == original, "equal padding moved the reader")
  }
  host.flushMacScrollReports()
  precondition(host.ends.isEmpty, "title bar credit is not a user scroll")
  do {
    // Allow a live pull beyond the resting limit without synthesizing wheel events.
    final class ElasticClip: NSClipView {
      override func constrainBoundsRect(_ proposedBounds: NSRect) -> NSRect { proposedBounds }
    }
    let pane = SceneScrollView(nodeId: 31, frame: root.bounds)
    pane.contentView = ElasticClip(frame: pane.bounds)
    pane.documentView = pane.flippedDoc
    root.addSubview(pane)
    pane.updateExtent(CGSize(width: 600, height: 1200))
    root.additionalSafeAreaInsets = NSEdgeInsets(top: 16, left: 0, bottom: 0, right: 0)
    root.layoutSubtreeIfNeeded()
    let limit = NSEdgeInsets(top: bar + 16, left: 0, bottom: 0, right: 0)
    let minimum = NSEdgeInsets(top: 140, left: 0, bottom: 0, right: 0)
    pane.setNavigationInsets(primary: true, creditLimit: limit, padding: minimum)
    root.layoutSubtreeIfNeeded()
    precondition(pane.scrollerInsets.top == bar + 16 && pane.contentInsets.top == 0)
    pane.isLiveScrolling = true
    pane.contentView.scroll(to: CGPoint(x: 0, y: -24))
    precondition(pane.contentView.bounds.minY == -24, "missing elastic pull")
    root.additionalSafeAreaInsets = NSEdgeInsets()
    root.layoutSubtreeIfNeeded()
    precondition(pane.scrollerInsets.top == bar && pane.contentInsets.top == 0)
    precondition(pane.contentView.bounds.minY == -24, "indicator change stopped elastic pull")
    pane.removeFromSuperview()
  }
  // A new credit and a larger document can leave the clip inset unchanged.
  let fixed = NSEdgeInsets(top: 140, left: 0, bottom: 0, right: 0)
  root.additionalSafeAreaInsets = NSEdgeInsets(top: 16, left: 0, bottom: 0, right: 0)
  root.layoutSubtreeIfNeeded()
  scroll.setNavigationInsets(
    primary: true, creditLimit: NSEdgeInsets(top: bar + 16, left: 0, bottom: 0, right: 0),
    padding: fixed)
  root.layoutSubtreeIfNeeded()
  let oldEnd = scroll.mainAxis().maximum
  scroll.contentView.scrollToPosition(CGPoint(x: 0, y: oldEnd))
  root.additionalSafeAreaInsets = NSEdgeInsets()
  root.layoutSubtreeIfNeeded()
  precondition(scroll.mainAxis().offset == oldEnd && scroll.contentInsets.top == 0)
  scroll.updateExtent(CGSize(width: 600, height: 1400))
  scroll.setNavigationInsets(
    primary: true, creditLimit: NSEdgeInsets(top: bar, left: 0, bottom: 0, right: 0),
    padding: fixed)
  root.layoutSubtreeIfNeeded()
  precondition(scroll.mainAxis().maximum == oldEnd + 200)
  precondition(scroll.mainAxis().offset == oldEnd + 200, "credit change lost the new end")
  scroll.updateExtent(CGSize(width: 600, height: 1200))
  scroll.setNavigationInsets(primary: true, creditLimit: NSEdgeInsets())
  root.layoutSubtreeIfNeeded()
  // AppKit can lay out the window after placement and before the new
  // navigation credit. Both changes must keep the same document point.
  do {
    let pane = SceneScrollView(nodeId: 32, frame: root.bounds)
    root.addSubview(pane)
    pane.updateExtent(CGSize(width: 1200, height: 1200))
    let padding = NSEdgeInsets(top: 140, left: 80, bottom: 0, right: 0)
    pane.setNavigationInsets(
      primary: true, creditLimit: NSEdgeInsets(top: bar, left: 0, bottom: 0, right: 0),
      padding: padding)
    root.layoutSubtreeIfNeeded()
    pane.contentView.scroll(to: CGPoint(x: 180, y: 300))
    let point = CGPoint(x: 240, y: 400)
    let anchor = pane.flippedDoc.convert(point, to: nil)
    let changes: [(CGFloat, CGFloat)] = [(16, 16), (0, 0), (16, 8), (0, 0)]
    for (delta, paid) in changes {
      pane.updateExtent(CGSize(width: 1200 + delta, height: 1200 + delta))
      root.additionalSafeAreaInsets = NSEdgeInsets(top: delta, left: delta / 2, bottom: 0, right: 0)
      root.layoutSubtreeIfNeeded()
      precondition(pane.contentView.contentInsets.top == delta)
      precondition(pane.contentView.contentInsets.left == delta / 2)
      precondition(pane.flippedDoc.convert(point, to: nil) == anchor, "layout moved the reader")
      pane.setNavigationInsets(
        primary: true,
        creditLimit: NSEdgeInsets(top: bar + paid, left: paid / 2, bottom: 0, right: 0),
        padding: padding)
      root.layoutSubtreeIfNeeded()
      let actual = pane.flippedDoc.convert(point, to: nil)
      precondition(pane.contentView.contentInsets.top == delta - paid)
      precondition(pane.contentView.contentInsets.left == (delta - paid) / 2)
      precondition(actual == anchor, "settled credit moved the reader from \(anchor) to \(actual)")
    }
    pane.removeFromSuperview()
  }
  for distance: CGFloat in [20, 0] {
    let unpadded = CGSize(width: 600, height: 1200)
    let padded = CGSize(width: 600, height: 1232)
    scroll.updateExtent(padded)
    scroll.setNavigationInsets(
      primary: true, creditLimit: NSEdgeInsets(top: 32, left: 0, bottom: 0, right: 0),
      padding: NSEdgeInsets(top: 32, left: 0, bottom: 0, right: 0))
    root.layoutSubtreeIfNeeded()
    let position = scroll.mainAxis().maximum - distance
    scroll.contentView.scrollToPosition(CGPoint(x: 0, y: position))
    scroll.updateExtent(unpadded)
    scroll.setNavigationInsets(primary: true, creditLimit: NSEdgeInsets())
    root.layoutSubtreeIfNeeded()
    precondition(scroll.mainAxis().offset == position, "removal lost distance to end")
    scroll.updateExtent(padded)
    scroll.setNavigationInsets(
      primary: true, creditLimit: NSEdgeInsets(top: 32, left: 0, bottom: 0, right: 0),
      padding: NSEdgeInsets(top: 32, left: 0, bottom: 0, right: 0))
    root.layoutSubtreeIfNeeded()
    precondition(scroll.mainAxis().offset == position, "restoring padding moved the reader")
    scroll.updateExtent(unpadded)
    scroll.setNavigationInsets(primary: true, creditLimit: NSEdgeInsets())
  }
  scroll.contentView.scrollToPosition(CGPoint(x: 0, y: scroll.mainAxis().maximum))
  for extra: CGFloat in [20, 0] {
    scroll.updateExtent(CGSize(width: 600, height: 1200 + extra))
    scroll.setNavigationInsets(
      primary: true, creditLimit: NSEdgeInsets(),
      padding: NSEdgeInsets(top: 0, left: 0, bottom: extra, right: 0))
    root.layoutSubtreeIfNeeded()
    precondition(scroll.mainAxis().offset == scroll.mainAxis().maximum, "bottom padding lost end")
  }
  host.flushMacScrollReports()
  host.ends.removeAll()
  root.additionalSafeAreaInsets = NSEdgeInsets(top: 0, left: 12, bottom: 28, right: 16)
  root.layoutSubtreeIfNeeded()
  precondition(scroll.mainAxis().maximum == 800 + bar + 28)
  host.flushMacScrollReports()
  precondition(host.ends.isEmpty, "safe area adjustment cannot settle a scroll")
  scroll.contentView.scroll(to: CGPoint(x: -12, y: 828))
  scroll.updateExtent(CGSize(width: 600, height: 800))
  precondition(scroll.contentView.bounds.origin == CGPoint(x: -12, y: 428))
  host.flushMacScrollReports()
  host.ends.removeAll()
  let start = NSScrollView.willStartLiveScrollNotification
  let end = NSScrollView.didEndLiveScrollNotification
  let nc = NotificationCenter.default
  let still = scroll.mainAxis().offset
  scroll.snapAxis = 2
  nc.post(name: start, object: scroll)
  nc.post(name: end, object: scroll)
  nc.post(name: end, object: scroll)
  precondition(
    scroll.mainAxis().offset == still && host.ends.isEmpty, "a stationary gesture cannot snap")
  scroll.snapAxis = 0
  host.scrollActivity.removeAll()
  scroll.rowImages = MacRowImages()
  nc.post(name: start, object: scroll)
  let posted = host.scrollReports.postedCount
  scroll.contentView.scrollToPosition(CGPoint(x: 0, y: 230))
  host.flushMacScrollReports()
  precondition(host.scrollReports.postedCount == posted, "a quiet listener woke the engine")
  precondition(host.ends.isEmpty, "the list is still scrolling")
  precondition(scroll.rowImages?.active == true)
  precondition(host.scrollActivity == [true], "quiet scrolling must suspend idle relief")
  nc.post(name: end, object: scroll)
  nc.post(name: end, object: scroll)
  precondition(scroll.rowImages?.active == false)
  precondition(host.scrollActivity == [true, false], "settlement must resume relief once")
  precondition(host.ends == [230], "one end for motion inside a quiet interval")
  scroll.snapAxis = 2
  nc.post(name: start, object: scroll)
  scroll.contentView.scrollToPosition(CGPoint(x: 0, y: 180))
  nc.post(name: end, object: scroll)
  precondition(host.ends == [230, 100], "completion must see the snap")
  nc.post(name: start, object: scroll)
  scroll.contentView.scrollToPosition(CGPoint(x: 0, y: 210))
  host.snapshot?.generation += 1
  nc.post(name: end, object: scroll)
  precondition(scroll.mainAxis().offset == 210, "a replacement must not inherit a snap")
  precondition(host.ends == [230, 100], "a replacement must not inherit a completion")
  scroll.snapAxis = 0
  let other = SceneScrollView(nodeId: 5, frame: root.bounds)
  other.host = host
  host.views[5] = other
  root.addSubview(other)
  other.updateExtent(CGSize(width: 600, height: 1200))
  root.layoutSubtreeIfNeeded()
  host.flushMacScrollReports()
  host.changes.removeAll()
  host.scrollActivity.removeAll()
  host.reportModes.removeAll()
  nc.post(name: start, object: other)
  other.contentView.scrollToPosition(CGPoint(x: 0, y: 70))
  scroll.contentView.scrollToPosition(CGPoint(x: 0, y: 170))
  nc.post(name: start, object: scroll)
  other.contentView.scrollToPosition(CGPoint(x: 0, y: 90))
  scroll.contentView.scrollToPosition(CGPoint(x: 0, y: 190))
  nc.post(name: end, object: scroll)
  precondition(host.ends == [230, 100, 170, 190], "a gesture cannot swallow a preceding jump")
  other.contentView.scrollToPosition(CGPoint(x: 0, y: 120))
  other.contentView.scrollToPosition(CGPoint(x: 0, y: 110))
  precondition(host.changes.isEmpty, "a clip posted before the turn ended")
  // A busy loop can process the next input without ever going to sleep.
  CFRunLoopRunInMode(.defaultMode, 0, true)
  precondition(host.changes == [110], "other scroller posted \(host.changes)")
  precondition(host.reportModes.last == true, "the worker lost the live sample")
  precondition(!host.reportInteractive, "the live flag leaked past the batch")
  // A script can settle a view that AppKit has already released.
  scroll.finishScrollSettle()
  precondition(
    host.scrollActivity == [true, true, false], "a second settlement ended the other gesture")
  nc.post(name: end, object: other)
  precondition(host.reportModes.last == false && host.scrollActivity == [true, true, false, false])
  let second = SceneScrollView(nodeId: 6, frame: root.bounds)
  second.host = host
  host.views[6] = second
  root.addSubview(second)
  second.updateExtent(CGSize(width: 600, height: 1200))
  root.layoutSubtreeIfNeeded()
  host.flushMacScrollReports()
  host.ends.removeAll()
  scroll.contentView.scrollToPosition(CGPoint(x: 0, y: 120))
  second.contentView.scrollToPosition(CGPoint(x: 0, y: 85))
  nc.post(name: start, object: second)
  precondition(host.ends == [120, 85], "jumps outstanding at take: \(host.ends)")
  nc.post(name: end, object: second)
  scroll.contentView.scrollToPosition(CGPoint(x: 0, y: 160))
  precondition(host.scrollReports.pending[3]?.completed == true)
  host.snapshot?.header.revision += 1
  host.enqueueMacScroll(scroll, allowQuiet: false, interactive: false)
  host.flushMacScrollReports()
  precondition(host.ends == [120, 85], "layout inherited the previous revision's jump")
  nc.post(name: start, object: second)
  second.contentView.scrollToPosition(CGPoint(x: 0, y: 140))
  host.snapshot?.generation += 1
  let replacement = SceneScrollView(nodeId: 6, frame: root.bounds)
  replacement.host = host
  host.views[6] = replacement
  root.addSubview(replacement)
  replacement.updateExtent(CGSize(width: 600, height: 1200))
  root.layoutSubtreeIfNeeded()
  replacement.contentView.scrollToPosition(CGPoint(x: 0, y: 165))
  precondition(host.scrollReports.pending[6]?.completed == true)
  nc.post(name: end, object: second)
  host.flushMacScrollReports()
  precondition(host.ends == [120, 85, 165], "late end erased the replacement jump")
  let rotating = SceneScrollView(nodeId: 7, frame: NSMakeRect(0, 0, 320, 600))
  rotating.host = host
  host.views[7] = rotating
  rotating.flippedDoc.frame.size = CGSize(width: 500, height: 450)
  rotating.contentView.scrollToPosition(CGPoint(x: 100, y: 0))
  host.enqueueMacScroll(rotating, allowQuiet: false, interactive: false)
  host.flushMacScrollReports()
  precondition(rotating.mainAxis().across && rotating.mainAxis().offset == 100)
  let horizontal = host.ends.count
  rotating.frame.size = CGSize(width: 600, height: 320)
  rotating.contentView.scrollToPosition(.zero)
  host.enqueueMacScroll(rotating, allowQuiet: false, interactive: false)
  host.flushMacScrollReports()
  precondition(
    !rotating.mainAxis().across && host.ends.count == horizontal,
    "axis change settled a stationary view")
  rotating.contentView.scrollToPosition(CGPoint(x: 0, y: 80))
  host.flushMacScrollReports()
  precondition(host.ends.count == horizontal + 1 && host.ends.last == 80)
  rotating.contentView.scrollToPosition(CGPoint(x: 0, y: rotating.mainAxis().maximum))
  host.flushMacScrollReports()
  let bottom = host.ends.count
  let inputs = host.editorIdle.inputs
  rotating.contentView.bounds.size.height += 12
  host.enqueueMacScroll(rotating, allowQuiet: false, interactive: false)
  host.flushMacScrollReports()
  precondition(host.editorIdle.inputs == inputs, "layout postponed editor preparation")
  let atRest = host.ends.count == bottom
  rotating.snapAxis = 2
  nc.post(name: start, object: rotating)
  rotating.contentView.bounds.size.height += 12
  host.enqueueMacScroll(rotating, allowQuiet: true, interactive: true)
  precondition(host.editorIdle.inputs > inputs, "live scroll missed editor preparation")
  nc.post(name: end, object: rotating)
  precondition(
    atRest && host.ends.count == bottom
      && abs(rotating.mainAxis().offset - rotating.mainAxis().maximum) < 1e-7,
    "shorter range created motion or a snap")
  rotating.snapAxis = 0
  rotating.contentView.scrollToPosition(CGPoint(x: 0, y: 50))
  host.flushMacScrollReports()
  precondition(host.ends.count == bottom + 1 && abs((host.ends.last ?? 0) - 50) < 1e-7)
  rotating.revealPosition(CGPoint(x: 0, y: 30))
  host.flushMacScrollReports()
  precondition(
    abs((host.ends.last ?? -1) - 30) < 1e-7, "an immediate reveal must deliver scrollend")
  host.changes.removeAll()
  other.revealPosition(CGPoint(x: 0, y: 90))
  precondition(flushAppScrollReports(host, beforeDrop: true))
  precondition(host.changes == [90], "a scroll listener must see the reveal")
  host.changes.removeAll()
  let beforeBlock = other.lastReportedOffset
  host.full = true
  nc.post(name: start, object: other)
  other.contentView.scrollToPosition(CGPoint(x: 0, y: 150))
  precondition(!flushAppScrollReports(host, beforeDrop: true))
  precondition(other.lastReportedOffset == beforeBlock && host.changes.isEmpty)
  guard host.scrollReports.pending[5]?.offset == 150 else {
    fatalError("lost scroll under worker pressure")
  }
  precondition(host.scrollReports.observer == nil && host.scrollReports.needsFlushAfterDrain)
  other.contentView.scrollToPosition(CGPoint(x: 0, y: 180))
  host.flushMacScrollReports()
  host.full = false
  flushAppScrollReports(host)
  flushAppScrollReports(host)
  precondition(host.changes == [180] && other.lastReportedOffset == 180)
  precondition(host.scrollReports.pending.isEmpty && !host.scrollReports.needsFlushAfterDrain)
  host.full = true
  other.contentView.scrollToPosition(CGPoint(x: 0, y: 220))
  host.flushMacScrollReports()
  host.full = false
  host.snapshot?.header.revision += 1
  flushAppScrollReports(host)
  precondition(host.changes == [180, 220], "a surviving list lost its scroll")
  host.full = true
  other.contentView.scrollToPosition(CGPoint(x: 0, y: 250))
  host.flushMacScrollReports()
  host.full = false
  host.snapshot?.header.generation += 1
  host.snapshot?.generation += 1
  flushAppScrollReports(host)
  precondition(host.changes == [180, 220], "a replacement inherited an earlier scroll")
  nc.post(name: end, object: other)
  let following = SceneScrollView(nodeId: 8, frame: root.bounds)
  following.host = host
  host.views[8] = following
  root.addSubview(following)
  following.updateExtent(CGSize(width: 600, height: 1200))
  root.layoutSubtreeIfNeeded()
  host.flushMacScrollReports()
  host.changes.removeAll()
  for y in [36.0, 72.0, 108.0] {
    following.revealPosition(CGPoint(x: 0, y: y))
    host.flushMacScrollReports()
    precondition(following.mainAxis().offset == y && host.changes.isEmpty)
  }
  // A busy first turn can run past both the timer and the run loop's deadline.
  let reportDeadline = Date().addingTimeInterval(2)
  repeat {
    RunLoop.main.run(until: Date().addingTimeInterval(0.2))
  } while host.changes.isEmpty && Date() < reportDeadline
  precondition(host.changes == [108], "only the resting offset is due")
  following.revealPosition(CGPoint(x: 0, y: 144))
  following.syncAccessibility(label: "Archive", identifier: "folder", hidden: true)
  precondition(!following.isAccessibilityElement())
  following.resetForRecycle(oldId: 8, newId: 9, host: host)
  precondition(following.isAccessibilityElement() && following.accessibilityLabel() == nil)
  precondition(following.accessibilityIdentifier() == "")
  host.views.removeValue(forKey: 8)
  host.views[9] = following
  host.flushMacScrollReports()
  let afterReuse = host.scrollReports.postedCount
  RunLoop.main.run(until: Date().addingTimeInterval(0.2))
  precondition(host.scrollReports.postedCount == afterReuse && host.changes == [108])
  scroll.resetForRecycle(oldId: 3, newId: 4, host: host)
  precondition(
    !scroll.automaticallyAdjustsContentInsets && scroll.contentView.bounds.origin == .zero)
  precondition(scroll.contentInsets.top == 0 && scroll.scrollerInsets.top == 0)
  let retired = heading.frame
  scroll.contentView.scrollToPosition(CGPoint(x: 0, y: 150))
  precondition(heading.frame == retired)
  checkHeaderTransfer()
  checkNestedWheels(in: root)
}
