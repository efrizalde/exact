import AppKit
import Foundation

extension SessionView {
  func sequentialKeyView(_ id: UInt32, kind: UInt32) -> NSView? {
    guard let view = workspaceKeyView(self, id) ?? macTabKeyView(views[id]) ?? views[id]
    else { return nil }
    return isFormControlSceneKind(kind) ? macFocusTargetView(view) : macVideoKeyView(view) ?? view
  }

  private func eligibleKeyView(_ id: UInt32, in snapshot: Snapshot, owner: NSWindow) -> NSView? {
    guard let node = snapshot.node(id), node.width > 0, node.height > 0,
      node.flags & SceneFlag.disabled == 0,
      let view = sequentialKeyView(id, kind: node.kind), view.acceptsFirstResponder,
      view.window === owner, !view.isHiddenOrHasHiddenAncestor
    else { return nil }
    return view
  }

  // AppKit inserts toolbar buttons around the content under Keyboard Navigation.
  // Keep both ends of the active document or sheet in its own tab order.
  func traverseContent(from view: NSView, forward: Bool) -> Bool {
    rebuildKeyViewLoopIfNeeded()
    guard let owner = macInputWindow(self) else { return false }
    let first = forward ? firstContentStop : lastContentStop
    let last = forward ? lastContentStop : firstContentStop
    let wrap = view === self || view === routeSheets.front?.contentView || view === last
    if wrap || (view is SceneControlView && view.nextKeyView != nil) {
      let neighbor = forward ? view.nextKeyView : view.previousKeyView
      guard let target = wrap ? first : neighbor, target.window === owner, target.canBecomeKeyView
      else { return false }
      return owner.makeFirstResponder(target)
    }
    // Explicitly focused negative ranks are outside the cycle.
    guard macHasTabRanks, let snapshot, let id = activeFocusedMacNodeId(),
      (macTabRank(snapshot, id) ?? 0) < 0,
      view === owner.firstResponder || view === eligibleKeyView(id, in: snapshot, owner: owner)
    else { return false }
    let order = snapshot.order
    guard let current = order.firstIndex(of: id) else { return false }
    for step in 1..<order.count {
      let other = order[(current + (forward ? step : order.count - step)) % order.count]
      guard let target = eligibleKeyView(other, in: snapshot, owner: owner),
        (macTabRank(snapshot, other) ?? 0) >= 0, target.canBecomeKeyView
      else { continue }
      return owner.makeFirstResponder(target)
    }
    return false
  }

  // Only sequential traversal rebuilds the key loop. Ordinary keys never walk it.
  func rebuildKeyViewLoopIfNeeded() {
    guard keyViewLoopDirty, let snapshot, let owner = macInputWindow(self) else { return }
    keyViewLoopDirty = false
    keyLoopRebuildCount += 1
    var focusables: [NSView] = []
    var ranked: [(rank: Int64, view: NSView)] = []
    // The scene's reading order already excludes inert and covered subtrees.
    for id in snapshot.order {
      guard let view = eligibleKeyView(id, in: snapshot, owner: owner) else { continue }
      let rank = macTabRank(snapshot, id) ?? 0
      if rank > 0 {
        ranked.append((rank, view))
      } else if rank == 0 {
        focusables.append(view)
      } else if view.nextKeyView != nil {
        view.nextKeyView = nil
      }
    }
    if !ranked.isEmpty {
      // Stable sorting keeps document order for equal ranks.
      ranked.sort { $0.rank < $1.rank }
      focusables.insert(contentsOf: ranked.map(\.view), at: 0)
    }
    firstContentStop = focusables.first
    lastContentStop = focusables.last
    let root = owner === window ? self : owner.contentView
    root?.nextKeyView = firstContentStop
    for (index, view) in focusables.enumerated() {
      view.nextKeyView = focusables[(index + 1) % focusables.count]
    }
    restoreRootResponder()
  }

