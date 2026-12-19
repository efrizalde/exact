import AppKit
import QuartzCore

@MainActor func updateAppScrollExtent(
  _ view: NSView, _ extent: @autoclosure () -> CGSize, revision: Revision? = nil,
  paneSize: CGSize? = nil, extentDirty: Bool? = nil, place: () -> Void = {}
) {
  guard let scroll = view as? SceneScrollView else {
    place()
    return
  }
  let reuse =
    scroll.measuredPort != .zero
    && (extentDirty.map { !$0 }
      ?? revision.map {
        $0.header.whole == 0 && $0.nodes.isEmpty && $0.removals.isEmpty
          && $0.scroll_extents.isEmpty && !appDialogRowsChanged($0)
      } ?? false)
  if !reuse, scroll.deferredDisplays != nil { scroll.needsLayout = true }
  scroll.updateExtent(
    reuse ? scroll.flippedDoc.frame.size : extent(), paneSize: paneSize, place: place)
}

@MainActor func macScrollPath(_ view: NSView) -> some Sequence<NSView> {
  sequence(first: view) { $0.enclosingScrollView }.dropFirst()
}

@MainActor func macScrollOwner(_ view: NSView) -> SceneScrollView? {
  macScrollPath(view).first { $0 is SceneScrollView } as? SceneScrollView
}

struct MacWheelState {
  var unsentBegan: NSEvent?
  var pendingBeganDecision: Bool { unsentBegan != nil }
  var dragging = false
  weak var parent: SceneScrollView?
  // A retired parent must not hand its remaining events to a different list.
  var parentIncarnation: UInt64?
  var momentumChained: Bool { parentIncarnation != nil }
}

/// Flipped document view inside `SceneScrollView`.
final class FlippedDocumentView: NSView {
  weak var scrollOwner: SceneScrollView?
  fileprivate var pendingOrder: [NSView]?
  override var isFlipped: Bool { true }

  override func hitTest(_ point: NSPoint) -> NSView? {
    guard let rows = pendingOrder else { return super.hitTest(point) }
    // deferOrder proved that no two rows can take the same vertical point.
    // Keep AppKit's clip coordinates and let the row decide the actual hit.
    let local = convert(point, from: superview)
    guard !isHidden, bounds.contains(local) else { return nil }
    var lo = 0
    var hi = rows.count
    while lo < hi {
      let mid = (lo + hi) / 2
      let row = rows[mid]
      let frame = row.frame
      if local.y < frame.minY {
        hi = mid
      } else if local.y >= frame.maxY {
        lo = mid + 1
      } else {
        return row.hitTest(local) ?? self
      }
    }
    return self
  }

  // Sorting rebuilds the layer tree. Hover waits for settlement, and a context
  // click has only one possible owner when row hit areas are disjoint.
  func deferOrder(_ desired: [NSView]) -> Bool {
    guard let scrollOwner, scrollOwner.isLiveScrolling, let host = scrollOwner.host,
      host.rowRecycleAllowed, !macosHasVisualEffects,
      desired.count == subviews.count
    else { return false }
    var bottom = -CGFloat.infinity
    for child in desired {
      guard type(of: child) == SceneBoxView.self, let row = child as? SceneBoxView,
        !row.headerFace.pinned, !row.isPressable, !row.isFocusableNode, !row.listensKey,
        !row.pointerTarget.listens,
        row.hitSlop.top <= 0, row.hitSlop.bottom <= 0,
        row.layer?.zPosition == 0, row.layer?.shadowOpacity == 0,
        row.frame.minY >= bottom,
        row.subviews.allSatisfy({
          ($0 is SceneTextView || macClippedRowImage($0)) && row.bounds.contains($0.frame)
        })
      else { return false }
      bottom = row.frame.maxY
    }
    pendingOrder = desired
    host.scrollReports.deferredDocuments[ObjectIdentifier(self)] = self
    return true
  }

  fileprivate func finishOrder() {
    guard let desired = pendingOrder else { return }
    pendingOrder = nil
    scrollOwner?.host?.scrollReports.deferredDocuments.removeValue(forKey: ObjectIdentifier(self))
    SessionView.sortMacSubviews(self, desired)
  }

  override func accessibilityChildren() -> [Any]? {
    finishOrder()
    return super.accessibilityChildren()
  }

  override func accessibilityVisibleChildren() -> [Any]? {
    finishOrder()
    return super.accessibilityVisibleChildren()
  }

  override func accessibilityChildrenInNavigationOrder() -> [NSAccessibilityElementProtocol]? {
    finishOrder()
    return super.accessibilityChildrenInNavigationOrder()
  }
}

// AppKit exposes one inset per edge for both tracks. The vertical track
// owns its two endpoints and the horizontal track owns the other two.
struct MacScrollPolicy: Equatable {
  var manual, automaticIndicators: Bool
  var content, track: NSEdgeInsets

  // AppKit adds the content inset to each endpoint.
  func offsets(safe: NSEdgeInsets, inset: NSEdgeInsets) -> NSEdgeInsets {
    let base = automaticIndicators ? safe : NSEdgeInsets()
    return NSEdgeInsets(
      top: base.top + track.top - inset.top, left: base.left + track.left - inset.left,
      bottom: base.bottom + track.bottom - inset.bottom,
      right: base.right + track.right - inset.right)
  }

  static func == (a: Self, b: Self) -> Bool {
    a.manual == b.manual && a.automaticIndicators == b.automaticIndicators
      && NSEdgeInsetsEqual(a.content, b.content) && NSEdgeInsetsEqual(a.track, b.track)
  }
}

extension NSClipView {
  // AppKit's native origin at rest includes the leading insets. Core and
  // snap targets measure distance from that resting position.
  var scrollRange: CGRect { measuredScrollRange.range }

  fileprivate var measuredScrollRange: (range: CGRect, valid: Bool) {
    let edges = contentInsets
    let doc = documentRect
    let width = doc.width - bounds.width + edges.left + edges.right
    let height = doc.height - bounds.height + edges.top + edges.bottom
    let range = CGRect(
      x: -edges.left, y: -edges.top, width: max(0, width), height: max(0, height))
    return (range, width.isFinite && height.isFinite)
  }

  var scrollPosition: CGPoint {
    CGPoint(x: bounds.minX + contentInsets.left, y: bounds.minY + contentInsets.top)
  }

  func scrollToPosition(_ point: CGPoint) {
    scroll(to: CGPoint(x: point.x - contentInsets.left, y: point.y - contentInsets.top))
  }
}

/// Clamp only subpixel drift at either native limit, preserving elastic overscroll.
final class RangeClipView: NSClipView {
  override func scroll(to newOrigin: NSPoint) {
    guard documentView != nil else {
      super.scroll(to: newOrigin)
      return
    }
    let scale = macRasterScale(self, window?.backingScaleFactor ?? 2.0)
    let eps = 1.0 / scale
    let range = scrollRange
    var p = newOrigin
    if p.x < range.minX && p.x > range.minX - eps { p.x = range.minX }
    if p.x > range.maxX && p.x < range.maxX + eps { p.x = range.maxX }
    if p.y < range.minY && p.y > range.minY - eps { p.y = range.minY }
    if p.y > range.maxY && p.y < range.maxY + eps { p.y = range.maxY }
    super.scroll(to: p)
  }
}

