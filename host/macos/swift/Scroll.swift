import AppKit
import QuartzCore

@MainActor func updateAppScrollExtent(
  _ view: NSView, _ extent: @autoclosure () -> CGSize, paneSize: CGSize? = nil,
  extentDirty: Bool = true, place: () -> Void = {}
) {
  guard let scroll = view as? SceneScrollView else { return place() }
  let reuse = !extentDirty && scroll.measuredPort != .zero
  if !reuse, scroll.deferredDisplays != nil { scroll.needsLayout = true }
  scroll.updateExtent(
    reuse ? scroll.flippedDoc.frame.size : extent(), paneSize: paneSize, place: place)
}

final class FlippedDocumentView: NSView {
  weak var scrollOwner: SceneScrollView?
  var pendingOrder: [NSView]?
  override var isFlipped: Bool { true }

  override func hitTest(_ point: NSPoint) -> NSView? {
    guard let rows = pendingOrder else { return super.hitTest(point) }
    // Deferred rows never overlap vertically. Let the candidate row test the clip point.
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

  // Disjoint rows need no layer reorder during a drag. Hover resumes at rest.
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

@MainActor func macScrollPath(_ view: NSView) -> some Sequence<NSView> {
  sequence(first: view) { $0.enclosingScrollView }.dropFirst()
}

@MainActor func macScrollOwner(_ view: NSView) -> SceneScrollView? {
  macScrollPath(view).first { $0 is SceneScrollView } as? SceneScrollView
}

extension NSClipView {
  // Core and snap offsets start at rest, where AppKit includes the leading insets.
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
    guard documentView != nil else { return super.scroll(to: newOrigin) }
    let eps = 1 / macRasterScale(self, window?.backingScaleFactor ?? 2)
    let range = scrollRange
    var p = newOrigin
    if p.x < range.minX && p.x > range.minX - eps { p.x = range.minX }
    if p.x > range.maxX && p.x < range.maxX + eps { p.x = range.maxX }
    if p.y < range.minY && p.y > range.minY - eps { p.y = range.minY }
    if p.y > range.maxY && p.y < range.maxY + eps { p.y = range.maxY }
    super.scroll(to: p)
  }
}

// Coalesce clip reports between run-loop callbacks (LLP 1172.002 E1, LLP 1252).
final class SceneScrollView: NSScrollView, MacAccessibilityLeaf {
  var nodeId: UInt32
  var incarnation: UInt64 = 1
  weak var host: SessionView?
  let flippedDoc = FlippedDocumentView(frame: .zero)
  var rowImages: MacRowImages?
  var sectionHeaders = MacSectionHeaders()
  fileprivate var lastClipOffset = CGPoint.zero
  fileprivate var reportedRange: (across: Bool, maximum: Double)?
  fileprivate(set) var movedGeneration: UInt32?
  private var geometryDepth = 0
  fileprivate var adjustingGeometry: Bool { geometryDepth > 0 }
  fileprivate var lastReportedOffset = 0.0
  var stripReader = MacStripReader()
  var reportAxis: UInt32 = 0
  var snapAxis: UInt32 = 0
  var isLiveScrolling = false {
    didSet {
      if oldValue != isLiveScrolling, let session = host?.session {
        setAppScrollActive(session, isLiveScrolling)
      }
      rowImages?.active = isLiveScrolling
      if isLiveScrolling {
        inspectorReader = MacInspectorReader()
        stripReader.cancel()
      } else {
        wheelLive = false
        settleTimer?.invalidate()
        knob = nil
        pendingPosition = nil
        listAnchor?.liveStart = nil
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

    // Mouse-up can deliver the last drag or a layout jump under a stationary pointer.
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
  private var canRestoreKnob: Bool { pendingPosition == nil && placement?.end != .held }
  private var nodeGeneration: UInt32? { host?.snapshot?.node(nodeId)?.generation }

  var wheelState = MacWheelState()
  private var quietReveal = false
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
    let top, endSlack: CGFloat
    var liveStart: (insets: ListInsets, reading: Bool)?

    func follows(remaining: CGFloat) -> Bool {
      endSlack > 0 && remaining < endSlack
    }
  }
  private var listAnchor: ListAnchor?
  private var placement: MacAppliedPlacement?
  /// A movement outside a gesture sent its epoch notice and awaits its report.
  fileprivate var movementNoticed = false
  private var roundedClip: (mask: CAShapeLayer, radius: CGFloat, border: NSEdgeInsets)?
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
    let center = NotificationCenter.default
    center.addObserver(
      self, selector: #selector(handleBoundsDidChange), name: NSView.boundsDidChangeNotification,
      object: clip)
    center.addObserver(
      self, selector: #selector(handleWillStartLiveScroll),
      name: NSScrollView.willStartLiveScrollNotification, object: self)
    center.addObserver(
      self, selector: #selector(handleDidEndLiveScroll),
      name: NSScrollView.didEndLiveScrollNotification, object: self)
  }

  required init?(coder: NSCoder) {
    preconditionFailure("create SceneScrollView programmatically")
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
      if !isLiveScrolling { handleWillStartLiveScroll(nil) }
      super.scrollWheel(with: event)
      if wheelLive { scheduleDeferredSettle(0.12) }
      return
    }
    // After release only momentum can still use the saved parent.
    if !wheelState.dragging && momentum.isEmpty && wheelState.parentIncarnation != nil {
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
    } else if wheelState.unsentBegan != nil {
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
    // Wait for primary padding so a smaller inset cannot clamp the old document.
    policyPending =
      placing && primary
      && !NSEdgeInsetsEqual(
        scrollPolicy?.content ?? NSEdgeInsets(), next?.content ?? NSEdgeInsets())
    scrollPolicy = next
    if policyPending { return }
    geometryDepth += 1
    defer { geometryDepth -= 1 }
    applyNavigationInsets(previous: documentPadding, replacingPolicy: true)
    refreshReportedRange()
  }

  var visibleDocumentTop: CGFloat { contentView.scrollPosition.y + documentCredit.top }

  private func listInsets(_ top: CGFloat) -> ListInsets {
    ListInsets(top: top, credit: documentCredit.top, inset: contentView.contentInsets.top)
  }

  private func readingStart(_ top: CGFloat) -> (insets: ListInsets, reading: Bool) {
    let insets = listInsets(top)
    let offset = pendingPosition?.offset ?? contentView.scrollPosition.y
    let atEnd =
      pendingPosition?.following ?? (contentView.bounds.minY >= contentView.scrollRange.maxY)
    return (insets, !atEnd && offset > insets.gap)
  }

  var inspectorReader = MacInspectorReader()
  private var primary = false
  private var creditLimit = NSEdgeInsets()
  private var readsInset = false
  private var documentPadding = NSEdgeInsets()
  private var navigationGeneration: UInt32?
  private var navigationRows = 0

  // Keep the actual offset inside the follow tolerance, excluding elastic overscroll.
  private func listPosition(sameCount: Bool = true, mayClamp: Bool = false) -> ListPosition? {
    guard let anchor = listAnchor else { return nil }
    let range = contentView.scrollRange
    let origin = contentView.bounds.minY
    let atEnd = range.height > 0 && origin >= range.maxY - 1e-7
    let following = sameCount && (atEnd || anchor.follows(remaining: range.maxY - origin))
    let offset = min(range.height, max(0, origin - range.minY))
    guard following || (mayClamp && offset > 0) else { return nil }
    return ListPosition(
      generation: anchor.generation, rows: listRowCount, offset: offset, limit: range.height,
      bottom: contentView.contentInsets.bottom, following: following)
  }

  // Save the clip before AppKit lays out a resize with the previous padding.
  private struct ClipPosition {
    var origin: CGPoint
    var offsetY: CGFloat
    var readerY: CGFloat?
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
    geometryDepth += 1
    defer { geometryDepth -= 1 }
    defer {
      beforeResize = nil
      if primary { recoverInspectorReader() }
      navigationGeneration = primary ? listAnchor?.generation : nil
      navigationRows = listRowCount
    }
    // At fixed pane size, only a content change invalidates a clamped reader.
    if let saved = beforeResize, !saved.paneResized {
      let growth = padding.top - documentPadding.top + padding.bottom - documentPadding.bottom
      if saved.extentChange.width != 0 || saved.extentChange.height != growth {
        inspectorReader = MacInspectorReader()
      }
    }
    // A wider pane can change safe area under an inspector even at fixed padding.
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
    geometryDepth += 1
    defer { geometryDepth -= 1 }
    // Attachment can reset automatic insets. Restore only an existing primary reader.
    let previous = primary && !automaticallyAdjustsContentInsets ? documentPadding : nil
    super.viewDidMoveToWindow()
    if window == nil && isLiveScrolling { isLiveScrolling = false }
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
    geometryDepth += 1
    defer { geometryDepth -= 1 }
    if primary, geometryDepth == 1, beforeResize == nil, automaticallyAdjustsContentInsets {
      inspectorReader.beforeInsetChange(self)
    }
    // Compensate for automatic insets before AppKit tiles a fixed track.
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
      if primary && beforeResize == nil && geometryDepth == 1 { recoverInspectorReader() }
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

  // Report range changes on resize without waking a steady list for position alone.
  private func refreshReportedRange() {
    guard let host else { return }
    if let pending = host.scrollReports.pending[nodeId], pending.view === self {
      let axis = mainAxis()
      let last = (pending.across, pending.maximum, pending.offset)
      guard last != (axis.across, axis.maximum, axis.offset) else { return }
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
    // Keep manual control while padding reads an inset, even at zero.
    let extra = scrollPolicy?.content ?? NSEdgeInsets()
    let automatic =
      primary && !readsInset && NSEdgeInsetsEqual(creditLimit, NSEdgeInsets())
      && scrollPolicy?.manual != true && NSEdgeInsetsEqual(extra, NSEdgeInsets())
    let safe = primary ? safeAreaInsets : NSEdgeInsets()
    // Negative margins move safe area into scrollable padding up to the full inset.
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
        listAnchor?.liveStart = readingStart(previous.top)
      }
      // Moving clearance between edges can leave the range unchanged.
      if update || policy, inset.top != clip.top || inset.bottom != clip.bottom,
        pendingPosition == nil, navigationRows == listRowCount
      {
        // AppKit can clamp a reader without the reader choosing to follow the end.
        pendingPosition = listPosition(mayClamp: inset.top + inset.bottom < clip.top + clip.bottom)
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
    // New rows can replace padding at fixed size. A credit change alone keeps the pin.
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
    // Preserve distance from rest without counting space moved into padding twice.
    let y =
      (replacingPolicy && top == 0) || (listAnchor != nil && saved.visibleTop <= previous.top)
      ? range.minY + saved.offsetY : saved.origin.y + top
    // Detect reader motion before the new top inset shifts the origin.
    let reader =
      keepListY ? nil : inspectorReader.recover(self, from: saved.readerY ?? saved.offsetY)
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

  // A discrete wheel starts the gesture directly. A trackpad can continue it.
  @objc private func handleWillStartLiveScroll(_ notification: Notification?) {
    guard host?.views[nodeId] === self else { return }
    if !wheelLive { movedGeneration = nil }
    if host?.scrollReports.pending[nodeId]?.completed == true {
      host?.flushMacScrollReports(finishedOnly: true)
      guard host?.views[nodeId] === self else { return }
    }
    settleTimer?.invalidate()
    if !wheelLive { beginScrollGesture() }
    wheelLive = notification == nil
    let event = NSApp.currentEvent
    knob = event?.type == .leftMouseDown ? KnobPosition(self, event: event) : nil
  }

  // Key repeat and wheel steps have no matching live-scroll end notification.
  func revealPosition(_ point: CGPoint) {
    // Core needs an end crossing before the next append, even inside the quiet interval.
    quietReveal =
      (listAnchor?.endSlack ?? 0) <= 0
      || leavesMeasuredEnd(at: contentView.scrollPosition.y) == leavesMeasuredEnd(at: point.y)
    contentView.scrollToPosition(point)
    reflectScrolledClipView(contentView)
    quietReveal = false
    guard !isLiveScrolling, let host, host.scrollReports.due[nodeId] == .quiet else { return }
    scheduleDeferredSettle(0.1)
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
          self.handleDidEndLiveScroll(nil)
        } else if !self.isLiveScrolling, host.scrollReports.due[self.nodeId] == .quiet {
          host.flushMacScrollSettled(self)
        }
      }
    }
    settleTimer = timer
    RunLoop.main.add(timer, forMode: .common)
  }

  @objc private func handleBoundsDidChange(_ notification: Notification) {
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
        guard canRestoreKnob else { return }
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
    if !adjustingGeometry {
      pendingPosition = nil
      if !isLiveScrolling {
        // Wheel and key events can move the reader outside a live scroll.
        inspectorReader = MacInspectorReader()
        if !quietReveal && !movementNoticed {
          movementNoticed = beginScrollGesture(live: false)
        }
      } else if let end = placement?.end, end != .none {
        placement?.end = leavesMeasuredEnd(at: contentView.scrollPosition.y) ? .left : .held
      }
    }
    // Ignore initial pixel alignment. Viewport measurement requests its own report.
    if adjustingGeometry, !isLiveScrolling, reportedRange == nil,
      lastClipOffset == .zero, mainAxis().position == .zero
    {
      return
    }
    host?.enqueueMacScroll(
      self, allowQuiet: isLiveScrolling || quietReveal, interactive: isLiveScrolling)
  }

  func requestedTop(_ y: CGFloat, in range: CGRect, scale: CGFloat) -> CGFloat {
    let remaining = range.maxY - y
    guard y > range.minY, remaining > 0, remaining * scale <= 0.5,
      listAnchor?.follows(remaining: remaining) == true
    else { return y }
    return range.maxY
  }

  // The worker may have prepared a different band while the clip stayed still.
  func reportResumedClip(viewportChanged: Bool = false) {
    guard viewportChanged || listAnchor != nil else { return }
    host?.enqueueMacScroll(self, allowQuiet: false, interactive: false)
    host?.scrollReports.needsFlushAfterDrain = true
  }

  func leavesMeasuredEnd(at offset: CGFloat) -> Bool {
    let pixel = 1 / (window?.backingScaleFactor ?? 2)
    return contentView.scrollRange.height - offset > pixel + 1e-6
  }

  func discardDeferredPlacement(leavingEnd: Bool) {
    host?.deferredWrites.remove(self)
    // A reveal uses the new layout. Consume its placement without moving the clip twice.
    if isLiveScrolling { _ = takePlacement(leavingEnd: leavingEnd) }
    pendingPosition = nil
    listAnchor?.liveStart = nil
  }

  // Combine changes before moving the clip. An insertion can cancel a padding change.
  private func readingShift(_ displacement: CGFloat) -> CGFloat {
    guard let listAnchor, nodeGeneration == listAnchor.generation else { return 0 }
    // A later change in toolbar clearance keeps the pin even after a keyed edit.
    if let pin = pendingPosition, pin.following, pin.bottom != contentView.contentInsets.bottom {
      return 0
    }
    guard let start = listAnchor.liveStart else { return displacement }
    let current = listInsets(listAnchor.top)
    guard start.insets != current else { return displacement }
    // An append makes the old end a reading position until the user moves.
    let wasLastRow =
      pendingPosition.map { $0.rows < listRowCount && $0.offset == $0.limit } ?? false
    guard pendingPosition?.following != true, start.reading || wasLastRow,
      (pendingPosition?.offset ?? contentView.scrollPosition.y) > start.insets.gap,
      pendingPosition != nil || contentView.bounds.minY < contentView.scrollRange.maxY
    else { return 0 }
    // AppKit has already moved the clip by the change in content inset.
    return displacement + (current.firstRow - start.insets.firstRow)
  }

  @objc private func handleDidEndLiveScroll(_ notification: Notification?) {
    guard isLiveScrolling else { return }
    let ownsView = host?.views[nodeId] === self
    if !ownsView || (movedGeneration != nil && movedGeneration != nodeGeneration) {
      movedGeneration = nil
      if ownsView { host?.clearMacScrollReports(for: nodeId) }
      isLiveScrolling = false
      return
    }
    // Settlement owns a pending end. Restoring the knob first would cancel it.
    let target = canRestoreKnob ? knob?.target(contentView) : nil
    knob = nil
    if let target { moveClip(to: target) }
    finishScrollSettle(scripted: false)
  }

  /// A scripted settlement can request alignment even without a live gesture.
  func finishScrollSettle(scripted: Bool = true) {
    let placed = takePlacement(resting: true)
    let shift = readingShift(placed.shift)
    let align = scripted || movedGeneration != nil || shift != 0
    let original = pendingPosition.flatMap { $0.generation == nodeGeneration ? $0 : nil }
    if placed.end {
      moveToMeasuredEnd()
    } else if let original, original.following, shift == 0,
      original.rows != listRowCount || original.limit != contentView.scrollRange.height
        || original.bottom != contentView.contentInsets.bottom
    {
      if let session = host?.session, appListRows(session, nodeId, nil) == listRowCount {
        moveToMeasuredEnd()
      }
    } else if original != nil || shift != 0 {
      shiftReadingRow(contentView.scrollPosition, by: shift, from: original?.offset)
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
    // Safe edges can make an otherwise fitting strip scroll. Keyed lists stay vertical.
    let strip = docSize.width > port.width + 0.5 && docSize.height <= port.height + 0.5
    let across =
      reportAxis == 0
      ? listAnchor == nil && (strip || (range.width > 0.5 && range.height <= 0.5))
      : reportAxis == 1
    let maxVal = across ? range.width : range.height
    // Exclude elastic overscroll from the report.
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

  // Each Delta carries the cumulative displacement since the run began (LLP 1172.002.001 D2).
  private func takePlacement(resting: Bool = false, leavingEnd: Bool? = nil) -> (
    shift: Double, end: Bool
  ) {
    guard var state = placement, state.generation == nodeGeneration else { return (0, false) }
    defer { placement = state }
    if resting && state.gesture {
      state.gesture = false
      answerPlacement(state)
    }
    guard let row = appListPlacementRow(host?.snapshot, nodeId), row.sequence > state.sequence
    else {
      state.end = .none
      state.deferred = nil
      return (0, false)
    }
    let stale = row.kind == 0 && row.input_epoch < state.epoch
    if state.deferred?.run != row.run { state.deferred = nil }
    if isLiveScrolling && !resting && leavingEnd == nil && !stale {
      if row.kind != 0 { state.end = .none } else if state.end == .none { state.end = .held }
      if row.kind == 1, state.deferred == nil {
        state.deferred = (row.run, contentView.scrollPosition.y)
      }
      return (0, false)
    }
    // A reader who moved more than a viewport has left the anchor's window.
    let left = leavingEnd ?? (state.end == .left)
    let distance = state.deferred.map { abs(contentView.scrollPosition.y - $0.offset) } ?? 0
    let cancelled = row.kind == 0 ? stale || left : distance > contentView.bounds.height
    state.deferred = nil
    state.end = .none
    var shift = 0.0
    if !cancelled && row.kind != 0 {
      shift = Double(row.total) - (state.run == row.run ? state.total : 0)
      (state.run, state.total) = (row.run, Double(row.total))
    }
    state.sequence = row.sequence
    answerPlacement(state, sequence: row.sequence, cancelled: cancelled)
    return (shift, !cancelled && row.kind == 0)
  }

  // Only live gestures need a separate rest notice for their input epoch.
  @discardableResult func beginScrollGesture(live: Bool = true) -> Bool {
    if live { isLiveScrolling = true }
    guard listAnchor != nil, var state = placement, state.generation == nodeGeneration else {
      return false
    }
    state.epoch &+= 1
    state.gesture = live
    state.end = .none
    placement = state
    answerPlacement(state)
    return true
  }

  /// Answer after acceptance of the revision, before reporting the clip it moved.
  private func answerPlacement(
    _ state: MacAppliedPlacement, sequence: UInt32 = 0, cancelled: Bool = false
  ) {
    host?.scrollReports.answers.append(
      MacPlacementAnswer(
        view: self, node: nodeId, generation: state.generation, sequence: sequence,
        epoch: state.epoch,
        run: sequence == 0 ? 0 : state.run, applied: sequence == 0 ? 0 : state.total,
        cancelled: cancelled))
    host?.armMacScrollFlush()
  }

  private func shiftReadingRow(_ position: CGPoint, by shift: Double, from offset: CGFloat? = nil) {
    let y = offset ?? position.y
    if y > 0 { moveReadingRow(x: position.x, y: y + shift) }
  }

  private func moveReadingRow(x: CGFloat, y: CGFloat) {
    geometryDepth += 1
    defer { geometryDepth -= 1 }
    let y = max(0, min(contentView.scrollRange.height, y))
    guard y != contentView.scrollPosition.y else { return }
    contentView.scrollToPosition(CGPoint(x: x, y: y))
    reflectScrolledClipView(contentView)
  }

  func updateExtent(_ size: CGSize, paneSize: CGSize? = nil, place: () -> Void = {}) {
    geometryDepth += 1
    defer { geometryDepth -= 1 }
    // NSClipView fills spare space. Filling it twice adds toolbar height to the range.
    let target = CGSize(
      width: size.width.isFinite ? max(0, size.width) : 0,
      height: size.height.isFinite ? max(0, size.height) : 0)
    let resized = paneSize.map { $0 != bounds.size } ?? false
    let restore = resized ? inspectorReader.beforeResize(self) : nil
    let prev = flippedDoc.frame.size
    // A replacement can have the same estimated height with a different row count.
    var endSlack = 0.0
    let rows = host?.session.map { appListRows($0, nodeId, &endSlack) } ?? 0
    let previous = listAnchor
    if rows > 0 || endSlack > 0, let snapshot = host?.snapshot,
      let generation = snapshot.node(nodeId)?.generation
    {
      // The first spacer or row starts at the resolved top padding.
      let first = snapshot.firstChild(nodeId).flatMap { snapshot.node($0) }
      if placement?.generation != generation { placement = .init(generation: generation) }
      listAnchor = ListAnchor(
        generation: generation, top: CGFloat(first?.y ?? 0), endSlack: endSlack)
    } else {
      listAnchor = nil
    }
    let placed = listAnchor == nil ? (shift: 0.0, end: false) : takePlacement()
    let retained = previous != nil && previous?.generation == listAnchor?.generation
    if !retained { movementNoticed = false }
    var padding = 0.0
    var correction = retained ? placed.shift : 0
    if retained, let previous, let current = listAnchor {
      padding = current.top - previous.top
      listAnchor?.liveStart = previous.liveStart
      if padding != 0, previous.liveStart == nil {
        if isLiveScrolling {
          listAnchor?.liveStart = readingStart(previous.top)
        } else if !primary {
          correction = readingStart(previous.top).reading ? correction + padding : 0
        }
      }
    }
    let continued = rows > 0 && retained
    let sameCount = continued && rows == listRowCount
    let replacesPadding = rows > listRowCount && padding < 0
    // Keep the reader across appends that collapse a header and clamp the clip.
    let reading = continued && rows > listRowCount && pendingPosition?.following == false
    if !sameCount && !reading { pendingPosition = nil }
    if isLiveScrolling, pendingPosition == nil,
      replacesPadding || (sameCount && target.height < prev.height)
    {
      pendingPosition = listPosition(sameCount: sameCount, mayClamp: true)
    }
    listRowCount = rows
    if resized || prev != target {
      stripReader.prepare(
        self, pane: paneSize, document: target, previous: prev,
        eligible: !primary && listAnchor == nil)
    }
    if prev != target || correction != 0 || padding != 0 {
      let position = contentView.scrollPosition
      // Use Core’s end request for both the append and the sheet’s bottom clearance.
      let growingList = continued && (target.height > prev.height || replacesPadding)
      let end = growingList && sameCount ? listPosition() : nil
      if primary && !isLiveScrolling {
        beforeResize = ClipPosition(self, following: growingList ? (placed.end || end != nil) : nil)
        beforeResize?.extentChange = CGSize(
          width: target.width - prev.width, height: target.height - prev.height)
      }
      // Grow first to avoid clamping, except at the origin where pixel alignment can scroll.
      let expanded =
        position == .zero
        ? prev
        : CGSize(width: max(prev.width, target.width), height: max(prev.height, target.height))
      if expanded != prev { flippedDoc.frame.size = expanded }
      place()
      if target != expanded { flippedDoc.frame.size = target }
      if correction != 0 {
        // Keep the unclamped destination and edge flags until navigation settles credit.
        beforeResize?.origin.y += correction
        if !primary || padding == 0 { shiftReadingRow(position, by: correction) }
      } else if isLiveScrolling {
        pendingPosition = pendingPosition ?? end
      } else if end != nil {
        moveToMeasuredEnd()
      }
      let cur = contentView.bounds.origin
      let clamped = contentView.constrainBoundsRect(contentView.bounds).origin
      let originClamped = abs(clamped.x - cur.x) > 0.5 || abs(clamped.y - cur.y) > 0.5
      if originClamped { moveClip(to: clamped) }
      if originClamped || padding != 0 || (abs(prev.height - target.height) > 1.0 && cur.y > 0.5)
        || (abs(prev.width - target.width) > 1.0 && cur.x > 0.5)
      {
        host?.enqueueMacScroll(self, allowQuiet: false, interactive: false)
      }
    } else {
      // A pane-only resize can clamp the clip against the previous insets.
      if primary, !isLiveScrolling, resized, !automaticallyAdjustsContentInsets {
        beforeResize = ClipPosition(self)
      }
      place()
    }
    if placed.end {
      inspectorReader = MacInspectorReader()
      moveToMeasuredEnd()
      beforeResize?.top = false
      beforeResize?.bottom = true
    } else if let restore {
      moveReadingRow(x: contentView.scrollPosition.x, y: restore + placed.shift)
      // Settle the new clearance from the restored row. Keep horizontal edge intent.
      beforeResize?.origin.y = contentView.bounds.minY
      beforeResize?.offsetY = contentView.scrollPosition.y
      beforeResize?.top = false
      beforeResize?.bottom = false
    }
    if resized, let point = stripReader.destination(contentView) { moveClip(to: point) }
    if resized { beforeResize?.paneResized = true }
    if resized || placed.shift != 0 {
      let readerY = inspectorReader.afterResize(contentView, shift: placed.shift)
      beforeResize?.readerY = readerY
    }
    if prev != target || (previous == nil) != (listAnchor == nil) {
      refreshReportedRange()
    }
    // A stationary clip may miss the first measured rows or a larger viewport.
    let viewport = size.height > 0 ? bounds.size : .zero
    guard viewport != measuredPort else { return }
    measuredPort = viewport
    guard viewport.width > 0, viewport.height > 0, let session = host?.session else { return }
    var lo = 0.0
    var hi = 0.0
    if !queryAppScrollQuiet(session, nodeId, &lo, &hi) { reportResumedClip(viewportChanged: true) }
  }

  // Clip at the padding edge.
  func applyRoundedClip(radius: CGFloat, border: NSEdgeInsets) {
    guard radius > 0 else {
      guard roundedClip != nil else { return }
      layer?.mask = nil
      roundedClip = nil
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
    placement = nil
    movementNoticed = false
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

extension SessionView {
  func enqueueMacScroll(_ scroll: SceneScrollView, allowQuiet: Bool, interactive: Bool) {
    let id = scroll.nodeId
    guard views[id] === scroll, let snapshot, let node = snapshot.node(id) else { return }
    if interactive { editorIdle.activity() }
    let header = snapshot.header
    let axis = scroll.mainAxis()
    guard axis.valid else { return }
    let offset = axis.offset
    let previous = scroll.lastClipOffset
    // Leave a moving row before reuse. A range change alone can leave it in place.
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
    // Keep pending motion live across repeated changes of geometry during a drag.
    let reports = scrollReports
    let prior = interactive ? nil : reports.pending[id]
    let same =
      prior?.view === scroll && prior?.session == header.session
      && prior?.publicationGeneration == header.generation
      && prior?.target.generation == node.generation
    let live = interactive || (scroll.isLiveScrolling && same && prior?.interactive == true)
    var completed = false
    if !interactive && !scroll.isLiveScrolling {
      let listEnd = scroll.listRowCount > 0 && axis.maximum > 0 && offset == axis.maximum
      if node.flags & SceneFlag.scrollCompletion != 0 || listEnd {
        completed =
          scroll.movedGeneration == node.generation
          || (same && prior?.target.revision == header.revision && prior?.completed == true)
      }
      scroll.movedGeneration = nil
    }
    if allowQuiet && !completed, let session {
      var q = reports.quiet[id]
      if q?.revision != header.revision || q?.bounds != scroll.bounds.size {
        var lo = 0.0
        var hi = 0.0
        let ok = queryAppScrollQuiet(session, id, &lo, &hi)
        q = (header.revision, scroll.bounds.size, ok ? lo : 1, ok ? hi : -1)
        reports.quiet[id] = q
      }
      if let q, offset >= q.lo && offset <= q.hi {
        // A jump widens the quiet interval. Anticipate its edge only inside the document.
        let last = scroll.lastReportedOffset
        let next = min(axis.maximum, max(0, offset + delta))
        // Refill before the projected step needs views beyond the mounted edge.
        let leavingEdge =
          (q.lo <= 0 && next > q.hi) || (q.hi >= axis.maximum && next < q.lo)
        let refill =
          macCoreOffMain && interactive && !axis.across
          && (leavingEdge || abs(next - last) >= 0.45 * scroll.contentView.bounds.height)
          && ((delta > 0 && offset >= last && q.hi < axis.maximum)
            || (delta < 0 && offset <= last && q.lo > 0))
        if !refill && reports.pending[id] == nil {
          reports.due[id] = .quiet
          reports.quietHitCount += 1
          return
        }
      }
    }
    reports.due[id] = live ? .interactive : nil
    reports.pending[id] = MacScrollReport(
      view: scroll, session: header.session, publicationGeneration: header.generation,
      target: ExactSceneTarget(revision: header.revision, node: id, generation: node.generation),
      offset: offset, maximum: axis.maximum, across: axis.across, interactive: live,
      completed: completed)
    armMacScrollFlush()
  }

  func flushMacScrollReports(finishedOnly: Bool = false) {
    var sent = flushMacListPlacements()
    defer { if sent { take() } }
    let reports = scrollReports
    // Live reports can coalesce. A refused answer holds the matching position.
    var pending = reports.pending
    if finishedOnly && pending.count > 1 && pending.values.contains(where: { $0.interactive }) {
      pending = pending.filter { !$0.value.interactive }
      for id in pending.keys { reports.pending[id] = nil }
    } else {
      reports.cancel()
    }
    for answer in reports.answers where pending[answer.node] != nil {
      reports.pending[answer.node] = pending.removeValue(forKey: answer.node)
    }
    guard let session, !pending.isEmpty else { return }
    let scene = pending.count < 2 ? nil : snapshot
    let placed = pending.map { (scene?.place($0.key) ?? Int.max, $0.key, $0.value) }
    for (_, id, report) in placed.sorted(by: { $0.0 < $1.0 }) {
      guard let scroll = report.view, views[id] === scroll, let snapshot,
        snapshot.header.session == report.session,
        snapshot.header.generation == report.publicationGeneration,
        snapshot.node(id)?.generation == report.target.generation
      else { continue }
      var (offset, maximum, across) = (report.offset, report.maximum, report.across)
      // After a revision, send changed ranges and finish reported gestures. Drop stale jumps.
      let revised = snapshot.header.revision != report.target.revision
      let rangeChanged = scroll.reportedRange.map { $0 != (across, maximum) } ?? false
      let owesPosition = rangeChanged || scroll.movementNoticed
      guard !revised || report.interactive || owesPosition else { continue }
      var target = ExactSceneTarget(
        revision: snapshot.header.revision, node: id, generation: report.target.generation)
      // Several resizes can share one revision without moving the clip.
      if revised || rangeChanged || !report.interactive {
        let axis = scroll.mainAxis()
        guard axis.valid else { continue }
        (offset, maximum, across) = (axis.offset, axis.maximum, axis.across)
      }
      setAppScrollInteractive(session, report.interactive)
      if postAppScrolled(
        session, report.session, report.publicationGeneration, &target, offset, maximum,
        report.completed && !revised)
      {
        sent = true
        scroll.movementNoticed = false
        scroll.lastReportedOffset = offset
        scroll.reportedRange = (across, maximum)
        reports.postedCount += 1
      } else if macCoreOffMain && (!report.completed || owesPosition) {
        // A refused jump may still owe the worker its new range.
        var retry = report
        retry.completed = false
        reports.pending[id] = retry
        reports.needsFlushAfterDrain = true
      }
    }
    setAppScrollInteractive(session, false)
  }
}