  // A window can remain its own responder at launch or after an editor is removed.
  // AppKit does not forward those keys to its content view.
  func restoreRootResponder() {
    guard let window, !retired, window.firstResponder === window, macInputWindow(self) === window
    else { return }
    window.makeFirstResponder(self)
  }

  // Send any pending focus loss before the next key, pointer, IME or menu event.
  func flushPendingFocusOut() {
    guard let pending = fieldFocus, pending.ending else { return }
    guard snapshot?.node(pending.node)?.generation == pending.generation else {
      fieldFocus = nil
      return
    }
    deliverMacNodeFocus(pending.node, focused: false)
  }

  // One viewport hit serves both hover and the cursor (LLP 1252 D3).
  func updatePointerTarget(windowPoint: NSPoint, motion: NSEvent? = nil, resting: Bool = false) {
    let hit = contentHit(at: windowPoint)
    // A list moving under a resting pointer hands hover to its row once it settles.
    if resting, appDefersRestingPointer(hit) { return }
    if let motion { pointerInput.moved(self, motion, hit) }
    updateHover(hit)
    if let cursor = pointerInput.cursor(hit) {
      currentCursor = cursor
    } else if hit == nil {
      // Leave the cursor of a toolbar or another window alone.
      currentCursor = .arrow
      return
    } else if hit is NSTextField || hit is NSTextView {
      currentCursor = .iBeam
    } else if let box = hit as? SceneBoxView, box.isPressable && !box.isDisabled {
      currentCursor = .pointingHand
    } else {
      currentCursor = .arrow
    }
    currentCursor.set()
  }

  func refreshPointerTarget() {
    guard let key = pointerRoot.window, key.isKeyWindow, !routeSheets.transitioning else { return }
    updatePointerTarget(windowPoint: key.mouseLocationOutsideOfEventStream, resting: true)
  }

  private func tracksPointer(_ event: NSEvent) -> Bool {
    if let sheet = routeSheets.front {
      return (event.window == nil || event.window === sheet)
        && macInputWindow(self) === sheet && !routeSheets.transitioning
    }
    return isWindowKey && (event.window == nil || event.window === window)
  }

  override func mouseMoved(with event: NSEvent) {
    guard tracksPointer(event) else { return }
    updatePointerTarget(windowPoint: event.locationInWindow, motion: event)
  }

  func leavePointer() {
    updateHover(nil)
    currentCursor = pointerInput.cursor(nil) ?? .arrow
  }

  override func mouseExited(with event: NSEvent) {
    guard tracksPointer(event) else { return }
    leavePointer()
    currentCursor.set()
  }

  override func cursorUpdate(with event: NSEvent) {
    guard tracksPointer(event) else { return }
    updatePointerTarget(windowPoint: event.locationInWindow)
  }

  override func rightMouseDown(with event: NSEvent) {
    flushPendingFocusOut()
    let point = event.locationInWindow
    var view = appContextHit(self, point)
    while let hit = view {
      if let id = (hit as? SceneBoxView)?.nodeId ?? macFieldNodeId(hit) ?? macFormControlNodeId(hit)
      {
        if triggerContextMenu(for: id, at: convert(point, from: nil)) { return }
        break
      }
      view = hit.superview
    }
    super.rightMouseDown(with: event)
  }

  @discardableResult
  func triggerContextMenu(for nodeId: UInt32, at localPoint: NSPoint) -> Bool {
    requestAppContextMenu(self, nodeId, localPoint)
  }

  override func keyDown(with event: NSEvent) {
    if dispatchMacKeyEvent(event) { return }
    super.keyDown(with: event)
  }

  override func keyUp(with event: NSEvent) {
    if forwardMacWorldKey(self, event: event, down: false) { return }
    super.keyUp(with: event)
  }