final class SceneScrollView: NSScrollView, MacAccessibilityLeaf {
  var nodeId: UInt32
  var incarnation: UInt64 = 1
  weak var host: SessionView?
  let flippedDoc = FlippedDocumentView(frame: .zero)
  var rowImages: MacRowImages?
  var sectionHeaders = MacSectionHeaders()
  fileprivate var lastClipOffset = CGPoint.zero
  fileprivate var reportedRange: (across: Bool, maximum: Double)?
  fileprivate var movedGeneration: UInt32?
  fileprivate var adjustingGeometry = false
  fileprivate var lastReportedOffset = 0.0
  var stripReader = MacStripReader()
  var reportAxis: UInt32 = 0, snapAxis: UInt32 = 0
  var isLiveScrolling = false {
    didSet {
      if isLiveScrolling {
        inspectorReader = MacInspectorReader()
        stripReader.cancel()
      } else {
        wheelLive = false
        settleTimer?.invalidate()
        knob = nil
        discardDeferredPlacement(cancelWrite: false)
        flippedDoc.finishOrder()
        host?.deferredWrites.resume(self)
      }
    }
  }
  private var heldScrollbar: NSUserInterfaceLayoutOrientation? {
    if horizontalScroller?.hitPart == .knob { return .horizontal }
    if verticalScroller?.hitPart == .knob { return .vertical }
    return nil
  }

  // The listener can change axes without moving either scrollbar.
  private struct KnobPosition {
    var origin: CGPoint
    let axis: NSUserInterfaceLayoutOrientation?
    let right, bottom: Bool
    let pointer: CGPoint?

    @MainActor init(_ scroll: SceneScrollView, event: NSEvent?, previous: Self? = nil) {
      let clip = scroll.contentView
      let range = clip.scrollRange
      origin = clip.bounds.origin
      pointer = event?.locationInWindow
      if let held = previous?.axis ?? scroll.heldScrollbar {
        axis = held
      } else if let previous, origin != previous.origin {
        // AppKit can announce tracking before a scroller identifies its part.
        axis =
          abs(origin.x - previous.origin.x) > abs(origin.y - previous.origin.y)
          ? .horizontal : .vertical
      } else {
        axis = nil
      }
      right = axis == .horizontal && range.width > 0 && origin.x >= range.maxX - 1
      bottom = axis == .vertical && range.height > 0 && origin.y >= range.maxY - 1
    }

    // AppKit can deliver the last drag with mouse-up. A stationary
    // pointer can still see a bounds jump when the document changes.
    @MainActor func moved(_ scroll: SceneScrollView, at point: CGPoint) -> Bool {
      guard let pointer, let held = scroll.heldScrollbar, axis == nil || axis == held else {
        return false
      }
      return held == .horizontal ? point.x != pointer.x : point.y != pointer.y
    }

    @MainActor func target(_ clip: NSClipView) -> CGPoint {
      let range = clip.scrollRange
      return CGPoint(
        x: right ? range.maxX : min(max(origin.x, range.minX), range.maxX),
        y: bottom ? range.maxY : min(max(origin.y, range.minY), range.maxY))
    }
  }
  private var knob: KnobPosition?
  var wheelState = MacWheelState()
  private var revealing = false
  private var wheelLive = false
  private var settleTimer: Timer?
  var deferredDisplays: NSHashTable<NSView>?
  var preparedBand = CGRect.null
  fileprivate var measuredPort: CGSize = .zero
  private struct ListPosition {
    let generation: UInt32
    let rows: Int
    let offset, limit, bottom: CGFloat
    let following: Bool
  }
  private var pendingPosition: ListPosition?
  fileprivate var listRowCount = 0
  private struct ListInsets: Equatable {
    let top, credit, inset: CGFloat
    var gap: CGFloat { top - credit }
    var firstRow: CGFloat { top + inset }
  }
  private struct ListAnchor {
    let generation: UInt32
    let shift: Double
    let top, endSlack: CGFloat
    var liveStart: (insets: ListInsets, reading: Bool)?

    func follows(remaining: CGFloat) -> Bool {
      endSlack > 0 && remaining < endSlack
    }
  }
  private var listAnchor: ListAnchor?
  private var pendingShift = 0.0
  private var roundedClip: (mask: CAShapeLayer, radius: CGFloat, border: NSEdgeInsets)?
  private var observers: [NSObjectProtocol] = []
  var axHidden = false {
    didSet { if axHidden != oldValue { setAccessibilityElement(!axHidden) } }
  }
  private var axLabel = ""

  init(nodeId: UInt32, frame: NSRect = .zero) {
    self.nodeId = nodeId
    super.init(frame: frame)
    let clip = RangeClipView()
    clip.drawsBackground = false
    contentView = clip
    wantsLayer = true
    drawsBackground = false
    borderType = .noBorder
    hasVerticalScroller = true
    hasHorizontalScroller = true
    autohidesScrollers = true
    scrollerStyle = .overlay
    automaticallyAdjustsContentInsets = false
    flippedDoc.translatesAutoresizingMaskIntoConstraints = false
    flippedDoc.wantsLayer = true
    flippedDoc.scrollOwner = self
    documentView = flippedDoc
    contentView.postsBoundsChangedNotifications = true
    installScrollObservers()
  }

  required init?(coder: NSCoder) {
    preconditionFailure("create SceneScrollView programmatically")
  }

  deinit {
    for token in observers { NotificationCenter.default.removeObserver(token) }
  }

  override func viewDidHide() {
    super.viewDidHide()
    rowImages = nil
  }

  override class var isCompatibleWithResponsiveScrolling: Bool { true }

  func syncAccessibility(label: String, identifier: String, hidden: Bool) {
    if axHidden != hidden { axHidden = hidden }
    if !axLabel.utf8.elementsEqual(label.utf8) {
      axLabel = label
      setAccessibilityLabel(label.isEmpty ? nil : label)
    }
    if !identifier.isEmpty || !accessibilityIdentifier().isEmpty {
      setAccessibilityIdentifier(identifier)
    }
  }

  // An ignored scroll area can still expose its document and native scrollers.
  override func accessibilityChildren() -> [Any]? {
    axHidden ? [] : super.accessibilityChildren()
  }

  override func accessibilityVisibleChildren() -> [Any]? {
    axHidden ? [] : super.accessibilityVisibleChildren()
  }

  override func accessibilityChildrenInNavigationOrder() -> [NSAccessibilityElementProtocol]? {
    axHidden ? [] : super.accessibilityChildrenInNavigationOrder()
  }

  override func accessibilityContents() -> [Any]? {
    axHidden ? [] : super.accessibilityContents()
  }

  override func accessibilityHorizontalScrollBar() -> Any? {
    axHidden ? nil : super.accessibilityHorizontalScrollBar()
  }

  override func accessibilityVerticalScrollBar() -> Any? {
    axHidden ? nil : super.accessibilityVerticalScrollBar()
  }

  // AppKit reapplies the system style when input devices change. The scene uses the full width.
  override var scrollerStyle: NSScroller.Style {
    get { super.scrollerStyle }
    set { super.scrollerStyle = .overlay }
  }

  func setIndicators(hidden: Bool, thin: Bool) {
    if hasVerticalScroller == hidden { hasVerticalScroller = !hidden }
    if hasHorizontalScroller == hidden { hasHorizontalScroller = !hidden }
    guard !hidden else { return }
    let size: NSControl.ControlSize = thin ? .small : .regular
    if verticalScroller?.controlSize != size { verticalScroller?.controlSize = size }
    if horizontalScroller?.controlSize != size { horizontalScroller?.controlSize = size }
  }

