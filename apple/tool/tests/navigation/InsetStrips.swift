private final class StripScroll: UIScrollView {
  var horizontalMoves: [CGFloat] = []
  override var contentOffset: CGPoint {
    didSet {
      if contentOffset.x != oldValue.x { horizontalMoves.append(contentOffset.x) }
    }
  }
  var simulateDrag = false
  override var isDragging: Bool { simulateDrag || super.isDragging }
}

private final class ResizingStrip: ViewportScroll {
  enum Motion: CaseIterable { case idle, returnedToStart, moved, tracking, dragging, decelerating }
  var originWrites = 0
  override var contentOffset: CGPoint {
    didSet { originWrites += 1 }
  }
  var motion = Motion.idle
  override var isTracking: Bool { motion == .tracking || super.isTracking }
  override var isDragging: Bool { motion == .dragging || super.isDragging }
  override var isDecelerating: Bool { motion == .decelerating || super.isDecelerating }
}

extension Snapshot {
  @MainActor fileprivate func publish(
    _ host: SessionView, node: UInt32 = 11, left: Float, top: Float
  ) {
    let row = ExactSceneScrollPosition(node: node, axes: 3, left: left, top: top)
    let writes = ScrollPositionWrites(Revision(scroll_positions: [row]), self)
    position = row
    writes.apply(to: host)
  }
}

extension FoldHostProbeMain {
  static func nestedStrip(_ parent: UIScrollView, controller: UIViewController) {
    let host = SessionView(frame: parent.bounds)
    host.snapshot?.header.revision = 9
    let width = parent.bounds.width
    let strip = StripScroll(frame: CGRect(x: 0, y: parent.bounds.minY, width: width, height: 48))
    parent.addSubview(strip)
    defer { strip.removeFromSuperview() }
    strip.contentSize = CGSize(width: width + 256, height: 48)
    host.views[11] = strip
    host.locateScrollInset(11, under: parent)
    let parentInset = parent.adjustedContentInset
    let band = parent.safeAreaInsets.right
    check(band >= 84 && parentInset.right == 0, "expected an unpaid right band")
    func sample(_ cover: Bool, _ right: CGFloat, _ reason: String) {
      host.applyScrollInsets(cover: cover, barChanges: [])
      strip.layoutIfNeeded()
      check(
        strip.adjustedContentInset.right == right,
        "\(reason): expected \(right), got \(strip.adjustedContentInset.right)")
      check(
        strip.contentInsetAdjustmentBehavior == (cover ? .never : .automatic),
        "\(reason): unexpected adjustment policy")
      check(parent.adjustedContentInset == parentInset, "nested strip changed its parent")
      check(
        strip.adjustedContentInset.top == 0 && strip.adjustedContentInset.bottom == 0,
        "the strip consumed a vertical inset")
      check(
        strip.contentInset == .zero && strip.verticalScrollIndicatorInsets == .zero,
        "the host wrote an extra inset")
      check(
        strip.automaticallyAdjustsScrollIndicatorInsets
          && strip.horizontalScrollIndicatorInsets == .zero,
        "nested strip changed the native indicator")
    }
    sample(false, band, "mounted strip")
    strip.frame.size.width = width - band
    sample(false, 0, "inside the safe area")
    strip.frame.size.width = width
    sample(false, band, "full width again")
    strip.setContentOffset(CGPoint(x: 90, y: 0), animated: false)
    sample(true, 0, "cover")
    sample(false, band, "return from cover")
    check(strip.contentOffset.x == 90, "returning to automatic adjustment moved the reader")
    strip.contentSize.width = width
    sample(false, 0, "exact fit")
    strip.contentSize.width += 256
    sample(false, band, "late overflow")
    strip.setContentOffset(CGPoint(x: 256 + band, y: 0), animated: false)
    sample(true, 0, "end to cover")
    check(strip.contentOffset.x == 256, "cover did not keep the last card visible")
    sample(false, band, "end from cover")
    check(strip.contentOffset.x == 256 + band, "the last card moved under the right band on return")
    host.terms.overlap.right = Float(band)
    host.applyScrollInsets(cover: true, barChanges: [])
    strip.layoutIfNeeded()
    check(
      strip.adjustedContentInset.right == band && strip.contentOffset.x == 256 + band,
      "cover lost the reported end clearance")
    strip.horizontalMoves.removeAll()
    sample(false, band, "return with reported clearance")
    check(
      strip.horizontalMoves.isEmpty,
      "reported clearance moved the reader through \(strip.horizontalMoves)")
    check(strip.contentOffset.x == 256 + band, "the same clearance was applied twice")
    strip.contentSize.width = width
    host.applyScrollInsets(cover: false, barChanges: [])
    strip.layoutIfNeeded()
    check(strip.adjustedContentInset.right == band, "exact fit lost reported clearance")
    strip.contentSize.width += 256
    sample(false, band, "overflow with reported clearance")
    host.terms.overlap.right = 0
    host.applyScrollInsets(cover: true, barChanges: [])
    strip.setContentOffset(CGPoint(x: 256, y: 0), animated: false)
    strip.simulateDrag = true
    sample(false, band, "return during a drag")
    check(strip.contentOffset.x == 256, "release of the safe area moved a live drag")
    strip.simulateDrag = false
    host.retireScrollInset(11, strip, keepingDisplay: false)
    host.views[12] = host.views.removeValue(forKey: 11)
    host.reportsTerms = false
    host.locateScrollInset(12, under: parent)
    sample(false, band, "reused without scroll reports")
    sample(true, 0, "cover before growth")
    strip.setContentOffset(CGPoint(x: 256, y: 0), animated: false)
    let previous = ViewportScrollInsets.Position(strip)
    strip.contentSize.width += 44
    host.applyScrollInsets(cover: false, barChanges: [], positions: [12: previous])
    strip.layoutIfNeeded()
    check(strip.contentOffset.x == 300 + band, "simultaneous growth lost the last card")
    sample(true, 0, "cover before shrink")
    strip.setContentOffset(CGPoint(x: 200, y: 0), animated: false)
    let interior = ViewportScrollInsets.Position(strip)
    strip.contentSize.width = width + 40
    strip.horizontalMoves.removeAll()
    host.applyScrollInsets(cover: false, barChanges: [], positions: [12: interior])
    strip.layoutIfNeeded()
    check(
      strip.contentOffset.x == 40 + band && strip.horizontalMoves.allSatisfy { $0 <= 40 + band },
      "shrink wrote beyond the new end: \(strip.horizontalMoves)")
    strip.contentSize.width = width + 300
    let old = controller.additionalSafeAreaInsets
    defer {
      controller.additionalSafeAreaInsets = old
      parent.window?.layoutIfNeeded()
    }
    controller.additionalSafeAreaInsets.left = 44
    parent.window?.layoutIfNeeded()
    strip.layoutIfNeeded()
    let left = strip.safeAreaInsets.left
    check(left >= 44 && strip.adjustedContentInset.left == left, "missing leading clearance")
    host.applyScrollInsets(cover: true, barChanges: [])
    strip.setContentOffset(CGPoint(x: 90, y: 0), animated: false)
    host.applyScrollInsets(cover: false, barChanges: [])
    strip.layoutIfNeeded()
    check(
      strip.adjustedContentInset.left == left && strip.contentOffset.x + left == 90,
      "return moved the reading position relative to the leading edge")
    host.reportsTerms = true
    host.terms.overlap.right = Float(band)
    host.applyScrollInsets(cover: true, barChanges: [])
    strip.setContentOffset(CGPoint(x: 90, y: 0), animated: false)
    strip.horizontalMoves.removeAll()
    sample(false, band, "both edges change")
    check(
      strip.horizontalMoves == [90 - left],
      "the reported right edge disturbed the leading origin: \(strip.horizontalMoves)")
    paidStrip(parent, controller: controller, left: left, right: band)
    compactStrip()
  }