  private func keyListener(in snapshot: Snapshot, modalOpen: Bool) -> ExactSceneNode? {
    guard !keyListeners.order.isEmpty else { return nil }
    func eligible(_ id: UInt32) -> ExactSceneNode? {
      guard let node = snapshot.node(id),
        node.flags & (SceneFlag.fieldKey | SceneFlag.disabled) == SceneFlag.fieldKey,
        !snapshot.inert(id), !modalOpen || isInsideOpenAppDialog(self, id, snapshot)
      else { return nil }
      return node
    }
    // Native superviews skip unpainted groups. Resolve focus once, then follow the scene.
    var current = activeFocusedMacNodeId()
    while let id = current {
      if let listener = eligible(id) { return listener }
      current = UInt32(exactly: snapshot.parent(id))
    }
    for id in keyListeners.order {
      if let listener = eligible(id), listener.kind != SceneKind.field.rawValue { return listener }
    }
    return nil
  }

  @discardableResult
  func dispatchMacKeyEvent(_ event: NSEvent) -> Bool {
    editorIdle.activity()
    // AppKit can forward a key the native editor did not consume.
    if editorKeys.delivered === event { return true }
    flushPendingFocusOut()
    guard let session, let snapshot else { return false }
    let modalOpen = macosHasDialogs && appOpenDialogsCount(self) > 0
    if modalOpen && (event.keyCode == 53 || event.charactersIgnoringModifiers == "\u{1B}") {
      requestCloseTopmostAppDialog(self)
      return true
    }
    if !event.modifierFlags.contains(.command), dispatchAppMenuKeyEquivalent(self, event) {
      return true
    }
    if let node = keyListener(in: snapshot, modalOpen: modalOpen) {
      let target = ExactSceneTarget(
        revision: snapshot.header.revision, node: node.node, generation: node.generation)
      if shortcutInput.postKey(self, session, target, snapshot, event) {
        take()
        return true
      }
    }
    return forwardMacWorldKey(self, event: event, down: true)
  }

  // Hidden commands have no layout. AppKit sizes native toolbar items separately.
  func hasCommandLayout(_ node: ExactSceneNode, in snapshot: Snapshot) -> Bool {
    node.width > 0 || node.height > 0 || isAppToolbarChromeNode(snapshot, node.node)
  }

  func performAccessiblePress(
    _ id: UInt32, shortcut: Bool = false, queuedGeneration: UInt32? = nil, mouse: NSEvent? = nil,
    stillEligible: () -> Bool = { true }
  ) -> Bool {
    flushPendingFocusOut()
    guard let session, let snapshot else { return false }
    // The toolbar owns Back while it covers the header button.
    if !shortcut, queuedGeneration == nil, appToolbarBack(self)?.id == id {
      return stillEligible() && performNavigationBack()
    }
    func pressTarget() -> ExactSceneNode? {
      guard let node = snapshot.node(id), snapshot.acceptsTarget(id, generation: node.generation),
        node.flags & (SceneFlag.pressable | SceneFlag.disabled) == SceneFlag.pressable
      else { return nil }
      if hasCommandLayout(node, in: snapshot) { return node }
      guard MacInlineRuns.enabled, macosHasHrefs, let link = views[id] as? SceneLinkTextView
      else { return nil }
      if let mouse { return contentHit(at: mouse.locationInWindow) === link ? node : nil }
      return link.accessibilityFrame().isEmpty ? nil : node
    }
    // Skip a stale shortcut without losing the keys queued behind it.
    guard let node = pressTarget() else { return queuedGeneration != nil }
    if let queuedGeneration, queuedGeneration != node.generation { return true }
    // The edit can remove or disable the command before the press is posted.
    let ready = prepareAppFieldPress(self) {
      self.session == session && self.snapshot === snapshot
        && pressTarget()?.generation == node.generation
    }
    guard ready else { return shortcut }
    guard stillEligible() else { return false }
    var mouseValue = ""
    if macMouseActivation != nil, let mouse {
      let p = pointerRoot.convert(mouse.locationInWindow, from: nil)
      mouseValue = "\(p.x),\(p.y),\(macMouseModifiers(mouse)),\(mouse.clickCount)"
    }
    if macosHasDialogs && handleAppDialogPress(self, id, snapshot, mouseValue) { return true }
    if macosHasHrefs && followAppHref(self, id, snapshot) { return true }
    let target = ExactSceneTarget(
      revision: snapshot.header.revision, node: id, generation: node.generation)
    if shortcut {
      guard shortcutInput.post(session, target, snapshot) else { return false }
    } else if let kind = macMouseActivation, !mouseValue.isEmpty {
      guard postAppNativeEvent(session, target, kind, mouseValue, snapshot) else { return false }
    } else if !postAppPress(session, target, snapshot) {
      return false
    }
    activateNativeModules(self)
    take()
    return true
  }
}

