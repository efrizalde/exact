import UIKit

enum ProbeTable { case viewmargins }
enum SceneTable: UInt32 { case controllermargins, scrollposition }
struct Revision {
  var scroll_positions: [ExactSceneScrollPosition] = []
  var nodes = [Node]()
  var controller_margins: [ExactSceneControllerMargins] = []
  var removals: [ExactSceneRemoval] = []
}
enum ScenePresentation: UInt32 { case sheet = 1 }
struct ProbeSnapshot {
  var entries: [ExactSceneEntry] { [] }
  var header = ExactSceneHeader()
  var generation: UInt32 = 2
  var minimum: ExactSceneControllerMargins?
  func row(_ id: UInt32, _ table: SceneTable) -> ExactSceneControllerMargins? {
    id == minimum?.node ? minimum : nil
  }
  var margins: ExactSceneViewMargins?
  func row(_ id: UInt32, _ table: ProbeTable) -> ExactSceneViewMargins? {
    id == 93 ? margins : nil
  }
  func node(_ id: UInt32) -> ExactSceneNode? {
    var node = ExactSceneNode()
    node.generation = generation
    return node
  }
}

// The fold probe uses page views without presenting a navigation controller.
struct ProbeSheets {
  func group(of nav: UINavigationController) -> UInt32? { nil }
  let dismissalOwners: [UInt32: (UInt64, UInt32, UInt32)] = [:]
  let navigation: [UInt32: UINavigationController] = [:]
}

extension SessionView {
  var acknowledgement: UInt64? { nil }
  var modals: ProbeSheets { ProbeSheets() }
  func finishSheetDismissal(_ group: UInt32, _ owner: (UInt64, UInt32, UInt32)) {
    fatalError("unexpected sheet dismissal")
  }
}

typealias GeometryScrollBase = UIScrollView
let readsNativeHierarchy = true
let readsVerticalBarEdge = true

@MainActor private func expectedBarEdge(_ view: UIView) -> UInt8 {
  let traits = view.traitCollection
  if hasHingeSDK, traits.responds(to: NSSelectorFromString("verticalBarEdge")),
    let raw = traits.value(forKey: "verticalBarEdge") as? NSNumber
  {
    return raw.uint8Value + 1
  }
  return 0
}

extension FoldHostProbeMain {
  static func verifyBarWidths() {
    let content = CGRect(x: 80, y: 10, width: 600, height: 700)
    let left = CGRect(x: 0, y: 50, width: 80, height: 600)
    let right = left.offsetBy(dx: 680, dy: 0)
    let first = CGRect(x: 80, y: 0, width: 300, height: 720)
    let last = first.offsetBy(dx: 300, dy: 0)
    func side(_ page: CGRect, _ rail: CGRect) -> UInt32 {
      adjoiningSide(page: page, content: content, rail: rail, pixel: 0.5)
    }
    check(side(first, left) == 2 && side(first, right) == 1, "first pane saw a distant bar")
    check(side(last, left) == 1 && side(last, right) == 3, "last pane saw a distant bar")
    check(side(last.offsetBy(dx: -0.5, dy: 0), right) == 3, "lost a pixel at the edge")
    check(side(last.offsetBy(dx: -1, dy: 0), right) == 1, "crossed the adjoining pixel")
    check(side(last, right.offsetBy(dx: 0, dy: 660)) == 1, "no vertical overlap")
    check(side(content, .null) == 1 && side(content, content) == 1, "covered or hidden bar")
    let bounds = CGRect(x: 0, y: 0, width: 760, height: 720)
    for onLeft in [true, false] {
      func inset(_ n: CGFloat) -> UIEdgeInsets {
        UIEdgeInsets(top: 0, left: onLeft ? n : 0, bottom: 0, right: onLeft ? 0 : n)
      }
      for (shift, safe): (CGFloat, CGFloat) in [(80, 12), (0, 116), (16, 84)] {
        let split = sidebarSplit(
          bounds, child: bounds.inset(by: inset(shift)),
          inherited: inset(24), safe: inset(safe), extra: inset(12))
        check(split.remainder == bounds.inset(by: inset(80)), "wrong sidebar edge or width")
      }
    }
  }