  override func scrollWheel(with event: NSEvent) {
    let phase = event.phase
    let momentum = event.momentumPhase
    if phase.isEmpty && momentum.isEmpty {
      // A mouse wheel has no gesture lifetime and can interleave with a trackpad.
      if let target = wheelParent(dx: event.scrollingDeltaX, dy: event.scrollingDeltaY) {
        target.scrollWheel(with: event)
        return
      }
      if !isLiveScrolling { handleWillStartLiveScroll(wheel: true) }
      super.scrollWheel(with: event)
      if wheelLive { scheduleDeferredSettle(0.12) }
      return
    }
    // After release only momentum can still use the saved parent.
    if !wheelState.dragging && momentum.isEmpty && wheelState.momentumChained {
      wheelState = MacWheelState()
    }
    // A zero-delta start carries no direction. The first movement can also
    // reach this view without a start, for example after a hierarchy change.
    let firstMove = phase == .changed && !wheelState.dragging
    if phase == .began || firstMove {
      let began = firstMove ? wheelState.unsentBegan : nil
      let dx = event.scrollingDeltaX
      let dy = event.scrollingDeltaY
      guard abs(dx) > 0.001 || abs(dy) > 0.001 else {
        if phase == .began { wheelState = MacWheelState(unsentBegan: event) }
        return
      }
      let target = wheelParent(dx: dx, dy: dy)
      wheelState = MacWheelState(
        dragging: true, parent: target, parentIncarnation: target?.incarnation)
      if let began { target?.scrollWheel(with: began) ?? super.scrollWheel(with: began) }
    } else if wheelState.pendingBeganDecision {
      if phase == .ended || phase == .cancelled { wheelState = MacWheelState() }
      return
    }
    if phase == .ended || phase == .cancelled || !momentum.isEmpty {
      wheelState.dragging = false
    }
    if let incarnation = wheelState.parentIncarnation {
      let target = wheelState.parent
      if phase == .cancelled || momentum == .ended || momentum == .cancelled {
        wheelState = MacWheelState()
      }
      guard let target, target.incarnation == incarnation, target.window === window else { return }
      target.scrollWheel(with: event)
      return
    }
    super.scrollWheel(with: event)
  }

  private func wheelParent(dx: CGFloat, dy: CGFloat) -> SceneScrollView? {
    let vertical = abs(dy) >= abs(dx)
    let delta = vertical ? dy : dx
    let origin = vertical ? contentView.scrollPosition.y : contentView.scrollPosition.x
    let limit = vertical ? contentView.scrollRange.height : contentView.scrollRange.width
    let atEdge = (delta > 0 && origin <= 0.5) || (delta < 0 && origin >= limit - 0.5)
    return limit > 0.5 && !atEdge ? nil : macScrollOwner(self)
  }

  // Keep the document's toolbar credit independent of authored indicator margins.
  private var scrollPolicy: MacScrollPolicy?
  private var policyPending = false
  private var policyCredit: NSEdgeInsets?
  var documentCredit: NSEdgeInsets { policyCredit ?? scrollerInsets }

  func setScrollPolicy(_ next: MacScrollPolicy?, placing: Bool = false) {
    guard next != scrollPolicy || (!placing && policyPending) else { return }
    // The primary port receives its padding after placement. Applying a
    // smaller inset now can clamp the reader against the old document.
    policyPending =
      placing && primary
      && !NSEdgeInsetsEqual(
        scrollPolicy?.content ?? NSEdgeInsets(), next?.content ?? NSEdgeInsets())
    scrollPolicy = next
    if policyPending { return }
    let adjusting = adjustingGeometry
    adjustingGeometry = true
    defer { adjustingGeometry = adjusting }
    applyNavigationInsets(previous: documentPadding, replacingPolicy: true)
    refreshReportedRange()
  }

  var visibleDocumentTop: CGFloat { contentView.scrollPosition.y + documentCredit.top }

  private func listInsets(_ top: CGFloat) -> ListInsets {
    ListInsets(top: top, credit: documentCredit.top, inset: contentView.contentInsets.top)
  }

  private func readingStart(_ top: CGFloat) -> (insets: ListInsets, reading: Bool) {
    let reading: Bool
    if let position = pendingPosition {
      reading = !position.following && position.offset + documentCredit.top > top
    } else {
      reading = visibleDocumentTop > top && contentView.bounds.minY < contentView.scrollRange.maxY
    }
    return (listInsets(top), reading)
  }

  var inspectorReader = MacInspectorReader()
  private var primary = false
  private var creditLimit = NSEdgeInsets()
  private var readsInset = false
  private var documentPadding = NSEdgeInsets()
  private var navigationGeneration: UInt32?
  private var navigationRows = 0

  // Keep a reader inside the follow tolerance at their actual row.
  // An elastic pull beyond the last row has no document position.
  private func listPosition(sameCount: Bool, mayClamp: Bool = false) -> ListPosition? {
    guard let anchor = listAnchor else { return nil }
    let range = contentView.scrollRange
    let origin = contentView.bounds.minY
    let atEnd = sameCount && range.height > 0 && origin >= range.maxY - 1e-7
    let following = atEnd || anchor.follows(remaining: range.maxY - origin)
    let offset = min(range.height, max(0, origin - range.minY))
    guard following || (mayClamp && offset > 0) else { return nil }
    return ListPosition(
      generation: anchor.generation, rows: listRowCount, offset: offset, limit: range.height,
      bottom: contentView.contentInsets.bottom, following: following)
  }

  // AppKit can lay out a resized document before its new padding arrives.
  // Keep the original clip coordinates independent of intermediate insets.
  private struct ClipPosition {
    var origin: CGPoint
    var offsetY: CGFloat
    let visibleTop: CGFloat
    let left: Bool
    var top, right, bottom: Bool
    var paneResized = false
    var extentChange = CGSize.zero

    @MainActor init(_ scroll: SceneScrollView, following: Bool? = nil) {
      let clip = scroll.contentView
      visibleTop = scroll.listAnchor == nil ? 0 : scroll.visibleDocumentTop
      origin = clip.bounds.origin
      let range = clip.scrollRange
      offsetY = origin.y - range.minY
      left = origin.x <= range.minX + 0.5
      right = origin.x >= range.maxX - 0.5
      // A short list touches both edges. A pending append decides which edge wins.
      let remaining = range.maxY - origin.y
      let follow = following ?? (scroll.listAnchor?.follows(remaining: remaining) == true)
      top = !follow && origin.y <= range.minY + 0.5
      bottom = follow || (following == nil && remaining <= 0.5)
    }
  }
  private var beforeResize: ClipPosition?

  func setNavigationInsets(
    primary: Bool, creditLimit: NSEdgeInsets, padding: NSEdgeInsets = NSEdgeInsets(),
    readsInset: Bool = false
  ) {
    let adjusting = adjustingGeometry
    adjustingGeometry = true
    defer { adjustingGeometry = adjusting }
    defer {
      beforeResize = nil
      if primary { recoverInspectorReader() }
      navigationGeneration = primary ? listAnchor?.generation : nil
      navigationRows = listRowCount
    }
    // Resizing either axis can reflow unchanged rows. At a fixed pane size,
    // only a change in row content invalidates a clamped inspector reader.
    if let saved = beforeResize, !saved.paneResized {
      let growth = padding.top - documentPadding.top + padding.bottom - documentPadding.bottom
      if saved.extentChange.width != 0 || saved.extentChange.height != growth {
        inspectorReader = MacInspectorReader()
      }
    }
    // A wider pane can reach under an inspector with unchanged document padding.
    // Reconcile its native safe area before discarding the pre-resize origin.
    let creditChanged = (
      x: self.creditLimit.left != creditLimit.left || self.creditLimit.right != creditLimit.right,
      y: self.creditLimit.top != creditLimit.top || self.creditLimit.bottom != creditLimit.bottom
    )
    guard
      policyPending || self.primary != primary || self.readsInset != readsInset || creditChanged.x
        || creditChanged.y
        || (beforeResize != nil && !automaticallyAdjustsContentInsets)
        || !NSEdgeInsetsEqual(documentPadding, padding)
    else { return }
    let continuing = self.primary && primary && navigationGeneration == listAnchor?.generation
    let previous = continuing ? documentPadding : nil
    self.primary = primary
    self.readsInset = readsInset
    self.creditLimit = creditLimit
    documentPadding = padding
    let replacing = policyPending
    policyPending = false
    applyNavigationInsets(
      previous: previous, replacingPolicy: replacing, creditChanged: creditChanged)
    refreshReportedRange()
  }

