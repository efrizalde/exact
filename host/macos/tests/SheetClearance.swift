import AppKit

// These scroll views have no mounted route changing its safe area.
struct TestRouteOwners {
  func topInsetChanged(_ id: UInt32) -> Bool { false }
}

extension SessionView {
  var geometryObservers: SessionView { self }
  func moved(_ host: SessionView, _ root: UInt32) {}
}

extension Snapshot {
  func childCount(_ id: UInt32) -> Int { children(id).count }
}

func queryAppScrollQuiet(
  _ raw: UnsafeMutableRawPointer, _ id: UInt32, _ lo: inout Double, _ hi: inout Double
) -> Bool {
  if id == 5 { return false }
  lo = -.infinity
  hi = .infinity
  return true
}
func postAppScrolled(
  _ raw: UnsafeMutableRawPointer, _ identity: UInt64, _ generation: UInt32,
  _ target: inout ExactSceneTarget, _ offset: Double, _ maximum: Double, _ completed: Bool
) -> Bool {
  let host = Unmanaged<SessionView>.fromOpaque(raw).takeUnretainedValue()
  if host.full { return false }
  host.reportModes.append(host.reportInteractive)
  host.wire.append("report \(target.node)")
  if target.node == 33 { host.lastStrip = (offset, maximum) }
  if target.node == 5 || target.node == 8 { host.changes.append(offset) }
  if completed { host.ends.append(offset) }
  return true
}
func setAppScrollInteractive(_ raw: UnsafeMutableRawPointer, _ active: Bool) {
  Unmanaged<SessionView>.fromOpaque(raw).takeUnretainedValue().reportInteractive = active
}
func setAppScrollActive(_ raw: UnsafeMutableRawPointer, _ active: Bool) {
  Unmanaged<SessionView>.fromOpaque(raw).takeUnretainedValue().scrollActivity.append(active)
}

protocol MacAccessibilityLeaf: AnyObject { var axHidden: Bool { get set } }

extension MacWheelState {
  var pendingBeganDecision: Bool { unsentBegan != nil }
  var momentumChained: Bool { parentIncarnation != nil }
  fileprivate var latchedToSelf: Bool { dragging && !momentumChained }
}

class RecordingScrollView: NSScrollView {
  var insetWrites = 0
  override var contentInsets: NSEdgeInsets { didSet { insetWrites += 1 } }
  override var scrollerInsets: NSEdgeInsets { didSet { insetWrites += 1 } }
  var wheels: [NSEvent] = []
  override func scrollWheel(with event: NSEvent) { wheels.append(event) }
}

precondition(MemoryLayout<Plain.MacDeferredWrites>.size == 0)

enum ScrollPositionWrites {
  @MainActor static func move(_ scroll: SceneScrollView, _ axes: UInt32) {
    scroll.host?.changes.append(Double(axes))
    scroll.moveClip(to: CGPoint(x: 0, y: 500))
  }
}

MainActor.assumeIsolated {
  let host = SessionView()
  let list = SceneScrollView(nodeId: 3)
  list.host = host
  host.rowCount = 100
  let range = CGRect(x: 0, y: -10, width: 0, height: 8650)
  func setSlack(_ slack: Double) {
    host.endSlack = slack
    list.updateExtent(CGSize(width: 240, height: 9000))
  }
  setSlack(1)
  precondition(list.requestedTop(8639.5, in: range, scale: 1) == 8640)
  precondition(list.requestedTop(8639.5, in: range, scale: 2) == 8639.5)
  precondition(list.requestedTop(8639.75, in: range, scale: 2) == 8640)
  precondition(list.requestedTop(8639.25, in: range, scale: 1) == 8639.25)
  let short = CGRect(x: 0, y: -10, width: 0, height: 0.5)
  precondition(list.requestedTop(-10, in: short, scale: 1) == -10)
  setSlack(0.5)
  precondition(list.requestedTop(8639.5, in: range, scale: 1) == 8639.5)
  setSlack(0)
  precondition(list.requestedTop(8639.75, in: range, scale: 1) == 8639.75)
}

MainActor.assumeIsolated {
  let host = SessionView()
  let list = SceneScrollView(nodeId: 3, frame: NSMakeRect(0, 0, 320, 200))
  host.views[3] = list
  list.host = host
  list.updateExtent(CGSize(width: 320, height: 2000))
  let center = NotificationCenter.default
  center.post(name: NSScrollView.willStartLiveScrollNotification, object: list)
  list.contentView.scrollToPosition(CGPoint(x: 0, y: 200))
  host.snapshot!.generation += 1
  host.deferredWrites.hold(list, generation: host.snapshot!.generation, axes: 2)
  center.post(name: NSScrollView.didEndLiveScrollNotification, object: list)
  precondition(
    list.contentView.scrollPosition.y == 500, "the old gesture discarded the replacement's request")
  precondition(host.changes == [2] && host.ends.isEmpty && host.deferredWrites[list] == nil)
  center.post(name: NSScrollView.willStartLiveScrollNotification, object: list)
  list.contentView.scrollToPosition(CGPoint(x: 0, y: 300))
  host.deferredWrites.hold(list, generation: host.snapshot!.generation, axes: 2)
  host.snapshot!.generation += 1
  center.post(name: NSScrollView.didEndLiveScrollNotification, object: list)
  precondition(list.contentView.scrollPosition.y == 300, "stale write reached a replacement")
  precondition(host.changes == [2] && host.deferredWrites[list] == nil)
}

MainActor.assumeIsolated {
  let list = SceneScrollView(nodeId: 1, frame: NSMakeRect(0, 0, 320, 200))
  var reads = 0
  var placements = 0
  var document = CGSize(width: 320, height: 2000)
  func measure() -> CGSize {
    reads += 1
    return document
  }
  @MainActor func place(dirty: Bool = false) {
    updateAppScrollExtent(list, measure(), extentDirty: dirty) { placements += 1 }
  }
  place()
  precondition(reads == 1 && list.flippedDoc.frame.size == document)
  list.contentView.scroll(to: CGPoint(x: 0, y: 340))
  for _ in 0..<8 { place() }
  precondition(reads == 1 && placements == 9, "a repaint measured the scroll subtree again")
  precondition(list.contentView.bounds.minY == 340)
  // HotPathParity exercises the revision changes that mark a document dirty.
  document.height += 40
  place(dirty: true)
  precondition(reads == 2 && list.flippedDoc.frame.size == document)
  place()
  precondition(reads == 2 && placements == 11)
  list.resetForRecycle(oldId: 1, newId: 2, host: nil)
  document.height = 1200
  place()
  precondition(reads == 3 && list.flippedDoc.frame.size == document)
}

// The engine can publish the new credit after AppKit has laid out the changed
// safe area. Check the row on both sides of that boundary, including a stale
// refresh of the previously published clearance.
MainActor.assumeIsolated {
  let rect = NSMakeRect(0, 0, 412, 301)
  let sheet = NSWindow(contentRect: rect, styleMask: [.titled], backing: .buffered, defer: false)
  let pane = NSView(frame: rect)
  sheet.contentView = pane
  let list = SceneScrollView(nodeId: 1, frame: pane.bounds)
  pane.addSubview(list)
  list.updateExtent(CGSize(width: 1200, height: 1200))
  let padding = NSEdgeInsets(top: 96, left: 60, bottom: 0, right: 0)
  func bind(_ inset: NSEdgeInsets, reads: Bool) {
    list.setNavigationInsets(
      primary: true, creditLimit: inset, padding: padding, readsInset: reads)
    pane.layoutSubtreeIfNeeded()
  }
  let zero = NSEdgeInsets()
  bind(zero, reads: false)
  precondition(list.automaticallyAdjustsContentInsets)
  bind(zero, reads: true)
  precondition(!list.automaticallyAdjustsContentInsets)
  let origin = NSPoint(x: 180, y: 160)
  list.contentView.scroll(to: origin)
  let point = NSPoint(x: 230, y: 220)
  let anchor = list.flippedDoc.convert(point, to: nil)
  var previous = zero
  for depth: CGFloat in [18, 46, 12, 0, 18, 0] {
    let next = NSEdgeInsets(top: depth, left: depth / 2, bottom: 0, right: 0)
    pane.additionalSafeAreaInsets = next
    pane.layoutSubtreeIfNeeded()
    precondition(NSEdgeInsetsEqual(list.safeAreaInsets, next))
    precondition(list.flippedDoc.convert(point, to: nil) == anchor)
    bind(previous, reads: true)
    precondition(list.contentView.bounds.origin == origin)
    bind(next, reads: true)
    precondition(list.flippedDoc.convert(point, to: nil) == anchor)
    precondition(NSEdgeInsetsEqual(list.contentInsets, zero))
    precondition(NSEdgeInsetsEqual(list.scrollerInsets, next))
    previous = next
  }
  bind(zero, reads: false)
  precondition(list.automaticallyAdjustsContentInsets)
}

