extension ExactMacAppDelegate {
  @MainActor func exerciseWindow() {
    applicationDidFinishLaunching(Notification(name: NSApplication.didFinishLaunchingNotification))
    guard let window, let host = sessionView, macCoreOffMain == expectsWorker
    else { fatalError("missing window or wrong owner") }
    window.layoutIfNeeded()
    precondition(!window.styleMask.contains(.fullSizeContentView))
    let size = host.bounds.size
    let initial = host.safeAreaInsets
    func check(_ extra: NSEdgeInsets) {
      host.additionalSafeAreaInsets = extra
      window.layoutIfNeeded()
      let safe = host.safeAreaInsets
      precondition(NSEdgeInsetsEqual(extra, NSEdgeInsets()) || !NSEdgeInsetsEqual(safe, initial))
      let expected = [safe.top, safe.right, safe.bottom, safe.left]
        .map { String(Int($0)) }.joined(separator: ",")
      let until = Date().addingTimeInterval(4)
      while true {
        let id = host.testIds.first { $0.value == "edges" }?.key
        let text = id.flatMap { host.snapshot?.text($0) }
        if text == expected { break }
        if Date() > until { fatalError("expected \(expected), got \(text ?? "missing")") }
        RunLoop.main.run(until: Date().addingTimeInterval(0.01))
      }
      precondition(!window.styleMask.contains(.fullSizeContentView))
      precondition(host.bounds.size == size)
    }
    check(NSEdgeInsets())
    check(NSEdgeInsets(top: 11, left: 17, bottom: 23, right: 31))
    check(NSEdgeInsets(top: 11, left: 17, bottom: 39, right: 31))
    check(NSEdgeInsets())
  }
}