  static func paidStrip(
    _ parent: UIScrollView, controller: UIViewController, left: CGFloat, right: CGFloat
  ) {
    let host = SessionView(frame: parent.bounds)
    host.snapshot?.header.revision = 9
    let width = parent.bounds.width - left - right
    let group = UIView(
      frame: CGRect(x: left, y: parent.bounds.minY + 100, width: width, height: 48))
    parent.addSubview(group)
    defer { group.removeFromSuperview() }
    func mount(_ id: UInt32, size: CGSize) -> ResizingStrip {
      let scroll = ResizingStrip(frame: group.bounds)
      scroll.tag = Int(id)
      scroll.contentSize = size
      group.addSubview(scroll)
      host.views[id] = scroll
      host.locateScrollInset(id, under: group)
      return scroll
    }
    let previousTag = parent.tag
    parent.tag = 12
    defer { parent.tag = previousTag }
    host.views[12] = parent
    var strip = mount(11, size: CGSize(width: width + 40, height: 48))
    host.locateScrollInset(12, under: parent.superview!)
    host.sideCredit = ExactSafeAreaInsets(top: 0, right: Float(right), bottom: 0, left: Float(left))
    func apply(_ cover: Bool = false) {
      host.applyScrollInsets(cover: cover, barChanges: [])
      strip.layoutIfNeeded()
    }
    apply()
    check(
      strip.frame.minX == -left && strip.bounds.width == parent.bounds.width,
      "the safe-width strip clipped the next card")
    check(
      strip.adjustedContentInset.left == left && strip.adjustedContentInset.right == right
        && strip.contentOffset.x == -left, "the strip lost its start")
    check(
      strip.horizontalScrollIndicatorInsets.right + strip.safeAreaInsets.right == right,
      "the indicator lost its side inset")
    check(strip.contentSize.width + right - strip.bounds.width + left == 40, "travel changed")
    let port = CGRect(x: left, y: 100, width: width, height: 48)
    check(strip.accessibilityFrame == port, "a wider view changed the accessible strip")
    strip.contentOffset.x = 21 - left
    apply()
    check(strip.contentOffset.x == 21 - left, "a repeated pass moved the reader")
    // A rotation can make the same cards taller and wider before the pane moves.
    for (start, kept, expected) in [(40.0, true, 110.0), (40.0, false, 40.0), (21.0, true, 21.0)] {
      strip.contentOffset.x = start - left
      let prior = ViewportScrollInsets.Position(strip, sameChildren: kept)
      strip.contentSize = CGSize(width: width + 110, height: 72)
      group.frame.size.height = 72
      strip.frame = strip.stripFrame(group.bounds)
      host.applyReportedInsets([11: prior])
      let x = strip.contentOffset.x + strip.adjustedContentInset.left
      check(x == expected, "taller gallery misplaced reader at \(x)")
      group.frame.size.height = 48
      strip.frame = strip.stripFrame(group.bounds)
      strip.contentSize = CGSize(width: width + 40, height: 48)
      apply()
    }
    // At 3x, a one-pixel inset falls between two layout units.
    let previous = controller.additionalSafeAreaInsets
    let pixel = 1 / parent.traitCollection.displayScale
    let originalMode = parent.contentInsetAdjustmentBehavior
    for mode in [originalMode, .always] {
      parent.contentInsetAdjustmentBehavior = mode
      for extra in [(pixel, CGFloat(0)), (0, pixel), (pixel, pixel), (0, 0)] {
        controller.additionalSafeAreaInsets.left = previous.left + extra.0
        controller.additionalSafeAreaInsets.right = previous.right + extra.1
        parent.window?.layoutIfNeeded()
        let safe = parent.safeAreaInsets
        let clip = parent.bounds.width - safe.left - safe.right
        group.frame.origin.x = safe.left
        group.frame.size.width = clip
        strip.frame = stripBacking(strip, group.bounds)
        host.sideCredit?.left = Float((safe.left * 64).rounded() / 64)
        host.sideCredit?.right = Float((safe.right * 64).rounded() / 64)
        apply()
        check(
          abs(strip.bounds.width - parent.bounds.width) < 0.001,
          "a pixel of side clearance clipped the gallery")
        check(
          abs(strip.contentOffset.x + strip.adjustedContentInset.left - 21) < 0.001
            && abs(strip.accessibilityFrame.width - clip) < 0.001,
          "a fractional edge moved the gallery reader or accessible clip")
      }
    }
    parent.contentInsetAdjustmentBehavior = originalMode
    apply()
    host.sideCredit?.left -= 1.0 / 64
    apply()
    check(strip.frame == group.bounds, "a missing layout unit counted as full clearance")
    host.sideCredit?.left = Float(left)
    host.paddingQueries = 0
    apply()
    check(host.paddingQueries == 2, "repeated gallery clearance reads: \(host.paddingQueries)")
    for id in UInt32(13)...19 {
      let sibling = ViewportScroll(frame: group.bounds.offsetBy(dx: 0, dy: CGFloat(id - 12) * 48))
      sibling.contentSize = strip.contentSize
      sibling.tag = Int(id)
      group.addSubview(sibling)
      host.views[id] = sibling
      host.locateScrollInset(id, under: group)
    }
    host.paddingQueries = 0
    apply()
    check(host.paddingQueries == 9, "eight galleries must share one parent reading")
    for id in UInt32(13)...19 {
      let sibling = host.views.removeValue(forKey: id)!
      check(sibling.bounds.width == parent.bounds.width, "sibling lost the shared clearance")
      host.retireScrollInset(id, sibling, keepingDisplay: false)
      sibling.removeFromSuperview()
    }
    let writes = strip.originWrites
    let tall = parent.contentSize.height
    for height in [parent.bounds.height, parent.bounds.height / 2, tall] {
      parent.contentSize.height = height
      apply()
      check(parent.contentSize.height == height, "unexpected list height")
      check(
        strip.frame.minX == -left && strip.bounds.width == parent.bounds.width,
        "a fitting list clipped the gallery at the safe edge")
      check(
        strip.contentOffset.x + strip.adjustedContentInset.left == 21
          && strip.accessibilityFrame == port,
        "list height changed the gallery reader or accessible area")
    }
    check(strip.originWrites == writes, "list height rewrote the gallery offset")
    // A wider document lets UIKit add side insets that the list pays in padding.
    // Returning to the original width withdraws both contributions in one pass.
    let originalWidth = parent.contentSize.width
    parent.contentSize.width = parent.bounds.width + 1
    apply()
    check(strip.frame == group.bounds, "a scrolling parent lent its horizontal clearance")
    parent.contentSize.width = originalWidth
    host.queries.removeAll()
    apply()
    check(host.queries == [12, 11], "the strip needs one update after its parent")
    check(strip.contentOffset.x == 21 - left, "the gallery lost its reader on return")
    func checkTravel(_ end: Double) {
      let axis = mainAxis(strip)
      check(
        axis.across && axis.offset == 21 && axis.maximum == end && axis.inset == left,
        "the wider backing hid horizontal travel")
    }
    checkTravel(40)
    strip.contentSize.width = parent.bounds.width + 40
    apply()
    checkTravel(Double(strip.contentSize.width - width))
    strip.contentSize.width = width + 40
    apply()
    checkTravel(40)
    // A split can withdraw its side bands before the new window width arrives.
    for together in [false, true] {
      func crossWindow(_ move: CGFloat? = nil, resize: Bool = false) {
        let credit = host.sideCredit
        host.sideCredit = nil
        if !together { apply() }
        var rect = group.bounds
        rect.size.width = strip.contentSize.width - 1
        strip.frame = strip.stripFrame(rect)
        apply()
        check(strip.contentOffset.x == 1, "the interim width did not clamp the reader")
        strip.frame = group.bounds
        if resize { strip.contentSize.width += 8 }
        if let move { strip.contentOffset.x = move }
        host.sideCredit = credit
        apply()
      }
      strip.contentOffset.x = 21 - left
      crossWindow()
      check(
        strip.contentOffset.x == 21 - left,
        together
          ? "a simultaneous width change lost the reader"
          : "the interim strip width became the reading position")
      crossWindow(12)
      check(strip.contentOffset.x == 12 - left, "a new scroll lost to an earlier position")
      strip.contentOffset.x = 40 - left
      crossWindow()
      check(strip.contentOffset.x == 40 - left, "a clamped strip lost its last card")
      strip.contentOffset.x = 21 - left
      crossWindow(resize: true)
      check(strip.contentOffset.x == 1 - left, "a replacement extent inherited the old position")
      strip.contentSize.width = width + 40
    }
    // A compact window may finish with no side bands on either edge.
    let credit = host.sideCredit
    for interim in [CGFloat(1), 0] {
      for start in [CGFloat(21), 40] {
        strip.contentOffset.x = start - left
        host.sideCredit = nil
        apply()
        strip.frame.size.width = strip.contentSize.width - interim
        apply()
        check(strip.contentOffset.x == interim, "expected an interim UIKit clamp")
        strip.frame.size.width = strip.contentSize.width - 10
        apply()
        check(strip.contentOffset.x == 10, "compact strip lost the reader during resize")
        strip.frame.size.width = width - 28
        apply()
        let expected: CGFloat = start == 40 ? 68 : start
        check(
          strip.contentOffset.x == expected,
          "compact strip lost the reader at \(start), got \(strip.contentOffset.x)")
        strip.frame = group.bounds
        host.sideCredit = credit
        apply()
      }
    }
    // A second widening can hide a swipe by clamping both the old and
    // the new position to the same point before the next inset report.
    for motion in ResizingStrip.Motion.allCases {
      func resize(travel: CGFloat) {
        var frame = group.bounds
        frame.size.width = strip.contentSize.width - travel
        strip.frame = stripBacking(strip, frame)
        // The gesture ends before the inset report can observe it.
        strip.motion = .idle
        apply()
      }
      strip.contentOffset.x = 21 - left
      host.sideCredit = nil
      apply()
      resize(travel: 10)
      check(strip.contentOffset.x == 10, "expected a partial clamp")
      strip.motion = motion
      let expected: CGFloat
      switch motion {
      case .idle: expected = 21
      case .returnedToStart, .moved:
        expected = motion == .moved ? 4 : 0
        strip.contentOffset.x = expected
      case .tracking, .dragging, .decelerating: expected = 0
      }
      resize(travel: 0)
      check(strip.contentOffset.x == 0, "expected a full clamp")
      resize(travel: 68)
      check(
        strip.contentOffset.x == expected,
        "after \(motion) expected \(expected), got \(strip.contentOffset.x)")
      strip.frame = group.bounds
      host.sideCredit = credit
      apply()
    }
    // A sidebar can change width without ever releasing the safe edge.
    func resizeSidebar(_ travel: CGFloat, expected: CGFloat, move: CGFloat? = nil) {
      controller.additionalSafeAreaInsets.left = 44 + travel - 40
      parent.window?.layoutIfNeeded()
      let side = parent.safeAreaInsets.left
      group.frame.origin.x = side
      group.frame.size.width = parent.bounds.width - side - right
      host.sideCredit?.left = Float(side)
      strip.frame = stripBacking(strip, group.bounds)
      if let move { strip.contentOffset.x = move - strip.adjustedContentInset.left }
      apply()
      let actual = strip.contentOffset.x + strip.adjustedContentInset.left
      // The side contribution crosses the bridge as a Float.
      let tolerance: CGFloat = travel == travel.rounded() ? 0 : 0.001
      check(
        abs(strip.adjustedContentInset.left - (travel == 0 ? 0 : side)) <= tolerance
          && abs(mainAxis(strip).maximum - Double(travel)) <= Double(tolerance),
        "expected a moving side inset and \(travel) points of travel")
      check(
        abs(actual - expected) <= tolerance,
        "sidebar resize expected \(expected) at \(travel) points of travel, got \(actual)")
    }
    for start in [CGFloat(0), 21, 40] {
      strip.contentOffset.x = start - left
      // A clamped reader can coincide with the last card for one frame.
      for travel in [
        CGFloat(10), 16, 21, 22, 40, 56, 40, 0, 10, 21, 21 + pixel, 22, 0, pixel,
        28 + pixel * 2, 29 + pixel * 2, 40,
      ] {
        resizeSidebar(travel, expected: start == 40 ? travel : min(start, travel))
        let settled = strip.originWrites
        apply()
        check(strip.originWrites == settled, "idle gallery wrote its offset at \(travel)")
      }
    }
    // When the sidebar gives the gallery an exact fit, both requests leave
    // the native offset unchanged. Only the horizontal one replaces the card.
    let requests = Snapshot()
    requests.publish(host, left: 21, top: 0)
    resizeSidebar(0, expected: 0)
    requests.publish(host, left: 21, top: 14)
    resizeSidebar(40, expected: 21)
    resizeSidebar(0, expected: 0)
    let settled = strip.originWrites
    requests.publish(host, left: 0, top: 14)
    check(strip.originWrites == settled, "a gallery reset rewrote the fitted offset")
    resizeSidebar(40, expected: 0)
    // The same width change on an ordinary vertical list belongs to UIKit.
    let list = mount(13, size: CGSize(width: group.bounds.width, height: 800))
    apply()
    var narrow = group.bounds
    narrow.size.width -= 40
    list.frame = stripBacking(list, narrow)
    let native = list.contentOffset
    let listWrites = list.originWrites
    apply()
    check(
      list.contentOffset == native && list.originWrites == listWrites,
      "gallery moved a vertical list")
    host.retireScrollInset(13, list, keepingDisplay: false)
    host.views[13] = nil
    list.removeFromSuperview()
    // A new gallery can mount while the sidebar is closed.
    for requested in [false, true] {
      resizeSidebar(0, expected: 0)
      host.retireScrollInset(11, strip, keepingDisplay: false)
      strip.removeFromSuperview()
      strip = mount(11, size: group.bounds.size)
      apply()
      if requested { Snapshot().publish(host, left: 0, top: 0) }
      resizeSidebar(40, expected: 0)
    }
    for moved in [CGFloat(4), 0] {
      strip.contentOffset.x = 21 - left
      resizeSidebar(10, expected: 10)
      strip.contentOffset.x = moved - strip.adjustedContentInset.left
      resizeSidebar(16, expected: moved)
      resizeSidebar(40, expected: moved)
    }
    strip.contentOffset.x = 21 - left
    resizeSidebar(0, expected: 0)
    resizeSidebar(40, expected: 4, move: 4)
    strip.contentOffset.x = 21 - left
    group.clipsToBounds = true
    apply()
    check(strip.frame == group.bounds && strip.contentOffset.x == 21, "a group clip was ignored")
    group.clipsToBounds = false
    strip.contentOffset.x = 40
    apply()
    check(strip.contentOffset.x == 40 - left, "the last card drifted")
    apply(true)
    check(strip.frame == group.bounds && strip.contentOffset.x == 40, "cover kept the extension")
    host.sideCredit = nil
    apply()
    check(strip.frame == group.bounds, "a matching fixed gutter was borrowed")
    host.sideCredit = .init(top: 0, right: Float(right), bottom: 0, left: Float(left))
    host.padding.right = Float(right)
    apply()
    check(strip.frame == group.bounds, "a strip with its own side credit expanded")
    host.padding.right = 0
    strip.frame.size.width -= 8
    apply()
    check(
      strip.frame == group.bounds.inset(by: .init(top: 0, left: 0, bottom: 0, right: 8)),
      "a narrow strip reached the side band")
    strip.frame = group.bounds
    strip.contentSize.width = width
    apply()
    check(strip.frame == group.bounds, "an exact fit gained a scrolling axis")
    check(!mainAxis(strip).across, "an exact fit reported a horizontal axis")
    parent.addSubview(strip)
    defer { strip.removeFromSuperview() }
    strip.frame = group.frame
    strip.contentSize.width = parent.bounds.width + 40
    apply()
    check(
      strip.frame.minX == 0 && strip.bounds.width == parent.bounds.width,
      "a direct strip stopped at the safe edge")
    check(
      strip.adjustedContentInset.left == left && strip.adjustedContentInset.right == right,
      "a direct strip counted the same inset twice")
    check(
      strip.contentInset == .zero && strip.horizontalScrollIndicatorInsets == .zero,
      "a direct strip overrode native adjustment")
    host.retireScrollInset(11, strip, keepingDisplay: false)
    check(strip.frame == group.frame, "a recycled view kept its extension")
  }
}

