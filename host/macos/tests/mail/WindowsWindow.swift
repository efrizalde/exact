extension ExactMacAppDelegate {
  @MainActor func exerciseWindow() {
    applicationDidFinishLaunching(Notification(name: NSApplication.didFinishLaunchingNotification))
    guard let window, let host = sessionView, let appHandle,
      let windows = windowRegistryStorage as? MacWindowRegistry, macCoreOffMain == expectsWorker
    else { fatalError("missing app or wrong window owner") }
    func until(_ label: String, _ ready: () -> Bool) {
      let deadline = Date().addingTimeInterval(8)
      while true {
        window.layoutIfNeeded()
        if ready() { return }
        if Date() > deadline {
          fatalError(
            "waiting for \(label), \(windows.liveCount) windows, \(host.testIds.values.sorted())")
        }
        RunLoop.main.run(until: Date().addingTimeInterval(0.01))
      }
    }
    func find(_ name: String, in view: SessionView) -> UInt32? {
      view.testIds.first { $0.value == name }?.key
    }
    func label(_ name: String, in view: SessionView) -> String? {
      find(name, in: view).flatMap { view.snapshot?.text($0) }
    }
    func press(_ name: String, in view: SessionView) {
      guard let node = find(name, in: view), view.performAccessiblePress(node) else {
        fatalError("press \(name) refused")
      }
    }
    func message(_ id: UInt64) -> SessionView {
      let secondary = { windows.findWindow(sessionId: id, targetId: nil) }
      until("message \(id)") {
        guard let win = secondary(), let view = win.sessionView else { return false }
        win.layoutIfNeeded()
        return label("title", in: view) == "Message"
      }
      return secondary()!.sessionView!
    }

    until("inbox") { find("open-0", in: host) != nil }
    let rows = find("rows", in: host)!
    guard let list = host.views[rows] as? SceneScrollView, scriptAppScroll(host, rows, 1200),
      scriptAppScrollSettle(host, rows)
    else { fatalError("scroll refused") }
    until("message row") { find("open-30", in: host) != nil }
    press("open-30", in: host)
    let detail = message(2)
    let target = "exact:entity:note:/note"
    guard findAppWindowByTarget(appHandle, target) == 2 else { fatalError("unregistered note") }
    press("star", in: detail)
    until("local edit") { label("title", in: detail) == "Starred" }
    let inboxSize = host.frame.size
    press("again", in: host)
    until("reuse request") { label("requests", in: host) == "Reuse 1" }
    guard windows.liveCount == 2, label("title", in: detail) == "Starred" else {
      fatalError("reopening the same destination lost its state")
    }
    guard host.frame.size == inboxSize, abs(host.bounds.width * 1.25 - inboxSize.width) < 0.01,
      abs(host.bounds.height * 1.25 - inboxSize.height) < 0.01,
      detail.bounds.size == detail.frame.size
    else { fatalError("page zoom must follow the issuing window across reuse") }
    press("fresh", in: host)
    let copy = message(3)
    guard copy.frame.size == inboxSize, copy.bounds.size == inboxSize else {
      fatalError("new window inherited the inbox zoom")
    }
    guard windows.liveCount == 3, copy !== detail, label("title", in: detail) == "Starred",
      host.views[rows] === list, abs(list.mainAxis().offset - 1200) < 1
    else { fatalError("fresh window changed another window") }
    func page(_ state: String) {
      until("inbox page \(state)") { label("page", in: host) == state }
      guard label("page", in: detail) == "visible live 0 idle" else {
        fatalError("restoring the inbox changed another page")
      }
    }
    page("visible live 0 idle")
    let original = host.session
    press("hide", in: host)
    until("command-only hide") { keptWindow.active && window.alphaValue == 0.375 }
    page("hidden kept 0 idle")
    guard host.bounds.size == inboxSize else { fatalError("reset left the inbox scaled") }
    guard !host.retired, host.session == original, detail.window?.alphaValue == 1,
      copy.window?.alphaValue == 1, windows.liveCount == 3
    else { fatalError("hide changed another window or lost a session") }
    press("show", in: host)
    until("window focus after revision") {
      !keptWindow.active && window.alphaValue == 1 && label("requests", in: host) == "Reuse 2"
    }
    page("visible live 1 idle")
    guard NSApp.delegate?.applicationShouldHandleReopen?(NSApp, hasVisibleWindows: true) == true,
      host.views[rows] === list, abs(list.mainAxis().offset - 1200) < 1
    else { fatalError("window focus left a stale reopen or lost the scrolled inbox") }
    press("chain", in: host)
    until("ordered commands") { window.alphaValue == 0.75 }
    guard !keptWindow.active else { fatalError("hide overtook focus") }
    page("visible live 2 idle")
    window.performClose(nil)
    page("hidden kept 2 idle")
    guard !applicationShouldTerminateAfterLastWindowClosed(NSApp), windows.liveCount == 3,
      !host.retired, host.session == original
    else { fatalError("Close retired the inbox") }
    copy.window?.performClose(nil)
    until("retired copy") { windows.liveCount == 2 && copy.session == nil }
    guard NSApp.delegate?.applicationShouldHandleReopen?(NSApp, hasVisibleWindows: true) == false,
      host.views[rows] === list, abs(list.mainAxis().offset - 1200) < 1,
      label("title", in: detail) == "Starred", host.session == original
    else { fatalError("Dock reopen lost the scrolled inbox or its sibling") }
    page("visible live 3 idle")
    press("leave", in: detail)
    until("new destination") {
      label("other", in: detail) == "Other" && findAppWindowByTarget(appHandle, target) == 0
    }
    guard windows.findWindow(sessionId: 0, targetId: target) == nil else {
      fatalError("reusing a window that left the destination")
    }
    press("again", in: host)
    let replacement = message(4)
    guard label("window-name", in: host) == "Window main.",
      label("window-name", in: replacement) == "Window ."
    else { fatalError("wrong primary or unnamed window identity") }
    press("compose", in: host)
    let compose = message(5)
    precondition(label("window-name", in: compose) == "Window compose.")
    press("compose-away", in: host)
    until("retarget same named window") {
      windows.liveCount == 4 && label("other", in: compose) == "Other"
        && label("window-name", in: compose) == "Window compose."
    }
    let before = exact_app_auth_epoch(appHandle)
    press("sign-out", in: host)
    until("sibling sign-out") {
      label("login", in: host) == "Signed out" && windows.liveCount == 1
        && detail.session == nil && replacement.session == nil && compose.session == nil
    }
    guard findAppWindowByTarget(appHandle, target) == 0 else { fatalError("stale target") }
    let late = windows.openAuxiliaryWindow(
      planData: planData, url: "/note", title: "Late", size: host.bounds.size, targetId: target,
      reuse: false, epoch: before)
    until("sign-out during launch") { windows.liveCount == 1 && late.sessionView?.session == nil }
    guard late.sessionView?.snapshot == nil else { fatalError("stale launch displayed a message") }
    print(
      "Checked list windows, reuse after navigation, independent edits, scroll, close and sign-out")

  }
}
