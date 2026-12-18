extension ExactMacAppDelegate {
  @MainActor func exerciseWindow() {
    applicationDidFinishLaunching(Notification(name: NSApplication.didFinishLaunchingNotification))
    guard let window, let host = sessionView, macCoreOffMain == expectsWorker else {
      fatalError("missing window")
    }
    func find(_ name: String) -> UInt32? { host.testIds.first { $0.value == name }?.key }
    func view(_ name: String) -> NSView? { find(name).flatMap { host.views[$0] } }
    func until(_ label: String, _ ready: () -> Bool) {
      let deadline = Date().addingTimeInterval(5)
      while !ready() {
        if Date() > deadline { fatalError(label) }
        RunLoop.main.run(until: Date().addingTimeInterval(0.01))
      }
    }
    func press(_ key: String) {
      until("mount " + key) { view(key)?.window != nil && !host.routeSheets.transitioning }
      precondition(host.performAccessiblePress(find(key)!))
    }
    func resize(_ width: CGFloat) {
      window.setContentSize(NSSize(width: width, height: 700))
      window.layoutIfNeeded()
    }
    resize(1024)
    press("enter")
    press("inspect")
    func attached() -> Bool {
      guard let id = find("panel"), let panel = host.views[id], let detail = view("detail"),
        let entry = host.snapshot?.entries.first(where: { $0.node == id })
      else { return false }
      return entry.column == 3 && entry.modal_group == 0 && panel.window === window
        && host.routeSheets.front == nil && detail.window === window
        && detail.convert(detail.bounds, to: host).maxX
          <= panel.convert(panel.bounds, to: host).minX
        && !host.routeSheets.transitioning
    }
    until("expected an attached inspector beside detail", attached)
    let panel = view("panel")!
    let pane = panel.superview!
    let native = NSSplitViewItem(inspectorWithViewController: NSViewController())
    precondition(abs(pane.bounds.width - native.minimumThickness) < 1)
    pane.additionalSafeAreaInsets = NSEdgeInsets(top: 13, left: 7, bottom: 17, right: 11)
    window.layoutIfNeeded()
    until("inspector used document edges") {
      let expected = pane.safeAreaLayoutGuide.frame
      return abs(panel.frame.minX - expected.minX) < 1 && abs(panel.frame.minY - expected.minY) < 1
        && abs(panel.bounds.width - expected.width) < 1
        && abs(panel.bounds.height - expected.height) < 1
    }
    until("native chain disagreed with inspector safe area") {
      let values = [pane.safeAreaInsets.top, window.contentView!.safeAreaInsets.top]
      return host.snapshot?.text(find("reported")!)
        == values.map { String(Int($0.rounded())) }.joined(separator: ",")
    }
    let choice = view("choose")!
    let point = choice.convert(
      CGPoint(x: choice.bounds.midX, y: choice.bounds.midY), to: host.superview)
    precondition(host.hitTest(point)?.isDescendant(of: choice) == true)
    press("choose")
    until("missing selection") { host.snapshot?.text(find("selection")!) == "Activities" }
    resize(390)
    func checkSheet(_ page: NSView) {
      until("compact inspector did not move to a sheet") {
        guard let sheet = host.routeSheets.front else { return false }
        return sheet.sheetParent === window && page.window === sheet
          && !host.routeSheets.transitioning
      }
      until("sheet reused the old column width") {
        guard let sheet = host.routeSheets.front?.contentView else { return false }
        return abs(sheet.bounds.width - host.bounds.width) < 1
      }
    }
    checkSheet(panel)
    resize(1024)
    until("inspector did not return to the split", attached)
    precondition(view("panel") === panel && host.snapshot?.text(find("selection")!) == "Activities")
    let previous = panel.superview!
    resize(900)
    until("split failed to follow the resized column") {
      abs(previous.convert(previous.bounds, to: host).maxX - host.bounds.maxX) < 1
    }
    press("close-panel")
    until("detail lost on close") { view("panel") == nil && view("detail")?.window === window }
    press("inspect")
    until("could not reopen", attached)
    let reopened = view("panel")!
    resize(390)
    checkSheet(reopened)
    precondition(host.performNavigationBack())
    until("compact Back should leave the detail") {
      view("panel") == nil && host.routeSheets.front == nil && view("detail")?.window === window
    }
    resize(1024)
    until("detail did not expand") {
      guard let id = find("detail") else { return false }
      return host.snapshot?.entries.contains { $0.node == id && $0.column == 1 } == true
    }
    press("inspect")
    until("could not attach after compact Back", attached)
    precondition(host.performNavigationBack())
    until("Back did not close detail and its inspector") {
      view("detail") == nil && view("panel") == nil && view("home")?.window === window
    }
  }
}
