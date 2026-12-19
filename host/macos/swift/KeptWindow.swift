// The primary window is eligible for Dock reopen until a command or the Dock restores it.
struct MacKeptWindow {
  weak var window: ExactWindow?
  var restores: UInt16 = 0
  @MainActor var active: Bool { window?.sessionView?.retired == false }
}

@MainActor func clearMacReopen(_ window: ExactWindow) {
  guard let app = NSApp.delegate as? ExactMacAppDelegate, app.keptWindow.window === window
  else { return }
  app.keptWindow.window = nil
  app.keptWindow.restores &+= 1
  if let host = window.sessionView { publishWindowPage(host) }
}

@MainActor func hideMacWindowIfKept(_ window: ExactWindow) -> Bool {
  guard let host = window.sessionView, host.isPrimaryWindow, !host.retired,
    let delegate = NSApp.delegate as? ExactMacAppDelegate,
    let options = Bundle.main.object(forInfoDictionaryKey: "ExactWindow") as? [String: Any],
    (!macAccessory && options["keepRunning"] as? Bool == true) || hasMacStatusItems(host)
  else { return false }
  if delegate.keptWindow.window === window { return true }
  delegate.keptWindow.window = window
  let wasKey = host.isWindowKey
  window.orderOut(nil)
  // An inactive window can hide without a resignKey callback.
  if wasKey == host.isWindowKey { publishWindowPage(host) }
  return true
}

// An accessory has no Dock tile. Decide after status placement and before
// launch commands, so an explicit focus can still show the first window.
@MainActor func settleMacAccessory(_ host: SessionView) {
  guard macAccessory, host.isPrimaryWindow, !host.retired,
    let window = host.window as? ExactWindow,
    let app = NSApp.delegate as? ExactMacAppDelegate,
    host.firstFrameTime == nil || app.keptWindow.active
  else { return }
  if !hasMacStatusItems(host) {
    fputs("exact-macos: no status item can reach the app, showing its window\n", stderr)
    showMacWindow(window)
  } else if host.firstFrameTime == nil {
    _ = hideMacWindowIfKept(window)
  }
}

extension ExactMacAppDelegate: NSWindowDelegate {
  // A standalone window has no registry to handle the delegate callbacks.
  func windowShouldClose(_ sender: NSWindow) -> Bool {
    guard let window = sender as? ExactWindow else { return true }
    return !hideMacWindowIfKept(window)
  }

  func windowWillClose(_ notification: Notification) {
    guard let window = notification.object as? ExactWindow, let host = window.sessionView
    else { return }
    host.retireWindow()
    releasePrimaryWindow(window)
  }

  @MainActor func applicationShouldHandleReopen(
    _ sender: NSApplication, hasVisibleWindows flag: Bool
  ) -> Bool {
    guard keptWindow.active, let window = keptWindow.window else { return true }
    clearMacReopen(window)
    if !ProcessInfo.processInfo.arguments.contains("--exact-background") {
      if window.isMiniaturized { window.deminiaturize(nil) }
      window.makeKeyAndOrderFront(nil)
    }
    return false
  }
}