func macMouseModifiers(_ event: NSEvent) -> Int {
  let flags = event.modifierFlags
  var modifiers = 0
  if flags.contains(.shift) { modifiers |= 1 }
  if flags.contains(.control) { modifiers |= 2 }
  if flags.contains(.option) { modifiers |= 4 }
  if flags.contains(.command) { modifiers |= 8 }
  return modifiers
}

// Keep the four keyboard fields in the same order as apple/swift/FieldKeys.swift.
func macKeyboardPayload(_ event: NSEvent, composing: Bool) -> String {
  let mods = event.modifierFlags.intersection(.deviceIndependentFlagsMask)
  var chord = ""
  if mods.contains(.shift) { chord += "Shift+" }
  if mods.contains(.control) { chord += "Control+" }
  if mods.contains(.option) { chord += "Alt+" }
  if mods.contains(.command) { chord += "Meta+" }
  let (specialName, code) = macKeyCodeToW3C(event.keyCode)
  let typed: String
  if mods.intersection([.command, .control]).isEmpty, let c = event.characters, !c.isEmpty {
    typed = c
  } else {
    typed = event.charactersIgnoringModifiers ?? ""
  }
  let name = specialName ?? (typed.isEmpty ? "Unidentified" : typed)
  return "\(chord)\(name)\n\(code)\n\(event.isARepeat)\n\(composing)"
}

private let macKeyCodes: [UInt16: (String?, String)] = [
  0: (nil, "KeyA"), 1: (nil, "KeyS"), 2: (nil, "KeyD"), 3: (nil, "KeyF"), 4: (nil, "KeyH"),
  5: (nil, "KeyG"), 6: (nil, "KeyZ"), 7: (nil, "KeyX"), 8: (nil, "KeyC"), 9: (nil, "KeyV"),
  11: (nil, "KeyB"), 12: (nil, "KeyQ"), 13: (nil, "KeyW"), 14: (nil, "KeyE"), 15: (nil, "KeyR"),
  16: (nil, "KeyY"), 17: (nil, "KeyT"), 18: (nil, "Digit1"), 19: (nil, "Digit2"),
  20: (nil, "Digit3"), 21: (nil, "Digit4"), 22: (nil, "Digit6"), 23: (nil, "Digit5"),
  24: (nil, "Equal"), 25: (nil, "Digit9"), 26: (nil, "Digit7"), 27: (nil, "Minus"),
  28: (nil, "Digit8"), 29: (nil, "Digit0"), 30: (nil, "BracketRight"), 31: (nil, "KeyO"),
  32: (nil, "KeyU"), 33: (nil, "BracketLeft"), 34: (nil, "KeyI"), 35: (nil, "KeyP"),
  36: ("Enter", "Enter"), 37: (nil, "KeyL"), 38: (nil, "KeyJ"), 39: (nil, "Quote"),
  40: (nil, "KeyK"), 41: (nil, "Semicolon"), 42: (nil, "Backslash"), 43: (nil, "Comma"),
  44: (nil, "Slash"), 45: (nil, "KeyN"), 46: (nil, "KeyM"), 47: (nil, "Period"),
  48: ("Tab", "Tab"), 49: (" ", "Space"), 50: (nil, "Backquote"), 51: ("Backspace", "Backspace"),
  53: ("Escape", "Escape"), 76: ("Enter", "NumpadEnter"), 115: ("Home", "Home"),
  116: ("PageUp", "PageUp"), 117: ("Delete", "Delete"), 119: ("End", "End"),
  121: ("PageDown", "PageDown"), 123: ("ArrowLeft", "ArrowLeft"), 124: ("ArrowRight", "ArrowRight"),
  125: ("ArrowDown", "ArrowDown"), 126: ("ArrowUp", "ArrowUp"), 122: ("F1", "F1"),
  120: ("F2", "F2"), 99: ("F3", "F3"), 118: ("F4", "F4"), 96: ("F5", "F5"), 97: ("F6", "F6"),
  98: ("F7", "F7"), 100: ("F8", "F8"), 101: ("F9", "F9"), 109: ("F10", "F10"),
  103: ("F11", "F11"), 111: ("F12", "F12"), 105: ("F13", "F13"),
]