// A sheet can cover the last row without moving the first or resizing the document.
MainActor.assumeIsolated {
  let frame = NSMakeRect(0, 0, 450, 320)
  let window = NSWindow(contentRect: frame, styleMask: [.titled], backing: .buffered, defer: false)
  let pane = NSView(frame: frame)
  window.contentView = pane
  enum Change: CaseIterable {
    case pinned, edited, restored, shrunk, swapped, mixed, nearEnd, roundTrip, outside
    case reading, readingEdit, readingAway
    case gap, enteredRows, reverse, append, replacement, automatic
    case knob, knobAway, knobUp
  }
  let bottom = NSEdgeInsets(top: 0, left: 0, bottom: 36, right: 0)
  let padding = NSEdgeInsets(top: 32, left: 0, bottom: 36, right: 0)
  for change in Change.allCases {
    let host = SessionView()
    let list = SceneScrollView(nodeId: 8, frame: pane.bounds)
    host.views[8] = list
    list.host = host
    host.rowCount = 60
    host.snapshot?.childIds[8] = [111]
    host.snapshot?.frames[111] = NSMakeRect(0, 32, 320, 40)
    let unpinned = change == .reading || change == .readingEdit || change == .readingAway
    let withinSlack = change == .nearEnd || change == .roundTrip
    let shrinking = change == .shrunk || withinSlack || unpinned
    let startsCovered = change == .swapped || shrinking
    if withinSlack || change == .outside { host.endSlack = 4 }
    let initial = change == .automatic || startsCovered ? bottom : NSEdgeInsets()
    pane.additionalSafeAreaInsets = initial
    pane.addSubview(list)
    defer { list.removeFromSuperview() }
    let size = CGSize(width: 450, height: 1200)
    list.updateExtent(size)
    list.setNavigationInsets(
      primary: true, creditLimit: change == .automatic ? bottom : NSEdgeInsets(), padding: padding,
      readsInset: true)
    pane.layoutSubtreeIfNeeded()
    let end = list.mainAxis().maximum
    let start: CGFloat
    switch change {
    case .gap, .enteredRows: start = 12
    case .reading, .readingEdit, .readingAway: start = end - 16
    case .nearEnd, .roundTrip: start = end - 2
    case .outside: start = end - 4
    default: start = end
    }
    list.contentView.scrollToPosition(CGPoint(x: 0, y: start))
    let center = NotificationCenter.default
    let dragging = change == .knob || change == .knobUp || change == .knobAway
    if dragging { knobEvent(.leftMouseDown, in: window) }
    center.post(name: NSScrollView.willStartLiveScrollNotification, object: list)
    if dragging { knobEvent(.leftMouseDragged, in: window) }
    if change == .swapped {
      // Redistribute the same clearance before extending the range.
      pane.additionalSafeAreaInsets = NSEdgeInsets(top: 18, left: 0, bottom: 18, right: 0)
      pane.layoutSubtreeIfNeeded()
      precondition(list.mainAxis().maximum == end)
      pane.additionalSafeAreaInsets = NSEdgeInsets(top: 18, left: 0, bottom: 36, right: 0)
      pane.layoutSubtreeIfNeeded()
      precondition(list.mainAxis().maximum == end + 18)
    }
    if shrinking {
      pane.additionalSafeAreaInsets = NSEdgeInsets()
      pane.layoutSubtreeIfNeeded()
      precondition(list.mainAxis().offset == end - 36)
    }
    if change == .automatic {
      list.setNavigationInsets(primary: true, creditLimit: NSEdgeInsets(), padding: padding)
      precondition(list.automaticallyAdjustsContentInsets)
    } else {
      pane.additionalSafeAreaInsets = bottom
    }
    pane.layoutSubtreeIfNeeded()
    let clamped = shrinking ? end - 36 : start
    precondition(list.mainAxis().maximum == (startsCovered ? end : end + 36))
    precondition(list.mainAxis().offset == clamped, "bottom inset interrupted live scrolling")
    let expected: CGFloat
    switch change {
    case .knob, .knobUp:
      host.anchorShift = -20
      expected = end + 36
    case .pinned, .automatic:
      expected = end + 36
    case .mixed:
      pane.additionalSafeAreaInsets = NSEdgeInsets(top: 12, left: 0, bottom: 18, right: 0)
      pane.layoutSubtreeIfNeeded()
      expected = end + 30
    case .outside, .reading, .roundTrip:
      expected = start
    case .edited, .restored, .shrunk, .nearEnd, .swapped, .gap, .readingEdit:
      host.anchorShift = change == .gap ? 8 : -20
      if change == .restored {
        pane.additionalSafeAreaInsets = NSEdgeInsets()
        pane.layoutSubtreeIfNeeded()
      }
      expected = change == .edited ? end + 36 : start + host.anchorShift
    case .enteredRows:
      // Bottom clearance must not choose the anchor for a later row change.
      list.contentView.scrollToPosition(CGPoint(x: 0, y: 160))
      host.snapshot?.frames[111] = NSMakeRect(0, 44, 320, 40)
      list.updateExtent(size)
      list.setNavigationInsets(
        primary: true, creditLimit: NSEdgeInsets(),
        padding: NSEdgeInsets(top: 44, left: 0, bottom: 36, right: 0), readsInset: true)
      expected = 172
    case .reverse, .knobAway, .readingAway:
      list.contentView.scrollToPosition(CGPoint(x: 0, y: end - 40))
      expected = end - 40
    case .append:
      host.rowCount += 1
      expected = end
    case .replacement:
      host.snapshot?.generation += 1
      expected = end
    }
    list.updateExtent(size)
    if dragging { knobEvent(.leftMouseUp, in: window) }
    if change == .knobUp {
      // AppKit can jump the clip during mouse-up, before ending the gesture.
      list.contentView.scrollToPosition(CGPoint(x: 0, y: end - 40))
    }
    center.post(name: NSScrollView.didEndLiveScrollNotification, object: list)
    precondition(
      list.mainAxis().offset == expected, "wrong position after bottom inset with \(change)")
  }
}

// Only a position inside the old range identifies the row that was being read.
MainActor.assumeIsolated {
  final class ElasticClip: NSClipView {
    override func constrainBoundsRect(_ proposedBounds: NSRect) -> NSRect { proposedBounds }
  }
  for position: CGFloat in [878, 925] {
    let host = SessionView()
    let list = SceneScrollView(nodeId: 8, frame: NSMakeRect(0, 0, 450, 320))
    list.contentView = ElasticClip(frame: list.bounds)
    list.documentView = list.flippedDoc
    host.views[8] = list
    list.host = host
    host.rowCount = 60
    host.endSlack = 4
    list.updateExtent(CGSize(width: 450, height: 1200))
    let end = list.mainAxis().maximum
    precondition(end == 880)
    list.isLiveScrolling = true
    list.contentView.scrollToPosition(CGPoint(x: 0, y: position))
    precondition(list.contentView.scrollPosition.y == position)
    host.anchorShift = -20
    list.updateExtent(CGSize(width: 450, height: 1210))
    list.finishScrollSettle()
    precondition(
      list.mainAxis().offset == min(end, position) - 20, "elastic offset moved the keyed row")
  }
}