  static func verifyNativeChain(_ host: SessionView, _ content: UIView) {
    let owner = probe_band(0)
    let raw = content.safeAreaInsets
    let rect = content.convert(content.bounds, to: content.window)
    check(
      owner.available == 1 && owner.relation == 0 && owner.insets.top == Float(raw.top)
        && owner.insets.bottom == Float(raw.bottom) && owner.frame.y == Float(rect.minY)
        && owner.frame.height == Float(rect.height), "raw owner replaced by allocation")
    check(
      probe_band(1).relation == 2 && probe_band(1).frame.width == Float(host.bounds.width)
        && probe_band(2).relation == 4, "missing session or window")

    let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 390, height: 844))
    let child = UIViewController()
    let navigation = UINavigationController(rootViewController: child)
    window.rootViewController = navigation
    window.isHidden = false
    defer { window.isHidden = true }
    navigation.view.layoutIfNeeded()
    verifyScrollGuides(in: child.view)
    child.additionalSafeAreaInsets.top = 13
    child.view.layoutIfNeeded()
    var sample = probe_owner()
    var regions = probe_regions()
    _ = reportController(
      host, child, host.session!, ExactContentOwnerId(node: 7, generation: 2),
      &sample, 0, 0, nil, &regions)
    check(
      probe_band(0).vertical_bar_edge == expectedBarEdge(child.view)
        && probe_band(1).vertical_bar_edge == 0, "wrong controller edge")
    let parent = probe_band(1)
    check(
      parent.available == 1 && parent.relation == 0 && parent.kinds == 1
        && parent.insets.top == Float(navigation.view.safeAreaInsets.top)
        && probe_band(0).insets.top == Float(child.view.safeAreaInsets.top)
        && probe_band(0).insets.top != parent.insets.top, "controller parent lost")
    check(
      probe_band(2).relation == 2 && probe_band(3).relation == 3 && probe_band(4).relation == 4
        && probe_band(4).available == 1 && probe_band(4).frame.width == Float(window.bounds.width),
      "related views did not follow parents")
    verifyBarWidths()
    if #available(iOS 18.0, *) {
      check(
        probe_band(0).bar_side == 1 && probe_band(0).bar_width == 0
          && probe_band(1).bar_side == 0, "clear allocation or parent was misreported")
      var empty = ExactNativeBand()
      let unloaded = UIViewController()
      readAdjacentBar(unloaded, &empty)
      check(!unloaded.isViewLoaded && empty.bar_side == 0, "loaded an offscreen page")
    }
    check(probe_band(0).sidebar_available == 0, "invented a sidebar outside tabs")
    #if compiler(>=6.4)
      if #available(iOS 27.0, *), hasHingeSDK {
        let page = SceneContent(frame: child.view.bounds)
        page.tag = 7
        child.view = page
        let tabs = UITabBarController()
        tabs.mode = .tabSidebar
        window.rootViewController = tabs
        tabs.viewControllers = [navigation]
        tabs.view.layoutIfNeeded()
        for hidden in [true, false] {
          tabs.sidebar.isHidden = hidden
          _ = reportController(
            host, child, host.session!, ExactContentOwnerId(node: 7, generation: 2),
            &sample, 0, 0, nil, &regions)
          check(tabs.sidebar.delegate === host, "missing availability observer")
          check(
            probe_band(0).sidebar_available == (tabs.sidebar.isAvailable ? 2 : 1)
              && probe_band(1).sidebar_available == 0, "wrong owner sidebar availability")
        }
        let previous = host.controllers[42]
        host.controllers[42] = child
        page.host = host
        defer {
          page.host = nil
          host.controllers[42] = previous
        }
        RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.05))
        let before = probe_owner_calls()
        for _ in 0..<3 {
          host.tabBarController(tabs, sidebarAvailabilityDidChange: tabs.sidebar)
        }
        check(probe_owner_calls() == before, "reentered layout from sidebar callback")
        RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.05))
        check(probe_owner_calls() == before + 1, "sidebar changes did not coalesce")
      }
    #endif
  }
}

