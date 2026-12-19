@MainActor
private final class CommandTarget: NSObject {
  var calls = 0
  @objc func performClose(_ sender: Any?) { calls += 1 }
  @objc func pasteAsPlainText(_ sender: Any?) { calls += 1 }
}

extension ExactMacAppDelegate {
  @MainActor func exerciseWindow() {
    guard let first = window, let original = sessionView else {
      fatalError("background window waited for a launch event")
    }
    applicationDidFinishLaunching(Notification(name: NSApplication.didFinishLaunchingNotification))
    guard let window, let host = sessionView, let bar = NSApp.mainMenu else {
      fatalError("missing command window")
    }
    guard window === first, host === original else { fatalError("started the session twice") }
    let standard = bar.items
    let app = standard.first!.submenu!
    let edit = standard.first { $0.submenu?.title == "Edit" }!.submenu!
    guard
      let plainPaste = edit.items.first(where: {
        $0.action == #selector(NSTextView.pasteAsPlainText(_:))
      }), plainPaste.target == nil, plainPaste.keyEquivalent == "V",
      plainPaste.keyEquivalentModifierMask == [.command, .option]
    else { fatalError("missing native Paste and Match Style shortcut") }
    let windows = NSApp.windowsMenu!
    let zoom = windows.addItem(
      withTitle: "Agrandir", action: #selector(NSWindow.performZoom(_:)), keyEquivalent: "")
    let close = windows.items.first { $0.action == #selector(NSWindow.performClose(_:)) }!
    let minimize = windows.items.first { $0.action == #selector(NSWindow.performMiniaturize(_:)) }!
    func checkWindowMenu(active: Bool) {
      guard close.keyEquivalent == (active ? "W" : "w"),
        close.keyEquivalentModifierMask == .command,
        windows.items.contains(minimize) != active,
        windows.items.contains(zoom) != active
      else {
        fatalError(
          "window commands did not follow activation: \(close.keyEquivalent), \(minimize.menu != nil)"
        )
      }
    }
    checkWindowMenu(active: false)
    let builtIns = [app, edit, windows].map { $0.items }
    func contains(_ menu: NSMenu, _ title: String) -> Bool {
      menu.items.contains { $0.title == title }
    }
    func view(_ name: String) -> NSView? {
      guard let id = host.testIds.first(where: { $0.value == name })?.key else { return nil }
      return host.views[id]
    }
    func checkTitles(_ flagged: Bool) {
      checkWindowMenu(active: true)
      let help = flagged ? nil : "Marquer comme lu : ⌘↩"
      guard let mark = view("mark"), mark.toolTip == help, mark.accessibilityHelp() == help,
        mark.accessibilityLabel() == "Mark read"
      else { fatalError("button lost its title or accessible name") }
      guard let command = edit.items.first(where: { $0.title == "Mark read" }),
        command.toolTip == help
      else { fatalError("wrong menu tooltip") }
      guard let details = view("details"), details.window === window,
        details.toolTip == (flagged ? "Hide details" : "Show details"),
        view("group")?.toolTip == (flagged ? nil : "Action group")
      else { fatalError("ordinary tooltips or their mounted children went stale") }
      guard let strip = view("scope")?.subviews.compactMap({ $0 as? NSSegmentedControl }).first,
        strip.toolTip(forSegment: 0) == nil,
        strip.toolTip(forSegment: 1) == (flagged ? nil : "Show flagged messages")
      else { fatalError("the segmented control lost the tab's title") }
    }
    func settings() -> [NSMenuItem] {
      app.items.filter { $0.keyEquivalent == "," && $0.keyEquivalentModifierMask == .command }
    }
    guard settings().isEmpty else { fatalError("inactive window owns Settings") }
    func dock(_ flagged: Bool) -> NSMenu {
      guard let menu = NSApp.delegate?.applicationDockMenu?(NSApp) else {
        fatalError("the app delegate supplied no Dock menu")
      }
      menu.update()
      guard
        menu.items.map({ $0.isSeparatorItem ? "-" : $0.title }) == [
          "Export", "Pin", "-", "Show unread", "Archive",
        ], menu.items.allSatisfy({ $0.keyEquivalent.isEmpty }),
        menu.items[1].state == (flagged ? .on : .off),
        menu.items[1].toolTip == "Pin this message",
        menu.items[3].state == (flagged ? .on : .off),
        menu.items[4].isEnabled == !flagged
      else { fatalError("incorrect Dock commands \(menu.items)") }
      return menu
    }
    func choose(_ item: NSMenuItem) {
      guard let target = item.target, let action = item.action else {
        fatalError("menu command has no target")
      }
      precondition(NSApp.sendAction(action, to: target, from: item))
    }
    precondition(NSApp.delegate?.applicationDockMenu?(NSApp) == nil)
    window.becomeKey()
    checkTitles(false)
    let handler = host.menuHostStorage as! MacMenuHost
    let initialDock = dock(false)
    let oldArchive = initialDock.items[4]
    choose(initialDock.items[1].copy() as! NSMenuItem)
    checkTitles(true)
    choose(oldArchive)
    checkTitles(true)
    let flaggedDock = dock(true)
    choose(flaggedDock.items[4])
    checkTitles(true)
    choose(flaggedDock.items[3])
    checkTitles(false)
    choose(oldArchive)
    checkTitles(false)
    precondition(!bar.items.compactMap(\.submenu).contains { contains($0, "Pin") })
    guard contains(app, "Mailboxes"), contains(edit, "Mark read"), contains(windows, "Next message")
    else {
      fatalError(
        "commands missed their standard menus: \(bar.items.map { $0.submenu?.title ?? "" })")
    }
    let menus = bar.items.compactMap(\.submenu)
    precondition(
      menus.dropFirst().map(\.title) == [
        "File", "Edit", "View", "Message", "Move To…", "Window", "Help",
      ])
    precondition(contains(menus[1], "Export") && contains(menus[7], "Commands"))
    let message = menus[4]
    precondition(
      message.items.map { $0.isSeparatorItem ? "-" : $0.title } == [
        "Flag", "Archive", "-", "Forward",
      ])
    precondition(message.items[0].state == .off && menus[5].items[0].state == .off)
    let archive = message.items[1]
    precondition(archive.keyEquivalent == "e" && archive.keyEquivalentModifierMask.isEmpty)
    precondition(archive.isEnabled)
    let mark = edit.items.first { $0.title == "Mark read" }!
    guard mark.keyEquivalent == "\r" && mark.keyEquivalentModifierMask == .command else {
      fatalError("wrong menu shortcut: \(mark.keyEquivalent)")
    }
    let next = windows.items.first { $0.title == "Next message" }!
    let down = String(UnicodeScalar(NSDownArrowFunctionKey)!)
    let f12 = String(UnicodeScalar(NSF12FunctionKey)!)
    guard next.keyEquivalent == down && next.keyEquivalentModifierMask == .option else {
      fatalError("wrong arrow shortcut: \(next.keyEquivalent)")
    }
    let functionKey = NSEvent.keyEvent(
      with: .keyDown, location: .zero, modifierFlags: .function, timestamp: 0,
      windowNumber: window.windowNumber, context: nil, characters: f12,
      charactersIgnoringModifiers: f12, isARepeat: false, keyCode: 111)!
    precondition(MacKeyChord.parse("Meta++") == MacKeyChord.parse("Meta+Plus"))
    precondition(MacKeyChord.parse("Meta+F36") == nil)
    func key(_ value: String, _ flags: NSEvent.ModifierFlags, _ code: UInt16) -> NSEvent {
      NSEvent.keyEvent(
        with: .keyDown, location: .zero, modifierFlags: flags, timestamp: 0,
        windowNumber: window.windowNumber, context: nil, characters: value,
        charactersIgnoringModifiers: value, isARepeat: false, keyCode: code)!
    }
    let receiver = CommandTarget()
    let previous = close.target
    close.target = receiver
    guard !bar.performKeyEquivalent(with: key("w", .command, 13)),
      bar.performKeyEquivalent(with: key("W", [.command, .shift], 13)), receiver.calls == 1
    else { fatalError("the remapped shortcut did not reach the native Close action exactly once") }
    close.target = previous
    for (name, value) in [("/", "?"), ("=", "+"), ("1", "!"), ("-", "_"), ("ä", "Ä")] {
      let chord = MacKeyChord.parse("Meta+Shift+\(name)")!
      let event = key(value, [.command, .shift], 40)
      precondition(chord == MacKeyChord.from(event) && chord.key == value)
      precondition(chord != MacKeyChord.parse("Meta+\(name)"))
    }
    precondition(MacKeyChord.parse("Meta+Shift+F12") != MacKeyChord.parse("Meta+F12"))
    let selectAll = edit.items.first { $0.action == #selector(NSText.selectAll(_:)) }!
    guard selectAll.keyEquivalent.isEmpty, message.items.last?.keyEquivalent == "a" else {
      fatalError("Select All shadowed the app's shortcut outside the editor")
    }
    guard let mute = menus[3].items.first(where: { $0.title == "Mute" }),
      let forwardItem = message.items.last
    else { fatalError("missing message commands") }
    func checkMuted(_ muted: Bool) {
      guard bar.items.compactMap(\.submenu).elementsEqual(menus, by: ===),
        menus[3].items.contains(where: { $0 === mute }),
        message.items.last === forwardItem, message.items[1] === archive,
        mute.state == (muted ? .on : .off), mute.title == (muted ? "Unmute" : "Mute"),
        mute.toolTip == (muted ? "Resume alerts" : nil),
        forwardItem.isEnabled == !muted, handler.validateMenuItem(forwardItem) == !muted,
        (handler.shortcutIndex[MacKeyChord.parse("Meta+A")!] == nil) == muted
      else { fatalError("a command state change replaced menu items or left them stale") }
    }
    // Help follows Edit in AppKit, but Send precedes Retry in the document.
    let send = menus[7].items.first { $0.title == "Send now" }!
    let retry = edit.items.first { $0.title == "Retry" }!
    let redo = edit.items.first { $0.action == #selector(SceneTextAreaView.redo(_:)) }!
    let redoKey = key("Z", [.command, .shift], 6)
    func recorded() -> String {
      let id = host.testIds.first { $0.value == "called" }!.key
      return host.snapshot!.text(id)
    }
    let move = edit.items.first { $0.title == "Move" }!
    let moveKey = key("u", .command, 32)
    let expandKey = key("b", .command, 11)
    let actions = host.testIds.first { $0.value == "actions" }!.key
    let scene = host.snapshot!
    var commands = handler.commands
    let roots = scene.all.filter { scene.parent($0) < 0 }
    precondition(
      !commands.update(
        whole: false, candidates: [], changed: [actions], removed: [], reordered: false,
        refreshAll: false, roots: roots, parent: { scene.parent($0) }, children: scene.children
      ) { _ in preconditionFailure("resizing a row decoded a command") })
    func checkOwner(_ winner: NSMenuItem) {
      let owners = [send, retry, redo].filter { $0.keyEquivalent == "Z" }
      guard owners.count == 1, owners.first === winner,
        winner.keyEquivalentModifierMask == .command,
        send.menu === menus[7], retry.menu === edit
      else { fatalError("wrong Redo equivalent on the menu bar") }
    }
    precondition(handler.dispatchKeyEquivalent(redoKey))
    precondition(recorded() == "S")
    guard bar.performKeyEquivalent(with: redoKey), recorded() == "SS" else {
      fatalError("main menu disagreed with the window for ⇧⌘Z: \(recorded())")
    }
    checkOwner(send)
    checkMuted(false)
    let center = NotificationCenter.default
    func resign(_ name: Notification.Name) {
      center.post(name: name, object: NSApp)
      window.resignKey()
    }
    func reactivate() {
      window.becomeKey()
      center.post(name: NSApplication.didBecomeActiveNotification, object: NSApp)
    }

    resign(NSApplication.willResignActiveNotification)
    precondition(!handler.validateMenuItem(mark))
    choose(mark)
    reactivate()
    checkTitles(false)
    checkMuted(false)
    precondition(mark.menu === edit && handler.validateMenuItem(mark))

    // A change while hidden must update the same items and transfer both shortcuts.
    resign(NSApplication.willHideNotification)
    precondition(host.performAccessiblePress(UInt32(mute.tag)))
    reactivate()
    checkMuted(true)
    checkOwner(retry)
    precondition(selectAll.keyEquivalent == "a" && forwardItem.keyEquivalent.isEmpty)
    choose(mute)
    checkMuted(false)
    checkOwner(send)
    choose(mute)
    checkMuted(true)
    checkOwner(retry)
    precondition(bar.performKeyEquivalent(with: redoKey) && recorded() == "SSR")
    precondition(handler.dispatchKeyEquivalent(redoKey) && recorded() == "SSRR")
    precondition(selectAll.keyEquivalent == "a" && forwardItem.keyEquivalent.isEmpty)
    choose(mute)
    checkMuted(false)
    precondition(selectAll.keyEquivalent.isEmpty && forwardItem.keyEquivalent == "a")
    checkOwner(send)
    // A shortcut-only owner can claim a second binding without changing the menu items.
    let alternate = edit.items.first { $0.title == "Alternate" }!
    func checkAlternate(_ shown: Bool) {
      guard alternate.isEnabled == shown, handler.validateMenuItem(alternate) == shown,
        alternate.keyEquivalent.isEmpty, move.keyEquivalent == (shown ? "" : "u")
      else { fatalError("hidden command changed the owner of ⌘U") }
    }
    checkAlternate(false)
    let revision = scene.header.revision
    precondition(window.performKeyEquivalent(with: expandKey))
    precondition(scene.header.revision > revision && scene.node(actions)?.width == 380)
    checkAlternate(true)
    precondition(move.menu === edit && move.keyEquivalent.isEmpty)
    precondition(!bar.performKeyEquivalent(with: moveKey))
    precondition(handler.dispatchKeyEquivalent(moveKey) && recorded() == "SSRRO")
    precondition(window.performKeyEquivalent(with: expandKey) && move.keyEquivalent == "u")
    precondition(scene.node(actions)?.width == 350 && move.isEnabled)
    checkAlternate(false)
    precondition(bar.performKeyEquivalent(with: moveKey) && recorded() == "SSRROM")
    let preview = edit.items.first { $0.title == "Preview" }!
    let pasteKey = key("V", [.command, .option, .shift], 9)
    func checkPlainPaste(editing: Bool) {
      guard plainPaste.keyEquivalent == (editing ? "V" : ""),
        preview.keyEquivalent == (editing ? "" : "V"),
        !editing || !handler.dispatchKeyEquivalent(pasteKey)
      else { fatalError("Paste and Match Style shortcut did not follow focus") }
    }
    checkPlainPaste(editing: false)
    let editor = SceneTextAreaView(nodeId: 0, frame: NSRect(x: 0, y: 0, width: 120, height: 30))
    host.addSubview(editor)
    precondition(window.makeFirstResponder(editor))
    checkPlainPaste(editing: true)
    checkOwner(redo)
    editor.insertText("draft", replacementRange: editor.selectedRange())
    editor.breakUndoCoalescing()
    editor.undo(nil)
    precondition(editor.string.isEmpty && editor.editorUndo.canRedo)
    guard !dispatchAppShortcutSpec(host, "Meta+Shift+Z"), recorded() == "SSRROM" else {
      fatalError("the scripted shortcut ran an app action while editing a draft")
    }
    guard !handler.dispatchKeyEquivalent(redoKey), host.performKeyEquivalent(with: redoKey),
      editor.string == "draft", recorded() == "SSRROM"
    else { fatalError("a shared shortcut took Redo from the focused draft") }
    // Check the native key equivalent without reading the system pasteboard.
    let pasteTarget = CommandTarget()
    plainPaste.target = pasteTarget
    precondition(bar.performKeyEquivalent(with: pasteKey) && pasteTarget.calls == 1)
    plainPaste.target = nil
    choose(mute)
    checkMuted(true)
    checkOwner(redo)
    choose(mute)
    checkMuted(false)
    precondition(selectAll.keyEquivalent == "a" && forwardItem.keyEquivalent.isEmpty)
    let letter = key("e", [], 14)
    guard !host.performKeyEquivalent(with: letter) else {
      fatalError("a menu command intercepted typing in the editor")
    }
    guard archive.keyEquivalent.isEmpty, handler.validateMenuItem(archive),
      message.items.last?.keyEquivalent == "", selectAll.keyEquivalent == "a",
      mark.keyEquivalent == "\r",
      !bar.performKeyEquivalent(with: letter)
    else {
      fatalError("main menu intercepted typing in the editor")
    }
    for (label, code) in [("a", UInt16(0)), ("c", 8), ("v", 9), ("x", 7)] {
      guard !handler.dispatchKeyEquivalent(key(label, .command, code)) else {
        fatalError("intercepted editor command ⌘\(label)")
      }
    }
    editor.removeFromSuperview()
    precondition(window.makeFirstResponder(host))
    guard archive.keyEquivalent == "e", message.items.last?.keyEquivalent == "a" else {
      fatalError("shortcuts did not return after leaving the text view")
    }
    guard let field = view("search") as? NSTextField else { fatalError("missing search field") }
    guard window.makeFirstResponder(field) else { fatalError("field refused focus") }
    guard window.firstResponder is NSTextView, archive.keyEquivalent.isEmpty,
      !bar.performKeyEquivalent(with: letter)
    else { fatalError("field editor lost typed characters to a menu command") }
    checkPlainPaste(editing: true)
    checkOwner(redo)
    precondition(!dispatchAppShortcutSpec(host, "e") && !dispatchAppShortcutSpec(host, "Meta+A"))
    guard window.makeFirstResponder(host) else { fatalError("field retained focus") }
    checkPlainPaste(editing: false)
    checkOwner(send)
    precondition(dispatchAppShortcutSpec(host, "Meta+Shift+Z") && recorded() == "SSRROMS")
    guard archive.keyEquivalent == "e", archive.keyEquivalentModifierMask.isEmpty else {
      fatalError("archive failed to reclaim its key after field editing")
    }
    precondition(NSApp.sendAction(mark.action!, to: mark.target, from: mark))
    precondition(host.snapshot!.order.contains { host.snapshot!.text($0) == "Flagged" })
    let view = bar.items.first { $0.submenu?.title == "View" }!.submenu!
    precondition(view.items.first { $0.title == "Show unread" }?.state == .on)
    checkTitles(true)
    let changed = bar.items.compactMap(\.submenu)
    guard changed[4].items[0].state == .on, changed[5].items[0].state == .on else {
      fatalError("pressed or selected menu state missing")
    }
    precondition(!changed[4].items[1].isEnabled && !handler.validateMenuItem(archive))
    guard changed[4].items[1].keyEquivalent == "e" else {
      fatalError("disabled Archive lost its key hint")
    }
    precondition(handler.shortcutIndex[MacKeyChord.parse("e")!] == nil)
    precondition(handler.dispatchKeyEquivalent(functionKey))
    checkTitles(false)
    let reset = bar.items.compactMap(\.submenu)
    precondition(reset[4].items[0].state == .off && reset[5].items[0].state == .off)
    precondition(reset[4].items[1].isEnabled)
    precondition(handler.shortcutIndex[MacKeyChord.parse("e")!] != nil)
    precondition(host.snapshot!.order.contains { host.snapshot!.text($0) == "Unflagged" })
    precondition(host.performKeyEquivalent(with: letter))
    precondition(host.snapshot!.order.contains { host.snapshot!.text($0) == "Flagged" })
    precondition(handler.dispatchKeyEquivalent(functionKey))
    guard settings().count == 1, let configure = settings().first,
      configure.title == "Settings…", handler.validateMenuItem(configure)
    else { fatalError("missing the key window's Settings command") }
    precondition(NSApp.sendAction(configure.action!, to: configure.target, from: configure))
    app.update()
    guard settings().count == 1, settings().first?.title == "Preferences…",
      settings().first?.isEnabled == false, !handler.validateMenuItem(configure),
      handler.shortcutIndex[MacKeyChord.parse("Meta+,")!] == nil,
      host.snapshot!.order.contains(where: { host.snapshot!.text($0) == "Flagged" })
    else { fatalError("disabled authored preferences duplicated or lost") }
    precondition(NSApp.sendAction(configure.action!, to: configure.target, from: configure))
    guard host.snapshot!.order.contains(where: { host.snapshot!.text($0) == "Flagged" }) else {
      fatalError("a detached Settings item still acts")
    }
    precondition(handler.dispatchKeyEquivalent(functionKey))
    guard settings().count == 1, settings().first?.title == "Settings…",
      settings().first?.isEnabled == true, !handler.validateMenuItem(configure)
    else { fatalError("Settings failed to remount") }
    guard
      let forward = bar.items.first(where: { $0.submenu?.title == "File" })?.submenu?
        .items.first(where: { $0.title == "Export" }),
      let back = app.items.first(where: { $0.title == "Mailboxes" }),
      forward.keyEquivalent == "}", back.keyEquivalent == "{",
      forward.keyEquivalentModifierMask == .command, back.keyEquivalentModifierMask == .command
    else { fatalError("split navigation lost AppKit's shifted bracket equivalents") }
    let shifted: NSEvent.ModifierFlags = [.command, .shift]
    guard !bar.performKeyEquivalent(with: key("k", .command, 40)),
      !bar.performKeyEquivalent(with: key("]", .command, 30)),
      bar.performKeyEquivalent(with: key("K", shifted, 40))
    else { fatalError("AppKit conflated shifted and plain menu equivalents") }
    checkTitles(true)
    precondition(bar.performKeyEquivalent(with: key("{", shifted, 33)))
    checkTitles(false)
    precondition(host.performKeyEquivalent(with: key("}", shifted, 30)))
    checkTitles(true)
    precondition(host.performKeyEquivalent(with: key("{", shifted, 33)))
    checkTitles(false)
    precondition(!handler.dispatchKeyEquivalent(key("]", .command, 30)))
    precondition(!handler.dispatchKeyEquivalent(key("k", .command, 40)))
    precondition(handler.dispatchKeyEquivalent(key("K", shifted, 40)))
    checkTitles(true)
    precondition(handler.dispatchKeyEquivalent(key("a", .command, 0)))
    checkTitles(false)
    // A fresh owner can occupy the same slot with the same title.
    var replacement = handler.projectedItems
    let index = replacement.firstIndex { $0.title == "Mute" }!
    let priorMute = replacement[index]
    let stale = bar.items.compactMap(\.submenu).flatMap(\.items).first { $0.title == "Mute" }!
    replacement[index] = MacProjectedMenuItem(
      menuTitle: priorMute.menuTitle, title: priorMute.title, nodeId: priorMute.nodeId,
      generation: priorMute.generation + 1, chord: priorMute.chord, enabled: priorMute.enabled,
      checked: priorMute.checked, startsSection: priorMute.startsSection, toolTip: priorMute.toolTip
    )
    handler.setProjectedMenuItems(replacement)
    precondition(!handler.validateMenuItem(stale))
    handler.publishCommands()
    let retainedMark = edit.items.first { $0.title == "Mark read" }!
    resign(NSApplication.willHideNotification)
    handler.setProjectedMenuItems(replacement)
    reactivate()
    precondition(!handler.validateMenuItem(retainedMark))
    handler.publishCommands()

    // A panel can become key before the app reactivates.
    let beforePanel = edit.items.first { $0.title == "Mark read" }!
    resign(NSApplication.willResignActiveNotification)
    let foreignPanel = NSWindow(
      contentRect: NSRect(x: 0, y: 0, width: 100, height: 100),
      styleMask: [.titled], backing: .buffered, defer: true)
    center.post(name: NSWindow.didBecomeKeyNotification, object: foreignPanel)
    checkWindowMenu(active: false)
    precondition(selectAll.keyEquivalent == "a" && bar.items.elementsEqual(standard, by: ===))
    reactivate()
    guard contains(edit, "Mark read"), !handler.validateMenuItem(beforePanel) else {
      fatalError("reactivating after a foreign panel did not reinstall menus")
    }
    checkWindowMenu(active: true)

    // The app may also return with no key window.
    resign(NSApplication.willResignActiveNotification)
    center.post(name: NSApplication.didBecomeActiveNotification, object: NSApp)
    checkWindowMenu(active: false)
    precondition(bar.items.elementsEqual(standard, by: ===))
    window.becomeKey()
    checkTitles(false)
    window.resignKey()
    checkWindowMenu(active: false)
    let inactiveDock = dock(false)
    choose(inactiveDock.items[0])
    precondition(host.snapshot!.order.contains { host.snapshot!.text($0) == "Flagged" })
    choose(dock(true).items[1])
    precondition(host.snapshot!.order.contains { host.snapshot!.text($0) == "Unflagged" })
    precondition(selectAll.keyEquivalent == "a" && plainPaste.keyEquivalent == "V")
    precondition(settings().isEmpty && redo.keyEquivalent == "Z")
    precondition(bar.items.elementsEqual(standard, by: ===))
    for (menu, original) in zip([app, edit, windows], builtIns) {
      precondition(menu.items.elementsEqual(original, by: ===))
    }

    // A standalone window can close without a registry or a window delegate.
    window.becomeKey()
    resign(NSApplication.willResignActiveNotification)
    checkWindowMenu(active: true)
    window.close()
    checkWindowMenu(active: false)
    precondition(bar.items.elementsEqual(standard, by: ===))
  }
}