  override func viewDidMoveToWindow() {
    let adjusting = adjustingGeometry
    adjustingGeometry = true
    defer { adjustingGeometry = adjusting }
    // AppKit can reset automatic adjustment on attachment. Keep the reader's
    // position only when the document already participates in clearance.
    let previous = primary && !automaticallyAdjustsContentInsets ? documentPadding : nil
    super.viewDidMoveToWindow()
    fitRoundedClip()
    applyNavigationInsets(previous: previous)
    if let host { host.scrollGeometry.schedule(host, node: nodeId) }
    refreshReportedRange()
  }

  override func viewDidChangeBackingProperties() {
    super.viewDidChangeBackingProperties()
    fitRoundedClip()
  }

  override func layout() {
    let adjusting = adjustingGeometry
    adjustingGeometry = true
    defer { adjustingGeometry = adjusting }
    if primary, !adjusting, beforeResize == nil, automaticallyAdjustsContentInsets {
      inspectorReader.beforeInsetChange(self)
    }
    // AppKit tiles the tracks during layout. When it supplies the content
    // inset, cancel the incoming band before it positions a fixed track.
    if !policyPending, primary, automaticallyAdjustsContentInsets, let authored = scrollPolicy,
      !authored.automaticIndicators
    {
      let tracks = authored.offsets(safe: safeAreaInsets, inset: safeAreaInsets)
      if !NSEdgeInsetsEqual(scrollerInsets, tracks) { scrollerInsets = tracks }
    }
    super.layout()
    fitRoundedClip()
    flushDeferredDisplays()
    if primary && !automaticallyAdjustsContentInsets {
      applyNavigationInsets(previous: documentPadding)
    } else {
      // AppKit can adjust its own insets without publishing a new document.
      if primary && beforeResize == nil && !adjusting { recoverInspectorReader() }
      sectionHeaders.position(self)
    }
    if let host { host.scrollGeometry.schedule(host, node: nodeId) }
    refreshReportedRange()
  }

  private func recoverInspectorReader() {
    if let y = inspectorReader.recover(self) {
      moveReadingRow(x: contentView.scrollPosition.x, y: y)
    }
  }

  // A resize can change the range without moving the clip. Preserve
  // quiet intervals when only the position of a steady list changes.
  private func refreshReportedRange() {
    guard let host, let reports = host.scrollReportsStorage as? MacScrollReports else { return }
    if let pending = reports.pending[nodeId], pending.view === self {
      let axis = mainAxis()
      guard
        (pending.across, pending.maximum, pending.offset) != (
          axis.across, axis.maximum, axis.offset
        )
      else { return }
    } else {
      guard let reportedRange, reportedRange.across || listAnchor == nil else { return }
      let axis = mainAxis()
      guard reportedRange != (axis.across, axis.maximum) else { return }
    }
    host.enqueueMacScroll(self, allowQuiet: false, interactive: false)
  }

  private func applyNavigationInsets(
    previous: NSEdgeInsets?, replacingPolicy: Bool = false,
    creditChanged: (x: Bool, y: Bool) = (false, false)
  ) {
    guard !policyPending else { return }
    defer { sectionHeaders.position(self) }
    // An inset can grow from zero before the next measurement arrives.
    // Keep the same writer while the padding still reads that edge.
    let extra = scrollPolicy?.content ?? NSEdgeInsets()
    let automatic =
      primary && !readsInset && NSEdgeInsetsEqual(creditLimit, NSEdgeInsets())
      && scrollPolicy?.manual != true && NSEdgeInsetsEqual(extra, NSEdgeInsets())
    let safe = primary ? safeAreaInsets : NSEdgeInsets()
    // Negative margins reduce the clip inset only down to zero. Keep the
    // displaced part of the safe band with the padding that scrolls away.
    let credit = NSEdgeInsets(
      top: min(safe.top, creditLimit.top - min(0, extra.top)),
      left: min(safe.left, creditLimit.left - min(0, extra.left)),
      bottom: min(safe.bottom, creditLimit.bottom - min(0, extra.bottom)),
      right: min(safe.right, creditLimit.right - min(0, extra.right)))
    let inset = NSEdgeInsets(
      top: safe.top - credit.top + max(0, extra.top),
      left: safe.left - credit.left + max(0, extra.left),
      bottom: safe.bottom - credit.bottom + max(0, extra.bottom),
      right: safe.right - credit.right + max(0, extra.right))
    let update = !automatic && !NSEdgeInsetsEqual(contentInsets, inset)
    let policy = automaticallyAdjustsContentInsets != automatic
    let clip = contentView.contentInsets
    let topChanged = credit.top != documentCredit.top || inset.top != clip.top
    if isLiveScrolling, let previous, let anchor = listAnchor,
      anchor.generation == navigationGeneration
    {
      if topChanged, anchor.liveStart == nil {
        let start = readingStart(previous.top)
        listAnchor?.liveStart = start
      }
      // Moving clearance between edges can leave the range unchanged.
      if update || policy, inset.top != clip.top || inset.bottom != clip.bottom,
        pendingPosition == nil, navigationRows == listRowCount
      {
        // AppKit can clamp a reader without the reader choosing to follow the end.
        pendingPosition = listPosition(
          sameCount: true, mayClamp: inset.top + inset.bottom < clip.top + clip.bottom)
      }
    }
    let restore =
      !isLiveScrolling
      && previous.map {
        // A larger document alone does not request following its new end.
        (beforeResize != nil && (creditChanged.x || creditChanged.y)) || update || policy
          || !NSEdgeInsetsEqual($0, documentPadding)
      } == true
    let saved = restore ? beforeResize ?? ClipPosition(self) : nil
    // A horizontal adjustment must not undo a vertical row edit.
    let keepListY =
      listAnchor != nil && !topChanged && previous?.top == documentPadding.top
      && previous?.bottom == documentPadding.bottom
      && inset.bottom == clip.bottom
    // Moving a track alone must leave the clip's elastic position alone.
    let tracks = scrollPolicy?.offsets(safe: safe, inset: inset) ?? credit
    policyCredit = scrollPolicy == nil ? nil : credit
    if !NSEdgeInsetsEqual(scrollerInsets, tracks) { scrollerInsets = tracks }
    if policy { automaticallyAdjustsContentInsets = automatic }
    if update {
      if primary, beforeResize == nil {
        inspectorReader.beforeInsetChange(self, to: inset)
      }
      contentInsets = inset
    }
    guard let previous, var saved else { return }
    let left = documentPadding.left - previous.left
    let top = documentPadding.top - previous.top
    let right = documentPadding.right - previous.right
    let bottom = documentPadding.bottom - previous.bottom
    // New items can replace leading padding at unchanged document size.
    // Only a change in credit under fixed padding still pins a growing end.
    let fixedX = creditChanged.x && left == 0 && right == 0
    let fixedY = creditChanged.y && top == 0 && bottom == 0
    let change = saved.extentChange
    if !fixedX && change.width > left + right { saved.right = false }
    if !fixedY && listAnchor == nil && change.height > top + bottom { saved.bottom = false }
    let range = contentView.scrollRange
    func resolve(_ value: CGFloat, _ start: Bool, _ end: Bool, _ low: CGFloat, _ high: CGFloat)
      -> CGFloat
    {
      if start { return low }
      if end { return high }
      return min(max(low, value), high)
    }
    // Preserve distance from rest on a policy change. Where the same
    // space moves into padding, shift the document origin only once.
    let y =
      (replacingPolicy && top == 0) || (listAnchor != nil && saved.visibleTop <= previous.top)
      ? range.minY + saved.offsetY : saved.origin.y + top
    // A new top inset can move the origin before we resolve the saved row.
    // Check for a reader move using the distance before the inset changed.
    let reader = keepListY ? nil : inspectorReader.recover(self, from: saved.offsetY)
    let point = CGPoint(
      x: resolve(
        saved.origin.x
          + (replacingPolicy && left == 0
            ? clip.left - contentView.contentInsets.left
            : left),
        saved.left, saved.right, range.minX, range.maxX),
      y: keepListY
        ? contentView.bounds.minY
        : reader.map { range.minY + $0 }
          ?? resolve(y, saved.top, saved.bottom, range.minY, range.maxY))
    moveClip(to: point)
  }