private final class MovingList: UIScrollView {
  var policyWrites = 0
  var originChanges = 0
  override var contentInsetAdjustmentBehavior: UIScrollView.ContentInsetAdjustmentBehavior {
    didSet { policyWrites += 1 }
  }
  override var contentOffset: CGPoint {
    didSet { if oldValue != contentOffset { originChanges += 1 } }
  }
}

extension SessionView {
  func chrome(_ route: UInt32) -> (bar: UInt8, mode: UInt8, scroll: UInt32)? {
    switch route {
    case 71: return (1, 2, 11)
    case 73, 74: return (1, 0, 11)
    default: return nil
    }
  }
}

extension FoldHostProbeMain {
  // The old reader is at the end. Only the list can request following
  // appended rows. Clearance alone still keeps the last row in view.
  private static func appendedRows() {
    for growth: CGFloat in [0, 80] {
      for (top, bottom): (CGFloat, CGFloat) in [(0, 32), (16, 16), (32, 0)] {
        let host = SessionView(frame: CGRect(x: 0, y: 0, width: 320, height: 400))
        host.snapshot?.header.revision = 9
        let list = UIScrollView(frame: host.bounds)
        host.addSubview(list)
        host.views[11] = list
        host.locateScrollInset(11, under: host)
        list.contentSize = CGSize(width: 320, height: 1000)
        list.contentOffset.y = 600
        let saved = ViewportScrollInsets.Position(list)
        host.terms.overlap.top = Float(top)
        host.terms.overlap.bottom = Float(bottom)
        host.padding = host.terms.overlap
        list.contentSize.height += top + bottom + growth
        host.applyReportedInsets([11: saved])
        let expected = 600 + top + (growth == 0 ? bottom : 0)
        check(list.contentOffset.y == expected, "clearance followed appended rows")
        check(list.contentInset == .zero, "the appended rows duplicated the safe area")
        check(list.verticalScrollIndicatorInsets.bottom == bottom, "the last row hid the indicator")
        host.applyReportedInsets()
        check(list.contentOffset.y == expected, "the repeated sample moved the reader")
      }
    }
  }