extension FoldHostProbeMain {
  static func verifyKeyboardEdges(_ root: UIView, _ child: UIView) {
    let keyboard = root.keyboardLayoutGuide
    let existing = root.widthAnchor.constraint(greaterThanOrEqualToConstant: 0)
    keyboard.setConstraints([existing], activeWhenNearEdge: .top)
    _ = KeyboardEdges.update(root)
    let nearTop = keyboard.constraints(activeWhenNearEdge: .top)
    check(nearTop.count == 2 && nearTop.contains(existing), "replaced a host constraint")
    let count = root.layoutGuides.count
    // Control the independent decisions on each side of UIKit's tracking boundary.
    for edge: NSDirectionalRectEdge in [.top, .trailing, .bottom, .leading] {
      keyboard.constraints(activeWhenNearEdge: edge).last!.isActive = edge == .leading
      keyboard.constraints(activeWhenAwayFrom: edge).last!.isActive = edge == .bottom
    }
    // A floating drag can change the active constraints without laying out the root.
    var moved = ExactNativeBand()
    KeyboardEdges.read(child, into: &moved)
    check(moved.keyboard_near == 8 && moved.keyboard_away == 4, "drag waited for root layout")
    func sample(_ direction: UISemanticContentAttribute, expected: UInt8) {
      root.semanticContentAttribute = direction
      _ = KeyboardEdges.update(root)
      var band = ExactNativeBand()
      KeyboardEdges.read(child, into: &band)
      check(
        band.keyboard_tracking == 1 && band.keyboard_near == expected && band.keyboard_away == 4,
        "tracking lost the physical side or inferred the opposite state")
      check(
        !KeyboardEdges.update(root) && root.layoutGuides.count == count,
        "duplicate markers or update")
    }
    sample(.forceLeftToRight, expected: 8)
    sample(.forceRightToLeft, expected: 2)
    root.semanticContentAttribute = .unspecified
    var detached = ExactNativeBand()
    KeyboardEdges.read(UIView(), into: &detached)
    check(detached.keyboard_tracking == 0, "detached view reported tracking")
  }

  static func verifyDocumentChain() {
    let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 390, height: 844))
    let root = UIViewController()
    window.rootViewController = root
    window.isHidden = false
    let host = SessionView(frame: CGRect(x: 30, y: 210, width: 240, height: 400))
    root.view.addSubview(host)
    defer {
      FoldHost.detach(from: host)
      window.isHidden = true
    }
    func report() {
      window.layoutIfNeeded()
      check(host.prepareOpeningViewport() == nil, "document viewport refused")
    }
    report()
    let first = probe_band(0)
    check(
      first.vertical_bar_edge == expectedBarEdge(host)
        && probe_band(1).vertical_bar_edge == 0, "wrong session edge")
    let frame = host.convert(host.bounds, to: window)
    check(
      first.available == 1 && first.relation == 0 && first.frame.x == Float(frame.minX)
        && first.frame.y == Float(frame.minY) && first.insets.top == Float(host.safeAreaInsets.top),
      "session view did not supply document chain")
    check(
      probe_band(1).relation == 2 && probe_band(2).relation == 3
        && probe_band(3).relation == 4 && probe_band(3).available == 1
        && probe_band(3).frame.width == Float(window.bounds.width)
        && probe_band(3).frame.height == Float(window.bounds.height)
        && probe_band(3).insets.bottom == Float(window.safeAreaInsets.bottom)
        && probe_band(3).insets.top == Float(window.safeAreaInsets.top),
      "wrong document relations")
    verifyKeyboardEdges(root.view, host)
    verifyViewMargins(host)
    verifyViewGeometry(host)
    let calls = probe_sample_calls()
    let top = probe_band(2).insets.top
    root.additionalSafeAreaInsets.top = 23
    report()
    check(
      probe_sample_calls() == calls + 1 && probe_band(2).insets.top != top
        && probe_band(2).insets.top == Float(root.view.safeAreaInsets.top)
        && probe_band(0).insets.top == first.insets.top, "root-only change missed")
    host.frame.origin.y += 11
    report()
    check(
      probe_sample_calls() == calls + 2 && probe_band(0).frame.y == first.frame.y + 11,
      "session translation did not move the raw frame")
    report()
    check(probe_sample_calls() == calls + 2, "duplicate document report")
  }
}

