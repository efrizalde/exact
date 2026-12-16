extension FoldHostProbeMain {
  static func movingTitle() {
    let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 390, height: 844))
    let page = UIViewController()
    page.title = "Landmarks"
    let content = SceneContent(frame: window.bounds)
    page.view = content
    let nav = UINavigationController(rootViewController: page)
    nav.navigationBar.prefersLargeTitles = true
    page.navigationItem.largeTitleDisplayMode = .always
    let layout = ProbeLayout { _, environment in
      NSCollectionLayoutSection.list(
        using: .init(appearance: .insetGrouped), layoutEnvironment: environment)
    }
    let list = ProbeScroll(frame: content.bounds, collectionViewLayout: layout)
    list.register(UICollectionViewListCell.self, forCellWithReuseIdentifier: "row")
    let rows = ProbeRows()
    defer { withExtendedLifetime(rows) {} }
    list.dataSource = rows
    list.alwaysBounceVertical = true
    list.autoresizingMask = [.flexibleWidth, .flexibleHeight]
    content.addSubview(list)
    page.setContentScrollView(list, for: .top)
    window.rootViewController = nav
    window.isHidden = false
    defer { window.isHidden = true }
    let host = SessionView(frame: content.bounds)
    host.snapshot?.header.revision = 9
    host.views[11] = list
    host.locateScrollInset(11, under: content)
    func settle() {
      window.layoutIfNeeded()
      RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.05))
      window.layoutIfNeeded()
      list.layoutIfNeeded()
    }
    settle()
    let top = list.adjustedContentInset.top
    var heights: [CGFloat] = []
    let initial = layout.invalidations
    // Cross each title threshold and then set the settled position on
    // its new inset basis. UIKit can change the offset during the crossing.
    for offset: CGFloat in [-top, 12 - top, 24 - top, 180, 200, -top, -top] {
      list.setContentOffset(CGPoint(x: 0, y: offset), animated: false)
      settle()
      heights.append(nav.navigationBar.bounds.height)
      let before = layout.invalidations
      let writes = (list.contentWrites, list.indicatorWrites)
      let origin = list.contentOffset
      check(
        abs(list.adjustedContentInset.top - content.safeAreaInsets.top) < 0.5,
        "native list did not clear the title")
      host.terms.overlap.top = Float(content.safeAreaInsets.top)
      host.reportContentOwner(
        content, rect: content.bounds, node: 7, generation: 2,
        session: host.session!)
      list.layoutIfNeeded()
      print(
        "large title: bar \(heights.last!), safe \(content.safeAreaInsets.top), offset \(origin.y), native invalidations \(before - initial), added \(layout.invalidations - before)"
      )
      check(
        before == layout.invalidations && writes == (list.contentWrites, list.indicatorWrites)
          && origin == list.contentOffset, "writer disturbed native large title adjustment")
    }
    check(
      host.queries == Array(repeating: 11, count: heights.count),
      "missed the live navigation scroller")
    check(
      heights.min()! < heights[0] && abs(heights.last! - heights[0]) < 0.5,
      "large title did not collapse and expand")
    check(
      abs(list.contentOffset.y + list.adjustedContentInset.top) < 0.5,
      "did not return to the first row")

    // Drive one scroll step per display tick. UIKit can change the offset
    // when the title crosses a threshold, so start each step at its new value.
    final class Frames: NSObject {
      var sample: (() -> Void)?
      @objc func observe() { sample?() }
    }
    let steps = 28
    enum Motion { case scroll, reportedScroll, controllerEdge }
    func sweep(_ motion: Motion) -> [CGFloat] {
      let frames = Frames()
      let path = IndexPath(item: 4, section: 0)
      let samples = 2 * steps + 3
      var rows: [CGFloat] = []
      var collapsed = false
      var pendingTurn = false
      frames.sample = {
        guard !pendingTurn, rows.count < samples else { return }
        guard let cell = list.cellForItem(at: path) else {
          check(false, "missing reference row")
          return
        }
        let origin = list.contentOffset
        if motion == .reportedScroll {
          let queries = host.queries.count
          let invalidations = layout.invalidations
          let writes = (list.contentWrites, list.indicatorWrites)
          host.terms.overlap.top = Float(content.safeAreaInsets.top)
          host.reportContentOwner(
            content, rect: content.bounds, node: 7, generation: 2,
            session: host.session!)
          check(
            host.queries.count == queries + 1 && host.queries.last == 11,
            "expected one query for the moving list")
          check(
            invalidations == layout.invalidations && origin == list.contentOffset
              && writes == (list.contentWrites, list.indicatorWrites),
            "writer disturbed a title frame")
        }
        rows.append(cell.convert(cell.bounds, to: window).minY)
        if motion == .controllerEdge {
          check(
            abs(list.adjustedContentInset.top - content.safeAreaInsets.top) < 0.5,
            "automatic adjustment missed a moving controller edge")
          if rows.count <= 2 * steps {
            page.additionalSafeAreaInsets.top = 2 * CGFloat(min(rows.count, 2 * steps - rows.count))
            window.layoutIfNeeded()
            // A busy run loop can deliver two ticks before draining the main queue.
            // Give each distinct input one turn on both passes.
            pendingTurn = true
            DispatchQueue.main.async { pendingTurn = false }
          }
          return
        }
        if nav.navigationBar.bounds.height < heights[0] - 0.5 { collapsed = true }
        if rows.count <= 2 * steps {
          list.contentOffset.y = origin.y + (rows.count <= steps ? 4 : -4)
        } else if rows.count < samples {
          // Return to the native top after the expansion adjustment.
          list.contentOffset.y = -top
        }
      }
      let link = CADisplayLink(target: frames, selector: #selector(Frames.observe))
      link.add(to: .main, forMode: .common)
      defer { link.invalidate() }
      let deadline = Date(timeIntervalSinceNow: 10)
      while rows.count < samples && Date() < deadline {
        RunLoop.main.run(mode: .default, before: deadline)
      }
      check(
        rows.count == samples && (motion == .controllerEdge || collapsed)
          && abs(nav.navigationBar.bounds.height - heights[0]) < 0.5,
        "title sweep did not collapse and expand")
      check(
        abs(rows[0] - rows[steps]) > 1 && abs(rows[0] - rows[samples - 1]) < 0.5,
        "reference row did not move and return")
      return rows
    }
    let reference = sweep(.scroll)
    let observed = sweep(.reportedScroll)
    func firstDrift(_ positions: [CGFloat]) -> Int? {
      reference.indices.first { abs(reference[$0] - positions[$0]) >= 0.5 }
    }
    if let i = firstDrift(observed) {
      check(false, "row moved at title frame \(i): \(reference[i]) to \(observed[i])")
    }
    // A single bad position between two matching endpoints must be visible.
    var shifted = observed
    shifted[7] += 1
    check(firstDrift(shifted) == 7, "missed a one-point jump during title collapse")
    // Move the controller edge even on systems where the title changes
    // height in a single step. Only UIKit callbacks drive these reports.
    settle()
    let native = sweep(.controllerEdge)
    settle()
    content.tag = 7
    host.controllers[42] = page
    content.host = host
    defer { content.host = nil }
    var reported: [Float] = []
    host.onOwnerRefresh = { [weak host] edge in
      host?.terms.overlap.top = edge
      reported.append(edge)
    }
    content.setNeedsLayout()
    settle()
    let base = content.safeAreaInsets.top
    check(reported.last == Float(base), "missing initial controller edge")
    reported.removeAll()
    let writes = (list.contentWrites, list.indicatorWrites)
    let live = sweep(.controllerEdge)
    settle()
    let expected: [Float] = (1...(2 * steps)).map { i in
      Float(base) + 2 * Float(min(i, 2 * steps - i))
    }
    check(reported == expected, "missing, stale or repeated controller edge \(reported)")
    check(writes == (list.contentWrites, list.indicatorWrites), "rewrote native insets")
    check(zip(native, live).allSatisfy { abs($0 - $1) < 0.5 }, "controller report shifted a row")
    print(
      "controller sweep matched UIKit at \(live.count) positions with \(reported.count) reports")
    print("title sweep matched UIKit at \(reference.count) positions")
  }
}