  private static func appendedCards() {
    for growth: CGFloat in [0, 80] {
      for (left, right): (CGFloat, CGFloat) in [(0, 84), (42, 42), (84, 0)] {
        let host = SessionView(frame: CGRect(x: 0, y: 0, width: 320, height: 140))
        host.snapshot?.header.revision = 9
        let strip = UIScrollView(frame: host.bounds)
        let native = UIScrollView(frame: host.bounds)
        for port in [strip, native] {
          host.addSubview(port)
          port.contentSize = CGSize(width: 920, height: 140)
          port.contentOffset.x = 600
        }
        host.views[11] = strip
        host.locateScrollInset(11, under: host)
        let saved = ViewportScrollInsets.Position(strip)
        native.contentSize.width += growth
        strip.contentSize.width += left + right + growth
        host.terms.overlap.left = Float(left)
        host.terms.overlap.right = Float(right)
        host.padding = host.terms.overlap
        host.applyReportedInsets([11: saved])
        let expected = native.contentOffset.x + left + (growth == 0 ? right : 0)
        check(
          strip.contentOffset.x == expected,
          "clearance followed appended cards: expected \(expected), got \(strip.contentOffset.x)")
        check(strip.contentInset == .zero, "the cards duplicated the safe area")
        check(strip.horizontalScrollIndicatorInsets.right == right, "last card hid the indicator")
        host.applyReportedInsets()
        check(strip.contentOffset.x == expected, "the repeated sample moved the strip")
      }
    }
  }

  private static func changedLeadingInsets() {
    let host = SessionView(frame: CGRect(x: 0, y: 0, width: 466, height: 678))
    host.snapshot?.header.revision = 9
    let list = MovingList(frame: host.bounds)
    list.contentSize = CGSize(width: 1200, height: 1800)
    host.addSubview(list)
    host.views[11] = list
    host.locateScrollInset(11, under: host)
    host.applyReportedInsets()
    list.contentInset.top = 24
    list.contentOffset = CGPoint(x: 90, y: 206)
    for top: CGFloat in [82, 24, 0, 24] {
      let saved = ViewportScrollInsets.Position(list)
      // Model UIKit moving the reader with the bar before the new extent arrives.
      list.contentInset.top = top
      list.contentInset.left = top / 2
      let expected = CGPoint(x: 90 - top / 2, y: 230 - top)
      list.contentOffset = expected
      list.originChanges = 0
      host.terms.overlap.bottom = Float(top + 8)
      host.applyReportedInsets([11: saved])
      check(
        list.contentOffset == expected && list.originChanges == 0,
        "trailing clearance undid the native adjustment")
      check(list.contentInset.bottom == top + 8, "trailing clearance was skipped")
    }
    // A detached list loses its native band. The last owner can still
    // report it until the next controller mounts and supplies its own.
    let saved = ViewportScrollInsets.Position(list)
    list.contentInset.top = 0
    list.contentInset.left = 0
    list.contentOffset = CGPoint(x: 90, y: 230)
    list.originChanges = 0
    host.terms.overlap.top = 24
    host.terms.overlap.left = 12
    host.applyReportedInsets([11: saved])
    check(
      list.contentInset.top == 24 && list.contentInset.left == 12 && list.originChanges == 0
        && list.contentOffset == CGPoint(x: 90, y: 230),
      "an interim owner band undid UIKit's move")
    list.contentInset.top += 24
    list.contentInset.left += 12
    list.contentOffset = saved.offset
    host.terms.overlap = ExactSafeAreaInsets()
    host.applyReportedInsets()
    check(
      list.contentOffset == saved.offset && list.contentInset.top == 24
        && list.contentInset.left == 12,
      "returning the band to UIKit moved the list")
  }

  private static func returningBar() {
    let host = SessionView(frame: CGRect(x: 0, y: 0, width: 320, height: 400))
    host.snapshot?.header.revision = 9
    let list = StripScroll(frame: host.bounds)
    list.contentSize = CGSize(width: 320, height: 1000)
    host.addSubview(list)
    host.views[11] = list
    host.locateScrollInset(11, under: host)
    list.contentOffset.y = 240
    let prior = ViewportScrollInsets.Position(list)
    // UIKit moved the origin before the document gained the same padding.
    list.contentInset.top = 80
    list.contentOffset.y = 160
    host.padding.top = 80
    list.contentSize.height += 80
    host.applyReportedInsets([11: prior])
    check(list.contentOffset.y == 240, "top padding counted the bar twice")

    list.contentOffset.y = 680
    let last = ViewportScrollInsets.Position(list)
    list.contentOffset.y = 620
    list.simulateDrag = true
    host.restoreBarReader(list, last)
    check(list.contentOffset.y == 620, "the returning bar moved a drag")
    list.simulateDrag = false
    host.restoreBarReader(list, last)
    check(list.contentOffset.y == 680, "the returning bar lost the end")
    list.contentSize.height += 80
    host.restoreBarReader(list, last)
    check(list.contentOffset.y == 680, "the returning bar followed an append")

    // The frame changes while the old padding and inset still apply. By
    // the time the host removes the padding, the bar has gone away.
    list.contentOffset.y = 240
    let leaving = ViewportScrollInsets.Position(list)
    list.contentInsetAdjustmentBehavior = .never
    list.contentInset.top = 0
    list.contentOffset.y = 320
    host.padding.top = 0
    list.contentSize.height -= 80
    host.applyReportedInsets([11: leaving])
    check(list.contentOffset.y == 240, "removing padding counted the departing bar twice")
  }