extension FoldHostProbeMain {
  static func verifyViewGeometry(_ host: SessionView) {
    let card = UIScrollView(frame: CGRect(x: 8, y: 28, width: 210, height: 80))
    card.contentSize = CGSize(width: 480, height: 620)
    card.layoutMargins = UIEdgeInsets(top: 8, left: 30, bottom: 5, right: 5)
    host.addSubview(card)
    host.views[93] = card
    defer { host.views.removeValue(forKey: 93) }
    for offset in [CGPoint.zero, CGPoint(x: 10, y: 55)] {
      card.contentOffset = offset
      card.layoutIfNeeded()
      check(sampleViewGeometry(host), "missing view geometry")
      let guide = probe_guide()
      check(
        guide.top == 8 && guide.right == 5 && guide.bottom == 5 && guide.left == 30,
        "readable guide followed the document")
      if #available(iOS 26.0, *) {
        let regions = probe_view_regions()
        check(
          regions.present && regions.edges.1.1 == 5 && regions.edges.3.1 == 17.5,
          "view margins and readable region collapsed")
      }
    }
    card.frame.size.height = 6
    card.layoutIfNeeded()
    check(sampleViewGeometry(host) && probe_guide().bottom == 0, "empty readable guide lost")
    card.removeFromSuperview()
    check(
      sampleViewGeometry(host) && !probe_view_regions().present && probe_guide().left == 0,
      "detached view retained its measurements")
  }
}

@MainActor private final class MarginProbe: UIView {
  var writes = 0
  override var directionalLayoutMargins: NSDirectionalEdgeInsets {
    didSet { writes += 1 }
  }
}

extension FoldHostProbeMain {
  // The first layout enqueues a report. Its take can enqueue a second one.
  static func drainOwnerReports() {
    var finished = false
    DispatchQueue.main.async {
      DispatchQueue.main.async { finished = true }
    }
    let deadline = Date(timeIntervalSinceNow: 2)
    while !finished && Date() < deadline {
      RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.01))
    }
    check(finished, "main queue failed to drain owner reports")
  }

  static func verifyControllerMinimum(_ host: SessionView, _ controller: UIViewController) {
    var row = ExactSceneControllerMargins()
    row.node = 93
    row.minimum = 2
    func apply() {
      host.snapshot?.minimum = row
      syncControllerMargins(host, Revision(controller_margins: [row]), false)
    }
    apply()
    check(controller.viewRespectsSystemMinimumLayoutMargins, "descendant changed controller")
    row.node = 7
    apply()
    check(!controller.viewRespectsSystemMinimumLayoutMargins, "owner ignored minimum opt-out")
    drainOwnerReports()
    check(probe_min_left() == 0 && probe_min_right() == 0, "explicit zero minimums")
    let calls = probe_owner_calls()
    apply()
    drainOwnerReports()
    check(probe_owner_calls() == calls, "identical minimum policy resampled the controller")
    row.minimum = 1
    apply()
    check(controller.viewRespectsSystemMinimumLayoutMargins, "explicit minimum ignored")
    row.minimum = 2
    apply()
    row.minimum = 0
    apply()
    check(controller.viewRespectsSystemMinimumLayoutMargins, "unset did not restore minimums")
    row.minimum = 2
    apply()
    host.snapshot?.minimum = nil
    syncControllerMargins(host, Revision(), true)
    check(controller.viewRespectsSystemMinimumLayoutMargins, "retagged owner kept opt-out")
    drainOwnerReports()
  }

  static func verifyViewMargins(_ host: SessionView) {
    let parent = UIView(frame: CGRect(x: 8, y: 28, width: 210, height: 80))
    parent.layoutMargins = UIEdgeInsets(top: 3, left: 37, bottom: 3, right: 21)
    host.addSubview(parent)
    defer { parent.removeFromSuperview() }
    let card = MarginProbe(frame: parent.bounds)
    let original = card.directionalLayoutMargins
    let preserve = card.preservesSuperviewLayoutMargins
    let inset = card.insetsLayoutMarginsFromSafeArea
    var row = ExactSceneViewMargins()
    func write() {
      host.snapshot?.margins = row
      applyViewMargins(host, card, 93)
      card.layoutIfNeeded()
    }
    write()
    parent.addSubview(card)
    row.mode = 2
    row.right_or_leading = 30
    row.left_or_trailing = 5
    row.from_safe_area = 2
    row.preserve = 2
    card.semanticContentAttribute = .forceLeftToRight
    write()
    check(
      !card.insetsLayoutMarginsFromSafeArea && card.layoutMargins.left == 30
        && card.layoutMargins.right == 5, "logical margins lost")
    let writes = card.writes
    write()
    check(writes > 0 && card.writes == writes, "unchanged margins written")
    card.semanticContentAttribute = .forceRightToLeft
    check(card.layoutMargins.left == 5 && card.layoutMargins.right == 30, "logical margins frozen")
    row.mode = 1
    write()
    card.semanticContentAttribute = .forceLeftToRight
    check(
      card.layoutMargins.left == 5 && card.layoutMargins.right == 30, "physical margins reversed")
    row.preserve = 1
    write()
    check(
      card.preservesSuperviewLayoutMargins && card.layoutMargins.left == 37
        && card.layoutMargins.right == 30, "parent clearance added or ignored")
    func restored() -> Bool {
      card.directionalLayoutMargins == original && card.preservesSuperviewLayoutMargins == preserve
        && card.insetsLayoutMarginsFromSafeArea == inset
    }
    row = ExactSceneViewMargins()
    write()
    check(restored(), "unset did not restore this view's margins")
    row.mode = 2
    row.right_or_leading = 21
    write()
    resetViewMargins(host, card)
    check(restored(), "reused view retained margins")
    host.snapshot?.margins = nil
  }
}