func macKeyCodeToW3C(_ keyCode: UInt16) -> (String?, String) {
  macKeyCodes[keyCode] ?? (nil, "")
}

extension NSWindow {
  func handleContentTab(_ event: NSEvent, _ host: SessionView, from root: NSView) -> Bool {
    guard event.type == .keyDown, event.keyCode == 48,
      event.modifierFlags.isDisjoint(with: [.command, .control, .option]),
      macInputWindow(host) === self
    else { return false }
    let atRoot = firstResponder === self || firstResponder === root
    guard let origin = atRoot ? root : firstResponder as? NSView,
      atRoot || origin is SceneControlView || macTabFocusNode(origin) != nil
    else { return false }
    if atRoot && host.dispatchMacKeyEvent(event) { return true }
    if event.modifierFlags.contains(.shift) {
      selectKeyView(preceding: origin)
    } else {
      selectKeyView(following: origin)
    }
    return true
  }
}

// Tab, Full Keyboard Access and VoiceOver can enter through any traversal method.
final class ExactWindow: NSWindow {
  weak var sessionView: SessionView?

  override func makeFirstResponder(_ responder: NSResponder?) -> Bool {
    if macVideoBlocksFocus(responder) { return false }
    let accepted = super.makeFirstResponder(responder)
    syncAppEditorKeys(self)
    return accepted
  }

  private var traversalRoot: SessionView? {
    guard let host = sessionView, macInputWindow(host) === self else { return nil }
    return firstResponder === self || firstResponder === host ? host : nil
  }

  override func selectKeyView(following view: NSView) {
    defer { revealMacKeyView(sessionView, from: view) }
    if sessionView?.traverseContent(from: view, forward: true) == true { return }
    super.selectKeyView(following: view)
  }

  override func selectKeyView(preceding view: NSView) {
    defer { revealMacKeyView(sessionView, from: view) }
    if sessionView?.traverseContent(from: view, forward: false) == true { return }
    super.selectKeyView(preceding: view)
  }

  override func selectNextKeyView(_ sender: Any?) {
    if let root = traversalRoot { return selectKeyView(following: root) }
    sessionView?.rebuildKeyViewLoopIfNeeded()
    super.selectNextKeyView(sender)
  }

  override func selectPreviousKeyView(_ sender: Any?) {
    if let root = traversalRoot { return selectKeyView(preceding: root) }
    sessionView?.rebuildKeyViewLoopIfNeeded()
    super.selectPreviousKeyView(sender)
  }

  override func becomeKey() {
    super.becomeKey()
    sessionView?.restoreRootResponder()
    sessionView?.isWindowKey = true
    if let sessionView { activateAppWindowMenus(sessionView) }
  }

  override func resignKey() {
    super.resignKey()
    // Update visual window key state without blurring logical text-field focus (`LLP 1252` D3.3).
    sessionView?.isWindowKey = false
    if let sessionView { deactivateAppWindowMenus(sessionView) }
  }
}