// A mounted page can move between the window and a sheet without a new plan.
MainActor.assumeIsolated {
  let rect = NSMakeRect(0, 0, 412, 301)
  let document = NSWindow(
    contentRect: rect, styleMask: [.titled, .fullSizeContentView], backing: .buffered, defer: false)
  let sheet = NSWindow(contentRect: rect, styleMask: [.titled], backing: .buffered, defer: false)
  let root = NSView(frame: rect)
  let pane = NSView(frame: rect)
  document.contentView = root
  sheet.contentView = pane
  root.additionalSafeAreaInsets = NSEdgeInsets(top: 30, left: 43, bottom: 32, right: 17)
  pane.additionalSafeAreaInsets = NSEdgeInsets(top: 20, left: 15, bottom: 49, right: 22)
  let page = NSView(frame: root.bounds)
  let list = SceneScrollView(nodeId: 21, frame: page.bounds)
  page.addSubview(list)
  root.addSubview(page)
  list.updateExtent(CGSize(width: 1200, height: 1200))
  let clip = list.contentView
  enum Position: CaseIterable { case start, middle, nearEnd, end }
  func expected(_ position: Position) -> CGPoint {
    let range = clip.scrollRange
    switch position {
    case .start: return range.origin
    case .middle: return CGPoint(x: 176, y: 320)
    case .nearEnd: return CGPoint(x: 790, y: 910)
    case .end: return CGPoint(x: range.maxX, y: range.maxY)
    }
  }
  let padding = NSEdgeInsets(top: 12, left: 8, bottom: 14, right: 8)
  for credit in [padding, NSEdgeInsets()] {
    list.setNavigationInsets(primary: true, creditLimit: credit, padding: padding, readsInset: true)
    root.layoutSubtreeIfNeeded()
    for position in Position.allCases {
      clip.scroll(to: expected(position))
      precondition(clip.bounds.origin == expected(position))
      for target in [pane, root] {
        target.addSubview(page)
        target.layoutSubtreeIfNeeded()
        let safe = target.safeAreaInsets
        let remaining = NSEdgeInsets(
          top: safe.top - credit.top, left: safe.left - credit.left,
          bottom: safe.bottom - credit.bottom, right: safe.right - credit.right)
        precondition(!list.automaticallyAdjustsContentInsets)
        precondition(NSEdgeInsetsEqual(clip.contentInsets, remaining))
        precondition(NSEdgeInsetsEqual(list.scrollerInsets, credit))
        precondition(
          clip.bounds.origin == expected(position),
          "Moving the page changed \(position) to \(clip.bounds.origin), expected \(expected(position))"
        )
      }
    }
  }

  // With no edge reads, AppKit owns the entire adjustment.
  list.setNavigationInsets(primary: true, creditLimit: NSEdgeInsets())
  root.layoutSubtreeIfNeeded()
  clip.scroll(to: expected(.middle))
  let distance = clip.scrollPosition
  for target in [pane, root] {
    target.addSubview(page)
    target.layoutSubtreeIfNeeded()
    precondition(list.automaticallyAdjustsContentInsets)
    precondition(NSEdgeInsetsEqual(clip.contentInsets, target.safeAreaInsets))
    precondition(NSEdgeInsetsEqual(list.scrollerInsets, NSEdgeInsets()))
    precondition(clip.scrollPosition == distance)
  }
}

// A page can expand under fixed controls. Its top padding still reads
// the same safe edge, so the engine has no new credit to publish.
MainActor.assumeIsolated {
  let frame = NSMakeRect(0, 0, 830, 240)
  let window = NSWindow(contentRect: frame, styleMask: [.titled], backing: .buffered, defer: false)
  let pane = NSView(frame: frame)
  window.contentView = pane
  pane.additionalSafeAreaInsets = NSEdgeInsets(top: 0, left: 0, bottom: 84, right: 84)
  for layoutFirst in [true, false] {
    for start in [CGPoint(x: 91, y: 91), CGPoint(x: 288, y: 138), .zero] {
      let owner = SessionView()
      let page = SceneScrollView(nodeId: 33, frame: NSMakeRect(0, 100, 580, 140))
      owner.views[33] = page
      page.host = owner
      pane.addSubview(page)
      defer { page.removeFromSuperview() }
      let size = CGSize(width: 868, height: 278)
      page.updateExtent(size)
      page.setNavigationInsets(primary: true, creditLimit: NSEdgeInsets(), readsInset: true)
      pane.layoutSubtreeIfNeeded()
      let clip = page.contentView
      precondition(clip.scrollRange.size == CGSize(width: 288, height: 138))
      clip.scrollToPosition(start)
      owner.enqueueMacScroll(page, allowQuiet: false, interactive: false)
      owner.flushMacScrollReports()
      owner.ends.removeAll()
      let count = owner.scrollReports.postedCount
      updateAppScrollExtent(page, size, paneSize: frame.size) { page.frame = frame }
      if layoutFirst { pane.layoutSubtreeIfNeeded() }
      page.setNavigationInsets(primary: true, creditLimit: NSEdgeInsets(), readsInset: true)
      pane.layoutSubtreeIfNeeded()
      let expected = CGPoint(x: min(start.x, 122), y: min(start.y, 122))
      precondition(
        clip.scrollRange.size == CGSize(width: 122, height: 122),
        "unexpected pane range \(clip.scrollRange)")
      precondition(
        clip.scrollPosition == expected,
        "layout first \(layoutFirst), pane moved \(start) to \(clip.scrollPosition), expected \(expected)"
      )
      owner.flushMacScrollReports()
      precondition(owner.scrollReports.postedCount == count + 1 && owner.ends.isEmpty)
      precondition(
        owner.lastStrip?.0 == expected.y && owner.lastStrip?.1 == 122, "reported the interim clip")
      let writes = page.insetWrites
      page.updateExtent(CGSize(width: size.width + 90, height: size.height + 90))
      page.setNavigationInsets(primary: true, creditLimit: NSEdgeInsets(), readsInset: true)
      pane.layoutSubtreeIfNeeded()
      precondition(
        clip.scrollPosition == expected, "an append moved the reader to \(clip.scrollPosition)")
      precondition(page.insetWrites == writes, "unchanged clearance rewrote insets")
    }
  }
}

// The cards and the pane grow together. Compare the mounted clip with
// the same AppKit document at its new size before the pane widens.
MainActor.assumeIsolated {
  let frame = NSRect(x: 0, y: 0, width: 580, height: 140)
  let original = CGSize(width: 868, height: 140)
  for width: CGFloat in [830, 930] {
    for extent: CGFloat in [868, 986, 1159] {
      let owner = SessionView()
      let strip = SceneScrollView(nodeId: 33, frame: frame)
      owner.views[33] = strip
      strip.host = owner
      strip.updateExtent(original)
      let native = NSScrollView(frame: frame)
      native.documentView = NSView(frame: NSRect(origin: .zero, size: original))
      for view in [native, strip] {
        view.contentView.scroll(to: CGPoint(x: 91, y: 0))
        view.reflectScrolledClipView(view.contentView)
      }
      owner.flushMacScrollReports()
      owner.ends.removeAll()
      let count = owner.scrollReports.postedCount
      let pane = CGSize(width: width, height: 192)
      let document = CGSize(width: extent, height: 192)
      native.documentView?.frame.size = document
      native.frame.size = pane
      updateAppScrollExtent(strip, document) { strip.frame.size = pane }
      let expected = native.contentView.bounds.minX
      precondition(expected == min(91, max(0, extent - width)))
      precondition(
        strip.contentView.bounds.minX == expected,
        "strip moved to \(strip.contentView.bounds.minX) instead of \(expected)")
      strip.layoutSubtreeIfNeeded()
      owner.flushMacScrollReports()
      precondition(owner.scrollReports.postedCount == count + 1 && owner.ends.isEmpty)
      precondition(owner.lastStrip?.0 == expected && owner.lastStrip?.1 == max(0, extent - width))
      updateAppScrollExtent(strip, original) { strip.frame = frame }
      precondition(strip.contentView.bounds.minX == expected, "restored a discarded offset")
    }
  }
}