  private static func returningList() {
    let host = SessionView(frame: CGRect(x: 0, y: 0, width: 374, height: 565))
    host.snapshot?.header.revision = 9
    let pane = SceneContent(frame: host.bounds)
    pane.tag = 73
    host.addSubview(pane)
    let list = ResizingStrip(frame: pane.bounds)
    pane.addSubview(list)
    host.views[11] = list
    host.locateScrollInset(11, under: pane)
    host.applyReportedInsets()
    func resize(_ width: CGFloat, _ height: CGFloat, _ content: CGFloat, visit: UInt64 = 42) {
      host.entryByNode[73] = ProbeEntry(
        column: width == 374 ? 0 : 3, modal_group: width == 374 ? 4 : 0, visit: visit)
      let prior = ViewportScrollInsets.Position(list)
      list.contentSize = CGSize(
        width: max(width, prior.size.width), height: max(content, prior.size.height))
      list.frame.size = CGSize(width: width, height: height)
      list.contentSize = CGSize(width: width, height: content)
      host.applyReportedInsets([11: prior])
    }
    for start: CGFloat in [0, 26, 69, 108] {
      resize(374, 565, 673)
      list.contentOffset.y = start
      resize(280, 564, 597)
      check(list.contentOffset.y == min(33, start), "list exceeded the shorter document")
      resize(374, 565, 673)
      check(
        list.contentOffset.y == start, "the returning list lost \(start) at \(list.contentOffset.y)"
      )
    }
    list.contentOffset.y = 69
    resize(280, 564, 550)
    resize(374, 565, 673)
    check(list.contentOffset.y == 69, "a fitting inspector lost the reader")
    let requests = Snapshot()
    requests.publish(host, left: 0, top: 69)
    resize(280, 564, 550)
    check(list.contentOffset.y == 0, "a short inspector scrolled beyond its contents")
    host.views[12] = UIScrollView()
    Snapshot().publish(host, node: 12, left: 0, top: 0)
    host.views[12] = nil
    requests.publish(host, left: 14, top: 69)
    resize(374, 565, 673)
    check(list.contentOffset.y == 69, "an unrelated request lost the inspector row")
    resize(280, 564, 550)
    requests.publish(host, left: 14, top: 0)
    resize(374, 565, 673)
    check(
      list.contentOffset.y == 0,
      "restored the inspector over an explicit reset at \(list.contentOffset.y)")
    list.contentOffset.y = 69
    resize(300, 564, 550)
    resize(280, 564, 597)
    check(list.contentOffset.y == 33, "the narrower inspector lost its recovered travel")
    resize(374, 565, 673)
    check(list.contentOffset.y == 69, "an intermediate width replaced the reader")
    for final: CGFloat in [0, 34] {
      list.contentOffset.y = 69
      resize(280, 564, 597)
      for depth: CGFloat in [34, 15, 48, 0, final] {
        let paid = min(depth, 20)
        host.terms.overlap.bottom = Float(depth)
        host.padding.bottom = Float(paid)
        resize(280, 564, 597 + paid)
        check(list.adjustedContentInset.bottom == depth - paid, "charged inspector padding twice")
        check(list.verticalScrollIndicatorInsets.bottom == depth, "covered the inspector indicator")
        check(list.contentOffset.y == 33 + depth, "lost the last row during inspector padding")
      }
      host.terms.overlap.bottom = 0
      host.padding.bottom = 0
      resize(374, 565, 673)
      check(
        list.contentOffset.y == 69, "inspector padding lost the reader at \(list.contentOffset.y)")
    }
    resize(280, 564, 550)
    host.terms.overlap.bottom = 34
    host.padding.bottom = 20
    resize(280, 564, 570)
    check(list.contentOffset.y == 20, "an inset did not recover travel from a fitting list")
    host.terms.overlap.bottom = 0
    host.padding.bottom = 0
    resize(374, 565, 673)
    check(list.contentOffset.y == 69, "lost the reader when padding made the inspector scroll")
    list.contentOffset.y = 69
    resize(280, 564, 597)
    resize(374, 565, 673, visit: 43)
    check(list.contentOffset.y == 33, "a new visit inherited the old reader")
    for motion in ResizingStrip.Motion.allCases where motion != .idle {
      list.contentOffset.y = 108
      resize(280, 564, 597)
      list.motion = motion
      if motion == .moved { list.contentOffset.y = 14 }
      if motion == .returnedToStart { list.contentOffset.y = 0 }
      let expected = list.contentOffset.y
      resize(374, 565, 673)
      list.motion = .idle
      check(list.contentOffset.y == expected, "the returning list overrode \(motion)")
    }
    list.contentOffset.y = 108
    resize(280, 564, 597)
    resize(280, 564, 677)
    resize(374, 565, 753)
    check(list.contentOffset.y == 33, "the returning list followed an append")
    list.contentOffset.y = 108
    resize(280, 564, 597)
    resize(280, 564, 637)
    list.contentOffset.y = 73
    resize(374, 565, 713)
    check(list.contentOffset.y == 73, "an append kept the old inspector clamp")

    // The inspector can get taller without reflowing a single row.
    resize(280, 489, 597)
    func changeHeight(_ height: CGFloat, _ expected: CGFloat) {
      var positions: [UInt32: ViewportScrollInsets.Position] = [:]
      host.recordScrollFrame(11, list, &positions)
      list.frame.size.height = height
      host.applyReportedInsets(positions)
      check(
        abs(list.contentOffset.y - expected) < 0.5,
        "inspector height \(height) expected \(expected), got \(list.contentOffset.y)")
    }
    list.contentOffset.y = 69
    changeHeight(564, 33)
    changeHeight(611, 0)
    changeHeight(564, 33)
    changeHeight(489, 69)
    changeHeight(564, 33)
    list.contentOffset.y = 14
    changeHeight(489, 14)
    list.contentOffset.y = 69
    changeHeight(564, 33)
    // Growing the document can precede setting the frame in the same revision.
    var positions = [UInt32(11): ViewportScrollInsets.Position(list)]
    list.contentSize.height += 40
    host.recordScrollFrame(11, list, &positions)
    list.frame.size.height = 620
    host.applyReportedInsets(positions)
    check(list.contentOffset.y == 17, "UIKit did not clamp the new document")
    resize(280, 489, 637)
    check(list.contentOffset.y == 17, "an append during resize restored the previous reader")

    // A local owner can change clearance without publishing a new frame.
    func refreshOwner() {
      host.applyReportedInsets(within: pane)
      let writes = list.originWrites
      host.applyReportedInsets(within: pane)
      check(list.originWrites == writes, "repeated clearance rewrote the origin")
    }
    for keyboard in [false, true] {
      func report(_ depth: CGFloat, _ expected: CGFloat) {
        host.terms.overlap.bottom = keyboard ? 0 : Float(depth)
        host.terms.keyboard.bottom = keyboard ? Float(depth) : 0
        refreshOwner()
        check(list.adjustedContentInset.bottom == depth, "incorrect local clearance")
        check(list.verticalScrollIndicatorInsets.bottom == depth, "incorrect local track inset")
        check(
          abs(list.contentOffset.y - expected) < 0.5,
          "local clearance \(depth) expected \(expected), got \(list.contentOffset.y)")
      }
      for start: CGFloat in [0, 69, 7] {
        resize(374, 565, 673)
        list.contentOffset.y = start
        resize(280, 564, 550)
        for depth: CGFloat in [34, 15, 34, 0, 34, 0] {
          report(depth, min(start, max(0, depth - 14)))
        }
        // The sheet can receive an owner report before it gets its width.
        host.entryByNode[73] = ProbeEntry(column: 0, modal_group: 4, visit: 42)
        host.applyReportedInsets(within: pane)
        resize(374, 565, 673)
        check(list.contentOffset.y == start, "owner change lost the sheet position")
      }
      // Only a reader who started at the end should follow it beyond
      // the distance available in the sheet.
      for start: CGFloat in [69, 108] {
        list.contentOffset.y = start
        resize(280, 564, 550)
        report(180, start == 108 ? 166 : start)
        report(0, 0)
        resize(374, 565, 673)
        check(list.contentOffset.y == start, "lost the reader after keyboard dismissal")
      }
      // A reader who reaches the new end has left the restored row.
      list.contentOffset.y = 7
      resize(280, 564, 550)
      report(34, 7)
      list.contentOffset.y = 20
      refreshOwner()
      resize(374, 565, 673)
      check(list.contentOffset.y == 20, "the sheet overrode a move to the new end")
      report(0, 20)
      list.contentOffset.y = 69
      resize(280, 564, 550)
      report(34, 20)
      list.contentOffset.y = 0
      report(0, 0)
      resize(374, 565, 673)
      check(list.contentOffset.y == 0, "local clearance overrode a move to the top")
    }

    // UIKit can supply all the clearance. No contribution changes in this case.
    let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 280, height: 564))
    let root = UIViewController()
    root.view = host
    window.rootViewController = root
    window.isHidden = false
    defer { window.isHidden = true }
    pane.frame = host.bounds
    list.contentInsetAdjustmentBehavior = .always
    window.layoutIfNeeded()
    let height = host.bounds.height
    let base = list.adjustedContentInset
    // Make the sheet's travel independent of the window's own safe area.
    let sheetHeight = height + 108 - base.top - base.bottom
    let fittingHeight = height - 14 - base.top - base.bottom
    let pixel = 1 / window.traitCollection.displayScale
    for start: CGFloat in [69, 108, 0, 7] {
      resize(374, height, sheetHeight)
      list.contentOffset.y = start - list.adjustedContentInset.top
      resize(280, height, fittingHeight)
      for (top, bottom): (CGFloat, CGFloat) in [
        (0, 34), (0, 15), (0, 34), (0, 0), (0, 34), (0, 0),
        (34, 0), (15, 0), (34, 0), (90, 90), (7, 8), (0, 0),
        (0, 14 + pixel), (14 + pixel, 0), (34 + 2 * pixel, 0), (90 + pixel, 90 - pixel), (0, 0),
      ] {
        root.additionalSafeAreaInsets = UIEdgeInsets(top: top, left: 0, bottom: bottom, right: 0)
        window.layoutIfNeeded()
        host.terms.overlap.top = Float(list.safeAreaInsets.top)
        host.terms.overlap.bottom = Float(list.safeAreaInsets.bottom)
        refreshOwner()
        window.layoutIfNeeded()
        let inset = list.adjustedContentInset
        check(
          abs(inset.top - base.top - top) < 0.001
            && abs(inset.bottom - base.bottom - bottom) < 0.001,
          "lost native inset")
        check(
          list.verticalScrollIndicatorInsets == .zero
            && list.horizontalScrollIndicatorInsets == .zero,
          "duplicated UIKit indicator clearance")
        check(list.contentInset == .zero, "double counted native clearance")
        let distance = list.contentOffset.y + inset.top
        let depth = top + bottom
        let travel = max(0, depth - 14)
        let expected = start == 108 ? travel : min(start, travel)
        check(
          abs(distance - expected) < 0.001,
          "native clearance \(depth) left \(distance) from \(start), expected \(expected)")
      }
      resize(374, height, sheetHeight)
      check(
        abs(list.contentOffset.y + list.adjustedContentInset.top - start) < 0.5,
        "native clearance lost the sheet position")
    }
    resize(280, height, fittingHeight)
    for depth: CGFloat in [34, 15, 34, 0] {
      let paid = min(20, depth)
      host.padding.bottom = Float(paid)
      root.additionalSafeAreaInsets.bottom = depth
      window.layoutIfNeeded()
      host.terms.overlap.bottom = Float(list.safeAreaInsets.bottom)
      resize(280, height, fittingHeight + paid)
      let distance = list.contentOffset.y + list.adjustedContentInset.top
      check(
        abs(distance - min(7, max(0, depth - 14))) < 0.5,
        "padded travel at \(depth) left \(distance)")
    }
  }

  static func rotatingOwner() {
    let rect = CGRect(x: 0, y: 0, width: 844, height: 390)
    let host = SessionView(frame: rect)
    let window = UIWindow(frame: rect)
    window.addSubview(host)
    host.viewport = CGSize(width: 390, height: 844)
    let turn = CGAffineTransform(rotationAngle: .pi / 2)
    check(
      rotatesViewport(from: host.viewport, to: rect.size, transform: turn),
      "a quarter turn lost its window")
    check(
      !rotatesViewport(from: host.viewport, to: rect.size, transform: .identity),
      "a plain resize became a rotation")
    let open = CGSize(width: 951, height: 669)
    let closed = CGSize(width: 466, height: 678)
    check(
      !rotatesViewport(from: open, to: closed, transform: turn)
        && !rotatesViewport(from: closed, to: open, transform: turn.inverted()),
      "a display change became a rotation")
    let controller = UIViewController()
    let page = SceneContent(frame: rect)
    page.tag = 7
    controller.view = page
    let nav = UINavigationController(rootViewController: controller)
    host.navigation[1] = nav
    host.controllers[42] = controller
    nav.view.frame = rect
    host.addSubview(nav.view)
    nav.view.layoutIfNeeded()
    page.host = host
    host.scheduleOwnerReport(page)
    let prior = probe_owner_calls()
    flushWindowOwner(host)
    check(probe_owner_calls() == prior, "ordinary layout forced an owner report")
    UIView.animate(withDuration: 0.3) {
      flushWindowOwner(host)
      check(probe_owner_calls() == prior, "nonrotating resize forced an owner report")
      host.rotatingFrom = host.viewport
      flushWindowOwner(host)
      check(probe_owner_calls() == prior + 1, "rotation waited for the next turn")
      check(
        probe_owner().width == 844 && probe_owner().height == 390, "rotation reported an old size")
    }
    RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.05))
    check(probe_owner_calls() == prior + 1, "rotation submitted a second owner report")
  }

  static func movingScrollGroup() {
    returningList()
    changedLeadingInsets()
    returningBar()
    let host = SessionView(frame: CGRect(x: 0, y: 0, width: 390, height: 844))
    host.snapshot?.header.revision = 9
    host.terms.overlap.top = 64
    let clear = SceneContent(frame: host.bounds)
    let plain = SceneContent(frame: host.bounds)
    clear.tag = 71
    plain.tag = 72
    let opaque = SceneContent(frame: host.bounds)
    opaque.tag = 73
    host.addSubview(opaque)
    host.addSubview(clear)
    host.addSubview(plain)
    let group = UIView(frame: clear.bounds)
    let list = MovingList(frame: group.bounds)
    list.contentSize = CGSize(width: 390, height: 1800)
    group.addSubview(list)
    clear.addSubview(group)
    host.views[11] = list
    host.locateScrollInset(11, under: group)
    var distance: CGFloat = 0
    func inspect(_ owner: SceneContent?, _ label: String) {
      let overlay = owner === clear
      let route = owner.map { UInt32($0.tag) }
      print(
        "group route", label, host.scrollInsets.routes[11] as Any,
        list.contentInsetAdjustmentBehavior.rawValue, list.adjustedContentInset.top,
        list.contentOffset.y)
      check(
        list.contentOffset.y + list.adjustedContentInset.top == distance,
        label + " moved the reader relative to the leading edge")
      check(list.adjustedContentInset.top == (overlay ? 0 : 64), label + " used the wrong bar")
      check(
        list.contentInsetAdjustmentBehavior == (overlay || owner === opaque ? .automatic : .never),
        label + " kept the wrong adjustment policy")
      check(
        host.scrollInsets.routes[11] == .some(route)
          && host.scrollInsets.scrolls[route] == [11]
          && host.scrollInsets.scrolls.count == 1, label + " retained the old route")
    }
    host.applyScrollInsets(cover: true, barChanges: [])
    inspect(clear, "initial")
    distance = 135
    list.contentOffset.y = distance
    group.removeFromSuperview()
    host.applyScrollInsets(cover: true, barChanges: [])
    inspect(clear, "detached group")
    plain.addSubview(group)
    host.applyReportedInsets(within: plain)
    inspect(plain, "local move")
    check(host.scrollInsets.mounted[11] == nil, "scoped report left a pending move")
    clear.addSubview(group)
    host.applyScrollInsets(cover: true, barChanges: [])
    inspect(clear, "window move")
    distance = 30
    list.contentOffset.y = distance
    host.addSubview(group)
    host.applyScrollInsets(cover: true, barChanges: [])
    inspect(nil, "document")
    clear.addSubview(group)
    host.applyReportedInsets(within: clear)
    inspect(clear, "back from document")
    let writes = list.policyWrites
    opaque.addSubview(group)
    list.originChanges = 0
    host.applyReportedInsets(within: opaque)
    inspect(opaque, "same policy")
    check(list.policyWrites == writes && list.originChanges == 1, "redundant adjustment on move")
    clear.addSubview(group)
    host.applyReportedInsets(within: clear)
    inspect(clear, "same policy return")
    distance = 0
    list.contentOffset.y = 0
    plain.addSubview(group)
    host.applyReportedInsets(within: plain)
    inspect(plain, "top edge")
    list.originChanges = 0
    host.applyReportedInsets(within: plain)
    inspect(plain, "repeat")
    check(list.originChanges == 0 && list.policyWrites == writes + 1, "repeated adjustment")

    let window = UIWindow(frame: host.bounds)
    let root = UIViewController()
    root.view = host
    window.rootViewController = root
    root.additionalSafeAreaInsets.top = 32
    window.isHidden = false
    window.layoutIfNeeded()
    distance = 30
    list.contentOffset.y = distance - list.adjustedContentInset.top
    for pane in [clear, plain, clear, plain] {
      pane.addSubview(group)
      window.layoutIfNeeded()
      host.applyReportedInsets(within: pane)
      window.layoutIfNeeded()
      inspect(pane, "windowed move")
      check(list.safeAreaInsets.top >= 32, "missing native safe area")
      if pane === clear {
        check(
          list.adjustedContentInset.top - list.contentInset.top == list.safeAreaInsets.top,
          "transparent bar lost UIKit adjustment")
      }
    }
    window.isHidden = true

    // A scoped report may arrive before either list gets its first policy.
    host.retireScrollInset(11, list, keepingDisplay: false)
    clear.addSubview(group)
    list.contentInsetAdjustmentBehavior = .automatic
    host.locateScrollInset(11, under: group)
    let neighbor = UIScrollView(frame: clear.bounds)
    clear.addSubview(neighbor)
    host.views[12] = neighbor
    host.locateScrollInset(12, under: clear)
    plain.addSubview(group)
    host.queries.removeAll()
    host.applyReportedInsets(within: plain)
    check(
      list.contentInsetAdjustmentBehavior == .never && host.scrollInsets.mounted[11] == nil,
      "moved list missed its first adjustment")
    check(
      host.queries == [11] && host.scrollInsets.mounted[12] == true,
      "scoped move consumed a neighboring mount")
  }
}

