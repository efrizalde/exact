extension ExactMacAppDelegate {
  @MainActor func exerciseWindow() {
    applicationDidFinishLaunching(Notification(name: NSApplication.didFinishLaunchingNotification))
    guard let window, let host = sessionView, macCoreOffMain == expectsWorker
    else { fatalError("missing window or wrong owner") }
    func find(_ name: String) -> UInt32? { host.testIds.first { $0.value == name }?.key }
    func text(_ name: String) -> String { find(name).flatMap { host.snapshot?.text($0) } ?? "" }
    func until(_ label: String, timeout: TimeInterval = 4, _ ready: () -> Bool) {
      let deadline = Date().addingTimeInterval(timeout)
      while !ready() {
        if Date() > deadline {
          fatalError(
            "waiting for \(label), received \(text("log")) / \(text("editor-log")) / \(text("query")) / \(text("command")) / \(text("capture-log")) / \(text("deliveries")) / \(text("route")), responder \(String(describing: window.firstResponder))"
          )
        }
        RunLoop.main.run(until: Date().addingTimeInterval(0.01))
      }
    }
    func press(_ name: String, _ state: String, _ value: String) {
      guard let id = find(name), host.performAccessiblePress(id) else { fatalError(name) }
      until(value) { text(state) == value }
    }
    var expected = ""
    func send(_ owner: String, focus: String? = nil) {
      let target = focus.flatMap { find($0) }.flatMap { host.views[$0] }
      guard focus == nil || target != nil, window.makeFirstResponder(target ?? host)
      else { fatalError("cannot focus \(focus ?? "window")") }
      host.keyDown(
        with: NSEvent.keyEvent(
          with: .keyDown, location: .zero, modifierFlags: [],
          timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
          context: nil, characters: "j", charactersIgnoringModifiers: "j", isARepeat: false,
          keyCode: 38)!)
      expected += owner
      until(expected) { text("log").count == expected.count }
    }
    let openingCapture = expectsWorker ? "OKeyNOKeyOOKeyIOKeyNOEscape" : ""
    if expectsWorker {
      if !window.isKeyWindow { window.becomeKey() }
      precondition(host.snapshot == nil, "expected the worker to still be opening")
      type("p", 35)
      window.resignKey()
      window.becomeKey()
      type("p", 35)
      type("n", 45)
      type("o", 31)
      precondition(window.performKeyEquivalent(with: stroke("a", 0, .command)))
      type("i", 34)
      type("n", 45)
      type("\u{1b}", 53)
      type("j", 38)
      type("k", 40)
      type("u", 32, .command)
      type("j", 38)
      expected = "IKP"
      until("input before the first scene", timeout: 20) { text("log") == expected }
      precondition(text("command") == "in" && text("capture-log") == openingCapture)
      press("show", "palette", "Open")
    }
    until("panes") { find("own") != nil }
    guard let panel = find("panel"), host.views[panel] == nil else {
      fatalError("expected a layout-only key listener")
    }
    if !window.isKeyWindow { window.becomeKey() }
    guard let title = host.views[find("title")!] as? SceneTextField, title.currentEditor() == nil
    else { fatalError("launch focused a field without autofocus") }
    guard window.firstResponder === host else {
      fatalError("missing root responder at launch \(String(describing: window.firstResponder))")
    }
    type("j", 38)
    // AppKit can wait for its text input service on the first background responder change.
    expected += "I"
    until("launch list key", timeout: 15) { text("log") == expected }
    send("S", focus: "search")
    send("B", focus: "own")
    send("I")
    press("flip", "order", "Restore")
    send("S")
    send("I", focus: "inbox")
    func checkScrolls(_ exposed: Bool, _ title: String) {
      let elements = host.accessibilityChildren() ?? []
      for (name, label) in [("messages", title), ("preview", "Preview")] {
        guard let id = find(name), let view = host.views[id] as? SceneScrollView,
          !view.isHiddenOrHasHiddenAncestor, host.snapshot?.isAccessibilityHidden(id) == !exposed
        else { fatalError("missing scroll ancestry for \(name)") }
        let matches = elements.filter { ($0 as AnyObject) === view }
        guard matches.count == (exposed ? 1 : 0), view.isAccessibilityElement() == exposed else {
          fatalError("wrong scroll exposure for \(name), expected \(exposed)")
        }
        if exposed {
          guard view.accessibilityLabel() == label, view.accessibilityIdentifier() == name,
            view.accessibilityChildren()?.isEmpty == false
          else { fatalError("missing \(label) or children in \(name)") }
        } else {
          let leaked = elements.contains { ($0 as? NSView)?.isDescendant(of: view) == true }
          guard !leaked, view.accessibilityChildren()?.isEmpty != false,
            view.accessibilityChildrenInNavigationOrder()?.isEmpty != false,
            view.accessibilityVisibleChildren()?.isEmpty != false,
            view.accessibilityContents()?.isEmpty != false,
            view.accessibilityHorizontalScrollBar() == nil,
            view.accessibilityVerticalScrollBar() == nil
          else { fatalError("exposed hidden children in \(name)") }
        }
      }
    }
    guard let period = find("period"), let group = host.views[period],
      let strip = MacTabStrip.inGroup(group)
    else { fatalError("missing native Period strip") }
    func checkStrip(_ exposed: Bool) {
      guard MacTabStrip.inGroup(group) === strip, !strip.isHiddenOrHasHiddenAncestor,
        strip.isEnabled, strip.acceptsFirstResponder, host.views[find("today")!]?.isHidden == true,
        host.views[find("week")!]?.isHidden == true
      else { fatalError("hiding Period from accessibility changed its presentation") }
      let elements = host.accessibilityChildren() ?? []
      let matches = elements.filter {
        ($0 as AnyObject) === strip || ($0 as AnyObject) === strip.cell
      }
      guard matches.count == (exposed ? 1 : 0) else {
        fatalError("Period accessibility exposure expected \(exposed) but found \(matches.count)")
      }
      if exposed {
        guard let element = matches.first as? NSAccessibilityProtocol,
          element.accessibilityLabel() == "Period", element.accessibilityIdentifier() == "period",
          element.accessibilityChildren()?.compactMap({
            ($0 as? NSAccessibilityProtocol)?.accessibilityLabel()
          }) == ["Today", "Week"],
          element.accessibilityChildren()?.compactMap({
            ($0 as? NSAccessibilityProtocol)?.accessibilityIdentifier()
          }) == ["today", "week"]
        else { fatalError("missing accessible Period name, identifier or choices") }
      } else {
        guard group.accessibilityChildren()?.isEmpty != false,
          strip.accessibilityChildren()?.isEmpty != false,
          strip.accessibilityChildrenInNavigationOrder()?.isEmpty != false
        else { fatalError("exposed hidden Period choices") }
      }
    }
    func checkElements(_ exposed: Bool) {
      checkStrip(exposed)
      checkScrolls(exposed, "Search results")
      let elements = host.accessibilityChildren() ?? []
      for name in [
        "details", "caption", "decoration", "detail-field", "mark", "flag", "size", "notes",
      ] {
        guard let id = find(name), let view = host.views[id], let snapshot = host.snapshot,
          !view.isHiddenOrHasHiddenAncestor, !snapshot.inert(id)
        else { fatalError("expected a visible, active view for \(name)") }
        let expected = exposed && name != "decoration"
        guard snapshot.isAccessibilityHidden(id) == !expected else {
          fatalError("wrong accessibility ancestry for \(name), exposed \(exposed)")
        }
        let target = macFocusTargetView(view)
        let control = target as? NSControl
        precondition(control?.isEnabled != false)
        let cell = control?.cell
        let found = elements.contains {
          let child = $0 as AnyObject
          return child === target || child === cell || child === view
        }
        if !expected {
          precondition(view.accessibilityChildren()?.isEmpty != false, "exposed child of \(name)")
        }
        guard found == expected else {
          fatalError("stale accessibility for \(name), exposed \(exposed)")
        }
      }
    }
    guard let messages = find("messages"), let list = host.views[messages] as? SceneScrollView
    else { fatalError("missing message list") }
    func checkMessages(_ index: Int) {
      var rows: [String] = []
      until("accessible message \(index)") {
        rows = (list.accessibilityChildren() ?? []).compactMap {
          ($0 as? SceneTextView)?.accessibilityLabel()
        }
        return rows.contains("Message \(index)")
      }
      let numbers = rows.compactMap { Int($0.dropFirst("Message ".count)) }
      guard numbers.count == rows.count, numbers == Set(numbers).sorted(),
        !numbers.contains(index == 0 ? 79 : 0)
      else { fatalError("wrong accessible message order \(numbers)") }
    }
    let menus = host.menuHostStorage as! MacMenuHost
    let searchKey = MacKeyChord.parse("Meta+B")!
    let searchID = find("search")!
    precondition(menus.shortcutIndex[searchKey] == [searchID])
    let search = host.views[searchID] as! SceneControlView
    let frame = search.frame
    func checkSearch(_ active: Bool) {
      precondition(host.views[searchID] === search && search.frame == frame)
      precondition(
        search.isAccessibilityElement() == active && search.isAccessibilityEnabled() == active)
      precondition(search.acceptsFirstResponder == active)
      let center = NSPoint(x: frame.midX, y: frame.midY)
      precondition((search.hitTest(center) === search) == active)
      // Pausing changes input and accessibility, but none of the 80 tick frames.
      guard host.lastApplyPlacementCount < 80 else {
        fatalError("placed \(host.lastApplyPlacementCount) views including unchanged ticks")
      }
    }
    checkElements(true)
    checkMessages(0)
    precondition(window.makeFirstResponder(strip))
    press("pause", "enabled", "Resume")
    checkSearch(false)
    precondition(menus.shortcutIndex[searchKey] == nil)
    checkElements(false)
    guard window.firstResponder === strip else { fatalError("hiding Period moved keyboard focus") }
    let arrow = "\u{f703}"
    window.sendEvent(
      NSEvent.keyEvent(
        with: .keyDown, location: .zero, modifierFlags: [.numericPad, .function],
        timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
        context: nil, characters: arrow, charactersIgnoringModifiers: arrow, isARepeat: false,
        keyCode: 124)!)
    until("Week") { strip.selectedSegment == 1 && host.activeFocusedMacNodeId() == find("week") }
    precondition(
      scriptAppScroll(host, messages, list.mainAxis().maximum)
        && scriptAppScrollSettle(host, messages))
    send("I")
    checkElements(false)
    press("pause", "enabled", "Pause")
    checkSearch(true)
    precondition(menus.shortcutIndex[searchKey] == [searchID])
    checkElements(true)
    precondition(strip.selectedSegment == 1)
    checkMessages(79)
    send("S")
    press("show", "palette", "Close")
    send("P")
    press("show", "palette", "Open")
    send("S")
    press("flip", "order", "Swap")
    checkScrolls(true, "Inbox")
    send("I")
    guard text("log") == expected else {
      fatalError("expected key owners \(expected), got \(text("log"))")
    }
    if !window.isKeyWindow { window.becomeKey() }
    precondition(window.makeFirstResponder(host))
    func stroke(_ value: String, _ code: UInt16, _ flags: NSEvent.ModifierFlags) -> NSEvent {
      NSEvent.keyEvent(
        with: .keyDown, location: .zero, modifierFlags: flags,
        timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
        context: nil, characters: value, charactersIgnoringModifiers: value, isARepeat: false,
        keyCode: code)!
    }
    func type(_ value: String, _ code: UInt16, _ flags: NSEvent.ModifierFlags = []) {
      window.sendEvent(stroke(value, code, flags))
    }
    // The inbox handles Tab itself, even before a control takes focus.
    let loops = host.keyLoopRebuildCount
    for origin in [nil, host] {
      precondition(window.makeFirstResponder(origin))
      type("\t", 48)
      expected += "I"
      until("inbox Tab") { text("log") == expected }
      precondition(host.keyLoopRebuildCount == loops)
    }
    // These events can all be waiting in the same AppKit run-loop turn.
    type("j", 38)
    type("/", 44)
    type("i", 34)
    type("n", 45)
    until("slash followed by immediate typing") {
      text("query") == "in" && text("log") == expected + "I"
    }
    guard text("editor-log") == "KeyIKeyN" else {
      fatalError("field missed typing: \(text("editor-log"))")
    }
    // A fast user can already be composing when the window reaches its first idle editor pass.
    guard let editor = window.firstResponder as? NSTextView else { fatalError("missing editor") }
    editor.setMarkedText(
      "あ", selectedRange: NSRange(location: 1, length: 0),
      replacementRange: NSRange(location: 2, length: 0))
    let marked = editor.markedRange()
    let selection = editor.selectedRange()
    RunLoop.main.run(until: Date().addingTimeInterval(0.15))
    guard window.firstResponder === editor, editor.hasMarkedText(), editor.markedRange() == marked,
      editor.selectedRange() == selection, editor.string == "inあ", text("query") == "in"
    else { fatalError("idle preparation disturbed the active composition") }
    type("\u{f701}", 125)
    until("composing key") { text("editor-log") == "KeyIKeyNM" }
    editor.insertText(
      "愛", replacementRange: NSRange(location: 2, length: editor.string.utf16.count - 2))
    until("committed selection") { text("query") == "in愛" }
    type("\u{f701}", 125)
    until("field arrow") { text("editor-log") == "KeyIKeyNMArrowDown" }
    type("\u{1b}", 53)
    type("j", 38)
    until("immediate list key after Escape") {
      text("editor-log") == "KeyIKeyNMArrowDownEscape" && text("log") == expected + "II"
    }
    guard window.firstResponder === host, text("query") == "in愛" else {
      fatalError("Escape must return focus without reverting the search")
    }
    guard let field = find("query-field").flatMap({ host.views[$0] }),
      window.makeFirstResponder(field)
    else {
      fatalError("cannot refocus search")
    }
    type("\u{f700}", 126)
    type("j", 38)
    until("immediate list key after removing search") {
      find("query-field") == nil && text("log") == expected + "III"
    }
    type("p", 35)
    type("j", 38)
    type("\u{f701}", 125)
    until("palette text and arrow") {
      text("command") == "j" && text("capture-log") == openingCapture + "OKeyJOArrowDown"
    }
    guard let second = find("secondary-field").flatMap({ host.views[$0] }),
      window.makeFirstResponder(second), host.activeFocusedMacNodeId() == find("secondary-field")
    else { fatalError("missing second field") }
    let priorRoute = text("route")
    guard priorRoute.hasSuffix("PWPW") else { fatalError("missing ancestor keys") }
    type("k", 40)
    type("g", 5)
    type("l", 37)
    type("j", 38)
    let captured = openingCapture + "OKeyJOArrowDownOKeyKTOKeyGOKeyLTOKeyJT"
    until("capture, target and ancestor can stop a key without losing text") {
      text("capture-log") == captured && text("secondary") == "kglj"
        && text("route") == priorRoute + "KeyKKeyLPKeyJPW"
    }
    type("\u{1b}", 53)
    type("j", 38)
    until("list after palette dismissal") {
      find("capture-panel") == nil && text("log") == expected + "IIII" && text("command") == "j"
    }
    guard text("ran").isEmpty,
      text("capture-log") == captured + "OEscape", text("route") == priorRoute + "KeyKKeyLPKeyJPW"
    else {
      fatalError("dismissal delivered to a removed field: \(text("capture-log"))")
    }
    type("p", 35)
    type("a", 0)
    type("b", 11)
    type("\r", 36)
    type("j", 38)
    until("Return uses the last edit and restores list keys") {
      text("ran") == "ab" && text("log") == expected + "IIIII" && find("command-field") == nil
    }
    if expectsWorker {
      func shortcut(_ name: String, _ code: UInt16) {
        guard host.performKeyEquivalent(with: stroke(name, code, .command)) else {
          fatalError("missing shortcut \(name)")
        }
      }
      // Post the close before taking its scene. Otherwise a fast worker can
      // remove the next command before AppKit has had a chance to queue it.
      for (name, code) in [("y", UInt16(16)), ("d", 2), ("g", 5), ("u", 32)] {
        press("show", "palette", "Close")
        let before = text("log")
        guard let session = host.session, let snapshot = host.snapshot,
          let id = find("show"), let node = snapshot.node(id)
        else { fatalError("missing palette toggle") }
        var close = ExactSceneTarget(
          revision: snapshot.header.revision, node: id, generation: node.generation)
        precondition(host.shortcutInput.post(session, close, snapshot))
        if name == "u" {
          // The same slot now belongs to another generation.
          close.generation &-= 1
          precondition(host.shortcutInput.post(session, close, snapshot))
        } else {
          shortcut(name, code)
        }
        type("j", 38)
        shortcut("u", 32)
        type("k", 40)
        host.take()
        until("keys after stale shortcut \(name)") { text("log") == before + "IP" }
        guard text("enabled") == "Pause" else { fatalError("ran stale shortcut \(name)") }
        press("show", "palette", "Open")
      }
    }
    guard let draft = (host.views[find("notes")!] as? SceneTextAreaScroll)?.textArea,
      window.makeFirstResponder(draft)
    else { fatalError("cannot focus composer") }
    let layerID = find("draft-layer")!
    let draftSelection = NSRange(location: 1, length: 2)
    draft.setSelectedRange(draftSelection)
    guard host.views[layerID] == nil else { fatalError("draft layer already mounted") }
    press("pause", "enabled", "Resume")
    guard let layer = host.views[layerID], draft.isDescendant(of: layer) else {
      fatalError("raising the draft did not mount its stacking context")
    }
    guard window.firstResponder === draft && draft.selectedRange() == draftSelection else {
      fatalError("raising draft lost focus or selection")
    }
    press("pause", "enabled", "Pause")
    precondition(host.views[layerID] == nil && !draft.isDescendant(of: layer))
    guard window.firstResponder === draft && draft.selectedRange() == draftSelection else {
      fatalError("lowering draft lost focus or selection")
    }
    draft.setSelectedRange(NSRange(location: 4, length: 0))
    func delivered(_ result: String) {
      until("composer \(result)") {
        text("deliveries").count >= result.count
      }
      guard text("deliveries") == result, window.firstResponder === draft else {
        fatalError("expected composer \(result), received \(text("deliveries"))")
      }
    }
    precondition(window.performKeyEquivalent(with: stroke("\r", 36, .command)))
    delivered("S")
    precondition(NSApp.mainMenu?.performKeyEquivalent(with: stroke("\r", 36, .command)) == true)
    delivered("SS")
    guard window.performKeyEquivalent(with: stroke("\u{3}", 76, [.command, .numericPad])) else {
      fatalError("composer shortcut missed keypad Enter")
    }
    delivered("SSS")
    type("\r", 36, .command)
    delivered("SSSS")
    precondition(draft.string == "Note")
    type("\r", 36)
    delivered("SSSSR")
    precondition(draft.string.contains("\n"))
    type("\r", 36, .command)
    delivered("SSSSRK")
    func focusButton(_ name: String) {
      guard let id = find(name), let control = host.views[id] as? SceneControlView,
        window.makeFirstResponder(control)
      else { fatalError("cannot focus \(name)") }
    }
    func checkKey(
      _ value: String, _ code: UInt16, _ expected: String,
      _ flags: NSEvent.ModifierFlags = []
    ) {
      type(value, code, flags)
      until("button key \(expected)") { text("activations").count >= expected.count }
      precondition(
        text("activations") == expected,
        "button received \(text("activations")), expected \(expected)")
    }
    guard let plain = host.views[find("plain-button")!] as? SceneControlView,
      let accept = host.views[find("return-button")!] as? SceneControlView,
      let custom = host.views[find("custom-stop")!] as? SceneControlView
    else { fatalError("missing focus controls") }
    guard plain.canBecomeKeyView == NSApp.isFullKeyboardAccessEnabled,
      !plain.needsPanelToBecomeKey, !accept.needsPanelToBecomeKey,
      accept.canBecomeKeyView, custom.canBecomeKeyView, !custom.needsPanelToBecomeKey
    else { fatalError("retaining group changed Tab stops or took click focus") }
    guard let keys = host.views[find("key-stop")!] as? SceneBoxView,
      let skip = host.views[find("skip-stop")!] as? SceneBoxView,
      keys.canBecomeKeyView, !skip.canBecomeKeyView, !keys.needsPanelToBecomeKey
    else { fatalError("invalid custom Tab stops") }
    func traverse(to target: NSView, backwards: Bool = false) {
      type(backwards ? "\u{19}" : "\t", 48, backwards ? .shift : [])
      guard window.firstResponder === target else {
        fatalError("Tab expected \(target), received \(String(describing: window.firstResponder))")
      }
    }
    focusButton("return-button")
    traverse(to: keys)
    traverse(to: custom)
    traverse(to: keys, backwards: true)
    traverse(to: accept, backwards: true)
    precondition(window.makeFirstResponder(skip))
    traverse(to: custom)
    precondition(window.makeFirstResponder(skip))
    traverse(to: keys, backwards: true)
    focusButton("plain-button")
    checkKey("\r", 36, "K")
    checkKey("\u{3}", 76, "KK", .numericPad)
    checkKey(" ", 49, "KKP")
    focusButton("space-button")
    checkKey("\r", 36, "KKPK")
    focusButton("return-button")
    checkKey("\r", 36, "KKPKP")
    checkKey("\u{3}", 76, "KKPKPP", .numericPad)
    checkKey("\r", 36, "KKPKPPK", .shift)
    press("use-space", "mode", "Space")
    guard custom.canBecomeKeyView, custom.needsPanelToBecomeKey,
      !accept.needsPanelToBecomeKey
    else { fatalError("custom stop failed to regain click focus") }
    focusButton("return-button")
    checkKey("\r", 36, "KKPKPPKK")
    checkKey(" ", 49, "KKPKPPKKP")
    for box in [keys, skip] {
      let point = box.convert(NSPoint(x: box.bounds.midX, y: box.bounds.midY), to: nil)
      guard box.needsPanelToBecomeKey, !box.mouseDownCanMoveWindow,
        host.contentHit(at: point) === box
      else {
        fatalError("custom focus target missed click: \(box)")
      }
      box.pointerEventsNone = true
      precondition(host.contentHit(at: point) !== box)
      box.pointerEventsNone = false
      box.isDisabled = true
      precondition(!box.acceptsFirstResponder && host.contentHit(at: point) !== box)
      box.isDisabled = false
    }
    precondition(window.makeFirstResponder(keys))
    checkKey("k", 40, "KKPKPPKKPK")
    checkKey("\t", 48, "KKPKPPKKPKK", .control)
    precondition(window.firstResponder === keys)
    // A bare shortcut takes its key before the list's `keydown` listener.
    let log = text("log")
    precondition(window.makeFirstResponder(host))
    type("\u{1b}", 53)
    until("bare Escape shortcut") { text("escapes") == "E" }
    precondition(text("log") == log)
    print("Checked key owners \(expected), worker=\(macCoreOffMain)")
  }
}
