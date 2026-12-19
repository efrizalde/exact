extension ExactMacAppDelegate {
  @MainActor func exerciseWindow() {
    applicationDidFinishLaunching(Notification(name: NSApplication.didFinishLaunchingNotification))
    guard let window, let host = sessionView,
      let registry = windowRegistryStorage as? MacWindowRegistry
    else { fatalError("missing link window") }
    host.externalLinks.open = { _ in fatalError("internal route reached the system opener") }
    func click(_ name: String) {
      guard let id = host.testIds.first(where: { $0.value == name })?.key,
        let view = host.views[id]
      else { fatalError("missing link \(name)") }
      precondition(view.accessibilityURL() == nil)
      let center = view.convert(NSPoint(x: view.bounds.midX, y: view.bounds.midY), to: nil)
      func mouse(_ type: NSEvent.EventType) -> NSEvent {
        NSEvent.mouseEvent(
          with: type, location: center, modifierFlags: [], timestamp: 0,
          windowNumber: window.windowNumber, context: nil, eventNumber: 1, clickCount: 1,
          pressure: 1)!
      }
      let location = host.superview?.convert(center, from: nil) ?? center
      guard let hit = host.hitTest(location), hit === view else {
        fatalError("link was not the hit target at its center")
      }
      hit.mouseDown(with: mouse(.leftMouseDown))
      hit.mouseUp(with: mouse(.leftMouseUp))
    }
    window.becomeKey()
    let windows = NSApp.windowsMenu!
    let close = windows.items.first { $0.action == #selector(NSWindow.performClose(_:)) }!
    func checkStandardItems() {
      guard close.keyEquivalent.isEmpty,
        !windows.items.contains(where: { $0.action == #selector(NSWindow.performMiniaturize(_:)) })
      else { fatalError("window retained the disabled system shortcuts") }
    }
    checkStandardItems()
    let app = NSApp.mainMenu!.items.first!.submenu!
    let back = NSEvent.keyEvent(
      with: .keyDown, location: .zero, modifierFlags: .command, timestamp: 0,
      windowNumber: window.windowNumber, context: nil, characters: "[",
      charactersIgnoringModifiers: "[", isARepeat: false, keyCode: 33)!
    guard !host.performKeyEquivalent(with: back) else {
      fatalError("removed Back took its shortcut")
    }
    func preferences(_ id: UInt64) -> ExactWindow {
      guard registry.liveCount == 2,
        let win = registry.findWindow(sessionId: id, targetId: nil),
        let panel = win.sessionView?.snapshot,
        panel.order.contains(where: { panel.text($0) == "Preferences panel" })
      else { fatalError("expected one preferences window for session \(id)") }
      return win
    }
    func dockPin() -> NSMenuItem {
      guard let dock = NSApp.delegate?.applicationDockMenu?(NSApp),
        dock.items.count == 1, dock.items[0].title == "Pin"
      else { fatalError("missing the main window's Dock command") }
      return dock.items[0]
    }
    func choose(_ item: NSMenuItem, pinned: Bool) {
      guard let target = item.target, let action = item.action else {
        fatalError("missing Dock target")
      }
      precondition(NSApp.sendAction(action, to: target, from: item))
      let expected = pinned ? "Pinned" : "Unpinned"
      precondition(host.snapshot!.order.contains { host.snapshot!.text($0) == expected })
    }
    func checkName(_ win: ExactWindow, _ name: String) {
      guard let panel = win.sessionView?.snapshot,
        panel.order.contains(where: { panel.text($0) == "Name \(name)." })
      else { fatalError("wrong window identity for \(name)") }
    }
    let minimum = NSSize(width: 820, height: 540)
    func checkMinimum(_ win: ExactWindow) {
      win.setFrame(NSRect(origin: win.frame.origin, size: win.minSize), display: false)
      let content = win.contentView!.bounds.size
      guard content == minimum else {
        fatalError("\(win.title) has \(content) at its minimum, expected \(minimum)")
      }
    }
    checkName(window, "main")
    precondition(host.bounds.size == NSSize(width: 900, height: 640))
    checkMinimum(window)
    let initialPin = dockPin()
    click("preferences")
    let second = preferences(2)
    checkName(second, "settings")
    checkMinimum(second)
    guard second.title == "General" else { fatalError("Settings title is \(second.title)") }
    click("privacy")
    guard preferences(2) === second, second.title == "Privacy"
    else { fatalError("Expected Privacy in Settings, saw \(second.title)") }
    second.setFrameOrigin(NSPoint(x: 80, y: 90))
    let savedFrame = second.frame
    precondition(!second.styleMask.contains(.miniaturizable))
    precondition(second.standardWindowButton(.zoomButton)?.isEnabled != true)
    precondition(second.tabbingMode == .disallowed)
    window.resignKey()
    precondition(close.keyEquivalent == "w")
    second.becomeKey()
    checkStandardItems()
    precondition(NSApp.delegate?.applicationDockMenu?(NSApp) == nil)
    choose(initialPin, pinned: false)
    second.resignKey()
    precondition(close.keyEquivalent == "w" && close.keyEquivalentModifierMask == .command)
    window.becomeKey()
    checkStandardItems()
    choose(initialPin, pinned: false)
    choose(dockPin(), pinned: true)
    let key = NSEvent.keyEvent(
      with: .keyDown, location: .zero, modifierFlags: .command, timestamp: 0,
      windowNumber: window.windowNumber, context: nil, characters: ",",
      charactersIgnoringModifiers: ",", isARepeat: false, keyCode: 43)!
    precondition(host.performKeyEquivalent(with: key))
    precondition(preferences(2) === second && second.title == "Privacy")
    window.resignKey()
    second.becomeKey()
    precondition(!app.items.contains { $0.keyEquivalent == "," })
    precondition(!host.performKeyEquivalent(with: key))
    second.resignKey()
    window.becomeKey()
    second.close()
    precondition(registry.liveCount == 1)
    precondition(host.performKeyEquivalent(with: key))
    let fromKey = preferences(3)
    precondition(fromKey.title == "Privacy" && fromKey.frame == savedFrame)
    checkMinimum(fromKey)
    // A programmatic frame change can leave a saved window shorter than its minimum.
    fromKey.setFrame(NSRect(x: 80, y: 90, width: 860, height: 400), display: false)
    fromKey.close()
    guard let item = app.items.first(where: { $0.keyEquivalent == "," }) else {
      fatalError("no Settings command on the main window")
    }
    precondition(NSApp.sendAction(item.action!, to: item.target, from: item))
    let fromMenu = preferences(4)
    precondition(fromMenu.contentView?.bounds.size == NSSize(width: 860, height: 540))
    click("preferences")
    precondition(preferences(4) === fromMenu)
    click("fresh")
    precondition(registry.liveCount == 3)
    checkName(registry.findWindow(sessionId: 5, targetId: nil)!, "")
    window.setFrame(NSRect(x: 80, y: 90, width: 600, height: 400), display: false)
    click("compose")
    guard registry.liveCount == 4, let compose = registry.findWindow(sessionId: 6, targetId: nil)
    else { fatalError("expected a distinct named window at the same URL") }
    checkName(compose, "compose")
    precondition(compose.contentView?.bounds.size == minimum)
    precondition(compose.styleMask.contains(.miniaturizable))
    click("compose")
    precondition(registry.liveCount == 4)
    precondition(registry.findWindow(sessionId: 6, targetId: nil) === compose)
    checkMinimum(compose)
    compose.styleMask = [.borderless, .resizable]
    checkMinimum(compose)
    let settingsBefore = app.items.first { $0.keyEquivalent == "," }!
    let center = NotificationCenter.default
    center.post(name: NSApplication.willResignActiveNotification, object: NSApp)
    window.resignKey()
    window.becomeKey()
    center.post(name: NSApplication.didBecomeActiveNotification, object: NSApp)
    guard app.items.first(where: { $0.keyEquivalent == "," }) === settingsBefore
    else { fatalError("single-window reactivation rebuilt link window menus") }

    // Offscreen orderOut has no key callback. Supply it after the actual close request.
    window.performClose(nil)
    precondition(keptWindow.active && !host.retired)
    window.resignKey()
    precondition(applicationShouldHandleReopen(NSApp, hasVisibleWindows: false) == false)
    window.becomeKey()
    precondition(app.items.first(where: { $0.keyEquivalent == "," }) === settingsBefore)

    // A different window can take over a retained menu bar.
    center.post(name: NSApplication.willResignActiveNotification, object: NSApp)
    window.resignKey()
    compose.becomeKey()
    center.post(name: NSApplication.didBecomeActiveNotification, object: NSApp)
    precondition(!app.items.contains { $0.keyEquivalent == "," })
    checkStandardItems()
    compose.resignKey()
    window.becomeKey()
    guard app.items.contains(where: { $0.keyEquivalent == "," }) else {
      fatalError("returning from second window did not reinstall Settings")
    }
    let beforeClose = dockPin()
    center.post(name: NSApplication.willResignActiveNotification, object: NSApp)
    window.resignKey()
    checkStandardItems()
    precondition(app.items.contains { $0.keyEquivalent == "," })
    window.close()
    precondition(close.keyEquivalent == "w" && close.keyEquivalentModifierMask == .command)
    precondition(
      windows.items.contains(where: { $0.action == #selector(NSWindow.performMiniaturize(_:)) }))
    precondition(!app.items.contains { $0.keyEquivalent == "," })
    precondition(host.retired)
    precondition(NSApp.delegate?.applicationDockMenu?(NSApp) == nil)
    choose(beforeClose, pinned: true)
  }
}