extension FoldHostProbeMain {
  static func movingUnreportedGroup() {
    let host = SessionView(frame: CGRect(x: 0, y: 0, width: 390, height: 844))
    host.snapshot?.header.revision = 9
    host.reportsTerms = false
    host.reportsPadding = false
    let window = UIWindow(frame: host.bounds)
    let root = UIViewController()
    root.view = host
    window.rootViewController = root
    root.additionalSafeAreaInsets.top = 32
    let plain = SceneContent(frame: host.bounds)
    let bar = SceneContent(frame: host.bounds)
    plain.tag = 72
    bar.tag = 73
    host.addSubview(plain)
    host.addSubview(bar)
    let lower = SceneContent(frame: host.bounds.offsetBy(dx: 0, dy: 16))
    lower.tag = 74
    host.addSubview(lower)
    let neighbor = MovingList(frame: plain.bounds)
    plain.addSubview(neighbor)
    host.views[12] = neighbor
    host.locateScrollInset(12, under: plain)
    let group = UIView(frame: host.bounds)
    let list = MovingList(frame: group.bounds)
    list.contentSize = CGSize(width: 390, height: 1800)
    group.addSubview(list)
    bar.addSubview(group)
    host.views[11] = list
    host.locateScrollInset(11, under: group)
    window.isHidden = false
    defer { window.isHidden = true }
    window.layoutIfNeeded()
    host.applyScrollInsets(cover: true, barChanges: [])
    window.layoutIfNeeded()
    let top = list.adjustedContentInset.top
    check(top >= 32, "ordinary bar needs native adjustment")
    list.contentOffset.y = 90 - top
    let neighborWrites = neighbor.policyWrites
    neighbor.originChanges = 0
    func apply() {
      host.applyScrollInsets(cover: true, barChanges: [], checkRoutes: true)
      window.layoutIfNeeded()
    }
    func move(_ destination: UIView, _ route: UInt32?) {
      destination.addSubview(group)
      apply()
      let expected = destination === bar ? top : (destination === lower ? top - 16 : 0)
      print(
        "policy move", route as Any, host.scrollInsets.routes[11] as Any,
        list.adjustedContentInset.top, list.contentOffset.y)
      check(
        list.adjustedContentInset.top == expected,
        "ordinary group kept the previous controller's inset")
      check(
        host.scrollInsets.routes[11] == .some(route), "ordinary group stayed in the wrong route")
      check(list.contentOffset.y + expected == 90, "ordinary group drifted")
      check(
        host.queries.isEmpty && host.paddingQueries == 0, "ordinary group queried reported terms")
    }
    group.removeFromSuperview()
    host.locateScrollInset(11, under: group)
    apply()
    check(host.scrollInsets.routes[11] == .some(73), "detached group lost registration")
    plain.addSubview(group)
    host.applyScrollInsets(cover: true, barChanges: [])
    check(host.scrollInsets.routes[11] == .some(73), "unrelated update scanned all lists")
    move(plain, 72)
    move(bar, 73)
    move(host, nil)
    move(bar, 73)
    let policies = list.policyWrites
    move(lower, 74)
    move(bar, 73)
    check(list.policyWrites == policies, "same-policy move rewrote adjustment")
    check(
      neighbor.policyWrites == neighborWrites && neighbor.originChanges == 0,
      "group move disturbed another list")
  }
}