  func moveClip(to point: CGPoint) {
    guard point != contentView.bounds.origin else { return }
    contentView.scroll(to: point)
    reflectScrolledClipView(contentView)
  }

  private func installScrollObservers() {
    let nc = NotificationCenter.default
    observers = [
      nc.addObserver(forName: NSView.boundsDidChangeNotification, object: contentView, queue: .main)
      { [weak self] _ in self?.handleBoundsDidChange() },
      nc.addObserver(
        forName: NSScrollView.willStartLiveScrollNotification, object: self, queue: .main
      ) { [weak self] _ in self?.handleWillStartLiveScroll() },
      nc.addObserver(forName: NSScrollView.didEndLiveScrollNotification, object: self, queue: .main)
      { [weak self] _ in self?.handleDidEndLiveScroll() },
    ]
  }

  private func handleWillStartLiveScroll(wheel: Bool = false) {
    guard host?.views[nodeId] === self else { return }
    if !wheelLive { movedGeneration = nil }
    if host?.scrollReports.pending[nodeId]?.completed == true {
      host?.flushMacScrollReports(finishedOnly: true)
      guard host?.views[nodeId] === self else { return }
    }
    settleTimer?.invalidate()
    wheelLive = wheel
    isLiveScrolling = true
    let event = NSApp.currentEvent
    knob = event?.type == .leftMouseDown ? KnobPosition(self, event: event) : nil
  }

  // Key repeat and discrete wheel moves step the clip without a live-scroll end notification.
  func revealPosition(_ point: CGPoint) {
    revealing = true
    contentView.scrollToPosition(point)
    reflectScrolledClipView(contentView)
    revealing = false
    if !isLiveScrolling, host?.scrollReports.skipped.contains(nodeId) == true {
      scheduleDeferredSettle(0.1)
    }
  }

  private func scheduleDeferredSettle(_ delay: TimeInterval) {
    let due = Date().addingTimeInterval(delay)
    if let settleTimer, settleTimer.isValid {
      settleTimer.fireDate = due
      return
    }
    let timer = Timer(fire: due, interval: 0, repeats: false) { [weak self] _ in
      MainActor.assumeIsolated {
        guard let self, let host = self.host, host.views[self.nodeId] === self else { return }
        if self.wheelLive {
          self.handleDidEndLiveScroll()
        } else if host.scrollReports.skipped.contains(self.nodeId) {
          host.flushMacScrollSettled(self)
        }
      }
    }
    settleTimer = timer
    RunLoop.main.add(timer, forMode: .common)
  }

  private func handleBoundsDidChange() {
    if deferredDisplays != nil,
      !preparedBand.contains(contentView.bounds.insetBy(dx: -60, dy: -120))
    {
      flushDeferredDisplays()
    }
    sectionHeaders.position(self)
    if let host { host.geometryObservers.moved(host, nodeId) }
    if let knob {
      let event = NSApp.currentEvent
      if let event, event.type == .leftMouseUp,
        !knob.moved(self, at: event.locationInWindow)
      {
        // A jump during release is not a drag away from the pending end.
        guard pendingPosition == nil else { return }
        let target = knob.target(contentView)
        let current = contentView.bounds.origin
        if abs(target.x - current.x) > (knob.right ? 1 : 2)
          || abs(target.y - current.y) > (knob.bottom ? 1 : 2)
        {
          moveClip(to: target)
          return
        }
      } else if adjustingGeometry {
        // Layout changes the displayed origin without moving the held thumb.
        self.knob?.origin = contentView.bounds.origin
      } else {
        self.knob = KnobPosition(self, event: event, previous: knob)
      }
    }
    if !adjustingGeometry { pendingPosition = nil }
    // Pixel alignment can notify before the first scroll. The viewport
    // measurement below requests its own report when the engine needs one.
    if adjustingGeometry, !isLiveScrolling, reportedRange == nil,
      lastClipOffset == .zero, mainAxis().position == .zero
    {
      return
    }
    host?.enqueueMacScroll(
      self, allowQuiet: isLiveScrolling || revealing, interactive: isLiveScrolling)
  }

  func requestedTop(_ y: CGFloat, in range: CGRect, scale: CGFloat) -> CGFloat {
    let remaining = range.maxY - y
    guard y > range.minY, remaining > 0, remaining * scale <= 0.5,
      listAnchor?.follows(remaining: remaining) == true
    else { return y }
    return range.maxY
  }

  // The worker may have prepared a different band while the clip stayed still.
  func reportResumedClip() {
    guard listAnchor != nil else { return }
    host?.enqueueMacScroll(self, allowQuiet: false, interactive: false)
    host?.scrollReports.needsFlushAfterDrain = true
  }

  func discardDeferredPlacement(cancelWrite: Bool = true) {
    if cancelWrite { host?.deferredWrites.remove(self) }
    pendingPosition = nil
    pendingShift = 0
    listAnchor?.liveStart = nil
  }

  // Classify the original gap and the pinned end before applying either
  // movement. A row insertion can exactly cancel a change in padding.
  private func readingShift() -> CGFloat {
    guard let listAnchor, pendingShift != 0 || listAnchor.liveStart != nil,
      host?.snapshot?.node(nodeId)?.generation == listAnchor.generation
    else { return 0 }
    // Navigation can report a new toolbar inset after the extent grows.
    // A keyed edit alone follows the row. A change in clearance keeps the pin.
    if let original = pendingPosition, original.following,
      original.bottom != contentView.contentInsets.bottom
    {
      return 0
    }
    let current = listInsets(listAnchor.top)
    guard let start = listAnchor.liveStart, start.insets != current else {
      return pendingShift
    }
    // An append makes the old end a reading position until the user moves.
    let wasLastRow =
      pendingPosition.map { $0.rows < listRowCount && $0.offset == $0.limit } ?? false
    guard pendingPosition?.following != true, start.reading || wasLastRow,
      (pendingPosition?.offset ?? contentView.scrollPosition.y) > start.insets.gap,
      pendingPosition != nil || contentView.bounds.minY < contentView.scrollRange.maxY
    else { return 0 }
    // AppKit has already moved the clip by the change in content inset.
    return pendingShift + (current.firstRow - start.insets.firstRow)
  }

  private func handleDidEndLiveScroll() {
    guard isLiveScrolling else { return }
    let ownsView = host?.views[nodeId] === self
    if !ownsView
      || (movedGeneration != nil && movedGeneration != host?.snapshot?.node(nodeId)?.generation)
    {
      movedGeneration = nil
      if ownsView { host?.clearMacScrollReports(for: nodeId) }
      isLiveScrolling = false
      return
    }
    let shown = knob
    knob = nil
    // Settlement owns a pending end. Restoring the knob first would cancel it.
    if let shown, pendingPosition == nil { moveClip(to: shown.target(contentView)) }
    finishScrollSettle(scripted: false)
  }

  /// A scripted settlement can request alignment even without a live gesture.
  func finishScrollSettle() {
    finishScrollSettle(scripted: true)
  }