extension FoldHostProbeMain {
  static func verifyScrollGuides(in parent: UIView) {
    let host = SessionView(frame: parent.bounds)
    let scroll = GeometryScroll(frame: CGRect(x: 4, y: 12, width: 240, height: 120))
    scroll.tag = 94
    host.views[94] = scroll
    parent.addSubview(scroll)
    defer {
      scroll.removeFromSuperview()
      probe_scroll_fields(0)
    }
    func settle() {
      scroll.layoutIfNeeded()
      RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.05))
    }
    scroll.contentInsetAdjustmentBehavior = .never
    scroll.contentInset.top = 13
    scroll.contentSize = CGSize(width: 240, height: 504.5)
    settle()
    probe_scroll_fields(6)
    sampleScrollGeometry(host)
    settle()
    let initial = probe_scroll()
    check(initial.frame.height == 120 && initial.content.height == 504.5, "lost manual scroll size")
    check(initial.adjusted.top == 0, "sampled unrequested adjustment")
    let before = probe_scroll_calls()
    scroll.contentOffset.y = 40
    settle()
    check(probe_scroll_calls() == before, "size-only reader followed offset")
    probe_scroll_fields(31)
    sampleScrollGeometry(host)
    let reported = probe_scroll_calls()
    scroll.contentOffset.y = 80
    settle()
    let moved = probe_scroll()
    check(
      probe_scroll_calls() > reported
        && moved.frame.y == Float(scroll.frameLayoutGuide.layoutFrame.origin.y)
        && moved.adjusted.top == Float(scroll.adjustedContentInset.top),
      "stale scroll frame or adjustment")
    let item = UIView()
    item.translatesAutoresizingMaskIntoConstraints = false
    scroll.addSubview(item)
    let guide = scroll.contentLayoutGuide
    NSLayoutConstraint.activate([
      item.topAnchor.constraint(equalTo: guide.topAnchor),
      item.leadingAnchor.constraint(equalTo: guide.leadingAnchor),
      item.bottomAnchor.constraint(equalTo: guide.bottomAnchor),
      item.trailingAnchor.constraint(equalTo: guide.trailingAnchor),
      item.widthAnchor.constraint(equalTo: scroll.frameLayoutGuide.widthAnchor),
      item.heightAnchor.constraint(equalToConstant: 620),
    ])
    parent.layoutIfNeeded()
    settle()
    check(
      guide.layoutFrame.height == 620 && probe_scroll().content.height == 620,
      "missed native content guide change")
    scroll.removeFromSuperview()
    settle()
    check(probe_scroll().frame.height == 0, "kept detached scroll measurement")
  }
}