@MainActor func scrollPolicyHook(_ host: SessionView, _ id: UInt32) -> ViewportScrollInsets.Policy?
{
  id == 11 ? host.policy : nil
}

extension FoldHostProbeMain {
  private static func exchangedInsets(_ parent: UIView) {
    let host = SessionView(frame: parent.bounds)
    host.snapshot?.header.revision = 9
    let list = MovingList(frame: parent.bounds)
    list.alwaysBounceHorizontal = true
    list.alwaysBounceVertical = true
    parent.addSubview(list)
    defer { list.removeFromSuperview() }
    parent.layoutIfNeeded()
    host.views[11] = list
    host.locateScrollInset(11, under: parent)
    let band = list.safeAreaInsets
    check(band.right >= 84, "missing controller band during inset exchange")
    host.terms.overlap = ExactSafeAreaInsets(
      top: Float(band.top), right: Float(band.right), bottom: Float(band.bottom),
      left: Float(band.left))
    let width = list.bounds.width - band.left - band.right
    let height = list.bounds.height - band.top - band.bottom
    func reader() -> CGPoint {
      let inset = list.adjustedContentInset
      return CGPoint(x: list.contentOffset.x + inset.left, y: list.contentOffset.y + inset.top)
    }
    for leading: CGFloat in [0, 42, 84] {
      let trailing = 84 - leading
      let margin = UIEdgeInsets(top: leading, left: leading, bottom: trailing, right: trailing)
      func place(_ paid: CGFloat?, append: CGFloat = 0) {
        let prior = ViewportScrollInsets.Position(list)
        if let paid {
          host.policy = nil
          host.used = ExactSafeAreaInsets(
            top: Float(paid), right: Float(84 - paid), bottom: Float(84 - paid), left: Float(paid))
        } else {
          host.policy = .init(content: margin)
          host.used = ExactSafeAreaInsets()
        }
        let extra = paid == nil ? -44 : 40 + append
        list.contentSize = CGSize(width: width + extra, height: height + extra)
        host.applyReportedInsets([11: prior])
        list.layoutIfNeeded()
      }
      for start: CGFloat in [21, 40, 0] {
        place(nil)
        let inset = list.adjustedContentInset
        list.contentOffset = CGPoint(x: start - inset.left, y: start - inset.top)
        let expected = CGPoint(x: start, y: start)
        for paid in [leading, nil, leading, nil] {
          place(paid)
          check(
            reader() == expected,
            "inset exchange moved \(expected) to \(reader()), leading \(leading)")
          let changes = list.originChanges
          host.applyReportedInsets()
          check(changes == list.originChanges, "repeated inset exchange moved the reader")
        }
        if start == 21 && leading == 0 {
          place(12)
          check(reader() == CGPoint(x: 33, y: 33), "leading padding was lost")
          place(nil)
          check(reader() == expected, "returning to trailing insets moved the reader")
        }
        place(leading, append: 73)
        check(reader() == expected, "inset exchange followed appended content: \(reader())")
      }
    }
    // One axis loses a margin. On the other, padding replaces both
    // a margin and ten points of controller clearance.
    host.terms.overlap.top += 10
    host.terms.overlap.left += 10
    for across in [true, false] {
      host.policy = .init(
        mode: .never, content: UIEdgeInsets(top: 12, left: 12, bottom: 0, right: 0))
      host.used = nil
      host.padding = ExactSafeAreaInsets()
      list.contentSize = CGSize(width: width + 100, height: height + 100)
      host.applyReportedInsets()
      let inset = list.adjustedContentInset
      list.contentOffset = CGPoint(x: 21 - inset.left, y: 21 - inset.top)
      let prior = ViewportScrollInsets.Position(list)
      // UIKit moves the leading edge after the extent was sampled.
      list.contentInset.top += 7
      list.contentInset.left += 7
      host.policy = nil
      host.used = ExactSafeAreaInsets(
        top: across ? 0 : 22, right: 0, bottom: 0, left: across ? 22 : 0)
      if across {
        host.padding.left = 10
        list.contentSize.width += 22
      } else {
        host.padding.top = 10
        list.contentSize.height += 22
      }
      host.applyReportedInsets([11: prior])
      check(
        reader() == CGPoint(x: 21, y: 21), "credited inset exchange moved the reader to \(reader())"
      )
    }
  }

