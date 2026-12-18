extension ExactMacAppDelegate {
  @MainActor func exerciseWindow() {
    // Rust canonicalizes /tmp to /private/tmp. Compare the same directory on both sides.
    let home = URL(fileURLWithPath: ProcessInfo.processInfo.environment["CFFIXED_USER_HOME"]!)
    let support = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[
      0]
    let expected = home.resolvingSymlinksInPath().appendingPathComponent(
      "Library/Application Support")
    precondition(support.resolvingSymlinksInPath().path == expected.path)
    let background = ProcessInfo.processInfo.arguments.contains("--exact-background")
    precondition((Bundle.main.infoDictionary?["LSBackgroundOnly"] as? Bool ?? false) == background)
    if background {
      applicationDidFinishLaunching(
        Notification(name: NSApplication.didFinishLaunchingNotification))
    } else {
      NSApp.finishLaunching()
    }
    guard let window, let host = sessionView else { preconditionFailure("missing window") }
    window.layoutIfNeeded()
    RunLoop.main.run(until: Date().addingTimeInterval(0.4))

    func find(_ name: String) -> UInt32? {
      host.testIds.first { $0.value == name }?.key
    }
    func press(_ name: String) {
      guard let id = find(name) else { preconditionFailure("missing \(name)") }
      precondition(host.performAccessiblePress(id))
    }
    func descendant<T: NSView>(_ type: T.Type, _ view: NSView) -> T? {
      if let child = view as? T { return child }
      for sub in view.subviews {
        if let found = descendant(type, sub) { return found }
      }
      return nil
    }
    @discardableResult func checkGlass(_ clear: Bool) -> NSView {
      window.layoutIfNeeded()
      let toolbar = host.views[find("note-actions")!]!
      let preview = host.views[find("preview-btn")!]!
      if #available(macOS 26.0, *) {
        guard let group = descendant(NSGlassEffectContainerView.self, toolbar),
          group.spacing == 5, let content = group.contentView,
          preview.isDescendant(of: content),
          let glass = descendant(NSGlassEffectView.self, preview)
        else { fatalError("Missing native glass group or preview") }
        precondition(glass.frame.size == preview.bounds.size && glass.frame.height == 28)
        precondition(glass.style == (clear ? .clear : .regular))
        precondition(glass.cornerRadius == 14 && glass.tintColor == nil)
        #if compiler(>=6.4)
          if #available(macOS 27.0, *) { precondition(glass.effectIsInteractive) }
        #endif
        let delete = host.views[find("delete-btn")!]!
        let tint = descendant(NSGlassEffectView.self, delete)?.tintColor
        let expected: UInt32 = macViewIsDark(delete) ? 0x5A1F_2280 : 0xFCE8_E680
        precondition(tint == packedNSColor(expected), "wrong glass tint")
        return glass
      }
      return descendant(NSVisualEffectView.self, preview)!
    }

    func folders() -> NSSegmentedControl {
      guard let node = find("note-folder"), let view = host.views[node],
        let strip = descendant(NSSegmentedControl.self, view),
        strip.accessibilityLabel() == "Note folder", strip.segmentCount == 4,
        (0..<4).map({ strip.label(forSegment: $0) }) == ["Inbox", "Work", "Ideas", "Journal"]
      else { fatalError("missing folder picker") }
      return strip
    }
    func clickPreview() {
      guard let button = host.views[find("preview-btn")!] as? SceneControlView else {
        fatalError("missing preview button")
      }
      let pt = button.convert(NSPoint(x: button.bounds.midX, y: button.bounds.midY), to: nil)
      guard let target = host.hitTest(host.superview?.convert(pt, from: nil) ?? pt),
        target === button
      else { fatalError("glass blocked the preview button") }
      func mouse(_ type: NSEvent.EventType) -> NSEvent {
        NSEvent.mouseEvent(
          with: type, location: pt, modifierFlags: [],
          timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
          context: nil, eventNumber: 0, clickCount: 1, pressure: 1)!
      }
      target.mouseDown(with: mouse(.leftMouseDown))
      target.mouseUp(with: mouse(.leftMouseUp))
    }
    func capture(_ name: String, from view: NSView) {
      view.window?.layoutIfNeeded()
      let bitmap = view.bitmapImageRepForCachingDisplay(in: view.bounds)!
      view.cacheDisplay(in: view.bounds, to: bitmap)
      try! bitmap.representation(using: .png, properties: [:])!.write(
        to: URL(fileURLWithPath: name + ".png"))
    }
    func capture(_ name: String) { capture(name, from: host) }
    func focusField(_ name: String, spelling: Bool, quotes: Bool, dashes: Bool, replacements: Bool)
      -> NSTextView
    {
      guard let id = find(name), let field = host.views[id] as? SceneTextField,
        let owner = field.window, owner.makeFirstResponder(field), let active = field.activeEditor,
        active === owner.firstResponder
      else { fatalError("could not focus \(name)") }
      guard active.isContinuousSpellCheckingEnabled == spelling,
        active.isAutomaticSpellingCorrectionEnabled == spelling,
        active.isAutomaticQuoteSubstitutionEnabled == quotes,
        active.isAutomaticDashSubstitutionEnabled == dashes,
        active.isAutomaticTextReplacementEnabled == replacements
      else { fatalError("wrong typing settings before first input in \(name)") }
      return active
    }
    func openPanel() -> NSPanel {
      press("new-note-btn")
      until { appOpenDialogsCount(host) == 1 }
      let dialogID = find("new-entry-sheet")!
      let dialog = host.views[dialogID]!
      guard let panel = dialog.window as? NSPanel else {
        let material: ExactSceneMaterial? = host.snapshot?.row(dialogID, .material)
        fatalError(
          "New Note in \(String(describing: dialog.window)), material \(String(describing: material?.material)), open \(appOpenDialogsCount(host))"
        )
      }
      precondition(panel !== window && panel.canBecomeKey, "panel cannot accept input")
      precondition(!panel.isOpaque && panel.backgroundColor == .clear, "panel background")
      precondition(panel.title == "New Note", "panel title: \(panel.title)")
      precondition(dialog.frame == panel.contentView?.bounds, "panel layout")
      precondition(appOpenDialogsCount(host) == 1)
      if background {
        precondition(!panel.isVisible)
      } else {
        until {
          window.attachedSheet === panel && panel.sheetParent === window && panel.isKeyWindow
        }
        RunLoop.main.run(until: Date().addingTimeInterval(0.35))
      }
      panel.layoutIfNeeded()
      if #available(macOS 26.0, *) {
        guard let glass = descendant(NSGlassEffectView.self, dialog),
          glass.style == .regular, glass.cornerRadius == 18, glass.bounds.size == dialog.bounds.size
        else { fatalError("missing glass under New Note") }
      }
      guard let title = host.views[find("sheet-title-input")!] as? SceneTextField,
        title.window === panel, title.activeEditor === panel.firstResponder,
        host.activeFocusedMacNodeId() == title.nodeId
      else { fatalError("title did not take focus in the panel") }
      return panel
    }
    if find("editor-body") == nil {
      capture("light")
      if #available(macOS 26.0, *), background {
        let dialog = host.views[find("new-entry-sheet")!]!
        precondition(dialog.isHidden && dialog.subviews.first.map(isAppBackdropSubview) != true)
      }
      let first = openPanel()
      let parentResponder = window.firstResponder
      func keyEvent(_ owner: NSWindow, _ code: UInt16, _ string: String) -> NSEvent {
        NSEvent.keyEvent(
          with: .keyDown, location: .zero, modifierFlags: [],
          timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: owner.windowNumber,
          context: nil, characters: string, charactersIgnoringModifiers: string, isARepeat: false,
          keyCode: code)!
      }
      guard let titleField = host.views[find("sheet-title-input")!] as? SceneTextField,
        let folder = descendant(NSSegmentedControl.self, host.views[find("sheet-folder")!]!),
        let tagsField = host.views[find("sheet-tags-input")!] as? SceneTextField
      else { fatalError("missing panel fields") }
      titleField.activeEditor?.keyDown(with: keyEvent(first, 48, "\t"))
      precondition(titleField.nextKeyView === folder && folder.nextKeyView === tagsField)
      precondition(
        first.firstResponder === folder || first.firstResponder === tagsField.activeEditor)
      host.focusMacNodeById(find("search-input")!, notifyEngine: false)
      precondition(window.firstResponder === parentResponder, "focus leaked behind the panel")
      first.sendEvent(keyEvent(first, 53, "\u{1b}"))
      until { appOpenDialogsCount(host) == 0 }
      precondition(appOpenDialogsCount(host) == 0 && first.contentView?.subviews.isEmpty == true)
      precondition(macInputWindow(host) === window && window.firstResponder === parentResponder)
      let panel = openPanel()
      precondition(panel !== first)
      first.cancelOperation(nil)
      precondition(macInputWindow(host) === panel, "late Escape closed the reopened panel")
      _ = focusField(
        "sheet-tags-input", spelling: false, quotes: true, dashes: false, replacements: false)
      guard let id = find("sheet-title-input") else { preconditionFailure("missing sheet") }
      host.focusMacNodeById(id, notifyEngine: true)
      guard let title = host.views[id] as? SceneTextField, let editor = title.activeEditor,
        editor === panel.firstResponder
      else { fatalError("focus missed panel field") }
      editor.insertText("Tide pools at sunrise", replacementRange: NSRange(location: 0, length: 0))
      precondition(title.stringValue == "Tide pools at sunrise")
      precondition(title.window === panel, "a revision detached the panel")
      capture("panel", from: panel.contentView!)
      guard let create = host.views[find("sheet-create")!] as? SceneControlView,
        create.window === panel, create.accessibilityPerformPress()
      else { fatalError("panel action has no session") }
      until { appOpenDialogsCount(host) == 0 }
      precondition(appOpenDialogsCount(host) == 0 && panel.contentView?.subviews.isEmpty == true)
      until { window.attachedSheet == nil && find("editor-title") != nil }
      let savedTitle = host.views[find("editor-title")!] as! SceneTextField
      precondition(savedTitle.stringValue == "Tide pools at sunrise", "title lost during save")
      print("Glass panel opened, dismissed, reopened and saved")
      if !background {
        until { window.isKeyWindow && !panel.isVisible }
        print("Sheet attachment and return to the parent window passed")
        return
      }
      RunLoop.main.run(until: Date().addingTimeInterval(0.5))
    }
    // Exercise explicit saves without racing the next periodic autosave.
    cancelAppClock(host)
    if macCoreOffMain { _ = exact_session_live_clock(host.session!, { 0 }) }
    capture("note")
    checkGlass(false)
    let picker = folders()
    precondition(picker.selectedSegment == 0)
    guard let timer = descendant(NSSegmentedControl.self, host.views[find("timer-duration")!]!),
      timer.accessibilityLabel() == "Timer duration", timer.segmentCount == 3,
      timer.selectedSegment == 0, timer !== picker
    else { fatalError("missing timer duration control") }
    func checkTimerIdentifiers() {
      let modes = timer.cell?.accessibilityChildren()?.compactMap {
        ($0 as? NSAccessibilityProtocol)?.accessibilityIdentifier()
      }
      precondition(modes == ["mode-focus", "mode-short", "mode-long"], "timer segment identifiers")
    }
    checkTimerIdentifiers()
    if macCoreOffMain {
      until { macDraftReady(host) }
      let snapshot = host.snapshot!
      let id = find("mode-long")!
      let target = ExactSceneTarget(
        revision: snapshot.header.revision, node: id, generation: snapshot.node(id)!.generation)
      precondition(postAppPress(host.session!, target, snapshot))
      // The worker has to publish a frame before a clean close can be approved.
      var closed: Bool?
      let review = MacWorkspace.review(windows: [window]) { closed = $0 }
      precondition(review == .terminateLater && closed == nil)
      until { closed != nil }
      precondition(closed == true && timer.selectedSegment == 2)
    }
    for (selection, display) in [(1, "05:00"), (2, "15:00"), (0, "25:00")] {
      timer.selectedSegment = selection
      precondition(timer.sendAction(timer.action, to: timer.target))
      until { host.snapshot?.text(find("timer-display")!) == display }
      precondition(timer.selectedSegment == selection && picker.selectedSegment == 0)
      checkTimerIdentifiers()
    }
    for name in ["sidebar-size", "list-size"] {
      let range = host.views[find(name)!] as! SceneRangeView
      precondition(range.isHidden, "binding-only slider visible")
    }
    precondition(
      host.subviews.contains { $0 is NSSplitView && !$0.isHidden }, "hidden workspace dividers")
    guard let id = find("editor-body"), let scroll = host.views[id] as? SceneTextAreaScroll else {
      preconditionFailure("No editor body")
    }
    let shared = focusField(
      "editor-tags", spelling: false, quotes: true, dashes: false, replacements: false)
    let tags = host.views[find("editor-tags")!] as! SceneTextField
    let originalHints = tags.fieldHints
    for mask: UInt32 in [2, 4] {
      tags.fieldHints = MacFieldHints(
        placeholder: "", coloured: 0, light: 0, dark: 0, secure: 0, multiple: 0,
        correctionOff: 0, spellingOff: 1, substitutionsOff: mask)
      precondition(shared.isAutomaticDashSubstitutionEnabled == (mask != 2))
      precondition(shared.isAutomaticTextReplacementEnabled == (mask != 4))
    }
    tags.fieldHints = originalHints
    precondition(
      focusField("editor-title", spelling: true, quotes: true, dashes: true, replacements: true)
        === shared)
    let tab = NSEvent.keyEvent(
      with: .keyDown, location: .zero, modifierFlags: [],
      timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
      context: nil, characters: "\t", charactersIgnoringModifiers: "\t", isARepeat: false,
      keyCode: 48)!
    shared.keyDown(with: tab)
    guard let active = tags.activeEditor, window.firstResponder === active else {
      fatalError("first Tab did not advance from the title to tags")
    }
    precondition(
      focusField("search-input", spelling: false, quotes: false, dashes: false, replacements: false)
        === shared)
    precondition(
      focusField("editor-tags", spelling: false, quotes: true, dashes: false, replacements: false)
        === shared)
    let editor = scroll.textArea
    precondition(window.makeFirstResponder(editor))
    guard !editor.isAutomaticQuoteSubstitutionEnabled,
      editor.isAutomaticDashSubstitutionEnabled, editor.isAutomaticTextReplacementEnabled,
      editor.isContinuousSpellCheckingEnabled, editor.isAutomaticSpellingCorrectionEnabled
    else { fatalError("wrong typing settings in the Markdown editor") }
    let phrase = "Bring a pencil and the students' guide."
    editor.insertText(
      "Bring a pencil and the students", replacementRange: NSRange(location: 0, length: 0))
    let apostrophe = NSEvent.keyEvent(
      with: .keyDown, location: .zero, modifierFlags: [],
      timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
      context: nil, characters: "'", charactersIgnoringModifiers: "'", isARepeat: false,
      keyCode: 39)!
    editor.keyDown(with: apostrophe)
    editor.insertText(" guide.", replacementRange: editor.selectedRange())
    precondition(editor.string.hasPrefix(phrase), "smart quotes changed the Markdown text")
    func key(_ value: String, _ code: UInt16, shift: Bool = false) -> NSEvent {
      NSEvent.keyEvent(
        with: .keyDown, location: .zero,
        modifierFlags: shift ? [.command, .shift] : .command,
        timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
        context: nil, characters: value, charactersIgnoringModifiers: value, isARepeat: false,
        keyCode: code)!
    }
    func saveCommands() -> [NSMenuItem] {
      NSApp.mainMenu!.items.flatMap { $0.submenu?.items ?? [] }.filter {
        $0.keyEquivalent == "s" && $0.keyEquivalentModifierMask == .command
      }
    }
    func expectDocumentSave() {
      let commands = saveCommands()
      guard commands.count == 1 && commands[0].action == #selector(NSDocument.save(_:)) else {
        fatalError("a background library replaced the document Save command")
      }
    }
    func saveColor(_ active: Bool) -> Bool {
      guard let id = find("save-note"), let box = host.views[id] as? SceneBoxView,
        let layer = box.layer, let paint = box.paint
      else { return false }
      let expected: UInt32 =
        active
        ? (macViewIsDark(box) ? 0x2F81_F7FF : 0x1F6F_EBFF)
        : (macViewIsDark(box) ? 0x2326_2EFF : 0xF2F0_EAFF)
      let actual = macViewIsDark(box) ? paint.background_dark : paint.background_light
      guard actual == expected else { return false }
      // An offscreen window has no display pass to flush the pending AppKit repaint.
      box.displayIfNeeded()
      let layers = [layer] + (layer.sublayers ?? [])
      guard layers.contains(where: { $0.backgroundColor == packedNSColor(expected).cgColor }) else {
        fatalError(
          "Paint \(String(expected, radix: 16)) missing from \(layers.map { String(describing: $0.backgroundColor) })"
        )
      }
      return true
    }
    let insertion = editor.selectedRange()
    until { host.snapshot?.text(id).hasPrefix(phrase) == true && macDraftReady(host) }
    precondition(editor.string.hasPrefix(phrase) && editor.selectedRange() == insertion)
    until { saveColor(false) }
    // The fixture never orders the library window front. Booting it and
    // editing a note must leave the application's document commands intact.
    expectDocumentSave()
    let menuHost = host.menuHostStorage as! MacMenuHost
    precondition(!menuHost.dispatchKeyEquivalent(key("s", 1)))
    window.becomeKey()
    until { saveColor(true) }
    guard
      NSApp.mainMenu!.items.first?.submenu?.items.contains(where: {
        $0.keyEquivalent == "," && $0.keyEquivalentModifierMask == .command
      }) == false
    else { fatalError("library without preferences advertises Settings") }
    let names = NSApp.mainMenu!.items.compactMap { $0.submenu?.title }
    precondition(
      names.filter { $0 == "File" }.count == 1 && !names.contains("Document"), "menus \(names)")
    guard let add = find("new-note-btn").flatMap({ host.views[$0] }),
      add.toolTip == "Create a note (⌘N)", add.accessibilityLabel() == "New Note",
      let create = NSApp.mainMenu?.items.first(where: { $0.submenu?.title == "File" })?
        .submenu?.items.first(where: { $0.title == "New Note" }),
      create.toolTip == add.toolTip
    else { fatalError("the new note button and File command need the same help") }
    let toolbar = MacToolbarHost(identifier: "Actions", host: host)
    let createSpec = MacToolbarHost.ItemSpec(
      identifier: "create", title: create.title, toolTip: add.toolTip, symbolName: nil,
      nodeId: find("new-note-btn")!, enabled: true, leading: false)
    toolbar.sync(items: [createSpec], showBack: false)
    guard let action = toolbar.toolbar.items.first, action.label == "New Note",
      action.toolTip == create.toolTip, action.view?.toolTip == create.toolTip
    else { fatalError("toolbar lost command help") }
    let save = saveCommands()
    precondition(save.count == 1 && save[0].tag == Int(find("save-note")!), "wrong save binding")
    let chord = MacKeyChord.parse("Meta+S")!
    precondition(menuHost.shortcutIndex[chord] == [find("save-note")!], "duplicated shortcut owner")
    window.resignKey()
    until { saveColor(false) }
    precondition(window.firstResponder === editor && editor.selectedRange() == insertion)
    expectDocumentSave()
    precondition(!menuHost.dispatchKeyEquivalent(key("s", 1)))
    precondition(!menuHost.validateMenuItem(save[0]))
    window.becomeKey()
    until { saveColor(true) }
    precondition(window.firstResponder === editor && editor.selectedRange() == insertion)
    print("Save followed key changes without losing the selection")
    // The original item is detached, even though the new menu offers Save again.
    precondition(NSApp.sendAction(save[0].action!, to: menuHost, from: save[0]))
    guard menuHost.shortcutIndex[chord] != nil else {
      fatalError("a detached Save item acted on the current note")
    }
    precondition(host.performKeyEquivalent(with: key("s", 1)), "⌘S")

    RunLoop.main.run(until: Date().addingTimeInterval(0.5))
    capture("saved")
    precondition(host.views[id] === scroll && window.firstResponder === editor, "lost focus")
    precondition(host.window?.isDocumentEdited == false, "dirty after save")
    precondition(menuHost.shortcutIndex[chord] == nil, "disabled shortcut remained live")
    let saved = editor.string
    precondition(saved.hasPrefix(phrase), "the apostrophe changed during save")
    precondition(
      host.snapshot?.text(find("word-count")!) == "7 words", "missing writing statistics")
    precondition(window.makeFirstResponder(host))
    precondition(
      !editor.performKeyEquivalent(with: key("z", 6)), "undo targeted a background editor")
    precondition(window.makeFirstResponder(editor))
    precondition(editor.performKeyEquivalent(with: key("z", 6)), "undo lost while saving")
    precondition(
      editor.string == String(saved.dropFirst(phrase.count)),
      "undo data")
    precondition(editor.performKeyEquivalent(with: key("Z", 6, shift: true)), "redo unavailable")
    precondition(editor.string == saved, "redo data")
    precondition(editor.formatting != nil, "missing Markdown field hint")
    editor.setSelectedRange(NSRange(location: 0, length: 5))
    precondition(editor.performKeyEquivalent(with: key("b", 11)), "missing bold command")
    let bold = "**Bring**" + saved.dropFirst(5)
    precondition(editor.string == bold, "bold changed the wrong range")
    precondition(editor.selectedRange() == NSRange(location: 2, length: 5), "selection moved")
    func font(at offset: Int) -> NSFont {
      editor.textStorage!.attribute(.font, at: offset, effectiveRange: nil) as! NSFont
    }
    until {
      host.snapshot?.text(id) == bold
        && NSFontManager.shared.traits(of: font(at: 2)).contains(.boldFontMask)
    }
    precondition(editor.textLayoutManager != nil, "left TextKit 2")
    let enter = NSEvent.keyEvent(
      with: .keyDown, location: .zero, modifierFlags: [],
      timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
      context: nil, characters: "\r", charactersIgnoringModifiers: "\r", isARepeat: false,
      keyCode: 36)!
    // Change the Return policy on a live editor without changing its focus or style.
    func mode(_ paragraphs: Bool) {
      MacMarkdownEditor.configure(
        editor, font(at: 0), .labelColor, enabled: true, paragraphs: paragraphs)
    }
    mode(false)
    editor.setSelectedRange(NSRange(location: 2, length: 5))
    editor.keyDown(with: enter)
    let replaced = "\n" + saved.dropFirst(5)
    precondition(editor.string == replaced, "Return left bold markers")
    precondition(editor.selectedRange() == NSRange(location: 1, length: 0), "replacement caret")
    until { host.snapshot?.text(id) == replaced }
    precondition(editor.performKeyEquivalent(with: key("z", 6)), "replacement undo")
    precondition(editor.string == bold, "replacement undo lost formatting")
    until { host.snapshot?.text(id) == bold }
    precondition(editor.performKeyEquivalent(with: key("z", 6)), "format undo")
    precondition(editor.string == saved, "format undo lost source")
    until { host.snapshot?.text(id) == saved }
    editor.setSelectedRange(NSRange(location: 5, length: 0))
    mode(true)
    editor.keyDown(with: enter)
    let paragraph = "Bring\n\n" + saved.dropFirst(5)
    precondition(editor.string == paragraph, "paragraph break")
    precondition(editor.selectedRange() == NSRange(location: 7, length: 0), "paragraph caret")
    until { host.snapshot?.text(id) == paragraph }
    precondition(editor.performKeyEquivalent(with: key("z", 6)), "paragraph undo")
    precondition(editor.string == saved, "paragraph undo lost source")
    until { host.snapshot?.text(id) == saved }
    mode(false)
    let sample =
      "\n# Shore\n🌊 [Guide](https://example.org) **tide** at https://example.org/bay"
      + "\n[Call](tel:+15550100) or [archive](file:///private/example)\n1. First"
    editor.setSelectedRange(NSRange(location: saved.utf16.count, length: 0))
    editor.insertText(sample, replacementRange: editor.selectedRange())
    let marked = saved + sample
    let link = (marked as NSString).range(of: "Guide").location
    until {
      host.snapshot?.text(id) == marked
        && font(at: saved.utf16.count + 3).pointSize > font(at: 1).pointSize
        && editor.textStorage!.attribute(.link, at: link, effectiveRange: nil) as? URL
          == URL(string: "https://example.org")
    }
    let bare = (marked as NSString).range(of: "https://example.org/bay").location
    precondition(
      editor.textStorage!.attribute(.link, at: bare, effectiveRange: nil) as? URL
        == URL(string: "https://example.org/bay"), "bare link missing")
    let call = (marked as NSString).range(of: "Call").location
    let archive = (marked as NSString).range(of: "archive").location
    precondition(
      editor.textStorage!.attribute(.link, at: call, effectiveRange: nil) as? URL
        == URL(string: "tel:+15550100"), "telephone link missing")
    precondition(editor.textStorage!.attribute(.link, at: archive, effectiveRange: nil) == nil)
    capture("markdown")
    editor.keyDown(with: enter)
    precondition(editor.string == marked + "\n2. ", "ordered list continuation")
    until { host.snapshot?.text(id) == editor.string }
    editor.keyDown(with: enter)
    precondition(editor.string == marked + "\n", "empty item did not end the list")
    until { host.snapshot?.text(id) == editor.string }
    editor.setSelectedRange(NSRange(location: saved.utf16.count, length: sample.utf16.count + 1))
    editor.deleteBackward(nil)
    until { host.snapshot?.text(id) == saved }
    editor.setSelectedRange(NSRange(location: 0, length: 5))
    precondition(host.performKeyEquivalent(with: key("b", 11)), "bold routing")
    until { host.snapshot?.text(id) == bold && menuHost.shortcutIndex[chord] != nil }
    let bitmap = NSBitmapImageRep(
      bitmapDataPlanes: nil, pixelsWide: 60, pixelsHigh: 36, bitsPerSample: 8,
      samplesPerPixel: 4, hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB,
      bytesPerRow: 0, bitsPerPixel: 0)!
    for y in 0..<36 {
      for x in 0..<60 {
        bitmap.setColor(
          NSColor(deviceRed: x < 30 ? 1 : 0, green: 0.45, blue: x < 30 ? 0 : 1, alpha: 1), atX: x,
          y: y)
      }
    }
    let bytes = bitmap.representation(using: .png, properties: [:])!
    let picture = "![Shore](data:image/png;base64," + bytes.base64EncodedString() + ")"
    func pastedHTML(_ fragment: String, _ expected: String?) {
      let actual = MacMarkdownPaste.decode(Data(fragment.utf8), type: .html)
      guard actual == expected else {
        fatalError("pasted \(String(describing: actual)), expected \(String(describing: expected))")
      }
    }
    let header = "<thead><tr><th>Station</th><th>Height</th></tr></thead>"
    let body = """
      <tbody>
        <tr><td>Bay | 海</td><td><strong>2.4</strong></td></tr>
        <tr hidden><td>Skip</td><td>0</td></tr>
        <tr><td><a href="https://example.test/cove">Cove</a></td><td></td></tr>
      </tbody>
      """
    let table = """
      | Station | Height |
      | --- | --- |
      | Bay \\| 海 | **2.4** |
      | [Cove](https://example.test/cove) |  |
      """
    pastedHTML(
      "<div>Today</div><table>\(header)\(body)</table><div>End</div>", "Today\n\n\(table)\n\nEnd")
    pastedHTML("<table role='presentation'><tr><td>See</td><td>you</td></tr></table>", "See\tyou")
    pastedHTML(
      "<table><tr><td>12</td><td>34</td></tr><tr><td>Total</td></tr></table>", "12\t34\nTotal")
    pastedHTML(
      "<table><tr><td></td><td><img src='https://example.test/empty'></td></tr></table>", nil)
    pastedHTML(
      "<ol start='8'><li>Water<ul><li>High<br>at noon</li><li>Low</li></ul></li><li value='12'>Land</li><li>Sky</li></ol>",
      "8. Water\n  - High\n    at noon\n  - Low\n12. Land\n13. Sky")
    let empty = "<tr><td></td><td></td></tr>"
    pastedHTML("<table>\(empty)\(empty)</table>", nil)
    pastedHTML(
      "<table role='none'>\(header)\(body)</table>",
      "Station\tHeight\nBay | 海\t**2.4**\n[Cove](https://example.test/cove)")
    pastedHTML(
      "<table><tr><th colspan='2'>When</th><th>Where</th></tr><tr><td>Noon</td><td colspan='2'>Beach</td></tr></table>",
      "When\tWhere\nNoon\tBeach")
    pastedHTML(
      "<ol reversed><li>Sky</li><li>Sea<ul>\n<li>Foam</li>\n</ul></li></ol>",
      "2. Sky\n1. Sea\n  - Foam")
    let scratch = MacMarkdownArea(nodeId: id, frame: editor.frame)
    MacMarkdownEditor.configure(scratch, NSFont.systemFont(ofSize: 14), .labelColor, enabled: true)
    scratch.applyControlledValue("**Report**\n\n" + table)
    func pastedFont(_ offset: Int) -> NSFont {
      scratch.textStorage!.attribute(.font, at: offset, effectiveRange: nil) as! NSFont
    }
    until { NSFontManager.shared.traits(of: pastedFont(2)).contains(.boldFontMask) }
    precondition(pastedFont(15).isFixedPitch, "pipe table lost fixed pitch")
    for literal in [
      "`" + picture + "`", "![bad](data:image/png;base64,AA==)",
      "![local](file:///example.png)", "![remote](https://example.org/picture.png)",
    ] {
      scratch.applyControlledValue(literal)
      precondition(scratch.string == literal && scratch.editSource == literal)
    }
    let fence = "```\n\n```"
    scratch.applyControlledValue(fence)
    scratch.insertText(picture, replacementRange: NSRange(location: 4, length: 0))
    precondition(scratch.string == "```\n" + picture + "\n```", "image expanded in code")
    let pair = picture + "🌊" + picture
    scratch.applyControlledValue(pair)
    precondition(scratch.string == "\u{FFFC}🌊\u{FFFC}" && scratch.editSource == pair)
    let visible = NSRange(location: 1, length: 2)
    var raw = visible
    precondition(scratch.sourceForSelection(&raw) == pair && raw.location == picture.utf16.count)
    precondition(scratch.editorRange(forSourceRange: raw) == visible)
    precondition(scratch.editorRange(forSourceRange: NSRange(location: 3, length: 1)) == nil)
    scratch.setSelectedRange(NSRange(location: 3, length: 1))
    MacMarkdownEditor.configure(scratch, NSFont.systemFont(ofSize: 14), .labelColor, enabled: false)
    precondition(scratch.string == pair && scratch.selectedRange().length == picture.utf16.count)
    MacMarkdownEditor.configure(scratch, NSFont.systemFont(ofSize: 14), .labelColor, enabled: true)
    precondition(scratch.selectedRange() == NSRange(location: 3, length: 1))
    let start = bold + "\n🌊 "
    let annotated = start + picture + " Cove"
    let compact = start + "\u{FFFC} Cove"
    let index = start.utf16.count
    func attachment(_ area: SceneTextAreaView) -> NSTextAttachment? {
      guard area.string.utf16.count > index else { return nil }
      return area.textStorage!.attribute(.attachment, at: index, effectiveRange: nil)
        as? NSTextAttachment
    }
    editor.setSelectedRange(NSRange(location: bold.utf16.count, length: 0))
    editor.insertText("\n🌊 " + picture + " Cove", replacementRange: editor.selectedRange())
    precondition(editor.string == compact && editor.editSource == annotated, "image projection")
    until { host.snapshot?.text(id) == annotated }
    precondition(attachment(editor)?.image?.accessibilityDescription == "Shore", "caption")
    // The native undo manager groups calls made in the same event.
    RunLoop.main.run(until: Date().addingTimeInterval(0.02))
    editor.setSelectedRange(NSRange(location: index, length: 1))
    editor.deleteBackward(nil)
    until { host.snapshot?.text(id) == start + " Cove" }
    RunLoop.main.run(until: Date().addingTimeInterval(0.02))
    editor.undo(nil)
    until { host.snapshot?.text(id) == annotated }
    precondition(attachment(editor) != nil, "undo lost the picture")
    editor.redo(nil)
    until { host.snapshot?.text(id) == start + " Cove" }
    editor.undo(nil)
    until { host.snapshot?.text(id) == annotated }
    editor.setSelectedRange(NSRange(location: index, length: 6))
    precondition(editor.performKeyEquivalent(with: key("b", 11)))
    until { host.snapshot?.text(id) == start + "**" + picture + " Cove**" }
    RunLoop.main.run(until: Date().addingTimeInterval(0.02))
    editor.undo(nil)
    until { host.snapshot?.text(id) == annotated }
    let (source, offset) = editor.sourceForInsertion(at: index + 1)
    precondition(MacDrop.inserting("!", into: source, at: offset) == start + picture + "! Cove")
    func checkPicture(_ view: SceneTextAreaView) {
      window.layoutIfNeeded()
      let rect = host.convert(view.visibleRect, from: view)
      let bitmap = host.bitmapImageRepForCachingDisplay(in: rect)!
      host.cacheDisplay(in: rect, to: bitmap)
      var orange = 0
      var blue = 0
      for y in stride(from: 0, to: bitmap.pixelsHigh, by: 4) {
        for x in stride(from: 0, to: bitmap.pixelsWide, by: 4) {
          guard let c = bitmap.colorAt(x: x, y: y)?.usingColorSpace(.sRGB),
            c.alphaComponent > 0.95, c.greenComponent > 0.3, c.greenComponent < 0.6
          else { continue }
          if c.redComponent - c.blueComponent > 0.55 { orange += 1 }
          if c.blueComponent - c.redComponent > 0.55 { blue += 1 }
        }
      }
      precondition(orange > 20 && blue > 20, "missing picture pixels \(orange), \(blue)")
    }
    let board = NSPasteboard.withUniqueName()
    defer { board.releaseGlobally() }
    if board.clearContents() > 0 {
      editor.setSelectedRange(NSRange(location: index, length: 1))
      precondition(editor.writeSelection(to: board, types: editor.writablePasteboardTypes))
      precondition(board.data(forType: .png) == bytes && board.string(forType: .string) == picture)
      editor.setSelectedRange(NSRange(location: 0, length: compact.utf16.count))
      board.clearContents()
      precondition(editor.writeSelection(to: board, types: editor.writablePasteboardTypes))
      let html = board.string(forType: .html)!
      precondition(
        html.contains("<strong>Bring</strong>")
          && html.contains("<img alt=\"Shore\" src=\"data:image/png;base64,"))
      precondition(!html.contains("**") && board.string(forType: .string) == annotated)
      board.clearContents()
      precondition(board.setData(bytes, forType: .png))
      editor.setSelectedRange(NSRange(location: compact.utf16.count, length: 0))
      precondition(editor.readSelection(from: board), "image paste")
      precondition(editor.string == compact + "\u{FFFC}", "paste left image data in text")
      until { host.snapshot?.text(id) == editor.editSource }
      RunLoop.main.run(until: Date().addingTimeInterval(0.02))
      editor.undo(nil)
      until { host.snapshot?.text(id) == annotated }
      print("image transfer passed")
    }
    until {
      macDraftReady(host) && (!window.isDocumentEdited || menuHost.shortcutIndex[chord] != nil)
    }
    if window.isDocumentEdited {
      precondition(host.performKeyEquivalent(with: key("s", 1)), "save Markdown")
    }
    until { macDraftReady(host) && !window.isDocumentEdited }
    guard let workspace = host.workspaceStorage as? MacWorkspace else { preconditionFailure() }
    if workspace.showingTable { workspace.toggleTable() }
    workspace.toggleTable()
    capture("table")
    guard let table = window.firstResponder as? NSTableView else {
      preconditionFailure("table keyboard focus")
    }
    guard table.selectedRow == 0 else { fatalError("active note not selected") }
    let range = host.views[find("sidebar-size")!] as! SceneRangeView
    precondition(range.setValueFromScript("252"))
    RunLoop.main.run(until: Date().addingTimeInterval(0.1))
    let preferences = MacWorkspaceLayout.load(from: .standard)
    precondition(
      preferences.table && preferences.widths["sidebar-size"] == 252, "unrecorded layout")
    guard workspace.focus(workspace.options.documentField), window.firstResponder === editor
    else { fatalError("Table failed to return focus to the editor") }
    host.rebuildKeyViewLoopIfNeeded()
    guard editor.nextKeyView != nil else { fatalError("body missing in Tab order") }
    window.setContentSize(NSSize(width: 820, height: 570))
    window.layoutIfNeeded()
    RunLoop.main.run(until: Date().addingTimeInterval(0.15))
    capture("narrow")
    checkPicture(editor)
    for name in ["save-note", "delete-btn", "editor-body"] {
      let view = host.views[find(name)!]!
      let frame = host.convert(view.bounds, from: view)
      precondition(host.bounds.contains(frame), "clipped \(name): \(frame)")
    }
    window.appearance = NSAppearance(named: .darkAqua)
    host.appearance = window.appearance
    host.refreshAllAppearances()
    capture("dark")
    checkGlass(false)
    precondition(folders() === picker && picker.frame.width <= picker.superview!.bounds.width)
    guard let timerGroup = timer.superview, timer.frame.maxX <= timerGroup.bounds.maxX,
      timer.frame.width > 0
    else {
      fatalError("Timer \(timer.frame) outside \(String(describing: timer.superview?.bounds))")
    }
    checkPicture(editor)
    let ink =
      editor.textStorage!.attribute(.foregroundColor, at: 2, effectiveRange: nil) as! NSColor
    precondition(ink.usingColorSpace(.deviceRGB)!.redComponent > 0.75, "stale editor appearance")
    precondition(range.slider.doubleValue < 252, "pane failed to shrink")
    window.setContentSize(NSSize(width: 1160, height: 760))
    window.layoutIfNeeded()
    RunLoop.main.run(until: Date().addingTimeInterval(0.15))
    precondition(range.slider.doubleValue == 252, "shrink overwrote preferred width")
    precondition(timer.frame.width > 135 && timer.frame.maxX <= timerGroup.bounds.maxX)
    table.moveColumn(0, toColumn: 1)
    workspace.toggleTable()
    workspace.toggleTable()
    let restored = window.firstResponder as! NSTableView
    precondition(restored.tableColumns[0].identifier.rawValue == "Details", "lost column order")
    func until(_ line: UInt = #line, _ condition: () -> Bool) {
      let deadline = Date().addingTimeInterval(5)
      while !condition() && Date() < deadline {
        RunLoop.main.run(until: Date().addingTimeInterval(0.01))
      }
      precondition(condition(), "worker never settled at \(line)")
    }
    until { macDraftReady(host) && !window.isDocumentEdited }
    precondition(window.makeFirstResponder(picker))
    precondition(picker.sendAction(picker.action, to: picker.target))
    precondition(!window.isDocumentEdited, "choosing the current folder dirtied the note")
    let nextFolder = NSEvent.keyEvent(
      with: .keyDown, location: .zero, modifierFlags: [.function, .numericPad],
      timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
      context: nil,
      characters: "\u{f703}", charactersIgnoringModifiers: "\u{f703}", isARepeat: false,
      keyCode: 124)!
    picker.keyDown(with: nextFolder)
    until { picker.selectedSegment == 1 && window.isDocumentEdited }
    precondition(host.activeFocusedMacNodeId() == find("assign-folder-work"))
    precondition(host.views[find("assign-folder-work")!]!.isAccessibilitySelected())
    picker.selectedSegment = 2
    precondition(picker.sendAction(picker.action, to: picker.target))
    until { host.views[find("assign-folder-ideas")!]!.isAccessibilitySelected() }
    precondition(picker.selectedSegment == 2 && folders() === picker)
    precondition(host.performKeyEquivalent(with: key("s", 1)))
    until { macDraftReady(host) && !window.isDocumentEdited }
    precondition(host.snapshot?.text(find("status-note")!) == "Ideas")
    print("Folder selection followed the keyboard, action and save")
    let initial = workspace.tableWork
    host.deliverFieldText(nodeId: find("editor-title")!, value: "Cove at sunrise")
    until { menuHost.shortcutIndex[chord] != nil }
    let liveSave = saveCommands()[0]
    precondition(menuHost.validateMenuItem(liveSave))
    precondition(NSApp.sendAction(liveSave.action!, to: liveSave.target, from: liveSave))
    until { menuHost.shortcutIndex[chord] == nil }
    until { macDraftReady(host) && !window.isDocumentEdited }
    precondition(saveCommands().first === liveSave && !liveSave.isEnabled, "saving rebuilt File")
    let edited = workspace.tableWork
    let column = restored.tableColumns.first { $0.identifier.rawValue == "Title" }!
    precondition(
      restored.dataSource?.tableView?(restored, objectValueFor: column, row: 0) as? String
        == "Cove at sunrise", "stale table title")
    precondition(
      edited.pageReads == initial.pageReads && edited.reloads == initial.reloads
        && edited.rowReads == initial.rowReads + 1 && edited.patches == initial.patches + 1,
      "title edit rebuilt the note list")
    press("duplicate-btn")
    until { restored.numberOfRows == 2 && restored.selectedRow >= 0 && !window.isDocumentEdited }
    let oldTitle = workspace.text(workspace.options.documentTitle)
    let other = 1 - restored.selectedRow
    let before = workspace.tableWork
    restored.selectRowIndexes(IndexSet(integer: other), byExtendingSelection: false)
    until { workspace.text(workspace.options.documentTitle) != oldTitle && macDraftReady(host) }
    guard let returned = find("editor-body"),
      let reopened = host.views[returned] as? SceneTextAreaScroll
    else { fatalError("body missing on return") }
    precondition(
      host.snapshot?.text(returned) == annotated && reopened.textArea.string == compact
        && attachment(reopened.textArea) != nil,
      "lost Markdown on return")
    precondition(folders().selectedSegment == 2, "lost folder on return to the note")
    let after = workspace.tableWork
    precondition(
      after.selections > before.selections && restored.selectedRow == other, "stale selection")
    precondition(
      after.reloads == before.reloads && after.pageReads == before.pageReads
        && after.rowReads == before.rowReads, "selection rebuilt the note list")
    let regular = checkGlass(false)
    clickPreview()
    until { find("markdown-preview") != nil }
    let preview = (host.views[find("markdown-preview")!] as! SceneTextAreaScroll).textArea
    precondition(
      !preview.isEditable && preview.editSource == annotated && attachment(preview) != nil)
    RunLoop.main.run(until: Date().addingTimeInterval(0.05))
    checkPicture(preview)
    precondition(checkGlass(true) === regular)
    clickPreview()
    until { find("editor-body") != nil }
    precondition(checkGlass(false) === regular)
    print("Native toolbar glass passed")
    // Exercise the destructive acknowledgement with an isolated, real recovery file.
    until { macDraftReady(host) }
    host.deliverFieldText(nodeId: find("editor-body")!, value: "A draft to discard")
    precondition(!macDraftReady(host), "close review while a write is pending")
    until { macDraftReady(host) }
    let journal = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)
      .first!.appendingPathComponent(Bundle.main.bundleIdentifier!)
      .appendingPathComponent("library/drafts/0/draft")
    precondition(FileManager.default.fileExists(atPath: journal.path), "missing checkpoint")
    pauseMacDraft(host, true)
    var acknowledged: Bool?
    discardMacDraft(host) { acknowledged = $0 }
    precondition(acknowledged == nil, "discard blocked the window thread")
    until { acknowledged != nil }
    precondition(acknowledged == true && !FileManager.default.fileExists(atPath: journal.path))
    window.resignKey()
    expectDocumentSave()
    print("Checked workspace edits and draft discard, worker=\(macCoreOffMain)")
  }
}