  private func finishScrollSettle(scripted: Bool) {
    let shift = readingShift()
    let align = scripted || movedGeneration != nil || shift != 0
    let original = pendingPosition
    if let original, let host, host.snapshot?.node(nodeId)?.generation == original.generation {
      if original.following, shift == 0,
        original.rows != listRowCount || original.limit != contentView.scrollRange.height
          || original.bottom != contentView.contentInsets.bottom
      {
        if let session = host.session, appListPlacement(session, nodeId, nil, nil) == listRowCount {
          moveToMeasuredEnd()
        }
      } else {
        var position = contentView.scrollPosition
        position.y = original.offset
        shiftReadingRow(position, by: shift)
      }
    } else if shift != 0 {
      shiftReadingRow(contentView.scrollPosition, by: shift)
    }
    if align && macosHasSnap && snapAxis != 0, let host {
      let cur = contentView.scrollPosition
      let snapped = snapMacScrollTarget(host, nodeId, self, cur)
      if abs(snapped.x - cur.x) > 0.5 || abs(snapped.y - cur.y) > 0.5 {
        contentView.scrollToPosition(snapped)
        reflectScrolledClipView(contentView)
        host.enqueueMacScroll(self, allowQuiet: false, interactive: true)
      }
    }
    isLiveScrolling = false
    host?.flushMacScrollSettled(self)
  }

  func mainAxis() -> (offset: Double, maximum: Double, across: Bool, position: CGPoint, valid: Bool)
  {
    let docSize = flippedDoc.frame.size
    let port = contentView.bounds.size
    let position = contentView.scrollPosition
    let (range, valid) = contentView.measuredScrollRange
    // A strip may fit the full pane but overflow between the safe edges.
    // Keep vertical lists on their keyed axis and preserve two-axis behavior.
    let strip = docSize.width > port.width + 0.5 && docSize.height <= port.height + 0.5
    let across =
      reportAxis == 0
      ? listAnchor == nil && (strip || (range.width > 0.5 && range.height <= 0.5))
      : reportAxis == 1
    let maxVal = across ? range.width : range.height
    // Clamp rubber-band overscroll offsets before reporting to CoreEngine (`Trap 7`).
    let clamped = CGPoint(
      x: max(0, min(range.width, position.x)), y: max(0, min(range.height, position.y)))
    return (
      Double(across ? clamped.x : clamped.y), Double(maxVal), across, clamped,
      valid && position.x.isFinite && position.y.isFinite
    )
  }

  private func moveToMeasuredEnd() {
    moveClip(to: CGPoint(x: contentView.bounds.minX, y: contentView.scrollRange.maxY))
  }

  private func shiftReadingRow(_ position: CGPoint, by shift: Double) {
    guard position.y > 0 else { return }
    moveReadingRow(x: position.x, y: position.y + shift)
  }

  private func moveReadingRow(x: CGFloat, y: CGFloat) {
    let adjusting = adjustingGeometry
    adjustingGeometry = true
    defer { adjustingGeometry = adjusting }
    let y = max(0, min(contentView.scrollRange.height, y))
    guard y != contentView.scrollPosition.y else { return }
    contentView.scrollToPosition(CGPoint(x: x, y: y))
    reflectScrolledClipView(contentView)
  }

  func updateExtent(_ size: CGSize, paneSize: CGSize? = nil, place: () -> Void = {}) {
    let adjusting = adjustingGeometry
    adjustingGeometry = true
    defer { adjustingGeometry = adjusting }
    // NSClipView fills spare space in documentRect after accounting for
    // insets. Filling the frame here turns a toolbar into extra travel.
    let target = CGSize(
      width: size.width.isFinite ? max(0, size.width) : 0,
      height: size.height.isFinite ? max(0, size.height) : 0)
    let resized = paneSize.map { $0 != bounds.size } ?? false
    let restore = resized ? inspectorReader.beforeResize(self) : nil
    let prev = flippedDoc.frame.size
    // A replacement can have the same estimated height with a different row count.
    var shift = 0.0
    var endSlack = 0.0
    let rows = host?.session.map { appListPlacement($0, nodeId, &shift, &endSlack) } ?? 0
    let previous = listAnchor?.generation
    var paddingChanged = false
    var replacesPadding = false
    if rows > 0 || endSlack > 0, let snapshot = host?.snapshot,
      let generation = snapshot.node(nodeId)?.generation
    {
      // The first child is the leading spacer or the first row. Both
      // start immediately after the list's resolved top padding.
      let first = snapshot.firstChild(nodeId).flatMap { snapshot.node($0) }
      let top = CGFloat(first?.y ?? 0)
      var next = ListAnchor(generation: generation, shift: shift, top: top, endSlack: endSlack)
      if let listAnchor, listAnchor.generation == generation {
        pendingShift += shift - listAnchor.shift
        paddingChanged = top != listAnchor.top
        replacesPadding = rows > listRowCount && top < listAnchor.top
        next.liveStart = listAnchor.liveStart
        if paddingChanged, next.liveStart == nil, isLiveScrolling || !primary {
          let start = readingStart(listAnchor.top)
          if isLiveScrolling {
            // A temporary change can expose a row beneath a stationary clip.
            next.liveStart = start
          } else if start.reading {
            pendingShift += top - listAnchor.top
          } else {
            pendingShift = 0
          }
        }
      } else {
        pendingShift = 0
      }
      listAnchor = next
    } else {
      listAnchor = nil
      pendingShift = 0
    }
    let continued = rows > 0 && previous != nil && previous == listAnchor?.generation
    let sameCount = continued && rows == listRowCount
    let follows = continued && endSlack > 0
    // A collapsing header can clamp the clip before release. Keep the
    // original reader through consecutive appends until the user moves.
    let reading = continued && rows > listRowCount && pendingPosition?.following == false
    if !sameCount && !follows && !reading { pendingPosition = nil }
    if isLiveScrolling, replacesPadding, pendingPosition == nil {
      pendingPosition = listPosition(sameCount: false, mayClamp: true)
    }
    listRowCount = rows
    if resized || prev != target {
      stripReader.prepare(
        self, pane: paneSize, document: target, previous: prev,
        eligible: !primary && listAnchor == nil)
    }
    let correction = isLiveScrolling ? 0 : pendingShift
    if prev != target || correction != 0 || paddingChanged {
      let position = contentView.scrollPosition
      // A shorter document can clamp a live reader just like a smaller inset.
      if isLiveScrolling, sameCount, target.height < prev.height, pendingPosition == nil {
        pendingPosition = listPosition(sameCount: true, mayClamp: true)
      }
      // Only an opted-in list follows a changed row count or its first overflow.
      let growingList = continued && (target.height > prev.height || replacesPadding)
      let end = growingList && (sameCount || follows) ? listPosition(sameCount: sameCount) : nil
      if primary && !isLiveScrolling {
        beforeResize = ClipPosition(self, following: growingList ? end != nil : nil)
        beforeResize?.extentChange = CGSize(
          width: target.width - prev.width, height: target.height - prev.height)
      }
      // Grow first to protect an offset from a temporary clamp. At the origin,
      // size the pane first so pixel alignment cannot scroll a taller document.
      let expanded =
        position == .zero
        ? prev
        : CGSize(width: max(prev.width, target.width), height: max(prev.height, target.height))
      if expanded != prev { flippedDoc.frame.size = expanded }
      place()
      if target != expanded { flippedDoc.frame.size = target }
      if correction != 0 {
        pendingShift = 0
        // Credit can change even at fixed padding. Keep the unclamped
        // destination and original edge flags until navigation settles.
        beforeResize?.origin.y += correction
        if !primary || !paddingChanged { shiftReadingRow(position, by: correction) }
      } else if let end {
        if isLiveScrolling {
          pendingPosition = pendingPosition ?? end
        } else {
          moveToMeasuredEnd()
        }
      }
      // Let the clip view recompute the legal origins after an extent change.
      let cur = contentView.bounds.origin
      let clamped = contentView.constrainBoundsRect(contentView.bounds).origin
      let originClamped = abs(clamped.x - cur.x) > 0.5 || abs(clamped.y - cur.y) > 0.5
      if originClamped { moveClip(to: clamped) }
      if originClamped || paddingChanged || (abs(prev.height - target.height) > 1.0 && cur.y > 0.5)
        || (abs(prev.width - target.width) > 1.0 && cur.x > 0.5)
      {
        host?.enqueueMacScroll(self, allowQuiet: false, interactive: false)
      }
    } else {
      // A fit change can resize just the pane. Save the old range before
      // AppKit constrains the clip with the previous content insets.
      if primary, !isLiveScrolling, resized, !automaticallyAdjustsContentInsets {
        beforeResize = ClipPosition(self)
      }
      place()
    }
    if let restore {
      moveReadingRow(x: contentView.scrollPosition.x, y: restore)
      // Settle the new clearance from the restored row. Keep horizontal edge intent.
      beforeResize?.origin.y = contentView.bounds.minY
      beforeResize?.offsetY = contentView.scrollPosition.y
      beforeResize?.top = false
      beforeResize?.bottom = false
    }
    if resized {
      if let point = stripReader.destination(contentView) { moveClip(to: point) }
      beforeResize?.paneResized = true
      inspectorReader.afterResize(contentView)
    }
    if prev != target || (previous == nil) != (listAnchor == nil) {
      refreshReportedRange()
    }
    // The initial row count is only an estimate. A stationary clip need not
    // post a bounds change when the first rows arrive or its viewport grows.
    let viewport = size.height > 0 ? bounds.size : .zero
    guard viewport != measuredPort else { return }
    measuredPort = viewport
    guard viewport.width > 0, viewport.height > 0, let host, let session = host.session else {
      return
    }
    var lo = 0.0
    var hi = 0.0
    if !queryAppScrollQuiet(session, nodeId, &lo, &hi) {
      host.enqueueMacScroll(self, allowQuiet: false, interactive: false)
      host.scrollReports.needsFlushAfterDrain = true
    }
  }