  static func exerciseInsetPolicies(_ parent: UIView) {
    appendedRows()
    appendedCards()
    nativeInsets(parent)
    exchangedInsets(parent)
  }

  private static func nativeInsets(_ parent: UIView) {
    let port = ProbeScroll(frame: parent.bounds, collectionViewLayout: UICollectionViewFlowLayout())
    let rows = ProbeRows()
    port.register(UICollectionViewCell.self, forCellWithReuseIdentifier: "row")
    port.dataSource = rows
    port.alwaysBounceVertical = true
    parent.addSubview(port)
    defer {
      port.removeFromSuperview()
      withExtendedLifetime(rows) {}
    }
    parent.layoutIfNeeded()
    port.layoutIfNeeded()
    let host = SessionView(frame: parent.bounds)
    host.snapshot?.header.revision = 9
    host.views[11] = port
    host.locateScrollInset(11, under: parent)
    port.contentInset.top = 3
    let band = port.safeAreaInsets
    check(band.right >= 84, "missing controller side band")
    host.terms.overlap = ExactSafeAreaInsets(
      top: Float(band.top), right: Float(band.right), bottom: Float(band.bottom),
      left: Float(band.left))
    let extra = UIEdgeInsets(top: 20, left: 0, bottom: 10, right: -4)
    let vertical = UIEdgeInsets(top: 6, left: 1, bottom: 5, right: 3)
    let horizontal = UIEdgeInsets(top: 2, left: 4, bottom: 3, right: 1)
    port.contentOffset.y = -port.adjustedContentInset.top
    for mode: UIScrollView.ContentInsetAdjustmentBehavior in [
      .automatic, .never, .always, .scrollableAxes,
    ] {
      host.policy = .init(
        mode: mode, automaticIndicators: false, content: extra, vertical: vertical,
        horizontal: horizontal)
      host.applyReportedInsets()
      port.layoutIfNeeded()
      check(port.contentInsetAdjustmentBehavior == mode, "authored adjustment ignored")
      let actual = port.adjustedContentInset
      check(
        abs(actual.top - band.top - 23) < 0.5 && abs(actual.right - band.right + 4) < 0.5,
        "wrong content share under \(mode.rawValue): \(actual) against \(band)")
      check(abs(port.contentOffset.y + actual.top) < 0.5, "mode moved the leading row")
      check(!port.automaticallyAdjustsScrollIndicatorInsets, "automatic indicator policy still on")
      check(
        port.verticalScrollIndicatorInsets == vertical
          && port.horizontalScrollIndicatorInsets == horizontal,
        "indicator tracks shared a margin")
      let writes = (port.contentWrites, port.indicatorWrites)
      host.applyReportedInsets()
      check((port.contentWrites, port.indicatorWrites) == writes, "repeat rewrote insets")
    }
    // A sibling can still have the previous bar's larger safe area.
    host.policy?.mode = .always
    host.terms.overlap.right = 12
    host.applyReportedInsets()
    check(port.adjustedContentInset.right == 8, "stale native band exceeded the owner")
    host.terms.overlap.right = Float(band.right)
    host.policy = nil
    host.applyReportedInsets()
    check(
      port.contentInsetAdjustmentBehavior == .automatic
        && port.automaticallyAdjustsScrollIndicatorInsets,
      "removing a policy left stale settings")
    check(
      port.contentInset.top == 3 && port.verticalScrollIndicatorInsets == .zero
        && port.horizontalScrollIndicatorInsets == .zero,
      "withdrawal discarded another writer's contribution")
  }
}

extension FoldHostProbeMain {
  static func exerciseSignedClearance(_ host: SessionView, _ list: ViewportScroll) {
    let margin = UIEdgeInsets(top: -14, left: -5, bottom: -21, right: -9)
    host.policy = .init(mode: .never, automaticIndicators: false, content: margin)
    for paid in [false, true] {
      host.padding = paid ? host.terms.overlap : ExactSafeAreaInsets()
      if paid { host.padding.bottom = 140 }
      host.applyReportedInsets()
      list.contentOffset = CGPoint(x: 40, y: 90)
      let queries = host.queries.count
      let edges = host.scrollInsets.applied[11]?.reorder.edges ?? .zero
      var g = [Double](repeating: 0, count: 9)
      check(reorderViewport(list, in: host, &g, credit: edges), "missing signed inset list")
      check(
        Array(g.prefix(4)) == [24, 64, 320, 196],
        "signed margins moved a drop under an obstruction: \(g)")
      check(
        g[4] == (paid ? 76 : 140) && g[5] == (paid ? 465 : 669)
          && g[1] - g[8] - g[4] == -90 && g[7] == -40,
        "visible edges changed native travel: \(g)")
      check(host.queries.count == queries, "a drop queried layout again")
    }
    host.padding = ExactSafeAreaInsets()
    host.policy?.content = UIEdgeInsets(top: 8, left: 6, bottom: 9, right: 4)
    host.applyReportedInsets()
    check(host.scrollInsets.applied[11]?.reorder.edges == .zero, "credited a positive margin")
    host.policy = nil
    host.applyReportedInsets()
    check(host.scrollInsets.applied[11]?.reorder.edges == .zero, "retained a signed margin")
  }
}

private final class TitleLayoutBar: UINavigationBar {
  var requests = 0
  override func setNeedsLayout() {
    requests += 1
    super.setNeedsLayout()
  }
}

extension FoldHostProbeMain {
  static func exerciseTitleLayout() {
    let host = SessionView(frame: CGRect(x: 0, y: 0, width: 390, height: 844))
    let page = UIViewController()
    let content = SceneContent(frame: host.bounds)
    content.tag = 7
    page.view = content
    let nav = UINavigationController(navigationBarClass: TitleLayoutBar.self, toolbarClass: nil)
    nav.viewControllers = [page]
    let bar = nav.navigationBar as! TitleLayoutBar
    bar.prefersLargeTitles = true
    page.navigationItem.largeTitleDisplayMode = .always
    host.controllers[42] = page
    let list = ViewportScroll(frame: content.bounds)
    list.tag = 11
    host.views[11] = list
    content.addSubview(list)
    host.locateScrollInset(11, under: content)
    page.setContentScrollView(list, for: .top)
    bar.requests = 0
    list.frame = CGRect(x: 0, y: 153, width: 390, height: 657)
    check(bar.requests > 0, "contained list clipped the large title without a bar layout")
    bar.requests = 0
    list.frame.size.height -= 40
    check(bar.requests == 0, "bottom clearance invalidated the large title")
    let other = UIScrollView()
    page.setContentScrollView(other, for: .top)
    bar.requests = 0
    list.frame.origin.y = 0
    check(bar.requests == 0, "unselected list invalidated the large title")
  }
}