// A gallery can lose all horizontal travel while its window or safe area changes.
MainActor.assumeIsolated {
  let strip = SceneScrollView(nodeId: 33, frame: CGRect(x: 0, y: 0, width: 580, height: 140))
  let owner = SessionView()
  owner.views[33] = strip
  owner.snapshot?.childIds[33] = [51, 52, 53]
  strip.host = owner
  strip.reportAxis = 1
  let clip = strip.contentView
  strip.updateExtent(CGSize(width: 658, height: 140))
  @MainActor func move(_ x: CGFloat) {
    clip.scrollToPosition(CGPoint(x: x, y: 0))
    strip.reflectScrolledClipView(clip)
  }
  @MainActor func size(
    _ width: CGFloat, _ expected: CGFloat, height: CGFloat = 140, extent: CGFloat = 658
  ) {
    let pane = CGSize(width: width, height: height)
    let document = CGSize(width: max(width, extent), height: height)
    updateAppScrollExtent(strip, document, paneSize: pane) { strip.frame.size = pane }
    strip.layoutSubtreeIfNeeded()
    guard abs(clip.scrollPosition.x - expected) < 0.5, clip.scrollPosition.y == 0 else {
      fatalError(
        "strip \(pane) in \(document) landed at \(clip.scrollPosition), expected \(expected)")
    }
    owner.flushMacScrollReports()
    guard owner.lastStrip?.0 == expected, owner.lastStrip?.1 == clip.scrollRange.width else {
      fatalError(
        "strip reported \(String(describing: owner.lastStrip)), expected \(expected) of \(clip.scrollRange.width)"
      )
    }
  }
  move(21)
  owner.flushMacScrollReports()
  for start: CGFloat in [0, 58, 78] {
    move(start)
    size(498, start == 78 ? 160 : start)
    size(648, min(start, 10))
    size(704, 0)
    size(630, min(start, 28))
    size(580, start)
    size(420, start == 78 ? 238 : start)
    size(580, start)
  }
  size(580, 254, height: 182, extent: 834)
  size(580, 78)
  size(648, 10)
  move(4)
  size(704, 0)
  size(580, 4)
  move(58)
  size(648, 10)
  strip.isLiveScrolling = true
  size(580, 10)
  strip.isLiveScrolling = false
  move(78)
  size(580, 78, extent: 868)
  size(420, 78, extent: 868)
  move(448)
  owner.snapshot?.childIds[33]?.append(54)
  size(400, 448, extent: 1078)
  move(58)
  size(1090, 0, extent: 1078)
  strip.resetForRecycle(oldId: 33, newId: 33, host: owner)
  strip.reportAxis = 1
  owner.enqueueMacScroll(strip, allowQuiet: false, interactive: false)
  size(420, 0, extent: 1078)
}

// Growing a quiet strip at rest must not create vertical travel while
// AppKit aligns it to a fractionally scrolled parent.
MainActor.assumeIsolated {
  let frame = NSMakeRect(0, 0, 580, 420)
  let window = NSWindow(contentRect: frame, styleMask: [.titled], backing: .buffered, defer: false)
  let page = SceneScrollView(nodeId: 4, frame: frame)
  window.contentView?.addSubview(page)
  page.updateExtent(CGSize(width: 580, height: 1528.21875))
  for id: UInt32 in [33, 5] {
    let owner = SessionView()
    let strip = SceneScrollView(nodeId: id, frame: NSMakeRect(0, 1200, 580, 140))
    owner.views[id] = strip
    strip.host = owner
    page.flippedDoc.addSubview(strip)
    defer { strip.removeFromSuperview() }
    strip.updateExtent(strip.frame.size)
    window.contentView?.layoutSubtreeIfNeeded()
    page.contentView.scrollToPosition(CGPoint(x: 0, y: 1108.21875))
    page.reflectScrolledClipView(page.contentView)
    owner.flushMacScrollReports()
    let initial = owner.scrollReports.postedCount
    let next = CGSize(width: 930, height: 192)
    updateAppScrollExtent(strip, next) {
      precondition(strip.contentView.scrollRange.height == 0, "temporary vertical travel")
      strip.frame.size = next
      // Pixel alignment can notify even when the legal position stays at zero.
      NotificationCenter.default.post(
        name: NSView.boundsDidChangeNotification, object: strip.contentView)
    }
    window.contentView?.layoutSubtreeIfNeeded()
    owner.flushMacScrollReports()
    precondition(strip.contentView.scrollPosition == .zero)
    // Only node 5 needs a viewport report from the host.
    precondition(
      owner.scrollReports.postedCount == initial + (id == 5 ? 1 : 0),
      "unexpected viewport report count for strip \(id)")
    precondition(owner.ends.isEmpty)
  }
}

// Neither a whole-frame nor a whole-document update can go first here.
// One axis would temporarily allow just 20 or 30 points of travel.
MainActor.assumeIsolated {
  let wide = CGSize(width: 580, height: 200)
  let tall = CGSize(width: 480, height: 340)
  let original = CGSize(width: 868, height: 360)
  let wrapped = CGSize(width: 610, height: 616)
  let page = SceneScrollView(nodeId: 33, frame: CGRect(origin: .zero, size: wide))
  page.updateExtent(original)
  let reader = CGPoint(x: 91, y: 91)
  page.contentView.scrollToPosition(reader)
  for (pane, document) in [(tall, wrapped), (wide, original)] {
    updateAppScrollExtent(page, document) { page.frame.size = pane }
    page.layoutSubtreeIfNeeded()
    precondition(page.contentView.scrollPosition == reader, "lost reader during reflow")
    precondition(page.mainAxis().maximum == document.height - pane.height)
  }
}

// A change to the clip's clearance can coincide with new cards or rows.
MainActor.assumeIsolated {
  let frame = NSMakeRect(0, 0, 320, 200)
  let window = NSWindow(contentRect: frame, styleMask: [.titled], backing: .buffered, defer: false)
  let pane = NSView(frame: frame)
  window.contentView = pane
  let band = NSEdgeInsets(top: 0, left: 0, bottom: 32, right: 84)
  let size = CGSize(width: 920, height: 800)
  for layoutFirst in [false, true] {
    for (cards, right): (CGFloat, CGFloat) in [(0, 0), (80, 0), (80, 84)] {
      // A fixed minimum can gain credit while the other axis gains padding.
      for (rows, bottom): (CGFloat, CGFloat) in [(0, 0), (60, 0), (60, 32)] {
        pane.additionalSafeAreaInsets = NSEdgeInsets()
        let page = SceneScrollView(nodeId: 33, frame: frame)
        pane.addSubview(page)
        defer { page.removeFromSuperview() }
        page.updateExtent(size)
        let padding = NSEdgeInsets(top: 0, left: 0, bottom: bottom, right: right)
        page.setNavigationInsets(
          primary: true, creditLimit: NSEdgeInsets(), padding: padding, readsInset: true)
        pane.layoutSubtreeIfNeeded()
        let clip = page.contentView
        clip.scrollToPosition(CGPoint(x: 600, y: 600))
        pane.additionalSafeAreaInsets = band
        if layoutFirst { pane.layoutSubtreeIfNeeded() }
        let before = layoutFirst ? CGPoint(x: 684, y: 632) : CGPoint(x: 600, y: 600)
        precondition(clip.scrollPosition == before)
        let document = CGSize(
          width: size.width + cards + band.right - right,
          height: size.height + rows + band.bottom - bottom
        )
        page.updateExtent(document)
        pane.layoutSubtreeIfNeeded()
        precondition(
          clip.scrollPosition == before,
          "pending padding moved the clip from \(before) to \(clip.scrollPosition)")
        page.setNavigationInsets(primary: true, creditLimit: band, padding: band, readsInset: true)
        pane.layoutSubtreeIfNeeded()
        precondition(
          clip.scrollRange.size
            == CGSize(
              width: 684 + cards - right, height: 632 + rows - bottom))
        let x = right > 0 ? 600 + cards : (cards == 0 ? 684 : before.x)
        let y = bottom > 0 ? 600 + rows : (rows == 0 ? 632 : before.y)
        let expected = CGPoint(x: x, y: y)
        precondition(
          clip.scrollPosition == expected,
          "gallery: layout \(layoutFirst), cards \(cards), rows \(rows), padding \(padding), moved \(before) to \(clip.scrollPosition), expected \(expected)"
        )
        precondition(NSEdgeInsetsEqual(page.scrollerInsets, band))
        precondition(NSEdgeInsetsEqual(clip.contentInsets, NSEdgeInsets()))
        let writes = page.insetWrites
        page.setNavigationInsets(primary: true, creditLimit: band, padding: band, readsInset: true)
        precondition(page.insetWrites == writes && clip.scrollPosition == expected)
      }
    }
  }
}

