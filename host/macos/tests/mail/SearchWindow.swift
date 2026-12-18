extension ExactMacAppDelegate {
  @MainActor func exerciseWindow() {
    applicationDidFinishLaunching(Notification(name: NSApplication.didFinishLaunchingNotification))
    guard let window, let host = sessionView, macCoreOffMain == expectsWorker
    else { fatalError("missing window or wrong owner") }

    func find(_ name: String) -> UInt32? { host.testIds.first { $0.value == name }?.key }
    func text(_ name: String) -> String? { find(name).flatMap { host.snapshot?.text($0) } }
    func until(_ label: String, _ ready: () -> Bool) {
      let deadline = Date().addingTimeInterval(4)
      while !ready() {
        if Date() > deadline {
          fatalError(
            "waiting for \(label), toolbar \(window.toolbar?.items.map(\.label) ?? []), echo \(text("echo") ?? "-"), events \(text("events") ?? "-")"
          )
        }
        RunLoop.main.run(until: Date().addingTimeInterval(0.01))
      }
    }
    func check(_ condition: Bool, line: Int = #line) {
      if !condition { fatalError("search window line \(line), events \(text("events") ?? "-")") }
    }
    func press(_ name: String) {
      guard let id = find(name), host.performAccessiblePress(id) else {
        fatalError("press \(name)")
      }
    }
    func search() -> NSSearchToolbarItem? {
      let fields = window.toolbar?.items.compactMap { $0 as? NSSearchToolbarItem } ?? []
      check(fields.count <= 1)
      return fields.first
    }
    window.setContentSize(NSSize(width: 390, height: 688))
    until("search toolbar") { search()?.searchField.window === window && find("search") != nil }
    // On the direct owner, a blur can replace the next editor inside the focus request.
    if !macCoreOffMain {
      guard let prior = find("prior"), let target = find("search") else {
        fatalError("missing fields")
      }
      check(host.focusMacNodeById(prior, notifyEngine: true))
      check(window.makeFirstResponder(host))
      check(host.fieldFocus?.node == prior && host.fieldFocus?.ending == true)
      check(!host.focusMacNodeById(target, notifyEngine: true))
      until("blur moved search inline") { search() == nil && host.views[target] is NSTextField }
      check(host.fieldFocus == nil && text("events") == "")
      press("move")
      until("mount compact toolbar") { search()?.searchField.window === window }
    }
    guard let item = search(), let id = find("search") else { fatalError("search disappeared") }
    check((window.toolbarStyle == .unifiedCompact) == expectsWorker)
    let field = item.searchField
    check(field.placeholderString == "Find mail" && field.isEnabled)
    check(!window.toolbar!.items.contains { $0.label == "Action" })
    check(host.views[id]?.isHiddenOrHasHiddenAncestor != false)
    check(host.focusMacNodeById(id, notifyEngine: false))
    check(host.focusMacNodeById(id, notifyEngine: true))
    check(host.focusMacNodeById(id, notifyEngine: true))
    until("compact search") { field.currentEditor() != nil && text("events") == "F" }
    check(window.makeFirstResponder(host))
    until("compact blur") { text("events") == "FB" }
    window.setContentSize(NSSize(width: 990, height: 688))
    press("open")
    until("visible split") { find("page") != nil && search()?.searchField === field }
    check(host.focusMacNodeById(id, notifyEngine: true))
    until("native focus") { text("events") == "FBF" && field.currentEditor() != nil }
    guard let editor = field.currentEditor() as? NSTextView else { fatalError("missing editor") }
    editor.insertText("fuji", replacementRange: NSRange(location: 0, length: 0))
    until("results") { text("echo") == "Query: fuji" }
    let original = host.additionalSafeAreaInsets
    func checkSplit(_ width: Int, _ left: Int, _ right: Int) {
      guard let page = find("page"), let pane = host.views[page],
        let inner = find("safe-detail").flatMap({ host.views[$0] }),
        let action = find("swap").flatMap({ host.views[$0] }) as? SceneControlView
      else { fatalError("missing detail controls") }
      func frame(_ view: NSView) -> NSRect { view.convert(view.bounds, to: host) }
      var extra = original
      extra.left += CGFloat(left)
      extra.right += CGFloat(right)
      host.additionalSafeAreaInsets = extra
      let origin: CGFloat = width == 390 ? 0 : 320
      let deadline = Date().addingTimeInterval(3)
      until("displayed split at \(width) with \(extra)") {
        if Date() > deadline {
          fatalError(
            "split at \(width), host \(host.safeAreaRect), scene \(String(describing: host.snapshot?.node(page)?.x)), pane \(frame(pane)), inner \(frame(inner)), action \(frame(action))"
          )
        }
        guard host.bounds.width == CGFloat(width), host.safeAreaInsets.left == extra.left,
          host.safeAreaInsets.right == extra.right, host.snapshot?.node(page)?.x == Float(origin)
        else { return false }
        let safe = frame(pane).intersection(host.safeAreaRect)
        return frame(pane).minX == origin && frame(pane).maxX == CGFloat(width)
          && frame(inner).minX == safe.minX && frame(inner).maxX == safe.maxX
          && frame(action).maxX == safe.maxX - 16
      }
      check(!window.styleMask.contains(.fullSizeContentView))
      let center = NSPoint(x: frame(action).midX, y: frame(action).midY)
      check(host.contentHit(at: host.convert(center, to: nil)) === action)
      check(action.isAccessibilityElement() && action.accessibilityLabel() == "Swap")
    }
    editor.setSelectedRange(NSRange(location: 1, length: 2))
    press("neighbor")
    until("neighbor") { window.toolbar?.items.contains { $0.label == "Hide" } == true }
    let buttons = window.toolbar!.items
    check(buttons.first { $0.label == "Folders" }?.isNavigational == true)
    check(buttons.first { $0.label == "Hide" }?.isNavigational == false)
    check(search() === item && field.currentEditor() === editor)
    check(editor.selectedRange() == NSRange(location: 1, length: 2))
    check(host.activeFocusedMacNodeId() == id)
    editor.setMarkedText(
      "海", selectedRange: NSRange(location: 1, length: 0),
      replacementRange: editor.selectedRange())
    func publish(_ name: String) {
      // A user press ends composition. Publish a change from the app while the editor owns marked text.
      guard let session = host.session, let scene = host.snapshot, let neighbor = find(name),
        let button = scene.node(neighbor)
      else { fatalError("missing command") }
      let target = ExactSceneTarget(
        revision: scene.header.revision, node: neighbor, generation: button.generation)
      check(postAppPress(session, target, scene))
      host.take()
    }
    let marked = editor.markedRange()
    for right in [68, 0] {
      checkSplit(990, 0, right)
      check(search() === item && field.currentEditor() === editor)
      check(editor.hasMarkedText() && editor.markedRange() == marked && editor.string == "f海i")
      check(text("echo") == "Query: fuji" && text("events") == "FBF")
    }
    publish("neighbor")
    until("remove neighbor") { window.toolbar?.items.contains { $0.label == "Hide" } == false }
    check(search() === item && field.currentEditor() === editor)
    check(editor.hasMarkedText() && text("echo") == "Query: fuji")
    editor.insertText("uj", replacementRange: editor.markedRange())
    check(!editor.hasMarkedText() && editor.string == "fuji")
    editor.doCommand(by: #selector(NSResponder.insertNewline(_:)))
    until("submit") { text("events") == "FBFS" }
    check(window.makeFirstResponder(host))
    until("blur") { text("events") == "FBFSB" }
    check(host.focusMacNodeById(id, notifyEngine: true))
    until("refocus") { text("events") == "FBFSBF" }
    press("block")
    until("blocked header") { search()?.searchField.isEnabled == false }
    check(!host.focusMacNodeById(id, notifyEngine: true))
    until("retire blocked focus") { host.fieldFocus == nil && field.currentEditor() == nil }
    press("block")
    until("unblocked header") { search()?.searchField.isEnabled == true }
    check(host.focusMacNodeById(id, notifyEngine: true))
    until("new visit") { text("events") == "FBFSBFF" }
    func markSearch() {
      guard let editor = search()?.searchField.currentEditor() as? NSTextView else {
        fatalError("no editor to mark")
      }
      editor.setMarkedText(
        "海", selectedRange: NSRange(location: 1, length: 0),
        replacementRange: NSRange(location: 1, length: 2))
      check(editor.hasMarkedText())
    }
    markSearch()
    publish("move")
    until("inline search") {
      search() == nil && host.views[id]?.isHiddenOrHasHiddenAncestor == false
    }
    check((host.views[id] as? NSTextField)?.stringValue == "fuji")
    press("move")
    until("restored search") {
      search()?.searchField.window === window && search()?.searchField.stringValue == "fuji"
    }
    check(search()?.searchField !== field)
    check(host.focusMacNodeById(id, notifyEngine: true))
    until("before swap") { text("events") == "FBFSBFFF" }
    markSearch()
    publish("swap")
    until("active detail search") { search()?.searchField.placeholderString == "Find page" }
    check(!host.focusMacNodeById(id, notifyEngine: true))
    check(text("echo") == "Query: fuji" && host.fieldFocus == nil)
    press("swap")
    until("sidebar search") {
      search()?.searchField.window === window
        && search()?.searchField.placeholderString == "Find mail"
    }
    check(host.focusMacNodeById(id, notifyEngine: true))
    until("replacement focus") { text("events") == "FBFSBFFFF" }
    field.stringValue = "stale"
    field.delegate?.controlTextDidChange?(
      Notification(name: NSControl.textDidChangeNotification, object: field))
    field.delegate?.controlTextDidEndEditing?(
      Notification(name: NSControl.textDidEndEditingNotification, object: field))
    check(host.fieldFocus?.node == id && host.fieldFocus?.ending == false)
    press("block")
    until("drain late callback") { search()?.searchField.isEnabled == false }
    check(text("echo") == "Query: fuji" && text("events") == "FBFSBFFFF")
    for (width, left, right) in [(990, 0, 68), (990, 68, 0), (390, 68, 0), (990, 0, 0)] {
      window.setContentSize(NSSize(width: width, height: 688))
      checkSplit(width, left, right)
    }
  }
}
