import UIKit

private final class RangeProbeScroll: UIScrollView {
  var invalid = false
  override var adjustedContentInset: UIEdgeInsets {
    UIEdgeInsets(top: 0, left: 0, bottom: invalid ? .infinity : 0, right: 0)
  }
}

final class NavigationChecks {
  weak var host: SessionView?
  var stage = 0, ticks = 0, comparisons = 0, failures: [String] = [], finished = false
  var geometry: [[String: Any]] = []
  var geometryComparisons = 0
  weak var originalEntry: UIViewController?
  weak var retiredScroll: UIScrollView?
  weak var insetScroll: UIScrollView?
  var expandedBarHeight: CGFloat = 0
  var replyDeadline: CFTimeInterval = 0
  var firstLateScrollFrame:
    (revision: UInt64, containsLoadingLabel: Bool, loadingVisible: Bool, routeChildren: Int?)?
  var visitsBeforeSelectingOther: Set<UInt64>?
  var reselectScroll: Bool?
  var uncovered = false
  let start = CACurrentMediaTime()
  init(_ host: SessionView) {
    self.host = host
    DispatchQueue.main.async { self.next() }
  }
  func check(_ ok: Bool, _ name: String) {
    comparisons += 1
    if !ok { failures.append("stage \(stage) \(name)") }
  }
  func button(_ name: String) -> UIControl? {
    host?.views.values.compactMap { $0 as? UIControl }.first(where: {
      $0.accessibilityLabel == name
    })
  }
  func press(_ name: String) {
    guard let c = button(name), let w = host?.window else {
      check(false, "control \(name)")
      return
    }
    let r = c.convert(c.bounds, to: w)
    check(w.hitTest(CGPoint(x: r.midX, y: r.midY), with: nil) === c, "hittable \(name)")
    c.sendActions(for: .touchUpInside)
  }
  func readScrollGeometry() {
    guard let host, let window = host.window, let nav = host.navigation.values.first,
      let scroll = nav.topViewController?.contentScrollView(for: .top)
    else {
      failures.append("stage \(stage) scroll geometry unavailable")
      return
    }
    func expect(_ matches: Bool, _ name: String) {
      geometryComparisons += 1
      if !matches { failures.append("stage \(stage) \(name)") }
    }
    func rect(_ frame: CGRect) -> [CGFloat] {
      [frame.minX, frame.minY, frame.width, frame.height]
    }
    let inset = scroll.adjustedContentInset
    let safeArea = scroll.safeAreaInsets
    // The route's first child is its header: a bar that shows it replaces it, and a route
    // that says it has no bar keeps it on the page, as the web paints it.
    let route = host.snapshot?.entries.first(where: {
      host.controllers[$0.visit] === nav.topViewController
    })
    let header = route.flatMap { host.snapshot?.children($0.node).first }.flatMap { host.views[$0] }
    let top = header.map { $0.convert($0.bounds, to: window) }
    if stage == 1 { expect(inset.top == 116, "automatic inset of 116 points") }
    if stage == 3 && uncovered {
      // The window is uncovered with no bar: the scroll returns to the platform's insets
      // where the document left it, its content still at its origin.
      expect(
        !host.viewportCover && scroll.contentInsetAdjustmentBehavior == .automatic
          && scroll.contentOffset.y == -scroll.adjustedContentInset.top,
        "uncovered scroll returns to automatic insets at its origin")
    } else if stage == 3 {
      expect(host.viewportCover && nav.isNavigationBarHidden, "covered viewport with hidden bar")
      expect(scroll.contentInsetAdjustmentBehavior == .never, "covered scroll disables adjustment")
    } else if stage == 4 {
      // The bar is back over an uncovered window: the scroll's content starts under it.
      expect(
        scroll.contentInsetAdjustmentBehavior == .automatic
          && Float(scroll.contentOffset.y) == Float(-scroll.adjustedContentInset.top),
        "restored scroll starts at its origin under the bar")
    }
    var row: [String: Any] = [
      "stage": stage,
      "cover": host.viewportCover,
      "policy": scroll.contentInsetAdjustmentBehavior.rawValue,
      "insets": [inset.top, inset.left, inset.bottom, inset.right],
      "safeArea": [safeArea.top, safeArea.left, safeArea.bottom, safeArea.right],
      "offset": [scroll.contentOffset.x, scroll.contentOffset.y],
      "scroll": rect(scroll.convert(scroll.bounds, to: window)),
      "bar": rect(nav.navigationBar.convert(nav.navigationBar.bounds, to: window)),
    ]
    if let header, let top { row["header"] = ["frame": rect(top), "hidden": header.isHidden] }
    #if DEVELOPMENT
      row["originWrites"] = host.operationWork["scroll-origin-writes", default: 0]
    #endif
    let names =
      stage == 4 || stage == 6 ? ["Details", "External"] : ["Toggle cover", "Change chrome"]
    for name in names {
      guard let control = button(name) else {
        failures.append("stage \(stage) geometry for \(name)")
        continue
      }
      let frame = control.convert(control.bounds, to: window)
      let hit = window.hitTest(CGPoint(x: frame.midX, y: frame.midY), with: nil)
      if stage == 1 || stage == 2 { expect(hit === control, "scroll geometry hit \(name)") }
      row[name] = [
        "frame": rect(frame),
        "hit": hit.map { String(describing: type(of: $0)) } ?? "nil",
        "hitsControl": hit === control,
      ]
    }
    geometry.append(row)
  }
  func url() -> String {
    guard let s = host?.session else { return "" }
    return stringBytes { exact_session_url(s, $0) }
  }
  func compare(_ mode: Int, _ covered: Bool) {
    guard let h = host, let nav = h.navigation.values.first, let c = nav.topViewController,
      let owner = h.superview
    else {
      check(false, "navigation controller")
      return
    }
    let reference = UIViewController()
    reference.title = mode == 2 ? "" : "Home"
    reference.navigationItem.largeTitleDisplayMode = mode == 2 ? .never : .always
    let scroll = UIScrollView()
    reference.view.addSubview(scroll)
    reference.setContentScrollView(scroll, for: .top)
    // With no bar the page holds its header. The reference lays that page out by UIKit
    // alone: the fixture's "Home" in the platform's first title size, bold, from the top of
    // a covered window, and the scroll after it, moved by no inset.
    let heading = UILabel()
    if mode == 2 {
      heading.text = "Home"
      heading.font = .systemFont(
        ofSize: UIFontDescriptor.preferredFontDescriptor(
          withTextStyle: .title1,
          compatibleWith: UITraitCollection(preferredContentSizeCategory: .large)
        ).pointSize, weight: .bold)
      reference.view.addSubview(heading)
      scroll.contentInsetAdjustmentBehavior = .never
      heading.translatesAutoresizingMaskIntoConstraints = false
      scroll.translatesAutoresizingMaskIntoConstraints = false
      let page = reference.view!
      NSLayoutConstraint.activate([
        heading.topAnchor.constraint(equalTo: page.topAnchor),
        heading.leadingAnchor.constraint(equalTo: page.leadingAnchor),
        heading.trailingAnchor.constraint(equalTo: page.trailingAnchor),
        scroll.topAnchor.constraint(equalTo: heading.bottomAnchor),
        scroll.leadingAnchor.constraint(equalTo: page.leadingAnchor),
        scroll.trailingAnchor.constraint(equalTo: page.trailingAnchor),
        scroll.bottomAnchor.constraint(equalTo: page.bottomAnchor),
      ])
    }
    let expected = UINavigationController(rootViewController: reference)
    expected.navigationBar.prefersLargeTitles = mode != 2
    expected.setNavigationBarHidden(mode == 2, animated: false)
    if mode == 1 {
      let clear = UINavigationBarAppearance()
      clear.configureWithTransparentBackground()
      reference.navigationItem.scrollEdgeAppearance = clear
    }
    let window = UIWindow(windowScene: h.window!.windowScene!)
    window.rootViewController = expected
    window.windowLevel = .init(-1)
    window.isHidden = false
    window.layoutIfNeeded()
    defer { window.isHidden = true }
    check(nav.isNavigationBarHidden == expected.isNavigationBarHidden, "bar presence")
    check(
      nav.navigationBar.prefersLargeTitles == expected.navigationBar.prefersLargeTitles,
      "large title preference")
    check(
      c.navigationItem.largeTitleDisplayMode == reference.navigationItem.largeTitleDisplayMode,
      "large title mode")
    check(c.title == reference.title, "native title")
    let actualScroll = c.contentScrollView(for: .top)
    check(
      actualScroll != nil && h.views.values.contains(where: { $0 === actualScroll }),
      "authored navigationScroll")
    check(
      (c.navigationItem.scrollEdgeAppearance != nil)
        == (reference.navigationItem.scrollEdgeAppearance != nil), "scroll edge appearance")
    let wanted = covered ? owner.bounds : owner.safeAreaLayoutGuide.layoutFrame
    check(h.frame == wanted, "viewport frame \(h.frame) expected \(wanted)")
    if mode == 2 {
      // Both sides are read in their windows' coordinates: the header's frame, and where
      // the scroll's content starts. Project only the independent UIKit measurements onto
      // the core's 1/64 point grid, matching layout_seam::point_units (LLP 1186 E1).
      // Compare the reported frame and origin exactly, including one-unit differences.
      let wanted = heading.convert(heading.bounds, to: window)
      let start = scroll.convert(CGPoint.zero, to: window)
      let route = h.snapshot?.entries.first(where: { h.controllers[$0.visit] === c })
      let header = route.flatMap { h.snapshot?.children($0.node).first }.flatMap { h.views[$0] }
      let frame = header.map { $0.convert($0.bounds, to: h.window) }
      let origin = actualScroll.map { $0.convert(CGPoint.zero, to: h.window) }
      func rect(_ frame: CGRect?) -> [CGFloat] {
        frame.map { [$0.minX, $0.minY, $0.width, $0.height] } ?? []
      }
      func point(_ point: CGPoint?) -> [CGFloat] { point.map { [$0.x, $0.y] } ?? [] }
      func same(_ read: [CGFloat], _ wanted: [CGFloat]) -> Bool {
        read.map { Float($0) } == wanted.map { (Float($0) * 64).rounded() / 64 }
      }
      check(
        header?.isHidden == false && same(rect(frame), rect(wanted)),
        "page header frame \(rect(frame)) expected \(rect(wanted))")
      check(
        same(point(origin), point(start)),
        "scroll content origin \(point(origin)) expected \(point(start))")
      geometry.append([
        "stage": stage,
        "reference": ["header": rect(wanted), "origin": point(start)],
        "product": ["header": rect(frame), "origin": point(origin)],
      ])
    }
    // Two stacks with different insets. The viewport is that of the first in the scene's
    // order: a second stack at a node after the outlet leaves the viewport. A scene whose
    // first outlet has the greater id is a fixture of the applier's rulings.
    if let outlet = h.viewportOutlet, let later = h.snapshot?.all.last, later != outlet,
      h.navigation[later] == nil
    {
      let viewport = h.contentRect
      let other = UINavigationController(rootViewController: UIViewController())
      other.additionalSafeAreaInsets = UIEdgeInsets(top: 40, left: 0, bottom: 0, right: 0)
      h.navigation[later] = other
      check(
        h.viewportOutlet == outlet && h.contentRect == viewport,
        "the viewport is the first outlet's in the scene's order")
      h.navigation[later] = nil
      // Number 0 is below every node's here and the scene shows no node of that number. A
      // stack held at it is not the first outlet, though its number is the least.
      h.navigation[0] = other
      check(
        h.snapshot?.place(0) == nil && h.viewportOutlet == outlet && h.contentRect == viewport,
        "the viewport is an outlet's that the scene shows, not the least number's")
      h.navigation[0] = nil
    }
    if covered { check(h.contentRect == h.bounds, "cover includes safe area") }
  }
  func next() {
    guard let h = host, !finished else { return }
    if let failure = h.failure {
      check(false, "native refusal: \(failure.text)")
      finish()
      return
    }
    if h.snapshot == nil || h.acknowledgement != nil || h.barsMoving() {
      ticks += 1
      if ticks > 140 {
        check(false, "did not settle: \(h.failure?.text ?? "no failure")")
        finish()
        return
      }
      DispatchQueue.main.asyncAfter(deadline: .now() + 0.05) { self.next() }
      return
    }
    ticks = 0
    #if VIEWPORT && NAV_CHROME && SCROLL
      if argument("--scroll-inset-work") == "move" {
        moveInsetGroup(h)
        return
      }
    #endif
    if argument("--scroll-inset-work") != nil {
      insetWork(h)
      return
    }
    if argument("--scroll-range") != nil {
      scrollRange(h)
      return
    }
    if argument("--window-padding") != nil {
      windowPadding(h)
      return
    }
    if argument("--heading-inset") != nil {
      headingInset(h)
      return
    }
    if argument("--scroll-inset-limit") != nil {
      insetLimit(h)
      return
    }
    if argument("--empty-navigation-scroll") != nil {
      emptyFirstScroll(h)
      return
    }
    if argument("--late-navigation-scroll") != nil {
      lateScroll(h)
      return
    }
    if argument("--retained-navigation-scroll") != nil {
      retainedScroll(h)
      return
    }
    if stage <= 4 || stage == 6 { readScrollGeometry() }
    switch stage {
    case 0:
      compare(0, false)
      press("Change chrome")
    case 1:
      compare(1, false)
      press("Toggle cover")
    case 2:
      compare(1, true)
      press("Change chrome")
    case 3:
      // One sequence restores the bar and uncovers the window in one turn; the other
      // uncovers the window first and reads it with no bar.
      if uncovered || argument("--navigation-reset") == "direct" {
        if !uncovered { compare(2, true) }
        press("Reset")
        break
      }
      compare(2, true)
      press("Toggle cover")
      uncovered = true
      DispatchQueue.main.asyncAfter(deadline: .now() + 0.25) { self.next() }
      return
    case 4:
      compare(0, false)
      press("Details")
    case 5:
      check(url() == "/detail", "href route URL \(url())")
      if let nav = h.navigation.values.first {
        check(nav.viewControllers.count == 2, "derived stack")
        check(nav.topViewController?.title == "Detail", "detail title")
        nav.popViewController(animated: false)
      }
    case 6:
      check(url() == "/", "Back route URL")
      compare(0, false)
      stage += 1
      press("External")
      DispatchQueue.main.asyncAfter(deadline: .now() + 3) {
        if !self.finished {
          self.check(false, "external URL completion")
          self.finish()
        }
      }
      return
    default:
      finish()
      return
    }
    stage += 1
    DispatchQueue.main.asyncAfter(deadline: .now() + 0.25) { self.next() }
  }
  private func scrollRange(_ host: SessionView) {
    guard let nav = host.navigation.values.first,
      let scroll = nav.topViewController?.contentScrollView(for: .top),
      let snapshot = host.snapshot
    else {
      check(false, "missing native scroll view")
      finish()
      return
    }
    let adjusted = scroll.adjustedContentInset
    let end = scroll.contentSize.height - scroll.bounds.height + adjusted.bottom
    check(!nav.isNavigationBarHidden && scroll.safeAreaInsets.top > 0, "missing bar")
    check(scroll.contentInsetAdjustmentBehavior == .automatic, "lost automatic adjustment")
    check(scroll.automaticallyAdjustsScrollIndicatorInsets, "lost automatic indicators")
    check(abs(adjusted.top) < 0.5, "transparent bar reserved \(adjusted.top) points")
    if stage == 0 {
      check(abs(scroll.contentOffset.y) < 0.5, "content starts below the clear bar")
    }
    if stage < 2 {
      // A large title can collapse during the first jump. Let UIKit settle
      // the new inset before asking for the document's exact trailing edge.
      scroll.contentOffset.y = stage == 0 ? 240 : end
      stage += 1
      DispatchQueue.main.asyncAfter(deadline: .now() + 0.25) { self.next() }
      return
    }
    let status = snapshot.all.map { snapshot.text($0) }.first { $0.hasPrefix("read:") }
    check(adjusted.top + adjusted.bottom > 0, "needs adjusted travel")
    check(abs(scroll.contentOffset.y - end) < 0.5, "did not reach the end")
    geometry.append([
      "native": end + adjusted.top, "reported": status ?? "", "raw": scroll.contentOffset.y,
      "top": adjusted.top, "bottom": adjusted.bottom,
    ])
    #if REPORTS
      let probe = RangeProbeScroll(frame: CGRect(x: 0, y: 0, width: 100, height: 100))
      probe.tag = scroll.tag
      let id = UInt32(probe.tag)
      probe.contentSize = CGSize(width: 100, height: 190)
      probe.contentOffset.y = 60
      host.views[id] = probe
      host.scrollViewDidScroll(probe)
      check(host.reports.pending[id]?.maximum == 90, "missing initial scroll sample")
      probe.contentOffset.y = 70
      probe.invalid = true
      host.scrollViewDidScroll(probe)
      probe.invalid = false
      let pending = host.reports.pending[id]
      check(pending?.offset == 60 && pending?.maximum == 90, "invalid range replaced queued scroll")
      check(host.reports.lastOffset[id]?.raw.y == 60, "invalid range changed movement history")
      host.reports.retire(id)
      host.views[id] = scroll
    #else
      check(false, "scroll range requires a reporting scroll view")
    #endif
    finish()
  }
  private func windowPadding(_ host: SessionView) {
    guard let window = host.window, let root = window.rootViewController,
      let nav = host.navigation.values.first,
      let scroll = nav.topViewController?.contentScrollView(for: .top),
      let marker = button("Back to map"), marker.isDescendant(of: scroll)
    else {
      check(false, "missing window, scroll or marker")
      finish()
      return
    }
    if stage == 0 { insetScroll = scroll }
    let safe = scroll.safeAreaInsets
    let applied = scroll.contentInset
    let adjusted = scroll.adjustedContentInset
    geometry.append([
      "revision": host.snapshot?.header.revision ?? 0,
      "width": window.bounds.width,
      "top": host.viewportInsets.top, "bottom": host.viewportInsets.bottom,
      "nativeTop": min(safe.top, adjusted.top - applied.top),
      "nativeBottom": min(safe.bottom, adjusted.bottom - applied.bottom),
      "paidTop": -applied.top, "paidBottom": -applied.bottom,
      "marker": marker.convert(marker.bounds, to: window).minY, "offset": scroll.contentOffset.y,
    ])
    check(
      scroll === insetScroll && scroll.contentInsetAdjustmentBehavior == .automatic
        && scroll.automaticallyAdjustsScrollIndicatorInsets, "scroll identity or adjustment")
    let changes: [(CGFloat, CGFloat)] = [(28, 17), (12, 5), (0, 0)]
    // Sample both sides of the large-title collapse. A synchronous read
    // inside the jump can pair the old credit with the new native inset.
    if stage == 0 {
      scroll.contentOffset.y = 220
      stage += 1
      DispatchQueue.main.asyncAfter(deadline: .now() + 0.25) { self.next() }
      return
    }
    guard stage <= changes.count else {
      #if SCROLL && VIEWPORT
        heldPull(host, scroll)
      #else
        check(false, "missing scroll viewport")
      #endif
      finish()
      return
    }
    let (top, bottom) = changes[stage - 1]
    root.additionalSafeAreaInsets = UIEdgeInsets(top: top, left: 0, bottom: bottom, right: 0)
    stage += 1
    DispatchQueue.main.asyncAfter(deadline: .now() + 0.25) { self.next() }
  }
  #if SCROLL && VIEWPORT
    private func heldPull(_ host: SessionView, _ scroll: UIScrollView) {
      // Supply the live pull at the UIKit boundary. Keep the real session
      // reading and change only the previously credited bottom edge.
      final class HeldScroll: UIScrollView {
        override var isTracking: Bool { true }
        // An unattached scroll view clamps its own offset when assigned
        // an inset. Isolate writes by the host from that UIKit behavior.
        private var supplied = UIEdgeInsets.zero
        override var contentInset: UIEdgeInsets {
          get { supplied }
          set { supplied = newValue }
        }
        var band = UIEdgeInsets.zero
        override var safeAreaInsets: UIEdgeInsets { band }
        override var adjustedContentInset: UIEdgeInsets {
          var value = contentInset
          value.top += band.top
          value.bottom += band.bottom
          return value
        }
      }
      guard let id = host.views.first(where: { $0.value === scroll })?.key,
        let current = host.scrollInsets.applied[id], current.content.bottom < 0
      else {
        check(false, "missing applied bottom credit")
        return
      }
      let pull = HeldScroll(frame: scroll.bounds)
      pull.band = scroll.safeAreaInsets
      pull.contentSize = scroll.contentSize
      var previous = current
      previous.content.bottom = 0
      pull.contentInset = previous.content
      pull.contentOffset.y = -pull.adjustedContentInset.top - 24
      let y = pull.contentOffset.y
      check(y == -pull.adjustedContentInset.top - 24, "missing top pull")
      host.views[id] = pull
      host.scrollInsets.applied[id] = previous
      defer {
        host.views[id] = scroll
        host.scrollInsets.applied[id] = current
      }
      host.applyReportedInsets()
      check(pull.contentInset == current.content, "bottom credit missing during pull")
      check(pull.contentOffset.y == y, "bottom credit stopped top pull")
    }
  #endif
  private func headingInset(_ host: SessionView) {
    guard let window = host.window, let nav = host.navigation.values.first,
      let scroll = nav.topViewController?.contentScrollView(for: .top),
      let marker = button("Change padding"),
      let label = host.views.values.compactMap({ $0 as? UILabel }).first(where: {
        $0.text == "Peaks"
      }),
      let header = label.superview, header.isDescendant(of: scroll)
    else {
      check(false, "heading, marker or scroll missing")
      finish()
      return
    }
    if stage == 0 {
      insetScroll = scroll
      scroll.contentOffset.y = 200
    }
    let y = header.convert(header.bounds, to: window).minY
    let edge = nav.navigationBar.convert(nav.navigationBar.bounds, to: window).maxY
    geometry.append([
      "width": window.bounds.width, "window": window.safeAreaInsets.top,
      "rev": host.snapshot?.header.revision ?? 0,
      "safe": scroll.safeAreaInsets.top,
      "inset": scroll.adjustedContentInset.top, "offset": scroll.contentOffset.y,
      "top": y, "bar": edge, "marker": marker.convert(marker.bounds, to: window).minY,
    ])
    check(
      scroll === insetScroll && scroll.contentInsetAdjustmentBehavior == .automatic
        && scroll.automaticallyAdjustsScrollIndicatorInsets,
      "scroll identity or policy")
    check(edge > 0 && abs(y - edge) <= 0.5, "heading at \(y), bar ends at \(edge)")
    if stage == 6 {
      finish()
      return
    }
    marker.sendActions(for: .touchUpInside)
    stage += 1
    DispatchQueue.main.asyncAfter(deadline: .now() + 0.25) { self.next() }
  }
  private func insetLimit(_ host: SessionView) {
    if stage >= 2 {
      guard let window = host.window, let nav = host.navigation.values.first,
        let scroll = nav.topViewController?.contentScrollView(for: .top),
        let marker = button("Pad safe area")
      else {
        check(false, "padding check needs window, route scroll and marker")
        finish()
        return
      }
      if stage == 2 { insetScroll = scroll }
      geometry.append([
        "sameScroll": insetScroll === scroll,
        "vertical": scroll.showsVerticalScrollIndicator,
        "horizontal": scroll.showsHorizontalScrollIndicator,
        "adjustsIndicators": scroll.automaticallyAdjustsScrollIndicatorInsets,
        "scrollEnabled": scroll.isScrollEnabled,
        "cover": host.viewportCover,
        "barVisible": !nav.isNavigationBarHidden,
        "automatic": scroll.contentInsetAdjustmentBehavior == .automatic,
        "nativeInset": scroll.adjustedContentInset.top,
        "offset": scroll.contentOffset.y,
        "distance": scroll.contentSize.height + scroll.adjustedContentInset.bottom
          - scroll.bounds.height - scroll.contentOffset.y,
        "scrollSafeArea": scroll.safeAreaInsets.top,
        "reportedInset": host.viewportInsets.top,
        "marker": marker.convert(marker.bounds, to: scroll).minY,
        "presentedMarker": marker.convert(marker.bounds, to: window).minY,
      ])
      if stage == 3 {
        scroll.setContentOffset(CGPoint(x: scroll.contentOffset.x, y: 12), animated: false)
      } else if stage == 6 || stage == 9 {
        let end =
          scroll.contentSize.height + scroll.adjustedContentInset.bottom - scroll.bounds.height
        scroll.setContentOffset(
          CGPoint(x: scroll.contentOffset.x, y: end - (stage == 6 ? 20 : 0)), animated: false)
      } else if stage == 7 || stage == 8 || stage == 10 || stage == 11 {
        // The toggle is offscreen while checking the last rows.
        marker.sendActions(for: .touchUpInside)
      }
    }
    if stage >= 12 {
      finish()
      return
    }
    if stage < 6 && stage != 3 {
      press(stage == 0 ? "Change chrome" : stage == 1 ? "Toggle cover" : "Pad safe area")
    }
    stage += 1
    DispatchQueue.main.asyncAfter(deadline: .now() + 0.25) { self.next() }
  }
  private func insetWorkReading(_ host: SessionView) -> [String: Any] {
    let scrolls = host.views.values.compactMap { $0 as? UIScrollView }.sorted { $0.tag < $1.tag }
    var row: [String: Any] = [
      "milliseconds": (CACurrentMediaTime() - start) * 1_000,
      "revision": host.snapshot?.header.revision ?? 0,
      "refusal": host.failure?.text ?? "",
      "scrolls": scrolls.map { scroll in
        [
          "node": scroll.tag,
          "name": scroll.accessibilityLabel ?? "",
          "policy": scroll.contentInsetAdjustmentBehavior.rawValue,
          "width": scroll.bounds.width,
          "contentWidth": scroll.contentSize.width,
          "verticalOverflow": scroll.contentSize.height > scroll.bounds.height,
        ] as [String: Any]
      },
    ]
    #if DEVELOPMENT
      row["writes"] = host.operationWork["scroll-inset-writes", default: 0]
      row["originWrites"] = host.operationWork["scroll-origin-writes", default: 0]
      row["aborts"] = host.refusedChanges
    #endif
    return row
  }
  #if VIEWPORT && NAV_CHROME && SCROLL
    private var groupViews = Set<ObjectIdentifier>()
    private func moveInsetGroup(_ host: SessionView) {
      guard
        let group = host.views.values.first(where: { $0.accessibilityLabel == "Window scroll" })
          as? UIScrollView, let pane = host.navigation.values.first?.topViewController?.view
      else {
        check(false, "missing scroll group or navigation pane")
        finish()
        return
      }
      let strips = host.views.values.compactMap { $0 as? UIScrollView }.filter {
        $0 !== group && $0.isDescendant(of: group)
      }
      check(strips.count == 2, "expected two nested strips")
      let members = [group] + strips
      let mounted = Set(members.map(ObjectIdentifier.init))
      if stage == 0 { groupViews = mounted }
      check(mounted == groupViews, "replaced the group or a nested strip")
      geometry.append(insetWorkReading(host))
      switch stage {
      case 0:
        press("Fit")
      case 1:
        check(group.contentInsetAdjustmentBehavior == .never, "document still adjusts")
        // Adopt the existing group under a bar. Add moves its frame in the
        // document, so the next scene mounts the parent alone back there.
        pane.addSubview(group)
        for view in members {
          if let parent = view.superview {
            host.locateScrollInset(UInt32(view.tag), under: parent)
          }
        }
        host.applyScrollInsets(cover: true, barChanges: [])
        check(
          strips.allSatisfy { $0.contentInsetAdjustmentBehavior == .automatic },
          "bar did not take over adjustment")
        geometry.append(insetWorkReading(host))
        press("Add")
      default:
        check(!group.isDescendant(of: pane), "scene did not return the group to the document")
        check(
          strips.allSatisfy { $0.contentInsetAdjustmentBehavior == .never },
          "return to the document left a nested strip under the bar")
        finish()
        return
      }
      stage += 1
      DispatchQueue.main.asyncAfter(deadline: .now() + 0.25) { self.next() }
    }
  #endif
  private func insetWork(_ host: SessionView) {
    guard let window = host.window else {
      check(false, "inset work needs a window")
      finish()
      return
    }
    if stage == 2 || stage == 3 {
      // Start one pixel inside the top edge so restoration runs even on
      // panes where UIKit leaves an exact zero unchanged.
      for case let route as UIScrollView in host.views.values
      where route.accessibilityLabel == "Route scroll" {
        if stage == 2 {
          route.contentOffset.y =
            1 / route.traitCollection.displayScale - route.adjustedContentInset.top
        } else {
          check(route.contentOffset.y == -route.adjustedContentInset.top, "route lost its top edge")
        }
      }
    }
    if stage == 6 || stage == 7,
      let strip = host.views.values.first(where: { $0.accessibilityLabel == "Contents change" })
        as? UIScrollView
    {
      if stage == 6 { strip.contentOffset.x = 19 - strip.adjustedContentInset.left }
      check(strip.bounds.width == (stage == 6 ? 52 : 80), "unexpected strip width")
      check(strip.contentSize.width == (stage == 6 ? 82 : 120), "unexpected card extent")
      check(
        strip.contentOffset.x + strip.adjustedContentInset.left == 19,
        "widening the pane lost the visible card")
    }
    geometry.append(insetWorkReading(host))
    let actions = [
      "Chrome", "Fit", "Chrome", "Fit", "Unrelated", "Fit",
      "Add", "Chrome", "Add", "Fit", "Both", "Both",
    ]
    guard stage < actions.count else {
      host.open("/absent")
      geometry.append(insetWorkReading(host))
      finish()
      return
    }
    guard let control = button(actions[stage]) else {
      check(false, "missing \(actions[stage])")
      finish()
      return
    }
    let frame = control.convert(control.bounds, to: window)
    guard window.hitTest(CGPoint(x: frame.midX, y: frame.midY), with: nil) === control else {
      check(false, "covered \(actions[stage])")
      finish()
      return
    }
    #if DEVELOPMENT
      if stage == actions.count - 1, argument("--scroll-inset-abort") != nil {
        host.seedOverride = "wrong-base"
      }
    #endif
    control.sendActions(for: .touchUpInside)
    stage += 1
    DispatchQueue.main.asyncAfter(deadline: .now() + 0.25) { self.next() }
  }
  func externalCompleted(_ url: String, _ opened: Bool) {
    check(url == "https://example.com" && opened, "system opens external href")
    finish()
  }
  func finish() {
    guard !finished else { return }
    finished = true
    let path = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
      .appendingPathComponent("navigation.json")
    var report: [String: Any] = [
      "comparisons": comparisons,
      "geometryComparisons": geometryComparisons,
      "failures": failures,
      "geometry": geometry,
    ]
    if let frame = firstLateScrollFrame {
      report["firstFrame"] = [
        "revision": frame.revision,
        "containsLoadingLabel": frame.containsLoadingLabel,
        "loadingVisible": frame.loadingVisible,
        "routeChildren": frame.routeChildren as Any,
      ]
    }
    try! JSONSerialization.data(withJSONObject: report).write(to: path, options: .atomic)
  }
}
