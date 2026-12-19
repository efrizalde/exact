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
      let page = nav.topViewController, let scroll = page.contentScrollView(for: .top),
      let content = host.snapshot?.children(UInt32(scroll.tag)).first.flatMap({ host.views[$0] })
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
    // Project the last row to the end of the scroll range without collapsing the title.
    let rows = content.convert(content.bounds, to: page.view)
    let end = scroll.contentSize.height + inset.bottom - scroll.bounds.height
    let last = rows.maxY - (end - scroll.contentOffset.y)
    // The route's first child is its header: a bar that shows it replaces it, and a route
    // that says it has no bar keeps it on the page, as the web paints it.
    let route = host.snapshot?.entries.first(where: {
      host.controllers[$0.visit] === page
    })
    let header = route.flatMap { host.snapshot?.children($0.node).first }.flatMap { host.views[$0] }
    let top = header.map { $0.convert($0.bounds, to: window) }
    if stage == 1 || stage == 2 {
      let start = content.convert(content.bounds, to: scroll).minY
      expect(
        start == safeArea.top,
        "content clears the transparent bar once: \(start) expected \(safeArea.top)"
      )
      expect(
        scroll.contentInsetAdjustmentBehavior == .automatic && inset.top == 0
          && safeArea.top > 0 && scroll.contentInset.top == -safeArea.top
          && scroll.automaticallyAdjustsScrollIndicatorInsets && inset.bottom == safeArea.bottom,
        "automatic inset under the transparent bar")
    } else if stage == 3 && uncovered {
      // The window is uncovered with no bar: the scroll returns to the platform's insets
      // where the document left it, its content still at its origin.
      expect(
        !host.viewportCover && scroll.contentInsetAdjustmentBehavior == .automatic
          && scroll.contentOffset.y == -inset.top,
        "uncovered scroll returns to automatic insets at its origin")
    } else if stage == 3 {
      expect(host.viewportCover && nav.isNavigationBarHidden, "covered viewport with hidden bar")
      expect(scroll.contentInsetAdjustmentBehavior == .never, "covered scroll disables adjustment")
    } else {
      let safe = page.view.safeAreaLayoutGuide.layoutFrame
      let adjusted = scroll.convert(scroll.bounds.inset(by: inset), to: page.view)
      expect(
        scroll.contentInsetAdjustmentBehavior == .automatic && adjusted == safe
          && Float(scroll.contentOffset.y) == Float(-inset.top),
        "large title viewport \(adjusted) at \(scroll.contentOffset.y) expected \(safe) at \(-inset.top)"
      )
      expect(
        rows.minY == safe.minY
          && abs(last - safe.maxY) <= 0.5 / window.traitCollection.displayScale,
        "large title row edges \(rows.minY), \(last) expected \(safe.minY), \(safe.maxY)")
    }
    var row: [String: Any] = [
      "stage": stage,
      "cover": host.viewportCover,
      "policy": scroll.contentInsetAdjustmentBehavior.rawValue,
      "insets": [inset.top, inset.left, inset.bottom, inset.right],
      "safeArea": [safeArea.top, safeArea.left, safeArea.bottom, safeArea.right],
      "offset": [scroll.contentOffset.x, scroll.contentOffset.y],
      "firstRowTop": rows.minY, "lastRowBottomAtEnd": last,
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
    // A heading uses the text style's line pitch, the extra height UIKit
    // gives a second line. A single line's ink can occupy fewer pixels.
    let heading = UILabel()
    if mode == 2 {
      heading.numberOfLines = 0
      heading.font = .preferredFont(forTextStyle: .title1, compatibleWith: h.traitCollection)
      heading.text = "Home\nHome"
      let pair = heading.intrinsicContentSize.height
      heading.text = "Home"
      let pitch = pair - heading.intrinsicContentSize.height
      reference.view.addSubview(heading)
      scroll.contentInsetAdjustmentBehavior = .never
      heading.translatesAutoresizingMaskIntoConstraints = false
      scroll.translatesAutoresizingMaskIntoConstraints = false
      let page = reference.view!
      NSLayoutConstraint.activate([
        heading.heightAnchor.constraint(equalToConstant: pitch),
        heading.topAnchor.constraint(equalTo: page.safeAreaLayoutGuide.topAnchor),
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
    var wanted = covered ? c.view.bounds : c.view.safeAreaLayoutGuide.layoutFrame
    if !covered && mode != 2 {
      // Both lists extend under the bar. A transparent bar leaves the safe bottom intact.
      let bottom = mode == 0 ? c.view.bounds.maxY : wanted.maxY
      wanted.origin.y = c.view.bounds.minY
      wanted.size.height = bottom - wanted.minY
    }
    let actual = actualScroll.map { $0.convert($0.bounds, to: c.view) }
    // The inline header owns the top edge. Compare that edge with the
    // independent label below, including the scroll origin that follows it.
    let fillsPage =
      actual.map {
        $0.minX == wanted.minX && $0.width == wanted.width && $0.maxY == wanted.maxY
          && (mode == 2 || $0.minY == wanted.minY)
      } ?? false
    check(
      h.viewportCover == covered && h.frame == owner.bounds && fillsPage,
      "viewport frame \(h.frame) scroll \(String(describing: actual)) expected \(wanted)")
    if mode == 0 {
      // Restoring the same title at the scroll origin gives the same
      // clearance as a fresh navigation controller on this display.
      let top = c.view.safeAreaLayoutGuide.layoutFrame.minY
      let initial = reference.view.safeAreaLayoutGuide.layoutFrame.minY
      check(top == initial, "expanded title clearance \(top) expected \(initial)")
    }
    if mode == 2 {
      // Both sides are read in their windows' coordinates: the header's frame, and where
      // the scroll's content starts. Project only the independent UIKit measurements onto
      // the core's 1/64 point grid, matching layout_seam::point_units (LLP 1186 E1).
      // Compare the reported frame and origin exactly, including one-unit differences.
      let wanted = heading.convert(heading.bounds, to: window)
      let start = scroll.convert(CGPoint.zero, to: window)
      let route = h.snapshot?.entries.first(where: { h.controllers[$0.visit] === c })
      let first = route.flatMap { h.snapshot?.children($0.node).first }
      let header = first.flatMap { h.views[$0] }
      // Pixel alignment can hide a one-unit error. Check the siblings'
      // layout boxes before alignment as well as their mounted views.
      let box = first.flatMap { h.snapshot?.node($0) }
      let port = actualScroll.flatMap { h.snapshot?.node($0.tag) }
      let layout = box.map { [$0.x, $0.y, $0.width, $0.height] } ?? []
      let position = port.map { [$0.x, $0.y] } ?? []
      let frame = header.map { $0.convert($0.bounds, to: h.window) }
      let origin = actualScroll.map { $0.convert(CGPoint.zero, to: h.window) }
      func rect(_ frame: CGRect?) -> [CGFloat] {
        frame.map { [$0.minX, $0.minY, $0.width, $0.height] } ?? []
      }
      func point(_ point: CGPoint?) -> [CGFloat] { point.map { [$0.x, $0.y] } ?? [] }
      func same(_ read: [CGFloat], _ layout: [Float], _ wanted: [CGFloat]) -> Bool {
        let expected = wanted.map { (Float($0) * 64).rounded() / 64 }
        return layout == expected && read.map { Float($0) } == expected
      }
      check(
        header?.isHidden == false && same(rect(frame), layout, rect(wanted)),
        "page header frame \(rect(frame)) layout \(layout) expected \(rect(wanted))")
      check(
        same(point(origin), position, point(start)),
        "scroll content origin \(point(origin)) layout \(position) expected \(point(start))")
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
    let pushedList = argument("--pushed-list") != nil
    if h.snapshot == nil || h.acknowledgement != nil || h.barsMoving()
      || (pushedList && stage == 1 && url() != "/detail")
    {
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
    if pushedList {
      if stage == 0 {
        stage = 1
        press("Show peaks")
        DispatchQueue.main.async { self.next() }
        return
      }
      defer { finish() }
      guard let window = h.window, let nav = h.navigation.values.first,
        let page = nav.topViewController?.view,
        let list = h.views.values.compactMap({ $0 as? UIScrollView }).first(where: {
          $0.isDescendant(of: page)
        }),
        let heading = h.views.values.compactMap({ $0 as? UILabel }).first(where: {
          $0.text == "Peaks" && $0.isDescendant(of: list)
        })
      else {
        check(false, "missing pushed list or first heading")
        return
      }
      let bar = nav.navigationBar
      geometry.append([
        "window": window.bounds.height, "port": list.bounds.height,
        "height": list.contentSize.height,
        "offset": list.contentOffset.y + list.adjustedContentInset.top,
        "heading": heading.convert(heading.bounds, to: window).minY,
        "bar": bar.convert(bar.bounds, to: window).maxY,
      ])
      return
    }
    if argument("--automatic-route-insets") != nil {
      automaticRouteInsets(h)
      return
    }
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
    if argument("--plain-fit") != nil {
      guard let controller = h.navigation.values.first?.topViewController,
        let page = button("Toggle fit")?.superview
      else {
        check(false, "missing page or controller")
        finish()
        return
      }
      let covered = stage == 2
      let view = controller.view!
      let safe = view.safeAreaLayoutGuide.layoutFrame
      let expected = covered ? view.bounds : safe
      let actual = page.convert(page.bounds, to: view)
      check(safe != view.bounds && h.viewportCover == covered, "viewport policy")
      check(actual == expected, "page \(actual) expected \(expected)")
      if stage == 3 {
        finish()
        return
      }
      let previous = h.snapshot?.header.revision
      press("Toggle fit")
      if stage == 0 {
        // Inspect the child edit after the posted press runs, before any queued window sample.
        DispatchQueue.main.async {
          self.check(h.snapshot?.header.revision != previous, "applied child edit")
          self.check(!h.viewportUpdatePending, "child edit scheduled a window sample")
        }
      }
      stage += 1
      DispatchQueue.main.asyncAfter(deadline: .now() + 0.25) { self.next() }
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
    if let sample = argument("--scroll-inset-limit") {
      switch sample {
      case "yes": insetLimit(h)
      case "sheet-reader", "sheet-end", "sheet-clear", "sheet-covered", "sheet-minimum",
        "sheet-late":
        sheetReading(h, sample)
      default: barReading(h, sample)
      }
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
      if argument("--applier-seed") == "collapse-before-hide" {
        h.navigation.values.first?.navigationBar.prefersLargeTitles = false
      }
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
        nav.view.layoutIfNeeded()
        nav.navigationBar.layoutIfNeeded()
        let bar = nav.navigationBar
        let trailing = nav.topViewController?.navigationItem.rightBarButtonItems ?? []
        let presented: (UIView) -> Bool = { v in
          let rect = bar.convert(v.bounds, from: v)
          return v.window != nil && v.isDescendant(of: bar) && !v.isHidden
            && !v.isUserInteractionEnabled
            && v.bounds.width > 0 && v.bounds.height > 0 && !bar.bounds.intersection(rect).isEmpty
        }
        let moveLabel = trailing.compactMap { $0.customView as? UILabel }.first {
          $0.text == "1 move"
        }
        check(moveLabel.map(presented) == true, "detail move count readout not presented in bar")
        let readyImg = trailing.compactMap { $0.customView as? UIImageView }.first {
          ($0.image?.size.width ?? 0) > 0 && ($0.image?.size.height ?? 0) > 0
            && ($0.accessibilityLabel == "Ready" || $0.superview?.accessibilityLabel == "Ready")
        }
        check(readyImg.map(presented) == true, "detail symbol readout not presented in bar")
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
    guard
      let strip = host.views.values.compactMap({ $0 as? UIScrollView }).first(where: {
        $0.bounds.width == 240 && $0.bounds.height == 40
      })
    else {
      check(false, "missing strip")
      finish()
      return
    }
    let sides = strip.adjustedContentInset
    let last = strip.contentSize.width - strip.bounds.width + sides.right
    if stage == 2 {
      strip.contentOffset.x = last
      stage += 1
      DispatchQueue.main.asyncAfter(deadline: .now() + 0.25) { self.next() }
      return
    }
    let label = snapshot.all.map { snapshot.text($0) }.first { $0.hasPrefix("across:") }
    check(
      last + sides.left == 80 && strip.contentOffset.x == last,
      "strip extent \(strip.contentSize), insets \(sides), offset \(strip.contentOffset)")
    check(label == "across:80:0:80:0", "programmatic travel reported \(label ?? "nothing")")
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
      strip.delegate?.scrollViewWillBeginDragging?(strip)
      DispatchQueue.main.async {
        let live = host.snapshot
        let grabbed = live?.all.contains { live?.text($0) == "across:80:0:80:1" }
        self.check(grabbed == true, "expected one drag start on the strip")
        self.finish()
      }
    #else
      check(false, "scroll range requires a reporting scroll view")
      finish()
    #endif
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
  private var sheetReference: UIScrollView?
  private func sheetReading(_ host: SessionView, _ sample: String) {
    let atEnd = sample == "sheet-end"
    let startsCovered = atEnd || sample == "sheet-covered"
    switch stage {
    case 0:
      if startsCovered { press("Toggle cover") }
      if sample == "sheet-minimum" { press("Pad safe area") }
    case 1:
      press("Open sheet")
    default:
      guard
        let nav = host.window?.rootViewController?.presentedViewController
          as? UINavigationController,
        let sheet = nav.sheetPresentationController, let page = nav.topViewController
      else {
        check(false, "missing presented sheet")
        finish()
        return
      }
      if sample == "sheet-late" {
        sheetBinding(page)
        break
      }
      guard let list = page.contentScrollView(for: .top), let toggle = button("Sheet cover")
      else {
        check(false, "missing presented sheet or named list")
        finish()
        return
      }
      if stage == 2 { insetScroll = list }
      let changingFit = sample == "sheet-end" || sample == "sheet-reader"
      let covered = changingFit && (stage == 4 || stage == 5) ? !startsCovered : startsCovered
      check(
        insetScroll === list && list.window != nil && toggle.isDescendant(of: list)
          && host.viewportCover == covered && list.contentInsetAdjustmentBehavior == .automatic
          && list.automaticallyAdjustsScrollIndicatorInsets,
        "sheet lost its list or native adjustment")
      if sample == "sheet-minimum" {
        sheetMinimum(page, list, toggle)
        break
      }
      if sample == "sheet-clear" || sample == "sheet-covered" {
        sheetBar(page, sheet, list, toggle)
        break
      }
      let safe = page.view.safeAreaLayoutGuide.layoutFrame
      let frame = list.convert(list.bounds, to: page.view)
      if stage == 2 {
        sheetReference = UIScrollView(frame: safe)
        sheetReference?.contentSize = CGSize(width: safe.width, height: 1600)
      }
      // Resize an ordinary UIKit scroll view in the controller's safe rectangle.
      // It decides whether to follow a receding edge after the detent changes.
      let reference = sheetReference!
      reference.frame = safe
      reference.layoutIfNeeded()
      let inset = list.adjustedContentInset
      let large = stage == 5 || stage == 6
      check(
        list.contentSize.height == 1600 && abs(frame.minY - safe.minY) < 0.5
          && abs(frame.maxY - safe.maxY) < 0.5
          && abs(frame.minX - safe.minX) < 0.5 && abs(frame.maxX - safe.maxX) < 0.5
          && abs(inset.top) < 0.5 && abs(inset.bottom) < 0.5,
        "sheet cleared \(safe) with \(frame) and \(inset)")
      check(
        abs(list.contentOffset.y - reference.contentOffset.y) < 0.5,
        "sheet offset \(list.contentOffset.y), UIKit \(reference.contentOffset.y)")
      geometry.append([
        "height": safe.height, "offset": list.contentOffset.y,
        "native": reference.contentOffset.y, "bottom": page.view.safeAreaInsets.bottom,
      ])
      if stage >= 5 {
        let initial = geometry[0]["height"] as! CGFloat
        check(
          (safe.height > initial + 50) == large
            && sheet.selectedDetentIdentifier == (large ? .large : .medium), "sheet detent")
      }
      switch stage {
      case 2:
        let offset = atEnd ? reference.contentSize.height - safe.height : 240
        list.contentOffset.y = offset
        reference.contentOffset.y = offset
      case 3, 5: toggle.sendActions(for: .touchUpInside)
      case 4: sheet.selectedDetentIdentifier = .large
      case 6: sheet.selectedDetentIdentifier = .medium
      default:
        finish()
        return
      }
    }
    if finished { return }
    stage += 1
    DispatchQueue.main.asyncAfter(deadline: .now() + (stage == 2 ? 0.7 : 0.3)) { self.next() }
  }
  private func sheetMinimum(_ page: UIViewController, _ list: UIScrollView, _ first: UIControl) {
    if stage == 2 {
      press("Sheet bar")
      return
    }
    let frame = list.convert(list.bounds, to: page.view)
    let top = page.view.safeAreaInsets.top
    let padding = first.convert(first.bounds, to: list).minY
    check(
      abs(frame.minY) < 0.5 && abs(list.safeAreaInsets.top - top) < 0.5
        && abs(padding - max(96, top)) < 0.5 && abs(list.contentSize.height - 1600 - padding) < 0.5
        && abs(list.adjustedContentInset.top) < 0.5 && abs(list.adjustedContentInset.bottom) < 0.5,
      "sheet frame \(frame), safe top \(top), padding \(padding)")
    // Compare the last row. The reference uses automatic insets and
    // the app places the clearance in its document.
    func end(_ scroll: UIScrollView) -> CGFloat {
      scroll.contentSize.height + scroll.adjustedContentInset.bottom - scroll.bounds.height
    }
    if stage == 3 {
      let reference = UIScrollView(frame: frame)
      reference.isUserInteractionEnabled = false
      reference.contentSize = CGSize(width: frame.width, height: 1600)
      page.view.insertSubview(reference, at: 0)
      reference.translatesAutoresizingMaskIntoConstraints = false
      let guide = page.view.safeAreaLayoutGuide
      NSLayoutConstraint.activate([
        reference.topAnchor.constraint(equalTo: page.view.topAnchor),
        reference.leftAnchor.constraint(equalTo: guide.leftAnchor),
        reference.rightAnchor.constraint(equalTo: guide.rightAnchor),
        reference.bottomAnchor.constraint(equalTo: guide.bottomAnchor),
      ])
      page.view.layoutIfNeeded()
      sheetReference = reference
    }
    let reference = sheetReference!
    let changes: [CGFloat] = [0, 12, 48, 12, 0]
    let step = stage - 4
    if step >= 0 {
      let index = step % changes.count
      let distance = end(list) - list.contentOffset.y
      let native = end(reference) - reference.contentOffset.y
      check(
        abs(reference.frame.minY - frame.minY) < 0.5 && abs(reference.frame.maxY - frame.maxY) < 0.5
          && abs(reference.adjustedContentInset.top - top) < 0.5
          && (top > 96) == (changes[index] == 48) && abs(distance - native) < 0.5,
        "sheet \(frame), distance \(distance), UIKit \(reference.frame), distance \(native), top \(top)"
      )
      geometry.append(["top": top, "padding": padding, "distance": distance, "native": native])
      if index + 1 < changes.count {
        page.additionalSafeAreaInsets.top = changes[index + 1]
        return
      }
      if step + 1 == 2 * changes.count {
        reference.removeFromSuperview()
        finish()
        return
      }
    }
    let gap: CGFloat = step < 0 ? 4 : 0
    list.contentOffset.y = end(list) - gap
    reference.contentOffset.y = end(reference) - gap
    check(
      abs(end(list) - list.contentOffset.y - gap) < 0.5
        && abs(end(reference) - reference.contentOffset.y - gap) < 0.5,
      "could not start both lists \(gap) points before the end")
  }
  private func sheetBinding(_ page: UIViewController) {
    if stage == 2 {
      press("Sheet bar")
      return
    }
    let safe = page.view.safeAreaLayoutGuide.layoutFrame
    let list = page.contentScrollView(for: .top)
    check(
      page.navigationItem.scrollEdgeAppearance != nil && safe.minY > 0, "missing transparent bar")
    if stage == 4 || stage == 6 {
      guard let loading = button("Show list") else {
        check(false, "missing loading control")
        finish()
        return
      }
      let frame = loading.convert(loading.bounds, to: page.view)
      check(
        list == nil && insetScroll?.window == nil && abs(frame.minY - safe.minY) < 0.5,
        "loading control at \(frame) with safe area \(safe)")
      loading.sendActions(for: .touchUpInside)
      return
    }
    guard let list, let first = button("Sheet cover"), let reload = button("Hide list") else {
      check(false, "missing remounted list")
      finish()
      return
    }
    let frame = list.convert(list.bounds, to: page.view)
    let row = first.convert(first.bounds, to: page.view)
    check(
      list.window != nil && first.isDescendant(of: list) && abs(frame.minY) < 0.5
        && abs(frame.maxY - safe.maxY) < 0.5 && abs(row.minY - safe.minY) < 0.5
        && list.contentInsetAdjustmentBehavior == .automatic
        && list.automaticallyAdjustsScrollIndicatorInsets,
      "list at \(frame), first row \(row), safe area \(safe)")
    insetScroll = list
    if stage == 7 { finish() } else { reload.sendActions(for: .touchUpInside) }
  }
  private func sheetBar(
    _ page: UIViewController, _ sheet: UISheetPresentationController,
    _ list: UIScrollView, _ first: UIControl
  ) {
    guard let toggle = button("Sheet bar") else {
      check(false, "missing sheet bar control")
      finish()
      return
    }
    let clear = stage != 2 && stage != 6 && stage != 9
    let safe = page.view.safeAreaLayoutGuide.layoutFrame
    let frame = list.convert(list.bounds, to: page.view)
    let top = clear ? safe.minY : 0
    let marker = first.convert(first.bounds, to: list).minY
    let offset: CGFloat = stage < 5 ? 0 : 240
    if stage >= 4 {
      let large = stage < 8
      let initial = geometry[0]["height"] as! CGFloat
      check(
        (safe.height > initial + 50) == large
          && sheet.selectedDetentIdentifier == (large ? .large : .medium), "bar test detent")
    }
    check(
      (page.navigationItem.scrollEdgeAppearance != nil) == clear
        && safe.minY > 0 && abs(frame.minY + top - safe.minY) < 0.5
        && abs(frame.maxY - safe.maxY) < 0.5 && abs(frame.minX - safe.minX) < 0.5
        && abs(frame.maxX - safe.maxX) < 0.5
        && abs(list.safeAreaInsets.top - top) < 0.5 && abs(marker - top) < 0.5,
      "sheet frame \(frame), safe \(safe), top \(list.safeAreaInsets.top), row \(marker)")
    check(
      abs(list.contentOffset.y - offset) < 0.5 && abs(list.adjustedContentInset.top) < 0.5
        && abs(list.adjustedContentInset.bottom) < 0.5, "sheet moved or cleared the row twice")
    geometry.append([
      "top": top, "marker": marker, "height": safe.height, "offset": list.contentOffset.y,
    ])
    switch stage {
    case 2, 5, 6, 8: toggle.sendActions(for: .touchUpInside)
    case 3: sheet.selectedDetentIdentifier = .large
    case 4: list.contentOffset.y = 240
    case 7: sheet.selectedDetentIdentifier = .medium
    default: finish()
    }
  }
  private func barReading(_ host: SessionView, _ sample: String) {
    guard let nav = host.navigation.values.first,
      let list = nav.topViewController?.contentScrollView(for: .top),
      let marker = button("Pad safe area"), marker.isDescendant(of: list)
    else {
      check(false, "missing navigation list or marker")
      finish()
      return
    }
    let end = list.contentSize.height + list.adjustedContentInset.bottom - list.bounds.height
    if stage == 0 { insetScroll = list }
    if stage < 2 {
      // Let the large title settle before sampling the native range.
      list.contentOffset.y = sample == "reader" ? 240 : end - (sample == "near" ? 20 : 0)
    } else {
      let y =
        marker.convert(marker.bounds, to: list).minY - list.contentOffset.y
        - list.safeAreaInsets.top
      let distance = end - list.contentOffset.y
      let clear = stage == 3 || stage == 4
      let hidden = stage == 5 || stage == 6
      check(
        list === insetScroll && nav.isNavigationBarHidden == hidden
          && host.viewportCover == (stage == 4 || stage == 5)
          && (nav.topViewController?.navigationItem.scrollEdgeAppearance != nil) == clear,
        "wrong list, bar or viewport")
      geometry.append(["marker": y, "distance": distance, "offset": list.contentOffset.y])
      switch sample {
      case "reader":
        let first = geometry[0]["marker"] as? CGFloat
        check(abs(y - (first ?? .infinity)) < 0.5 && list.contentOffset.y > 0, "reader moved")
      case "near":
        // The inline header changes the available height. Place the reader
        // just above the new end before the ordinary bar returns.
        if stage == 5 {
          list.contentOffset.y = end - 20
        } else if stage == 7 {
          let prior = geometry[geometry.count - 2]["marker"] as? CGFloat
          check(abs(y - (prior ?? .infinity)) < 0.5, "near-end reader moved")
        } else {
          check(abs(distance - 20) < 0.5, "near-end position clamped")
        }
      default:
        check(abs(distance) < 0.5 && list.contentOffset.y > 0, "last row lost")
      }
      if stage == 7 {
        finish()
        return
      }
      let action = ["Change chrome", "Toggle cover", "Change chrome", "Toggle cover", "Reset"]
      button(action[stage - 2])?.sendActions(for: .touchUpInside)
    }
    stage += 1
    DispatchQueue.main.asyncAfter(deadline: .now() + 0.25) { self.next() }
  }
  private func automaticRouteInsets(_ host: SessionView) {
    guard let window = host.window, let session = host.session,
      let route = host.navigation.values.first?.topViewController,
      let scroll = route.contentScrollView(for: .top),
      let marker = button("Change chrome"),
      let owner = window.rootViewController
    else {
      check(false, "missing automatic route inset fixture")
      finish()
      return
    }
    window.layoutIfNeeded()
    if stage > 0 {
      var row: [String: Any] = [
        "automatic": scroll.contentInsetAdjustmentBehavior == .automatic,
        "cover": host.viewportCover,
        "native": scroll.adjustedContentInset.top,
        "reported": host.viewportInsets.top,
        "marker": marker.convert(marker.bounds, to: scroll).minY,
        "layouts": exact_session_viewport_layout_pass(session),
        "revision": host.snapshot?.header.revision ?? 0,
      ]
      #if DEVELOPMENT
        row["ordered"] = host.revisionWork["ordered", default: []].count
      #endif
      geometry.append(row)
    }
    switch stage {
    case 0: press("Toggle cover")
    case 1: route.additionalSafeAreaInsets.top += 11
    case 2: owner.additionalSafeAreaInsets.top += 13
    case 3: press("Pad safe area")
    case 4: owner.additionalSafeAreaInsets.top += 17
    default:
      finish()
      return
    }
    stage += 1
    window.layoutIfNeeded()
    DispatchQueue.main.async { self.next() }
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
        "windowTop": window.safeAreaInsets.top,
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
    if stage == 0 {
      press("Toggle cover")
    } else if stage == 1 {
      check(host.viewportCover, "cover did not reach the viewport")
    } else if stage == 2 || stage == 4 || stage == 5 {
      press("Pad safe area")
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
    if (6...9).contains(stage) {
      guard
        let page = host.views.values.first(where: { $0.accessibilityLabel == "Window scroll" })
          as? UIScrollView
      else {
        check(false, "missing outer scroll")
        finish()
        return
      }
      if stage == 6 { page.contentOffset.y = 23 - page.adjustedContentInset.top }
      let tall = stage == 7 || stage == 8
      check(page.bounds.height == (tall ? 108 : 80), "unexpected page height")
      check(page.contentSize.height == (tall ? 160 : 112), "unexpected document height")
      check(
        page.contentOffset.y + page.adjustedContentInset.top == 23,
        "resizing the pane lost the visible row")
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
