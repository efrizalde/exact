extension ExactMacAppDelegate {
  @MainActor func exerciseWindow() {
    applicationDidFinishLaunching(Notification(name: NSApplication.didFinishLaunchingNotification))
    guard let window, let host = sessionView else { fatalError("missing window") }
    func find(_ name: String) -> UInt32? { host.testIds.first { $0.value == name }?.key }
    func wait(_ ready: () -> Bool) {
      let deadline = Date().addingTimeInterval(10)
      while !ready() {
        if Date() > deadline { fatalError("section update timed out") }
        RunLoop.main.run(until: Date().addingTimeInterval(0.01))
      }
      window.layoutIfNeeded()
    }
    wait { find("auto") != nil }
    guard let snapshot = host.snapshot, let list = host.views[find("groups")!] as? SceneScrollView,
      macCoreOffMain == expectsWorker
    else { fatalError("expected grouped list and correct session owner") }
    let doc = list.flippedDoc
    var extent = doc.frame.size
    let clip = list.contentView
    let label = host.views[find("first")!]!
    func header(_ name: String) -> UInt32 { UInt32(snapshot.parent(find(name)!)) }
    func slot(_ name: String) -> CGRect {
      let id = header(name)
      let section = snapshot.node(snapshot.parent(id))!.frame
      return snapshot.node(id)!.frame.offsetBy(dx: section.minX, dy: section.minY)
    }
    func move(_ offset: CGFloat) {
      clip.scrollToPosition(CGPoint(x: 0, y: offset))
      list.reflectScrolledClipView(clip)
      if abs(clip.scrollPosition.y - offset) > 0.5 { fatalError("unexpected clip offset") }
    }
    func check(_ name: String, _ y: CGFloat) {
      let id = find(name)!
      let view = host.views[id]!
      let actual: CGFloat
      if let box = host.views[header(name)] {
        precondition(view.isDescendant(of: box))
        actual = box.convert(box.bounds, to: doc).minY
      } else {
        actual = view.convert(view.bounds, to: doc).minY - snapshot.node(id)!.frame.minY
      }
      guard abs(actual - y) <= 0.5, doc.frame.size == extent else {
        fatalError("\(name) at \(actual), expected \(y), document \(doc.frame.size) vs \(extent)")
      }
    }
    func expectFront(_ name: String, _ color: UInt32) {
      guard let box = host.views[header(name)] as? SceneBoxView else {
        fatalError("missing header \(name)")
      }
      box.displayIfNeeded()
      let point = box.convert(CGPoint(x: box.bounds.midX, y: box.bounds.midY), to: doc)
      let target = doc.hitTest(doc.convert(point, to: doc.superview))
      guard target === box || target?.isDescendant(of: box) == true,
        box.layer?.backgroundColor == packedNSColor(color).cgColor
      else {
        fatalError(
          "\(name) hit \(String(describing: target)), color \(String(describing: box.layer?.backgroundColor))"
        )
      }
    }
    func toggle(_ pinned: Bool) {
      guard host.performAccessiblePress(find("switch")!) else { fatalError("missing switch") }
      wait {
        let flags = snapshot.node(header("first"))!.flags
        return (flags & SceneFlag.stickyTopHeader != 0) == pinned
      }
      precondition(host.views[find("first")!] === label)
    }
    for scale: CGFloat in [1, 2] {
      let grid = PixelGrid(scale: scale)
      let edge: CGFloat = 100 + 21 / 64
      let a = grid.snapRect(CGRect(x: 0, y: 0, width: edge, height: edge), origin: .zero)
      let b = grid.snapRect(
        CGRect(x: edge, y: edge, width: 37, height: 37),
        origin: CGPoint(x: edge, y: edge))
      precondition(a.maxX == b.minX && a.maxY == b.minY && a.maxY == grid.snap(edge))
    }
    let first = slot("first")
    move(60)
    check("first", 60)
    expectFront("first", 0xe4ec_f8ff)
    let second = slot("second")
    check("second", second.minY)
    toggle(false)
    check("first", first.minY)
    let point = doc.convert(CGPoint(x: 150, y: 78), to: doc.superview)
    guard let target = doc.hitTest(point), let row = host.views[find("covered")!],
      target === row || target.isDescendant(of: row)
    else { fatalError("released header still covers row") }
    toggle(true)
    check("first", 60)
    list.contentInsets = NSEdgeInsets(top: 13, left: 0, bottom: 0, right: 0)
    window.layoutIfNeeded()
    precondition(clip.contentInsets.top == 13)
    check("first", clip.bounds.minY + 13)
    let group = UInt32(snapshot.parent(header("first")))
    guard let cardID = snapshot.children(group).last,
      let card = host.views[cardID] as? SceneBoxView, let layer = card.layer
    else { fatalError("missing grouped card") }
    let frame = card.frame
    let appearance = window.appearance
    for (mode, rgba) in [(NSAppearance.Name.aqua, UInt32(0x0000_0008)), (.darkAqua, 0xffff_ff08)] {
      window.appearance = NSAppearance(named: mode)
      host.refreshAllAppearances()
      card.displayIfNeeded()
      let surfaces = [layer] + (layer.sublayers ?? [])
      guard
        surfaces.contains(where: {
          $0.cornerRadius == 10 && $0.backgroundColor == packedNSColor(rgba).cgColor
        })
      else { fatalError("grouped card lost the window tint in \(mode)") }
      let lines =
        layer.sublayers?.compactMap { $0 as? CAShapeLayer }.filter {
          $0.fillColor == packedNSColor((rgba & 0xffff_ff00) | 12).cgColor
        } ?? []
      guard lines.count == 1, let path = lines.first?.path else {
        fatalError("missing grouped separators")
      }
      let rows = snapshot.children(cardID).compactMap { snapshot.node($0)?.frame }
      precondition(rows.count == 5)
      for (index, row) in rows.enumerated() {
        let y = row.maxY + 0.5
        let expected = index == 0 || index == 3
        for x in [CGFloat(9.5), 10.5, frame.width - 10.5, frame.width - 9.5] {
          let inside = x > 10 && x < frame.width - 10
          precondition(path.contains(CGPoint(x: x, y: y)) == (expected && inside))
        }
        if index + 1 < rows.count {
          precondition(abs(rows[index + 1].minY - row.maxY - 1) < 0.01)
        }
      }
      precondition(card.frame == frame)
      check("first", clip.bounds.minY + 13)
      expectFront("first", 0xe4ec_f8ff)
    }
    window.appearance = appearance
    host.refreshAllAppearances()
    let end = snapshot.node(snapshot.parent(header("first")))!.frame.maxY
    move(end - 5)
    check("first", end - first.height)
    move(second.minY + 55)
    check("second", clip.scrollPosition.y)
    expectFront("second", 0xffee_ddff)
    move(slot("auto").minY + 50)
    check("auto", slot("auto").minY)
    for refresh in [false, true] {
      move(slot("third").minY + 45)
      check("third", clip.scrollPosition.y)
      if refresh { host.refreshAllAppearances() }
      move(end - 90)
      check("first", clip.scrollPosition.y)
      expectFront("first", 0xe4ec_f8ff)
      check("second", second.minY)
    }
    move(0)
    check("first", first.minY)
    precondition(slot("first") == first)
    let section = snapshot.parent(header("third"))
    let bottom = snapshot.node(section)!.frame.maxY
    let resizeOffset = bottom + 24
    move(resizeOffset)
    for growth in [CGFloat(100), 0] {
      guard host.performAccessiblePress(find("resize")!) else { fatalError("missing resize") }
      wait { abs(snapshot.node(section)!.frame.maxY - bottom - growth) <= 0.5 }
      extent.height += growth == 0 ? -100 : 100
      let grid = PixelGrid(scale: window.backingScaleFactor)
      let origin = host.placement(list.nodeId, in: snapshot).2.y
      let edge = grid.snap(origin + bottom + growth) - grid.snap(origin)
      check("third", min(resizeOffset, edge - host.views[header("third")]!.frame.height))
    }
    // The clip keeps the signed margin. The header stays below the toolbar.
    move(60)
    let zero = NSEdgeInsets()
    list.additionalSafeAreaInsets = NSEdgeInsets(top: 32, left: 0, bottom: 0, right: 0)
    list.setNavigationInsets(primary: true, creditLimit: zero)
    window.layoutIfNeeded()
    let band = list.safeAreaInsets.top
    precondition(band >= 32)
    for top: CGFloat in [0, 9, 32] {
      let paid = NSEdgeInsets(top: top, left: 0, bottom: 0, right: 0)
      list.setNavigationInsets(primary: true, creditLimit: paid, padding: paid)
      for margin: CGFloat in [-12, -60, 0] {
        let content = NSEdgeInsets(top: margin, left: 0, bottom: 0, right: 0)
        list.setScrollPolicy(
          MacScrollPolicy(manual: true, automaticIndicators: false, content: content, track: zero))
        window.layoutIfNeeded()
        move(90)
        precondition(clip.contentInsets.top == max(0, band - top + margin))
        check("first", clip.bounds.minY + band)
        expectFront("first", 0xe4ec_f8ff)
      }
    }
    print("Verified pinned section positions, hits, paints, insets and section resizing")
  }
}
