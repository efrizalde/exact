extension ExactMacAppDelegate {
  @MainActor func exerciseWindow() {
    applicationDidFinishLaunching(Notification(name: NSApplication.didFinishLaunchingNotification))
    guard let window, let host = sessionView else { fatalError("missing window") }
    defer { window.orderOut(nil) }
    window.layoutIfNeeded()
    if !window.isKeyWindow { window.becomeKey() }
    func node(_ name: String) -> UInt32 {
      guard let id = host.testIds.first(where: { $0.value == name })?.key else {
        fatalError("missing \(name)")
      }
      return id
    }
    func point(_ name: String, x: CGFloat? = nil) -> NSPoint {
      let view = host.views[node(name)]!
      let p = view.convert(NSPoint(x: x ?? view.bounds.midX, y: view.bounds.midY), to: nil)
      precondition((p.y > window.contentLayoutRect.maxY) == (name != "below"), name)
      return p
    }
    func click(_ name: String, at p: NSPoint, expecting log: String) {
      guard let hit = host.contentHit(at: p), hit === host.views[node(name)],
        !hit.mouseDownCanMoveWindow
      else { fatalError("window missed \(name) at \(p)") }
      for type in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
        window.sendEvent(
          NSEvent.mouseEvent(
            with: type, location: p, modifierFlags: [],
            timestamp: ProcessInfo.processInfo.systemUptime,
            windowNumber: window.windowNumber, context: nil, eventNumber: 1, clickCount: 1,
            pressure: type == .leftMouseDown ? 1 : 0)!)
      }
      guard host.snapshot?.text(node("log")) == log else { fatalError("missed press \(log)") }
    }
    click("below", at: point("below"), expecting: "-L")
    click("box", at: point("box", x: 8), expecting: "-LB")
    click("box", at: point("caption"), expecting: "-LBB")
    click("painted", at: point("painted"), expecting: "-LBBP")
    precondition(host.contentHit(at: point("painted"))?.mouseDownCanMoveWindow == true)
    precondition(host.contentHit(at: point("ground"))?.mouseDownCanMoveWindow == true)
    click("below", at: point("below"), expecting: "-LBBPL")
    click("painted", at: point("painted"), expecting: "-LBBPLP")
    let close = window.standardWindowButton(.closeButton)!
    let center = close.convert(NSPoint(x: close.bounds.midX, y: close.bounds.midY), to: nil)
    precondition(host.superview?.hitTest(center) === close)
    window.toolbar = NSToolbar(identifier: "navigation")
    window.layoutIfNeeded()
    precondition(host.contentHit(at: point("box")) == nil)
  }
}