  /// Apply rounded corner clipping at the scroller's padding edge (`Exact2 #1442` / `Trap 20`).
  func applyRoundedClip(radius: CGFloat, border: NSEdgeInsets) {
    guard radius > 0 else {
      if roundedClip != nil {
        layer?.mask = nil
        roundedClip = nil
      }
      return
    }
    if let clip = roundedClip, clip.radius == radius, NSEdgeInsetsEqual(clip.border, border) {
      return
    }
    let mask = roundedClip?.mask ?? CAShapeLayer()
    if roundedClip == nil {
      mask.actions = ["position": NSNull(), "bounds": NSNull(), "path": NSNull()]
    }
    roundedClip = (mask, radius, border)
    fitRoundedClip(styleChanged: true)
  }

  // Configuration can precede the first placement or describe the previous row's size.
  private func fitRoundedClip(styleChanged: Bool = false) {
    guard let (mask, radius, border) = roundedClip else { return }
    if let layer, layer.mask !== mask { layer.mask = mask }
    if let window {
      let scale = macRasterScale(self, window.backingScaleFactor)
      if mask.contentsScale != scale { mask.contentsScale = scale }
    }
    guard styleChanged || mask.frame != bounds else { return }
    let inset = CGRect(
      x: border.left, y: border.top,
      width: max(0, bounds.width - border.left - border.right),
      height: max(0, bounds.height - border.top - border.bottom))
    let r = max(0, radius - min(border.left, border.top))
    mask.frame = bounds
    mask.path = CGPath(roundedRect: inset, cornerWidth: r, cornerHeight: r, transform: nil)
  }

  override func hitTest(_ point: NSPoint) -> NSView? {
    if let path = roundedClip?.mask.path {
      let local = convert(point, from: superview)
      let inMask = CGPoint(x: local.x - bounds.minX, y: local.y - bounds.minY)
      guard path.contains(inMask) else { return nil }
    }
    return super.hitTest(point)
  }

  func resetForRecycle(oldId: UInt32, newId: UInt32, host: SessionView?) {
    deferredDisplays = nil
    host?.clearMacScrollReports(for: oldId)
    host?.deferredWrites.remove(self)
    (rowImages, movedGeneration, reportedRange, listAnchor, appearance) = (nil, nil, nil, nil, nil)
    (sectionHeaders, inspectorReader, stripReader, wheelState) = (
      MacSectionHeaders(), MacInspectorReader(), MacStripReader(), MacWheelState()
    )
    (lastClipOffset, lastReportedOffset, measuredPort, listRowCount) = (.zero, 0, .zero, 0)
    (nodeId, reportAxis, snapAxis, isLiveScrolling) = (newId, 0, 0, false)
    incarnation &+= 1
    syncAccessibility(label: "", identifier: "", hidden: false)
    setScrollPolicy(nil)
    setNavigationInsets(primary: false, creditLimit: NSEdgeInsets())
    moveClip(to: .zero)
    applyRoundedClip(radius: 0, border: NSEdgeInsets())
  }
}

struct MacScrollReport {
  weak var view: SceneScrollView?
  let session: UInt64
  let publicationGeneration: UInt32
  let target: ExactSceneTarget
  let offset: Double, maximum: Double
  let across: Bool, interactive: Bool
  var completed: Bool
}

final class MacScrollReports {
  var deferredDocuments: [ObjectIdentifier: FlippedDocumentView] = [:]

  // Recheck the new geometry on every revision, even if only a label changed.
  @MainActor func revisitOrder(_ parents: inout [ObjectIdentifier: NSView]) {
    for (key, doc) in deferredDocuments {
      doc.pendingOrder = nil
      parents[key] = doc
    }
    deferredDocuments.removeAll(keepingCapacity: true)
  }

  var pending: [UInt32: MacScrollReport] = [:]
  var observer: CFRunLoopObserver?
  var needsFlushAfterDrain = false
  var flushingAfterDrain = false
  var quiet: [UInt32: (revision: UInt64, bounds: CGSize, lo: Double, hi: Double)] = [:]
  var skipped = Set<UInt32>()
  var settle = Set<UInt32>()
  var quietHitCount = 0
  var postedCount = 0

  func cancel() {
    if let obs = observer { CFRunLoopObserverInvalidate(obs) }
    observer = nil
    needsFlushAfterDrain = false
    pending.removeAll(keepingCapacity: true)
  }

  func removeNode(_ id: UInt32) {
    pending.removeValue(forKey: id)
    quiet.removeValue(forKey: id)
    skipped.remove(id)
    settle.remove(id)
  }
}

@discardableResult
func flushAppScrollReports(_ host: SessionView, beforeDrop: Bool = false) -> Bool {
  guard let reports = host.scrollReportsStorage as? MacScrollReports else { return true }
  guard !reports.flushingAfterDrain else { return false }
  guard beforeDrop ? !reports.pending.isEmpty : reports.needsFlushAfterDrain else { return true }
  reports.flushingAfterDrain = true
  defer { reports.flushingAfterDrain = false }
  host.flushMacScrollReports()
  return reports.pending.isEmpty
}

extension SessionView {
  var scrollReports: MacScrollReports {
    if let existing = scrollReportsStorage as? MacScrollReports { return existing }
    let created = MacScrollReports()
    scrollReportsStorage = created
    return created
  }

  func clearMacScrollReports(for id: UInt32) {
    (scrollReportsStorage as? MacScrollReports)?.removeNode(id)
  }