// Cards and rows can replace the space vacated by a sidebar and a header
// without changing the document size. Compare the same item in both views.
MainActor.assumeIsolated {
  let frame = NSMakeRect(0, 0, 320, 200)
  let window = NSWindow(contentRect: frame, styleMask: [.titled], backing: .buffered, defer: false)
  let pane = NSView(frame: frame)
  window.contentView = pane
  let size = CGSize(width: 920, height: 800)
  let zero = NSEdgeInsets()
  for (left, top): (CGFloat, CGFloat) in [(84, 0), (0, 32), (84, 32)] {
    let band = NSEdgeInsets(top: top, left: left, bottom: 0, right: 0)
    pane.additionalSafeAreaInsets = band
    let native = NSScrollView(frame: frame)
    native.documentView = FlippedDocumentView(frame: CGRect(origin: .zero, size: size))
    native.automaticallyAdjustsContentInsets = true
    let page = SceneScrollView(nodeId: 34, frame: frame)
    pane.addSubview(native)
    pane.addSubview(page)
    defer {
      page.removeFromSuperview()
      native.removeFromSuperview()
    }
    let filled = CGSize(width: size.width + left, height: size.height + top)
    page.updateExtent(filled)
    page.setNavigationInsets(primary: true, creditLimit: band, padding: band, readsInset: true)
    pane.layoutSubtreeIfNeeded()
    let end = CGPoint(x: 600 + left, y: 600 + top)
    for clip in [native.contentView, page.contentView] {
      clip.scrollToPosition(end)
      precondition(clip.scrollPosition == end)
    }
    pane.additionalSafeAreaInsets = zero
    pane.layoutSubtreeIfNeeded()
    native.documentView!.frame.size = filled
    page.updateExtent(filled)
    page.setNavigationInsets(primary: true, creditLimit: zero, padding: zero, readsInset: true)
    pane.layoutSubtreeIfNeeded()
    let expected = native.contentView.scrollPosition
    precondition(expected == CGPoint(x: 600, y: 600))
    let clip = page.contentView
    precondition(clip.scrollRange == native.contentView.scrollRange)
    precondition(
      clip.scrollPosition == expected,
      "gallery: released \(band) at fixed size, expected \(expected), got \(clip.scrollPosition)")
  }
}

// A 32-point header can collapse as one, two or three 16-point rows arrive.
// Only the follow policy can ask to move from the old last row to a new one.
MainActor.assumeIsolated {
  let frame = NSMakeRect(0, 0, 320, 200)
  let window = NSWindow(contentRect: frame, styleMask: [.titled], backing: .buffered, defer: false)
  let pane = NSView(frame: frame)
  window.contentView = pane
  let center = NotificationCenter.default
  enum Change: CaseIterable { case idle, live, appendAgain, moveAway }
  for change in Change.allCases {
    for slack in [0.0, 4] {
      for rows in 1...3 {
        for distance in (change == .moveAway ? [0.0] : [0.0, 2, 4]) {
          let host = SessionView()
          let list = SceneScrollView(nodeId: 8, frame: frame)
          host.views[8] = list
          host.snapshot?.childIds[8] = [111]
          list.host = host
          host.endSlack = slack
          pane.addSubview(list)
          defer { list.removeFromSuperview() }
          func show(_ count: Int, top: CGFloat) {
            let edges = NSEdgeInsets(top: top, left: 0, bottom: 0, right: 0)
            pane.additionalSafeAreaInsets = edges
            pane.layoutSubtreeIfNeeded()
            host.rowCount = count
            host.snapshot?.frames[111] = NSMakeRect(0, top, 320, 16)
            list.updateExtent(CGSize(width: 320, height: CGFloat(count * 16) + top))
            list.setNavigationInsets(
              primary: true, creditLimit: edges, padding: edges, readsInset: true)
            pane.layoutSubtreeIfNeeded()
          }
          show(50, top: 32)
          let start = 632 - distance
          list.contentView.scrollToPosition(CGPoint(x: 0, y: start))
          if change != .idle {
            center.post(name: NSScrollView.willStartLiveScrollNotification, object: list)
          }
          // Core sends a measured end only for a reader pinned before the edit.
          if distance < slack { host.publish(8, kind: 0) }
          show(50 + rows, top: 0)
          var end = Double(600 + rows * 16)
          precondition(list.mainAxis().maximum == end)
          if change != .idle {
            precondition(list.mainAxis().offset == min(start, end))
            if change == .appendAgain {
              show(51 + rows, top: 0)
              end += 16
              precondition(list.mainAxis().offset == min(start, end - 16))
            }
            if change == .moveAway {
              list.contentView.scrollToPosition(CGPoint(x: 0, y: 440))
            }
            center.post(name: NSScrollView.didEndLiveScrollNotification, object: list)
          }
          let expected = change == .moveAway ? 440 : (distance < slack ? end : 600 - distance)
          precondition(
            list.mainAxis().offset == expected,
            "After \(change) with \(rows) new rows, slack \(slack), distance \(distance), expected \(expected), got \(list.mainAxis().offset)"
          )
        }
      }
    }
  }
}

// A sheet can gain a bottom inset in the same turn that adds rows.
MainActor.assumeIsolated {
  let frame = NSMakeRect(0, 0, 320, 200)
  let sheet = NSWindow(contentRect: frame, styleMask: [.titled], backing: .buffered, defer: false)
  let pane = NSView(frame: frame)
  sheet.contentView = pane
  let bottom = NSEdgeInsets(top: 0, left: 0, bottom: 32, right: 0)
  for height in [200, 340] {
    for layOutFirst in [false, true] {
      for slack in [0.0, 4] {
        for rows in [0, 6, 18] {
          for distance in (rows > 10 ? [0.0, 2, 4, 20] : [0]) {
            sheet.setContentSize(frame.size)
            let host = SessionView()
            let list = SceneScrollView(nodeId: 8, frame: frame)
            host.views[8] = list
            list.host = host
            host.endSlack = slack
            host.rowCount = rows
            pane.additionalSafeAreaInsets = NSEdgeInsets()
            pane.addSubview(list)
            defer { list.removeFromSuperview() }
            list.updateExtent(CGSize(width: 320, height: rows * 20))
            list.setNavigationInsets(primary: true, creditLimit: NSEdgeInsets(), readsInset: true)
            pane.layoutSubtreeIfNeeded()
            let offset = list.mainAxis().maximum - distance
            list.contentView.scrollToPosition(CGPoint(x: 0, y: offset))
            let size = CGSize(width: 320, height: height)
            sheet.setContentSize(size)
            pane.additionalSafeAreaInsets = bottom
            // A separate layout keeps the old last row above the inset.
            let pinned = rows > 10 && (distance == 0 || distance < slack)
            let beforeAppend = layOutFirst && pinned ? 192.0 : offset
            if layOutFirst { pane.layoutSubtreeIfNeeded() }
            precondition(list.mainAxis().offset == beforeAppend)
            host.rowCount = rows + 16
            // Model an end request with the fixture’s four-point tolerance.
            if distance < slack { host.publish(8, kind: 0) }
            let document = CGSize(width: 320, height: host.rowCount * 20 + 32)
            updateAppScrollExtent(list, document) { list.frame.size = size }
            list.setNavigationInsets(
              primary: true, creditLimit: bottom, padding: bottom, readsInset: true)
            pane.layoutSubtreeIfNeeded()
            let end = Double(host.rowCount * 20 + 32 - height)
            precondition(list.mainAxis().maximum == end)
            let expected = distance < slack ? end : beforeAppend
            precondition(
              list.mainAxis().offset == expected,
              "At height \(height) after appending at \(beforeAppend) with tolerance \(slack), expected \(expected), got \(list.mainAxis().offset)"
            )
          }
        }
      }
    }
  }
}

// Bottom clearance can move the last legal origin through document padding
// alone. AppKit owns the clip during the gesture, including its temporary clamp.
MainActor.assumeIsolated {
  let frame = NSMakeRect(0, 0, 450, 320)
  let sheet = NSWindow(contentRect: frame, styleMask: [.titled], backing: .buffered, defer: false)
  let pane = NSView(frame: frame)
  sheet.contentView = pane
  let center = NotificationCenter.default
  enum Change: CaseIterable { case stationary, moved, edited }
  for start: CGFloat in [900, 912, 914, 916] {
    for change in Change.allCases {
      let host = SessionView()
      let list = SceneScrollView(nodeId: 8, frame: frame)
      host.views[8] = list
      list.host = host
      host.rowCount = 60
      host.endSlack = 4
      pane.addSubview(list)
      defer { list.removeFromSuperview() }
      func apply(_ bottom: CGFloat) {
        let edges = NSEdgeInsets(top: 0, left: 0, bottom: bottom, right: 0)
        pane.additionalSafeAreaInsets = edges
        list.updateExtent(CGSize(width: 450, height: 1200 + bottom))
        list.setNavigationInsets(
          primary: true, creditLimit: edges, padding: edges, readsInset: true)
        pane.layoutSubtreeIfNeeded()
        precondition(list.contentView.contentInsets.bottom == 0)
        precondition(list.mainAxis().maximum == 880 + bottom)
      }
      apply(36)
      list.contentView.scrollToPosition(CGPoint(x: 0, y: start))
      center.post(name: NSScrollView.willStartLiveScrollNotification, object: list)
      apply(0)
      precondition(list.mainAxis().offset == 880)
      let expected: CGFloat
      switch change {
      case .stationary: expected = start
      case .moved:
        list.contentView.scrollToPosition(CGPoint(x: 0, y: 840))
        expected = 840
      case .edited:
        host.anchorShift = -20
        expected = start - 20
      }
      apply(36)
      precondition(list.mainAxis().offset == (change == .moved ? 840 : 880))
      center.post(name: NSScrollView.didEndLiveScrollNotification, object: list)
      precondition(
        list.mainAxis().offset == expected,
        "padding round trip settled at \(list.mainAxis().offset) instead of \(expected)")
    }
  }
}

