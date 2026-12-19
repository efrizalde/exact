extension ExactMacAppDelegate {
  @MainActor func exerciseWindow() {
    applicationDidFinishLaunching(Notification(name: NSApplication.didFinishLaunchingNotification))
    guard let window, let host = sessionView, macCoreOffMain == expectsWorker else {
      fatalError("missing pointer window or wrong engine")
    }
    func find(_ name: String) -> UInt32? { host.testIds.first { $0.value == name }?.key }
    func text(_ name: String) -> String { find(name).flatMap { host.snapshot?.text($0) } ?? "" }
    func until(_ label: String, _ ready: () -> Bool) {
      let deadline = Date().addingTimeInterval(15)
      while !ready() {
        if Date() > deadline {
          fatalError(
            "waiting for \(label), got \(text("sample")) and \(text("counts")) and \(text("edges")), pan \(text("pan-state")), press \(text("detail"))"
          )
        }
        RunLoop.main.run(until: Date().addingTimeInterval(0.01))
      }
    }
    until("divider") { find("divider") != nil }
    if !window.isKeyWindow { window.becomeKey() }
    guard let strip = host.views[find("divider")!] else { fatalError("divider has no hit surface") }
    func point(_ x: CGFloat, _ y: CGFloat = 25) -> NSPoint {
      host.convert(NSPoint(x: x, y: y), to: nil)
    }
    func send(
      _ type: NSEvent.EventType, _ x: CGFloat, _ flags: NSEvent.ModifierFlags = [], y: CGFloat = 25,
      at time: TimeInterval = ProcessInfo.processInfo.systemUptime
    ) {
      window.sendEvent(
        NSEvent.mouseEvent(
          with: type, location: point(x, y), modifierFlags: flags,
          timestamp: time, windowNumber: window.windowNumber,
          context: nil, eventNumber: 1, clickCount: 1, pressure: type == .leftMouseUp ? 0 : 0.5)!)
    }
    guard let thumb = host.views[find("thumb")!] as? SceneBoxView, thumb.pointerTarget.listens
    else { fatalError("a layout pan alone must accept a drag") }

    func midpoint(_ view: NSView) -> NSPoint {
      view.convert(NSPoint(x: view.bounds.midX, y: view.bounds.midY), to: host)
    }
    @discardableResult
    func checkCursor(_ name: String, _ x: CGFloat, _ expected: NSCursor, y: CGFloat? = nil)
      -> NSPoint
    {
      let view = host.views[find(name)!]!
      let p = view.convert(NSPoint(x: x, y: y ?? view.bounds.midY), to: nil)
      NSCursor.crosshair.push()
      defer { NSCursor.pop() }
      host.cursorUpdate(
        with: NSEvent.enterExitEvent(
          with: .cursorUpdate, location: p, modifierFlags: [],
          timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
          context: nil, eventNumber: 2, trackingNumber: 0, userData: nil)!)
      guard NSCursor.current == expected, host.currentCursor == expected else {
        fatalError("wrong cursor over \(name) at \(x): \(NSCursor.current)")
      }
      return p
    }
    checkCursor("box", 8, .pointingHand)
    checkCursor("link", 8, .pointingHand)
    let besideLink = checkCursor("paragraph", 95, .arrow)
    let overLink = checkCursor("paragraph", 8, .pointingHand)
    guard let link = host.contentHit(at: overLink), link === host.views[find("inline")!]
    else { fatalError("the inline cursor and press must target the same link") }
    checkCursor("wrapped", 8, .pointingHand, y: 8)
    checkCursor("wrapped", 8, .pointingHand, y: 24)
    checkCursor("wrapped", 68, .arrow, y: 24)

    func checkRotation(_ name: String, _ direction: CGFloat) {
      guard let id = find(name), let view = host.views[id], let snapshot = host.snapshot else {
        fatalError("missing rotated control")
      }
      let (parent, layout, _, _) = host.placement(id, in: snapshot)
      let mid = CGPoint(x: view.bounds.midX, y: view.bounds.midY)
      let centre = view.convert(mid, to: parent)
      let tip = view.convert(CGPoint(x: mid.x + 15, y: mid.y), to: parent)
      guard abs(centre.x - layout.midX) < 0.5, abs(centre.y - layout.midY) < 0.5,
        abs(tip.x - centre.x) < 0.5, abs(tip.y - centre.y - direction * 15) < 0.5,
        view.hitTest(tip) != nil, !placeMacView(view, layout, id, snapshot)
      else {
        fatalError("wrong rotated centre or hit geometry for \(name): \(centre) \(tip) \(layout)")
      }
    }
    checkRotation("thumb", 1)
    checkRotation("slider", -1)
    let pick = midpoint(host.views[find("pick")!]!)
    let x = floor(pick.x)
    let yPick = floor(pick.y)
    // A background window does not forward ordinary clicks to its first responder.
    // Use the hit view for an ordinary click and the window for pointer capture.
    let location = point(x, yPick)
    guard let hit = host.contentHit(at: location), hit === host.views[find("pick")!] else {
      fatalError("missing pick control at \(location)")
    }
    func edge(_ type: NSEvent.EventType, flags: NSEvent.ModifierFlags = [], at p: NSPoint? = nil)
      -> NSEvent
    {
      NSEvent.mouseEvent(
        with: type, location: p ?? location, modifierFlags: flags,
        timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
        context: nil, eventNumber: 3, clickCount: 2, pressure: type == .leftMouseUp ? 0 : 0.5)!
    }
    var opened: [String] = []
    host.externalLinks.open = { url in
      opened.append(url.absoluteString)
      return true
    }
    host.mouseMoved(with: edge(.mouseMoved, at: overLink))
    guard NSCursor.current == .pointingHand else { fatalError("mouse move missed inline link") }
    link.mouseDown(with: edge(.leftMouseDown, at: overLink))
    link.mouseUp(with: edge(.leftMouseUp, at: besideLink))
    guard opened.isEmpty else { fatalError("released outside the link") }
    link.mouseDown(with: edge(.leftMouseDown, at: overLink))
    link.mouseUp(with: edge(.leftMouseUp, at: overLink))
    guard opened == ["https://example.test/details"] else {
      fatalError("inline link opened \(opened)")
    }
    let paragraph = host.views[find("paragraph")!]!
    func labels() -> [String]? {
      paragraph.accessibilityChildrenInNavigationOrder()?.compactMap {
        ($0 as? NSAccessibilityProtocol)?.accessibilityLabel()
      }.filter { !$0.isEmpty }
    }
    guard labels() == ["More details", "available"],
      link.accessibilityFrame().contains(window.convertPoint(toScreen: overLink)),
      !link.accessibilityFrame().contains(window.convertPoint(toScreen: besideLink)),
      link.accessibilityPerformPress(),
      opened == Array(repeating: "https://example.test/details", count: 2)
    else {
      fatalError(
        "inline link accessibility: \(String(describing: labels())), \(link.accessibilityFrame()), \(opened)"
      )
    }
    hit.mouseDown(with: edge(.leftMouseDown))
    hit.mouseUp(with: edge(.leftMouseUp, flags: [.command, .shift, .option]))
    until("modified press at release") {
      text("detail") == "pickSAM/\(Int(x))/\(Int(yPick))/2"
    }
    precondition(host.performAccessiblePress(find("pick")!))
    until("accessibility clears the mouse record") { text("detail") == "pick/0/0/0" }

    let origin = midpoint(thumb)
    let t = floor(ProcessInfo.processInfo.systemUptime)
    send(.leftMouseDown, origin.x, y: origin.y, at: t)
    send(.leftMouseDragged, origin.x + 2, y: origin.y, at: t + 0.03125)
    send(.leftMouseDragged, origin.x + 12, y: origin.y + 4, at: t + 0.0625)
    until("pan from down") {
      text("pan-state") == "12/4/M/" && midpoint(thumb).x == origin.x + 12
    }
    send(.leftMouseDragged, origin.x + 15, y: origin.y + 6, at: t + 0.09375)
    send(.leftMouseDragged, origin.x + 20, y: origin.y + 8, at: t + 0.125)
    send(.leftMouseUp, origin.x + 20, y: origin.y + 8, at: t + 0.140625)
    until("window deltas and last sample speed") { text("pan-state") == "20/8/MMR/160/64" }

    checkRotation("thumb", 1)
    let slider = host.views[find("slider")!]!
    let s = midpoint(slider)
    send(.leftMouseDown, s.x, y: s.y)
    send(.leftMouseDragged, s.x, y: s.y + 9)
    send(.leftMouseDragged, s.x + 15, y: s.y)
    send(.leftMouseUp, s.x + 15, y: s.y)
    send(.leftMouseDown, s.x, y: s.y)
    send(.leftMouseUp, s.x + 2, y: s.y)
    until("reserved axis then click") { text("pan-state") == "20/8/MMRC/160/64" }

    send(.leftMouseDown, s.x, y: s.y, at: t)
    send(.leftMouseDragged, s.x + 10, y: s.y - 5, at: t + 0.0625)
    send(.leftMouseUp, s.x + 12, y: s.y - 6, at: t + 0.125)
    until("last delta before release without a click") {
      text("pan-state") == "32/2/MMRCMMR/32/-16"
    }
    let next = midpoint(slider)
    send(.leftMouseDown, next.x, y: next.y, at: t)
    send(.leftMouseDragged, next.x - 8, y: next.y, at: t + 0.0625)
    window.resignKey()
    send(.leftMouseUp, next.x - 14, y: next.y, at: t + 0.125)
    until("interruption calls cancel once") { text("pan-state") == "24/2/MMRCMMRMK/0/0" }
    window.becomeKey()

    host.updatePointerTarget(windowPoint: point(283))
    guard host.currentCursor == .resizeLeftRight else { fatalError("missing divider cursor") }
    until("divider hover") { text("hover") == "in/0" }
    let motion = NSEvent.mouseEvent(
      with: .mouseMoved, location: point(283), modifierFlags: [],
      timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
      context: nil, eventNumber: 2, clickCount: 0, pressure: 0)!
    NSCursor.crosshair.push()
    window.resignKey()
    host.mouseMoved(with: motion)
    host.cursorUpdate(with: motion)
    precondition(host.hoveredNode == nil && NSCursor.current == .crosshair)
    host.mouseExited(with: motion)
    guard host.hoveredNode == nil, host.currentCursor == .arrow, NSCursor.current == .crosshair
    else { fatalError("inactive window kept hover or set another window's cursor") }
    NSCursor.pop()
    until("divider exit on window change") { text("hover") == "out/1" }
    window.becomeKey()
    host.mouseMoved(with: motion)
    until("reenter after activation") { text("hover") == "in/1" }
    send(.leftMouseDown, 283)
    until("down") { text("sample") == "mouse/0/1/3" }
    send(.leftMouseDragged, 403, .shift)
    until("pane at 400") {
      strip.convert(.zero as NSPoint, to: host).x == 400 && text("sample") == "123/25/shift"
    }
    send(.leftMouseDragged, 390)
    send(.leftMouseDragged, 353)
    // The divider widens on pointerup. Sample the cursor during that publication,
    // before another mouse event can refresh it.
    let inbox = host.views[find("inbox")!]!
    precondition(host.pointerInput.cursor(inbox) == .resizeLeftRight)
    strip.postsFrameChangedNotifications = true
    var released = false
    let observer = NotificationCenter.default.addObserver(
      forName: NSView.frameDidChangeNotification, object: strip, queue: nil
    ) { _ in
      MainActor.assumeIsolated {
        if strip.frame.width == 8 { released = host.pointerInput.cursor(inbox) == .crosshair }
      }
    }
    send(.leftMouseUp, 60)
    until("last move before up") {
      strip.convert(.zero as NSPoint, to: host).x == 350 && text("counts") == "1/2/1"
    }
    NotificationCenter.default.removeObserver(observer)
    guard released else { fatalError("released divider retained its cursor") }
    send(.leftMouseDown, 353)
    window.resignKey()
    send(.leftMouseUp, 482)
    until("one release on cancellation") { text("counts") == "2/2/2" }
    window.becomeKey()
    guard let button = host.views[find("drag")!] else { fatalError("missing drag button") }
    let center = midpoint(button)
    send(.leftMouseDown, center.x, y: center.y)
    send(.leftMouseUp, center.x, [.shift], y: center.y)
    until("press after up") {
      text("edges") == "DU/1" && text("detail").hasPrefix("dragS/")
        && text("detail").hasSuffix("/1")
    }
    send(.leftMouseDown, center.x, y: center.y, at: t)
    send(.leftMouseDragged, center.x + 15, y: center.y, at: t + 0.0625)
    send(.leftMouseUp, center.x + 15, y: center.y, at: t + 0.25)
    until("pointer drag and pan with a pause before release") {
      text("edges") == "DUDMU/1" && text("pan-state") == "39/2/MMRCMMRMKMR/0/0"
    }
    send(.leftMouseDown, center.x, y: center.y)
    send(.leftMouseDragged, center.x + 7, y: center.y)
    until("pan before replacement") {
      text("edges") == "DUDMUDM/1" && text("pan-state") == "46/2/MMRCMMRMKMRM/0/0"
    }
    _ = host.performAccessiblePress(find("replace")!)
    until("replacement") { find("other") != nil }
    send(.leftMouseUp, center.x, y: center.y)
    _ = host.performAccessiblePress(find("other")!)
    until("only the explicit press and no stale release") {
      text("edges") == "DUDMUDM/2" && text("pan-state") == "46/2/MMRCMMRMKMRM/0/0"
    }
    let prefix = checkCursor("paragraph", 8, .arrow)
    let moved = checkCursor("paragraph", 48, .pointingHand)
    let frame = link.accessibilityFrame()
    guard labels() == ["Read", "More details", "available"],
      !frame.contains(window.convertPoint(toScreen: prefix)),
      frame.contains(window.convertPoint(toScreen: moved))
    else { fatalError("stale inline link frame or reading order") }

    // The toolbar can take the hit between mouse down and mouse up.
    window.styleMask.insert(.fullSizeContentView)
    window.layoutIfNeeded()
    let y = host.safeAreaInsets.top + 4
    let divider = point(353, y)
    host.updatePointerTarget(windowPoint: divider)
    guard host.currentCursor == .resizeLeftRight else { fatalError("missing exposed cursor") }
    send(.leftMouseDown, 70, y: y)
    until("capture before toolbar") { text("edges") == "DUDMUDMB/2" }
    window.toolbar = NSToolbar(identifier: "navigation")
    window.layoutIfNeeded()
    guard !window.contentLayoutRect.contains(divider),
      host.hitTest(host.superview!.convert(divider, from: nil)) === strip
    else { fatalError("toolbar did not cover the divider") }
    send(.leftMouseUp, 70, y: y)
    until("release under toolbar") { text("edges").hasPrefix("DUDMUDMBE") }
    _ = host.performAccessiblePress(find("other")!)
    until("press after toolbar") { text("edges").hasSuffix("/3") }
    NSCursor.crosshair.push()
    defer { NSCursor.pop() }
    host.updatePointerTarget(windowPoint: divider)
    let cursor = host.currentCursor == .resizeLeftRight || NSCursor.current != .crosshair
    let down = NSEvent.mouseEvent(
      with: .leftMouseDown, location: divider, modifierFlags: [],
      timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
      context: nil, eventNumber: 1, clickCount: 1, pressure: 0.5)!
    let captured = host.pointerInput.route(host, down)
    guard !cursor, !captured, text("edges") == "DUDMUDMBE/3" else {
      fatalError(
        "toolbar hit reached content, cursor=\(cursor) capture=\(captured) \(text("edges"))")
    }
  }
}