  func enqueueMacScroll(_ scroll: SceneScrollView, allowQuiet: Bool, interactive: Bool) {
    let id = scroll.nodeId
    guard views[id] === scroll, let snapshot, let node = snapshot.node(id) else { return }
    if interactive { editorIdle.activity() }
    let header = snapshot.header
    let axis = scroll.mainAxis()
    guard axis.valid else { return }
    let offset = axis.offset
    let previous = scroll.lastClipOffset
    // Leave a moving row before it can be recycled. A range change alone
    // can keep the same row under a stationary pointer.
    if let hov = hoveredNode, interactive || axis.position != previous,
      let hovView = views[hov], hovView.isDescendant(of: scroll),
      let session, let hNode = snapshot.node(hov),
      (hNode.flags & SceneFlag.nativeHover) != 0,
      (hNode.flags & SceneFlag.disabled) == 0, !snapshot.inert(hov)
    {
      hoveredNode = nil
      let hTarget = ExactSceneTarget(
        revision: snapshot.header.revision, node: hov, generation: hNode.generation)
      _ = postAppNativeEvent(session, hTarget, 8, "", snapshot)
    }
    // A larger clip can bring the end closer without any scroll motion.
    let delta = offset - min(axis.maximum, Double(axis.across ? previous.x : previous.y))
    scroll.lastClipOffset = axis.position
    // Clip scaling can leave subpixel roundoff at the constrained edge.
    if abs(delta) > 1e-7 && !scroll.adjustingGeometry && scroll.movedGeneration == nil {
      scroll.movedGeneration = node.generation
      if !axis.across && !scroll.isLiveScrolling { scroll.inspectorReader = MacInspectorReader() }
    }
    // Geometry can change twice during one drag. Keep its pending motion
    // live even if the final axis matches the last delivered one.
    var live = interactive
    if !live && scroll.isLiveScrolling, let pending = scrollReports.pending[id],
      pending.interactive, pending.view === scroll, pending.session == header.session,
      pending.publicationGeneration == header.generation,
      pending.target.generation == node.generation
    {
      live = true
    }
    var completed = false
    if !interactive && !scroll.isLiveScrolling {
      let listEnd = scroll.listRowCount > 0 && axis.maximum > 0 && offset == axis.maximum
      if node.flags & SceneFlag.scrollCompletion != 0 || listEnd {
        completed = scroll.movedGeneration == node.generation
        if let pending = scrollReports.pending[id], pending.completed,
          pending.view === scroll, pending.session == header.session,
          pending.publicationGeneration == header.generation,
          pending.target.revision == header.revision, pending.target.generation == node.generation
        {
          completed = true
        }
      }
      scroll.movedGeneration = nil
    }
    if allowQuiet && !completed, let session {
      var q = scrollReports.quiet[id]
      if q?.revision != header.revision || q?.bounds != scroll.bounds.size {
        var lo: Double = 0
        var hi: Double = 0
        let ok = queryAppScrollQuiet(session, id, &lo, &hi)
        q = (header.revision, scroll.bounds.size, ok ? lo : 1, ok ? hi : -1)
        scrollReports.quiet[id] = q
      }
      if let q, offset >= q.lo && offset <= q.hi {
        // A jump widens the quiet interval. Waiting for its edge can turn
        // small steps into another jump. Stop looking ahead at document ends.
        let last = scroll.lastReportedOffset
        let next = min(axis.maximum, max(0, offset + delta))
        // When the trailing edge is still mounted, the next batch needs new
        // views. Start it before the projected step leaves the quiet band.
        let leavingEdge =
          (q.lo <= 0 && next > q.hi) || (q.hi >= axis.maximum && next < q.lo)
        let refill =
          macCoreOffMain && interactive && !axis.across
          && (leavingEdge || abs(next - last) >= 0.45 * scroll.contentView.bounds.height)
          && ((delta > 0 && offset >= last && q.hi < axis.maximum)
            || (delta < 0 && offset <= last && q.lo > 0))
        if !refill && scrollReports.pending[id] == nil {
          scrollReports.skipped.insert(id)
          scrollReports.quietHitCount += 1
          return
        }
      }
    }
    scrollReports.skipped.remove(id)
    if live { scrollReports.settle.insert(id) } else { scrollReports.settle.remove(id) }
    scrollReports.pending[id] = MacScrollReport(
      view: scroll, session: header.session, publicationGeneration: header.generation,
      target: ExactSceneTarget(revision: header.revision, node: id, generation: node.generation),
      offset: offset, maximum: axis.maximum, across: axis.across, interactive: live,
      completed: completed)
    guard scrollReports.observer == nil else { return }
    // A busy loop can skip sleep for several clip movements. Give the
    // worker the latest offset before the next batch of sources in that case.
    let activities: CFRunLoopActivity =
      macCoreOffMain ? [.beforeSources, .beforeWaiting] : .beforeWaiting
    let obs = CFRunLoopObserverCreateWithHandler(nil, activities.rawValue, false, 1_000_000) {
      [weak self] _, _ in
      self?.flushMacScrollReports()
    }
    scrollReports.observer = obs
    CFRunLoopAddObserver(CFRunLoopGetMain(), obs, .commonModes)
  }

  func flushMacScrollSettled(_ scroll: SceneScrollView) {
    let id = scroll.nodeId
    if scrollReports.skipped.contains(id) || scrollReports.settle.contains(id)
      || scroll.movedGeneration != nil
    {
      enqueueMacScroll(scroll, allowQuiet: false, interactive: false)
      flushMacScrollReports(finishedOnly: true)
    }
    // Re-hit-test hover/cursor once scrolling rests under a stationary pointer (`Exact2 Trap 31`).
    refreshPointerTarget()
  }

  func flushMacScrollReports(finishedOnly: Bool = false) {
    let pending: [UInt32: MacScrollReport]
    // Finish jumps against the same scene before take can acknowledge
    // a replacement. Other live positions can still coalesce.
    if finishedOnly && scrollReports.pending.count > 1 {
      pending = scrollReports.pending.filter { !$0.value.interactive }
      for key in pending.keys { scrollReports.pending.removeValue(forKey: key) }
    } else {
      pending = scrollReports.pending
      scrollReports.pending.removeAll(keepingCapacity: true)
    }
    if scrollReports.pending.isEmpty { scrollReports.cancel() }
    guard let session, !pending.isEmpty else { return }
    var sent = false
    let scene = pending.count < 2 ? nil : snapshot
    let placed = pending.map { (scene?.place($0.key) ?? Int.max, $0.key, $0.value) }
    for (_, id, report) in placed.sorted(by: { $0.0 < $1.0 }) {
      guard let scroll = report.view, views[id] === scroll, let snapshot,
        snapshot.header.session == report.session,
        snapshot.header.generation == report.publicationGeneration,
        snapshot.node(id)?.generation == report.target.generation
      else { continue }
      var target = report.target
      var offset = report.offset
      var maximum = report.maximum
      var across = report.across
      // The surviving clip still owes its new range if a revision arrived
      // before the flush or while the worker was full. Never replay a jump.
      let revised = snapshot.header.revision != target.revision
      let rangeChanged = scroll.reportedRange.map { $0 != (across, maximum) } ?? false
      if revised {
        guard report.interactive || rangeChanged else { continue }
        target = ExactSceneTarget(
          revision: snapshot.header.revision, node: id, generation: target.generation)
      }
      // Several resizes can share one revision without moving the clip.
      if revised || rangeChanged || !report.interactive {
        let axis = scroll.mainAxis()
        guard axis.valid else { continue }
        offset = axis.offset
        maximum = axis.maximum
        across = axis.across
      }
      setAppScrollInteractive(session, report.interactive)
      if postAppScrolled(
        session, report.session, report.publicationGeneration, &target, offset, maximum,
        report.completed && !revised)
      {
        sent = true
        scroll.lastReportedOffset = offset
        scroll.reportedRange = (across, maximum)
        scrollReports.postedCount += 1
      } else if macCoreOffMain && (!report.completed || rangeChanged) {
        // A refused jump may still owe the worker its new range.
        var retry = report
        retry.completed = false
        scrollReports.pending[id] = retry
        scrollReports.needsFlushAfterDrain = true
      }
    }
    setAppScrollInteractive(session, false)
    if sent { take() }
  }
}