// A relative scroll starts at the live clip, including a previous command.
// Only the part of a safe edge left to AppKit extends the native range.
MainActor.assumeIsolated {
  let rect = NSMakeRect(0, 0, 400, 300)
  let window = NSWindow(contentRect: rect, styleMask: [.titled], backing: .buffered, defer: false)
  let pane = NSView(frame: rect)
  window.contentView = pane
  let scroll = SceneScrollView(nodeId: 7, frame: rect)
  pane.addSubview(scroll)
  scroll.updateExtent(CGSize(width: 900, height: 700))
  let host = SessionView()
  host.window = window
  host.views[7] = scroll
  host.snapshot?.frames[7] = rect
  let clip = scroll.contentView
  var commands = MacReveal()
  @MainActor func move(_ x: Float, _ y: Float, id: UInt32 = 7) {
    commands.apply(host, id, 54)
    commands.apply(host, x.bitPattern, 55)
    commands.apply(host, y.bitPattern, 56)
  }
  let safe = NSEdgeInsets(top: 40, left: 20, bottom: 30, right: 10)
  pane.additionalSafeAreaInsets = safe
  for paid in [false, true] {
    let credit = paid ? NSEdgeInsets(top: 12, left: 4, bottom: 8, right: 6) : NSEdgeInsets()
    scroll.setNavigationInsets(
      primary: true, creditLimit: credit, padding: credit, readsInset: paid)
    pane.layoutSubtreeIfNeeded()
    precondition(scroll.automaticallyAdjustsContentInsets == !paid)
    let rest = CGPoint(x: credit.left - safe.left, y: credit.top - safe.top)
    let end = CGPoint(x: 500 + safe.right - credit.right, y: 400 + safe.bottom - credit.bottom)
    clip.scroll(to: CGPoint(x: 90, y: 70))
    move(18, -24)
    move(-8, 36)
    precondition(clip.bounds.origin == CGPoint(x: 100, y: 82), "lost relative movement")
    move(3000, 3000)
    precondition(clip.bounds.origin == end, "trailing clearance counted twice")
    move(-3000, -3000)
    precondition(clip.bounds.origin == rest, "leading clearance lost")
    move(100, .nan)
    move(.infinity, 100)
    move(30, 40, id: 8)
    commands.apply(host, 7, 54)
    commands.apply(host, Float(40).bitPattern, 56)
    scroll.isHidden = true
    move(40, 40)
    scroll.isHidden = false
    precondition(clip.bounds.origin == rest, "an invalid command moved the document")
    precondition(NSEdgeInsetsEqual(scroll.scrollerInsets, credit))
  }
}

// The track endpoints are independent of the document's resting position.
MainActor.assumeIsolated {
  let rect = NSMakeRect(0, 0, 400, 300)
  let sheet = NSWindow(contentRect: rect, styleMask: [.titled], backing: .buffered, defer: false)
  let pane = NSView(frame: rect)
  sheet.contentView = pane
  let list = SceneScrollView(nodeId: 1, frame: pane.bounds)
  pane.addSubview(list)
  list.updateExtent(CGSize(width: 1200, height: 1200))
  let zero = NSEdgeInsets()
  let safe = NSEdgeInsets(top: 50, left: 20, bottom: 12, right: 14)
  let paid = NSEdgeInsets(top: 14, left: 6, bottom: 4, right: 2)
  let extra = NSEdgeInsets(top: -3, left: 2, bottom: 8, right: 5)
  let track = NSEdgeInsets(top: 5, left: 7, bottom: 9, right: 11)
  pane.additionalSafeAreaInsets = safe
  list.setNavigationInsets(primary: true, creditLimit: paid, padding: paid)
  pane.layoutSubtreeIfNeeded()
  let position = NSPoint(x: 194, y: 163)
  list.contentView.scrollToPosition(position)
  func verify(_ inset: NSEdgeInsets, _ delta: NSEdgeInsets) {
    pane.layoutSubtreeIfNeeded()
    precondition(NSEdgeInsetsEqual(list.contentView.contentInsets, inset))
    precondition(NSEdgeInsetsEqual(list.scrollerInsets, delta))
    precondition(list.contentView.scrollPosition == position)
    let visible = list.visibleDocumentTop - list.contentView.bounds.minY
    precondition(visible == safe.top, "heading at \(visible), toolbar ends at \(safe.top)")
    let credit = list.documentCredit
    precondition(
      credit.left == paid.left && credit.right == paid.right && credit.bottom == paid.bottom)
    precondition(list.verticalScroller!.frame.minY == inset.top + delta.top)
    precondition(list.horizontalScroller!.frame.minX == inset.left + delta.left)
  }
  let inset = NSEdgeInsets(top: 33, left: 16, bottom: 16, right: 17)
  var policy = MacScrollPolicy(
    manual: false, automaticIndicators: true, content: extra, track: track)
  list.setScrollPolicy(policy)
  verify(inset, NSEdgeInsets(top: 22, left: 11, bottom: 5, right: 8))
  policy.automaticIndicators = false
  list.setScrollPolicy(policy)
  verify(inset, NSEdgeInsets(top: -28, left: -9, bottom: -7, right: -6))
  // The clip clamps signed insets at zero. Restore only what was actually lost.
  policy.content = NSEdgeInsets(top: -90, left: -7, bottom: -8, right: -10)
  list.setScrollPolicy(policy)
  pane.layoutSubtreeIfNeeded()
  let clip = list.contentView
  precondition(
    NSEdgeInsetsEqual(clip.contentInsets, NSEdgeInsets(top: 0, left: 7, bottom: 0, right: 2)))
  let protected = NSEdgeInsets(top: 50, left: 13, bottom: 12, right: 12)
  precondition(NSEdgeInsetsEqual(list.documentCredit, protected))
  precondition(clip.scrollPosition == position)
  precondition(clip.scrollRange.width == 1200 - clip.bounds.width + 9)
  precondition(clip.scrollRange.height == 1200 - clip.bounds.height)

  // A nested reveal crosses two native clips. Compare the final row in
  // the outer clip with the pane's safe rectangle on all four edges.
  let nested = SceneScrollView(nodeId: 2, frame: NSMakeRect(520, 510, 180, 110))
  list.flippedDoc.addSubview(nested)
  nested.updateExtent(CGSize(width: 640, height: 590))
  nested.setScrollPolicy(policy)
  pane.layoutSubtreeIfNeeded()
  precondition(NSEdgeInsetsEqual(nested.documentCredit, zero))
  let host = SessionView()
  host.window = sheet
  host.views[1] = list
  host.views[2] = nested
  let target = NSMakeRect(370, 310, 45, 36)
  host.snapshot?.frames = [1: list.frame, 2: nested.frame, 3: target]
  host.snapshot?.parents = [3: 2, 2: 1]
  var commands = MacReveal()
  for alignment: UInt32 in [0, 10] {
    commands.apply(host, 3, alignment)
    let row = nested.flippedDoc.convert(target, to: clip)
    let visible = pane.convert(pane.safeAreaRect, to: clip)
    if alignment == 0 {
      precondition(row.origin == visible.origin, "row starts at \(row), safe area \(visible)")
    } else {
      precondition(
        row.maxX == visible.maxX && row.maxY == visible.maxY,
        "row ends at \(row), safe area \(visible)")
    }
  }
  nested.removeFromSuperview()
  clip.scrollToPosition(position)
  policy.content = extra
  list.setScrollPolicy(policy)
  pane.layoutSubtreeIfNeeded()
  let writes = list.insetWrites
  list.setScrollPolicy(policy)
  list.layout()
  precondition(list.insetWrites == writes)
  list.setScrollPolicy(nil)
  verify(NSEdgeInsets(top: 36, left: 14, bottom: 8, right: 12), paid)
  list.setNavigationInsets(primary: true, creditLimit: zero)
  precondition(list.automaticallyAdjustsContentInsets)
  policy.content = zero
  for manual in [false, true] {
    policy.manual = manual
    list.setScrollPolicy(policy)
    for depth: CGFloat in [64, 30, 50] {
      var next = safe
      next.top = depth
      pane.additionalSafeAreaInsets = next
      pane.layoutSubtreeIfNeeded()
      precondition(list.automaticallyAdjustsContentInsets == !manual)
      precondition(NSEdgeInsetsEqual(list.contentView.contentInsets, next))
      precondition(list.verticalScroller!.frame.minY == track.top)
    }
  }
  policy.content = extra
  list.setScrollPolicy(policy)
  list.setScrollPolicy(nil)
  pane.layoutSubtreeIfNeeded()
  precondition(list.automaticallyAdjustsContentInsets)
  precondition(NSEdgeInsetsEqual(list.contentView.contentInsets, safe))
  list.setNavigationInsets(primary: false, creditLimit: zero)
  policy.content = extra
  list.setScrollPolicy(policy)
  pane.layoutSubtreeIfNeeded()
  precondition(
    NSEdgeInsetsEqual(
      list.contentView.contentInsets,
      NSEdgeInsets(top: 0, left: 2, bottom: 8, right: 5)))
  precondition(NSEdgeInsetsEqual(list.documentCredit, zero), "secondary port used the outer band")
  list.resetForRecycle(oldId: 1, newId: 2, host: nil)
  precondition(NSEdgeInsetsEqual(list.contentView.contentInsets, zero))
  precondition(NSEdgeInsetsEqual(list.scrollerInsets, zero))
  let row = NSView()
  list.flippedDoc.addSubview(row)
  // The pointer refresh holds hover while the row's own list is live.
  precondition(row.enclosingScrollView === list && !list.isLiveScrolling)
}

// The policy, document extent and navigation padding arrive in that order.
// Trading the same clearance between the clip and the document leaves
// every card in place.
MainActor.assumeIsolated {
  let rect = NSMakeRect(0, 0, 400, 300)
  let window = NSWindow(contentRect: rect, styleMask: [.titled], backing: .buffered, defer: false)
  let pane = NSView(frame: rect)
  window.contentView = pane
  let zero = NSEdgeInsets()
  pane.additionalSafeAreaInsets = NSEdgeInsets(top: 50, left: 20, bottom: 0, right: 0)
  for leading: CGFloat in [0, 42, 84] {
    let space = NSEdgeInsets(top: leading, left: leading, bottom: 84 - leading, right: 84 - leading)
    let policy = MacScrollPolicy(
      manual: false, automaticIndicators: true, content: space, track: zero)
    for start: CGFloat in [21, 40, 0] {
      let strip = SceneScrollView(nodeId: 33, frame: rect)
      pane.addSubview(strip)
      defer { strip.removeFromSuperview() }
      let clip = strip.contentView
      @MainActor func place(_ padded: Bool, append: CGFloat = 0, early: Bool = false) {
        strip.setScrollPolicy(padded ? nil : policy, placing: true)
        if early { strip.layout() }
        let size =
          padded
          ? CGSize(width: 420 + append, height: 290 + append) : CGSize(width: 336, height: 206)
        updateAppScrollExtent(strip, size, paneSize: rect.size)
        strip.setNavigationInsets(primary: true, creditLimit: zero, padding: padded ? space : zero)
        pane.layoutSubtreeIfNeeded()
        precondition(clip.scrollRange.size == CGSize(width: 40 + append, height: 40 + append))
      }
      place(false)
      let expected = CGPoint(x: start, y: start)
      clip.scrollToPosition(expected)
      strip.reflectScrolledClipView(clip)
      for (padded, early) in [(true, false), (false, false), (true, true), (false, true)] {
        place(padded, early: early)
        precondition(
          clip.scrollPosition == expected,
          "trading inset and padding moved \(expected) to \(clip.scrollPosition), leading \(leading)"
        )
      }
      if leading == 0 && start == 21 {
        // Twelve points of the trailing inset move ahead of the reader.
        let split = NSEdgeInsets(top: 12, left: 12, bottom: 72, right: 72)
        strip.setScrollPolicy(nil, placing: true)
        strip.updateExtent(CGSize(width: 420, height: 290))
        strip.setNavigationInsets(primary: true, creditLimit: zero, padding: split)
        pane.layoutSubtreeIfNeeded()
        precondition(clip.scrollPosition == CGPoint(x: 33, y: 33), "leading padding was lost")
        place(false)
        precondition(clip.scrollPosition == expected)
      }
      place(true, append: 73)
      precondition(clip.scrollPosition == expected, "padding made an append follow the new end")
    }
  }
  // Only one axis trades space. The other loses a leading margin.
  for across in [true, false] {
    let inset = NSEdgeInsets(
      top: across ? 12 : 0, left: across ? 0 : 12,
      bottom: across ? 0 : 84, right: across ? 84 : 0)
    let policy = MacScrollPolicy(
      manual: false, automaticIndicators: true, content: inset, track: zero)
    let strip = SceneScrollView(nodeId: 33, frame: rect)
    pane.addSubview(strip)
    defer { strip.removeFromSuperview() }
    strip.setScrollPolicy(policy, placing: true)
    strip.updateExtent(CGSize(width: across ? 336 : 500, height: across ? 500 : 206))
    strip.setNavigationInsets(primary: true, creditLimit: zero)
    pane.layoutSubtreeIfNeeded()
    let position = CGPoint(x: 21, y: 21)
    strip.contentView.scrollToPosition(position)
    strip.setScrollPolicy(nil, placing: true)
    strip.layout()
    precondition(strip.contentView.scrollPosition == position, "temporary range clamped the reader")
    strip.updateExtent(CGSize(width: across ? 420 : 500, height: across ? 500 : 290))
    let padding = NSEdgeInsets(top: 0, left: 0, bottom: inset.bottom, right: inset.right)
    strip.setNavigationInsets(primary: true, creditLimit: zero, padding: padding)
    pane.layoutSubtreeIfNeeded()
    precondition(strip.contentView.scrollPosition == position, "the other axis moved")
    strip.setScrollPolicy(policy, placing: true)
    strip.setNavigationInsets(primary: true, creditLimit: zero, padding: padding)
    pane.layoutSubtreeIfNeeded()
    precondition(strip.contentView.contentInsets.bottom == inset.bottom)
    precondition(strip.contentView.contentInsets.right == inset.right)
    precondition(
      strip.contentView.scrollPosition == position, "a policy-only change moved the reader")
  }
}

@MainActor private func knobEvent(
  _ type: NSEvent.EventType, in window: NSWindow, at location: CGPoint = .zero
) {
  let event = NSEvent.mouseEvent(
    with: type, location: location, modifierFlags: [], timestamp: 0,
    windowNumber: window.windowNumber, context: nil, eventNumber: 1, clickCount: 1, pressure: 0)!
  NSApp.postEvent(event, atStart: true)
  _ = NSApp.nextEvent(
    matching: .init(rawValue: 1 << type.rawValue), until: .distantPast,
    inMode: .default, dequeue: true)
  precondition(NSApp.currentEvent?.type == type)
}

private final class HeldScroller: NSScroller {
  override var hitPart: NSScroller.Part { .knob }
}

// Both axes travel only because the pane supplies safe insets.
MainActor.assumeIsolated {
  let frame = NSMakeRect(0, 0, 240, 40)
  let window = NSWindow(contentRect: frame, styleMask: [.titled], backing: .buffered, defer: false)
  let pane = NSView(frame: frame)
  window.contentView = pane
  let band = NSEdgeInsets(top: 10, left: 16, bottom: 10, right: 84)
  let center = NotificationCenter.default
  enum Drag: CaseIterable { case horizontal, vertical, insetChange, growing, away }
  for drag in Drag.allCases {
    let horizontal = drag != .vertical
    let grows = drag == .growing || drag == .away
    let changing = drag == .insetChange || grows
    let starts = changing ? [CGPoint(x: 28, y: 0)] : [CGPoint(x: 28, y: 6), CGPoint(x: 79, y: 19)]
    for start in starts {
      for jump in [false, true] {
        pane.additionalSafeAreaInsets =
          changing ? NSEdgeInsets(top: 0, left: 16, bottom: 0, right: 84) : band
        let host = SessionView()
        let page = SceneScrollView(nodeId: 33, frame: pane.bounds)
        host.views[33] = page
        page.host = host
        pane.addSubview(page)
        defer { page.removeFromSuperview() }
        page.updateExtent(CGSize(width: 220, height: 40))
        page.setNavigationInsets(primary: true, creditLimit: NSEdgeInsets(), readsInset: true)
        pane.layoutSubtreeIfNeeded()
        let clip = page.contentView
        precondition(clip.scrollRange.size == CGSize(width: 80, height: changing ? 0 : 20))
        if !changing { page.reportAxis = horizontal ? 1 : 2 }
        precondition(page.mainAxis().across == horizontal)
        let shown = horizontal ? CGPoint(x: 80, y: start.y) : CGPoint(x: start.x, y: 20)
        // A held scroller identifies the drag even when the other coordinate
        // moves farther in the same bounds change.
        if !changing && jump {
          if horizontal {
            page.horizontalScroller = HeldScroller(frame: NSMakeRect(0, 0, 240, 12))
          } else {
            page.verticalScroller = HeldScroller(frame: NSMakeRect(0, 0, 12, 40))
          }
          clip.scrollToPosition(horizontal ? CGPoint(x: 78, y: 0) : .zero)
        } else {
          clip.scrollToPosition(start)
        }
        host.flushMacScrollReports()
        host.ends.removeAll()
        knobEvent(.leftMouseDown, in: window)
        center.post(name: NSScrollView.willStartLiveScrollNotification, object: page)
        knobEvent(.leftMouseDragged, in: window)
        clip.scrollToPosition(shown)
        precondition(clip.scrollPosition == shown)
        var expected = shown
        if changing {
          var newBand = band
          if grows { newBand.right += 14 }
          pane.additionalSafeAreaInsets = newBand
          pane.layoutSubtreeIfNeeded()
          precondition(clip.scrollPosition == shown && clip.scrollRange.height == 20)
          if grows {
            precondition(clip.scrollRange.width == 94)
            expected.x = 94
          }
          if drag == .away {
            expected.x = 45
            clip.scrollToPosition(expected)
          }
        } else {
          page.reportAxis = horizontal ? 2 : 1
        }
        precondition(page.mainAxis().across != horizontal)
        // Moving across the held track or moving after the scroller
        // releases its knob cannot turn a bounds jump into a new drag.
        let release =
          changing ? CGPoint(x: 8, y: 8) : horizontal ? CGPoint(x: 0, y: 8) : CGPoint(x: 8, y: 0)
        knobEvent(.leftMouseUp, in: window, at: release)
        if jump {
          clip.scrollToPosition(.zero)
          precondition(clip.scrollPosition == expected, "mouse-up exposed the wrong position")
        }
        center.post(name: NSScrollView.didEndLiveScrollNotification, object: page)
        precondition(
          clip.scrollPosition == expected,
          "after \(drag) expected \(expected), got \(clip.scrollPosition)")
        precondition(
          host.ends == [Double(horizontal ? expected.y : expected.x)],
          "wrong final listener offset: \(host.ends)")
      }
    }
  }
}

// Queue the drag and release together. AppKit can move the clip for the first
// time during mouse-up, while the scroller still reports its knob.
MainActor.assumeIsolated {
  let frame = NSMakeRect(0, 0, 400, 300)
  let window = NSWindow(contentRect: frame, styleMask: [.titled], backing: .buffered, defer: false)
  let pane = NSView(frame: frame)
  window.contentView = pane
  pane.additionalSafeAreaInsets = NSEdgeInsets(top: 40, left: 42, bottom: 48, right: 56)
  let size = CGSize(width: 396, height: 290)
  @MainActor func track(_ page: NSScrollView, horizontal: Bool, distance: CGFloat) -> CGPoint {
    pane.addSubview(page)
    defer { page.removeFromSuperview() }
    if let scene = page as? SceneScrollView {
      scene.updateExtent(size)
      scene.setNavigationInsets(primary: true, creditLimit: NSEdgeInsets(), readsInset: true)
      scene.reportAxis = horizontal ? 1 : 2
    } else {
      page.hasHorizontalScroller = true
      page.hasVerticalScroller = true
      page.autohidesScrollers = true
      page.scrollerStyle = .overlay
      page.documentView = FlippedDocumentView(frame: CGRect(origin: .zero, size: size))
      page.automaticallyAdjustsContentInsets = true
    }
    pane.layoutSubtreeIfNeeded()
    let clip = page.contentView
    let start = CGPoint(x: 40, y: 32)
    clip.scrollToPosition(start)
    page.reflectScrolledClipView(clip)
    if let host = (page as? SceneScrollView)?.host {
      host.flushMacScrollReports()
      host.ends.removeAll()
    }
    let bar = (horizontal ? page.horizontalScroller : page.verticalScroller)!
    let knob = bar.rect(for: .knob)
    let point = bar.convert(CGPoint(x: knob.midX, y: knob.midY), to: nil)
    precondition(bar.testPart(point) == .knob)
    let end = CGPoint(
      x: point.x + (horizontal ? distance : 0), y: point.y - (horizontal ? 0 : distance))
    let time = ProcessInfo.processInfo.systemUptime
    for (type, location, offset) in [
      (NSEvent.EventType.leftMouseUp, end, 0.002), (.leftMouseDragged, end, 0.001),
      (.leftMouseDown, point, 0.0),
    ] {
      let event = NSEvent.mouseEvent(
        with: type, location: location, modifierFlags: [], timestamp: time + offset,
        windowNumber: window.windowNumber, context: nil, eventNumber: 1, clickCount: 1, pressure: 0)!
      NSApp.postEvent(event, atStart: true)
    }
    let down = NSApp.nextEvent(
      matching: .leftMouseDown, until: .distantPast, inMode: .default, dequeue: true)!
    bar.mouseDown(with: down)
    return clip.scrollPosition
  }
  for horizontal in [true, false] {
    for distance: CGFloat in [14, -12, 400, -400] {
      let native = track(NSScrollView(frame: frame), horizontal: horizontal, distance: distance)
      let host = SessionView()
      let page = SceneScrollView(nodeId: 35, frame: frame)
      host.views[35] = page
      page.host = host
      let actual = track(page, horizontal: horizontal, distance: distance)
      let offset = horizontal ? native.x : native.y
      precondition(distance > 0 ? offset > (horizontal ? 40 : 32) : offset < (horizontal ? 40 : 32))
      precondition(actual == native, "scrollbar released at \(actual), expected \(native)")
      precondition(!page.isLiveScrolling && host.ends == [Double(offset)])
    }
  }
}

// The wheel double records delivery. Move the clip just as AppKit would during each event.
MainActor.assumeIsolated {
  let owner = SessionView()
  let list = SceneScrollView(nodeId: 9, frame: NSMakeRect(0, 0, 240, 120))
  list.updateExtent(CGSize(width: 240, height: 1200))
  list.host = owner
  owner.views[9] = list
  let wheel = NSEvent(
    cgEvent: CGEvent(
      scrollWheelEvent2Source: nil, units: .line, wheelCount: 1, wheel1: -1,
      wheel2: 0, wheel3: 0)!)!
  let reports = owner.scrollReports
  for i in 1...8 {
    list.scrollWheel(with: wheel)
    precondition(list.isLiveScrolling, "discrete wheel bypassed live scrolling")
    list.contentView.scrollToPosition(CGPoint(x: 0, y: 10 * i))
    owner.flushMacScrollReports()
  }
  precondition(reports.quietHitCount == 8 && reports.postedCount == 0 && owner.ends.isEmpty)
  precondition(owner.scrollActivity == [true], "one wheel burst must suspend relief once")
  let deadline = Date(timeIntervalSinceNow: 5)
  while list.isLiveScrolling && Date() < deadline {
    RunLoop.main.run(mode: .default, before: deadline)
  }
  precondition(!list.isLiveScrolling && owner.ends == [80] && reports.postedCount == 1)
  precondition(owner.scrollActivity == [true, false])
  list.scrollWheel(with: wheel)
  list.contentView.scrollToPosition(CGPoint(x: 0, y: 90))
  NotificationCenter.default.post(name: NSScrollView.willStartLiveScrollNotification, object: list)
  list.contentView.scrollToPosition(CGPoint(x: 0, y: 100))
  NotificationCenter.default.post(name: NSScrollView.didEndLiveScrollNotification, object: list)
  precondition(!list.isLiveScrolling && owner.ends == [80, 100])
  list.scrollWheel(with: wheel)
  list.resetForRecycle(oldId: 9, newId: 10, host: owner)
  precondition(!list.isLiveScrolling)
  precondition(owner.scrollActivity == [true, false, true, false, true, false])
}
