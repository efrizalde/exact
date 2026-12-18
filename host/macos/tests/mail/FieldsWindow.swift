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
        if Date() > deadline { fatalError("\(label) received \(text("events") ?? "no events")") }
        RunLoop.main.run(until: Date().addingTimeInterval(0.01))
      }
    }
    // The app appends F for focus, C for change, B for blur, S for submit and j for the list key.
    var events = ""
    func expect(_ suffix: String) {
      events += suffix
      until(events) { text("events") == events }
    }
    func press(_ name: String) {
      guard let id = find(name), host.performAccessiblePress(id) else {
        fatalError("press \(name)")
      }
    }
    func key() {
      host.keyDown(
        with: NSEvent.keyEvent(
          with: .keyDown, location: .zero, modifierFlags: [],
          timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
          context: nil, characters: "j", charactersIgnoringModifiers: "j", isARepeat: false,
          keyCode: 38)!)
    }
    until("mounted fields") { find("code") != nil }
    guard let field = host.views[find("subject")!] as? SceneTextField,
      let area = (host.views[find("note")!] as? SceneTextAreaScroll)?.textArea,
      let secure = host.views[find("code")!] as? SceneSecureTextField
    else { fatalError("missing editors") }
    func material(_ view: NSView, radius: CGFloat = 12) -> NSVisualEffectView? {
      let siblings = view.superview!.subviews
      guard let index = siblings.firstIndex(of: view), index > 0,
        let effect = siblings[index - 1].subviews.first as? NSVisualEffectView
      else { return nil }
      let background = siblings[index - 1]
      precondition(background.frame == view.frame && effect.frame == background.bounds)
      precondition(background.hitTest(view.frame.origin) == nil)
      precondition(effect.layer?.cornerRadius == radius)
      return effect
    }
    let note = area.enclosingScrollView!
    guard let subjectEffect = material(field), let noteEffect = material(note, radius: 0) else {
      fatalError("missing material behind a bare editor")
    }
    func checkUnderline(_ view: NSView, dark: Bool, thickness: Int) {
      window.layoutIfNeeded()
      let w = Int(view.bounds.width * 2)
      let h = Int(view.bounds.height * 2)
      let ctx = CGContext(
        data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4,
        space: CGColorSpace(name: CGColorSpace.sRGB)!,
        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
      ctx.translateBy(x: 0, y: CGFloat(h))
      ctx.scaleBy(x: 2, y: -2)
      view.layer!.render(in: ctx)
      let pixels = ctx.data!.assumingMemoryBound(to: UInt8.self)
      func pixel(_ x: Int, _ y: Int) -> [UInt8] {
        Array(UnsafeBufferPointer(start: pixels + (y * w + x) * 4, count: 4))
      }
      let ink: [UInt8] = dark ? [0, 0, 255, 255] : [255, 0, 0, 255]
      guard pixel(4, h - 1) == ink, pixel(w - 5, h - 1) == ink,
        pixel(4, h - thickness) == ink, pixel(4, h - thickness - 1)[3] == 0, pixel(4, 0)[3] == 0,
        pixel(0, h / 2)[3] == 0, pixel(w - 1, h / 2)[3] == 0
      else {
        fatalError(
          "wrong field underline at \(w)px: top \(pixel(4, 0)), bottom \(pixel(4, h - 1)), side \(pixel(0, h/2))"
        )
      }
    }
    func contentBox(_ phase: Int) {
      window.layoutIfNeeded()
      let inset = phase == 1
      let rect = field.cell!.drawingRect(forBounds: field.bounds)
      guard !field.isBezeled, !field.isBordered, !field.drawsBackground,
        rect.minX == (inset ? 19 : 0), rect.maxX == field.bounds.width - (inset ? 7 : 0),
        abs(rect.midY - field.bounds.midY - (inset ? 2 : 0)) <= 0.5
      else {
        fatalError("subject box \(phase) \(rect) in \(field.bounds), bezel \(field.isBezeled)")
      }
      guard let scroll = area.enclosingScrollView, scroll.borderType == .noBorder,
        !scroll.drawsBackground, let container = area.textContainer,
        container.lineFragmentPadding == 0,
        area.textContainerOrigin == NSPoint(x: inset ? 15 : 0, y: inset ? 3 : 8),
        container.size.width == area.bounds.width - (inset ? 20 : 0)
      else {
        fatalError(
          "message box \(phase) \(area.textContainerOrigin), width \(area.textContainer?.size.width ?? -1) of \(area.bounds.width)"
        )
      }
    }
    contentBox(0)
    let subjectFace = resolveMacFont(size: 13, weight: 400, slant: 1, numeric: 0, family: 3)
    let noteFace = resolveMacFont(size: 14, weight: 400, slant: 0, numeric: 1)
    let passwordFace = resolveMacFont(size: 13, weight: 400, slant: 0, numeric: 0, family: 5)
    func checkHint(_ expected: NSColor) {
      guard field.stringValue.isEmpty, field.font == subjectFace,
        let hint = field.placeholderAttributedString, hint.string == "Subject",
        hint.attribute(.font, at: 0, effectiveRange: nil) as? NSFont == subjectFace,
        hint.attribute(.foregroundColor, at: 0, effectiveRange: nil) as? NSColor == expected
      else { fatalError("wrong subject font or placeholder") }

      func pixels() -> Data {
        let bitmap = field.bitmapImageRepForCachingDisplay(in: field.bounds)!
        field.cacheDisplay(in: field.bounds, to: bitmap)
        return Data(bytes: bitmap.bitmapData!, count: bitmap.bytesPerRow * bitmap.pixelsHigh)
      }
      let placeholder = pixels()
      let ink = field.textColor
      field.placeholderAttributedString = nil
      defer {
        field.textColor = ink
        field.stringValue = ""
        field.placeholderAttributedString = hint
      }
      guard pixels() != placeholder else { fatalError("missing subject placeholder") }
      field.textColor = expected
      field.stringValue = hint.string
      guard pixels() == placeholder else { fatalError("placeholder painted differently from text") }
    }
    let before = window.appearance
    for dark in [false, true, false] {
      window.appearance = NSAppearance(named: dark ? .darkAqua : .aqua)
      host.refreshAllAppearances()
      checkUnderline(secure, dark: dark, thickness: 1)
      checkUnderline(area.enclosingScrollView!, dark: false, thickness: 2)
      checkHint(packedNSColor(dark ? 0x33df_76bf : 0xcc22_2299))
    }
    window.appearance = before
    host.refreshAllAppearances()
    guard let prompt = area.subviews.compactMap({ $0 as? NSTextField }).first,
      prompt.stringValue == "Write a message", prompt.frame.origin == area.textContainerOrigin,
      prompt.frame.width == area.bounds.width
    else { fatalError("message placeholder missed its content box") }
    guard area.font == noteFace, prompt.font == noteFace, secure.font == passwordFace
    else { fatalError("wrong message or password font") }
    guard field.alignment == .right, area.alignment == .center, prompt.alignment == .center,
      secure.alignment == .right
    else { fatalError("wrong alignment on the initial controls or message placeholder") }
    precondition(window.makeFirstResponder(host))
    window.becomeKey()
    window.resignKey()
    RunLoop.main.run(until: Date().addingTimeInterval(0.15))
    guard window.fieldEditor(false, for: nil) == nil, text("events") == "" else {
      fatalError("an inactive window prepared its field editor")
    }
    window.becomeKey()
    RunLoop.main.run(until: Date().addingTimeInterval(0.01))
    precondition(window.fieldEditor(false, for: nil) == nil, "editor prepared during first display")
    // Repeated list keys cross the initial preparation deadline. A
    // run-loop wait between two keys is still part of the interaction.
    for _ in 0..<6 {
      key()
      events += "j"
      RunLoop.main.run(until: Date().addingTimeInterval(0.025))
      precondition(window.fieldEditor(false, for: nil) == nil, "editor prepared during list input")
    }
    until("list keys before editing") { text("events") == events }
    let rows = find("rows")!
    for offset in [40, 80, 120, 80, 40, 0] {
      precondition(scriptAppScroll(host, rows, Double(offset)))
      RunLoop.main.run(until: Date().addingTimeInterval(0.025))
      precondition(window.fieldEditor(false, for: nil) == nil, "editor prepared during scrolling")
    }
    precondition(scriptAppScrollSettle(host, rows))
    until("prepare the shared editor at idle") { window.fieldEditor(false, for: nil) != nil }
    guard let prepared = window.fieldEditor(false, for: nil) as? NSTextView,
      prepared.window == nil, prepared.delegate == nil, prepared.string.isEmpty,
      prepared.selectedRange() == NSRange(location: 0, length: 0),
      window.firstResponder === host, field.currentEditor() == nil, text("events") == events
    else { fatalError("editor preparation started editing") }
    press("start")
    expect("F")
    guard let editor = field.activeEditor, editor === prepared else {
      fatalError("did not reuse the window editor")
    }
    func checkEditor(_ input: NSTextField, _ editing: NSTextView, inset: CGFloat) {
      window.layoutIfNeeded()
      let bounds = input.convert(editing.visibleRect, from: editing)
      guard abs(bounds.minX - inset) <= 0.5, abs(bounds.maxX - (input.bounds.maxX - inset)) <= 0.5
      else { fatalError("editor moved to \(bounds), expected inset \(inset) in \(input.bounds)") }
    }
    func checkCaret(_ editor: NSTextView, _ rgba: UInt32) {
      guard editor.insertionPointColor == packedNSColor(rgba) else {
        fatalError(
          "caret \(String(describing: editor.insertionPointColor)), expected \(packedNSColor(rgba))"
        )
      }
    }
    guard editor.font == subjectFace else {
      fatalError(
        "focused field switched to \(String(describing: editor.font)), expected \(subjectFace)")
    }
    precondition(editor.alignment == .right, "subject editor lost its alignment")
    checkEditor(field, editor, inset: 0)
    checkCaret(editor, 0xed18_18ff)
    guard field.focusRingType == .none, field.cell?.focusRingType == NSFocusRingType.none,
      secure.focusRingType == .default
    else { fatalError("outline must suppress only the authored control's focus ring") }
    // Mirror a change made through the native editor's Substitutions menu.
    precondition(editor.isAutomaticQuoteSubstitutionEnabled)
    editor.isAutomaticQuoteSubstitutionEnabled = false
    editor.insertText("x", replacementRange: NSRange(location: 0, length: 0))
    host.refreshAllAppearances()
    guard !editor.isAutomaticQuoteSubstitutionEnabled else {
      fatalError("a field refresh reset the user's quote setting")
    }
    let original = field.fieldHints
    field.fieldHints = MacFieldHints(
      placeholder: "Subject", coloured: 0, light: 0, dark: 0, secure: 0, multiple: 0,
      correctionOff: 0, spellingOff: 0, substitutionsOff: 2)
    precondition(
      !editor.isAutomaticDashSubstitutionEnabled && !editor.isAutomaticQuoteSubstitutionEnabled)
    field.fieldHints = original
    precondition(
      editor.isAutomaticDashSubstitutionEnabled && !editor.isAutomaticQuoteSubstitutionEnabled)
    guard editor.string == "x", text("saved-subject") == "" else {
      fatalError("refresh replaced or committed the single-line draft: \(editor.string)")
    }
    guard let preview = host.views[find("option")!] as? SceneControlView else {
      fatalError("missing preview")
    }
    guard let finish = host.views[find("finish")!] as? SceneControlView,
      [preview, finish].allSatisfy({ $0.acceptsFirstResponder && !$0.needsPanelToBecomeKey })
    else { fatalError("button click would take the editor's focus") }
    func clickPreview() {
      window.layoutIfNeeded()
      let point = preview.convert(NSPoint(x: preview.bounds.midX, y: preview.bounds.midY), to: nil)
      precondition(preview.acceptsPointerPress(at: point))
      func mouse(_ type: NSEvent.EventType) -> NSEvent {
        NSEvent.mouseEvent(
          with: type, location: point, modifierFlags: [],
          timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
          context: nil, eventNumber: 1, clickCount: 1, pressure: type == .leftMouseDown ? 1 : 0)!
      }
      preview.mouseDown(with: mouse(.leftMouseDown))
      preview.mouseUp(with: mouse(.leftMouseUp))
    }
    let selection = NSRange(location: 0, length: 1)
    editor.setSelectedRange(selection)
    clickPreview()
    until("read single-line draft") { text("preview") != "" }
    guard text("preview") == "x|", field.activeEditor === editor,
      editor.selectedRange() == selection
    else {
      fatalError("preview read \(text("preview") ?? "-") with \(text("events") ?? "-")")
    }
    expect("CP")
    precondition(editor.alignment == .center, "focused subject ignored alignment change")
    clickPreview()
    expect("P")
    editor.insertText("block", replacementRange: editor.selectedRange())
    clickPreview()
    until("commit disabled preview") { preview.isDisabled && text("saved-subject") == "block" }
    expect("C")
    editor.insertText("x", replacementRange: NSRange(location: 0, length: 5))
    press("finish")
    until("return to list") { window.firstResponder === host }
    key()
    expect("CBj")
    precondition(text("saved-subject") == "x" && text("preview") == "x|")
    guard window.makeFirstResponder(area) else { fatalError("focus note") }
    expect("F")
    precondition(field.alignment == .center, "blur lost the new subject alignment")
    guard area.focusRingType == .none,
      area.enclosingScrollView?.focusRingType == NSFocusRingType.none,
      field.focusRingType == .none
    else { fatalError("focus or refresh restored a suppressed ring") }
    let initialAppearance = window.appearance
    window.appearance = NSAppearance(named: .darkAqua)
    host.refreshAllAppearances()
    checkCaret(area, 0xbbff_aaff)
    window.appearance = NSAppearance(named: .aqua)
    host.refreshAllAppearances()
    checkCaret(area, 0x187c_35ff)
    window.appearance = initialAppearance
    host.refreshAllAppearances()
    precondition(area.isAutomaticTextReplacementEnabled)
    area.isAutomaticTextReplacementEnabled = false
    area.insertText("海🌊", replacementRange: NSRange(location: 0, length: 0))
    host.refreshAllAppearances()
    guard !area.isAutomaticTextReplacementEnabled else {
      fatalError("a text area refresh reset the user's replacement setting")
    }
    guard area.string == "海🌊", text("saved-note") == "" else { fatalError("lost multiline draft") }
    let wave = NSRange(location: 1, length: 2)
    area.setSelectedRange(wave)
    let previewKey = NSEvent.keyEvent(
      with: .keyDown, location: .zero, modifierFlags: .command,
      timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
      context: nil, characters: "y", charactersIgnoringModifiers: "y", isARepeat: false,
      keyCode: 16)!
    precondition(window.performKeyEquivalent(with: previewKey))
    expect("CP")
    guard text("preview") == "x|海🌊", window.firstResponder === area, area.selectedRange() == wave
    else {
      fatalError("shortcut lost the multiline draft or selection")
    }
    precondition(area.alignment == .right, "focused message ignored alignment change")
    guard window.makeFirstResponder(secure) else { fatalError("focus secure field") }
    expect("BF")
    precondition(text("saved-note") == "海🌊")
    guard let hidden = secure.currentEditor() as? NSTextView else { fatalError("missing editor") }
    guard let cell = secure.cell as? NSSecureTextFieldCell, cell.echosBullets,
      !secure.isBezeled
    else { fatalError("bare password field lost its secure cell") }
    precondition(hidden.alignment == .right, "password editor lost its alignment")
    checkEditor(secure, hidden, inset: 7)
    checkCaret(hidden, 0xfb71_25ff)
    hidden.insertText("7", replacementRange: NSRange(location: 0, length: 0))
    host.refreshAllAppearances()
    guard secure.stringValue == "7" else { fatalError("lost secure draft") }
    guard window.makeFirstResponder(host) else { fatalError("blur secure field") }
    key()
    expect("CBj")
    guard window.makeFirstResponder(field) else { fatalError("refocus") }
    expect("F")
    guard window.makeFirstResponder(host) else { fatalError("blur unchanged field") }
    expect("B")
    press("start")
    expect("F")
    guard let value = field.activeEditor else { fatalError("refocus subject") }
    precondition(
      value.isAutomaticQuoteSubstitutionEnabled, "shared editor retained the old override")
    value.insertText("order", replacementRange: NSRange(location: 0, length: 1))
    value.setSelectedRange(NSRange(location: 1, length: 2))
    window.resignKey()
    window.becomeKey()
    RunLoop.main.run(until: Date().addingTimeInterval(0.15))
    precondition(field.activeEditor === value && value.string == "order")
    press("start")
    host.refreshAllAppearances()
    precondition(value.selectedRange() == NSRange(location: 1, length: 2))
    value.keyDown(
      with: NSEvent.keyEvent(
        with: .keyDown, location: .zero, modifierFlags: [],
        timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
        context: nil, characters: "\r", charactersIgnoringModifiers: "\r", isARepeat: false,
        keyCode: 36)!)
    until("submit must read the committed value") { text("submitted") == "order" }
    guard window.makeFirstResponder(host) else { fatalError("blur after submit") }
    expect("CSB")
    guard window.makeFirstResponder(area) else { fatalError("refocus note") }
    expect("F")
    let end = NSRange(location: area.string.utf16.count, length: 0)
    area.setMarkedText("あ", selectedRange: NSRange(location: 1, length: 0), replacementRange: end)
    host.refreshAllAppearances()
    precondition(area.hasMarkedText() && !host.commitActiveFieldDraft())
    precondition(text("saved-note") == "海🌊")
    area.insertText("愛", replacementRange: area.markedRange())
    host.refreshAllAppearances()
    precondition(host.commitActiveFieldDraft())
    expect("C")
    precondition(text("saved-note") == "海🌊愛")
    guard window.makeFirstResponder(host) else { fatalError("blur after review") }
    expect("B")
    guard let copies = host.views[find("copies")!] as? NSTokenField,
      window.makeFirstResponder(copies), let copy = copies.currentEditor() as? NSTextView
    else { fatalError("focus recipients") }
    expect("F")
    checkCaret(copy, 0xcc22_88ff)
    let spelling = copy.isContinuousSpellCheckingEnabled
    copy.isContinuousSpellCheckingEnabled = !spelling
    copy.insertText("list@example.test", replacementRange: copy.selectedRange())
    host.refreshAllAppearances()
    guard copy.isContinuousSpellCheckingEnabled != spelling else {
      fatalError("a recipient refresh reset the user's spelling setting")
    }
    precondition(text("saved-copies") == "" && copy.string == "list@example.test")
    precondition(host.commitActiveFieldDraft())
    expect("C")
    precondition(text("saved-copies") == "list@example.test")
    guard window.makeFirstResponder(host) else { fatalError("blur recipients") }
    expect("B")
    key()
    expect("j")
    guard let step = host.views[find("step")!],
      let option = host.views[find("option")!] as? SceneControlView,
      let inner = host.views[find("inner")!] as? SceneControlView,
      let query = host.views[find("query")!] as? SceneTextField,
      let size = host.views[find("size")!]
    else { fatalError("missing Tab controls") }
    guard option.focusRingType == .exterior, inner.focusRingType == .none,
      query.focusRingType == .default
    else { fatalError("outline leaked between controls") }
    syncMacFocusRing(inner, 0)
    precondition(inner.focusRingType == .exterior, "recycled button lost its ring")
    syncMacFocusRing(inner, host.snapshot!.node(inner.nodeId)!.flags)
    precondition(inner.focusRingType == .none)
    guard query.isBezeled, query.bezelStyle == .roundedBezel else {
      fatalError("plain field lost its native rounded bezel")
    }
    func order(_ phase: Int) {
      if phase < 3 {
        contentBox(phase)
        checkUnderline(secure, dark: macViewIsDark(secure), thickness: 1)
        precondition(
          secure.alignment == (phase == 1 ? .center : .right), "stale password alignment")
      }
      host.rebuildKeyViewLoopIfNeeded()
      var expected = [step]
      if phase != 1 { expected.append(option) }
      if phase != 3 { expected.append(inner) }
      if phase != 3 && phase != 9 { expected.append(query) }
      if phase != 5 { expected.append(size) }
      expected.append(field)
      if phase != 6 && phase != 7 { expected.append(area) }
      expected.append(secure)
      for (index, pair) in zip(expected, expected.dropFirst()).enumerated() {
        guard pair.0.nextKeyView === pair.1, pair.1.previousKeyView === pair.0 else {
          fatalError("wrong Tab order at step \(phase), link \(index)")
        }
      }
      guard option.acceptsFirstResponder == (phase != 1),
        inner.acceptsFirstResponder == (phase != 3), query.isEnabled == (phase != 3),
        query.isEditable == (phase != 3 && phase != 9)
      else { fatalError("native controls retained stale availability at step \(phase)") }
    }
    order(0)
    let rebuilds = host.keyLoopRebuildCount
    key()
    expect("j")
    order(0)
    precondition(host.keyLoopRebuildCount == rebuilds, "typing invalidated Tab order")
    for phase in [1, 2, 3, 4, 5, 6, 7, 8, 9, 0] {
      let before = host.keyLoopRebuildCount
      if phase == 1 { precondition(window.makeFirstResponder(secure)) }
      let selected = secure.currentEditor()?.selectedRange
      press("step")
      until("step \(phase)") { text("current") == "Step \(phase)" }
      precondition(host.keyLoopRebuildCount == before, "eager Tab work")
      if phase == 1 {
        precondition(material(field) === subjectEffect && material(note) === noteEffect)
      } else if phase == 2 {
        precondition(subjectEffect.window == nil && noteEffect.window == nil)
      } else if phase == 0 {
        precondition(material(field) != nil && material(note, radius: 0) != nil)
      }
      if phase == 1 {
        guard let editing = secure.currentEditor(), editing.alignment == .center,
          editing.selectedRange == selected, editing.string == "7"
        else { fatalError("alignment lost the secure draft or selection") }
      }
      if phase == 5 {
        window.selectKeyView(preceding: field)
        guard let findEditor = query.currentEditor() as? NSTextView else {
          fatalError("Shift-Tab missed Find")
        }
        guard findEditor === prepared, findEditor.insertionPointColor == .textInsertionPointColor
        else { fatalError("the shared editor retained another field's caret") }
      } else if phase == 6 || phase == 7 {
        window.selectKeyView(following: field)
        guard secure.currentEditor() != nil else { fatalError("Tab missed secure field") }
        if phase == 6 {
          window.selectKeyView(preceding: secure)
          guard field.currentEditor() != nil else { fatalError("Shift-Tab entered the note") }
          precondition(
            window.makeFirstResponder(area), "cannot focus a negative tabindex explicitly")
          window.selectKeyView(following: area)
          guard secure.currentEditor() != nil else { fatalError("Tab stuck in note") }
          precondition(window.makeFirstResponder(area))
          window.selectKeyView(preceding: area)
          guard field.currentEditor() != nil else { fatalError("Shift-Tab stuck in note") }
        }
      } else {
        window.selectKeyView(following: field)
        guard window.firstResponder === area else { fatalError("Tab missed note") }
        if phase == 1 && secure.alignment != .center {
          fatalError("alignment was deferred past the end of editing")
        }
      }
      precondition(window.makeFirstResponder(host))
      precondition(host.keyLoopRebuildCount == before + 1)
      order(phase)
      precondition(host.keyLoopRebuildCount == before + 1)
    }
    if !window.isKeyWindow { window.becomeKey() }
    precondition(window.makeFirstResponder(host))
    func stroke(_ name: String, _ code: UInt16, _ flags: NSEvent.ModifierFlags = []) -> NSEvent {
      NSEvent.keyEvent(
        with: .keyDown, location: .zero, modifierFlags: flags,
        timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
        context: nil, characters: name, charactersIgnoringModifiers: name, isARepeat: false,
        keyCode: code)!
    }
    precondition(host.performKeyEquivalent(with: stroke("k", 40, .command)))
    if macCoreOffMain {
      window.sendEvent(stroke("n", 45))
      window.sendEvent(stroke("o", 31))
      let select = stroke("a", 0, .command)
      precondition(window.performKeyEquivalent(with: select), "Select All escaped the focus change")
    }
    window.sendEvent(stroke("i", 34))
    window.sendEvent(stroke("n", 45))
    until("typing immediately after the shortcut") {
      field.activeEditor?.string.hasSuffix("in") == true
    }
    guard field.activeEditor?.string == "in" else {
      fatalError("Select All missed queued text: \(field.activeEditor?.string ?? "no editor")")
    }
    // An already active editor keeps its caret on focus alone.
    guard field.activeEditor?.selectedRange().length == 0 else { fatalError("missing query caret") }
    press("size")
    until("select the active query without changing its text") {
      field.activeEditor?.selectedRange() == NSRange(location: 0, length: 2)
    }
    precondition(window.makeFirstResponder(host))
    until("committed subject") { text("saved-subject") == "in" }
    // Ordinary key handlers can also request focus without publishing a new scene.
    window.sendEvent(stroke("/", 44))
    window.sendEvent(stroke("n", 45))
    window.sendEvent(stroke("o", 31))
    until("typing after a key handler requested focus") { field.activeEditor?.string == "no" }
    precondition(window.makeFirstResponder(host))
    until("committed new subject") { text("saved-subject") == "no" }
    guard area.string == "海🌊愛" else { fatalError("unexpected note: \(area.string)") }
    window.sendEvent(stroke("m", 46))
    until("select the multiline field including the emoji") {
      window.firstResponder === area && area.selectedRange() == NSRange(location: 0, length: 4)
    }
    precondition(window.makeFirstResponder(host))
    window.sendEvent(stroke("r", 15))
    until("replace the selection and then the emoji in the same turn") {
      field.activeEditor?.string == "a🌴z"
        && field.activeEditor?.selectedRange() == NSRange(location: 1, length: 2)
    }
    precondition(window.makeFirstResponder(host))
    until("committed the replacement") { text("saved-subject") == "a🌴z" }
    // A shortcut without a focus command must return input to the list exactly once.
    precondition(host.performKeyEquivalent(with: stroke("u", 32, .command)))
    window.sendEvent(stroke("a", 0))
    window.sendEvent(stroke("b", 11))
    until("list keys after shortcut") {
      text("current") == "Step 1" && text("events")?.hasSuffix("ab") == true
    }
    if macCoreOffMain {
      // Post without taking the new step. Otherwise a fast acknowledgement
      // can deliver X before the window resigns and leave nothing to cancel.
      until("prior keys settled") { macEditsSettled(host) }
      guard let session = host.session, let snapshot = host.snapshot, let id = find("step"),
        let node = snapshot.node(id)
      else { fatalError("missing step command") }
      let target = ExactSceneTarget(
        revision: snapshot.header.revision, node: id, generation: node.generation)
      precondition(host.shortcutInput.post(session, target, snapshot))
      window.sendEvent(stroke("x", 7))
      window.resignKey()
      window.becomeKey()
      until("shortcut settled") { text("current") == "Step 2" && macEditsSettled(host) }
      // J has already reached the handler when the window resigns again.
      window.sendEvent(stroke("j", 38))
      window.resignKey()
      window.becomeKey()
      until("discard only held keys on window change") { text("events")?.hasSuffix("abj") == true }
    }
    // The destination does not exist when AppKit receives the first key.
    precondition(find("filter") == nil)
    let beforeShortcuts = text("events")!
    precondition(host.performKeyEquivalent(with: stroke("u", 32, .command)))
    window.sendEvent(stroke("j", 38))
    precondition(host.performKeyEquivalent(with: stroke("l", 37, .command)))
    window.sendEvent(stroke("i", 34))
    window.sendEvent(stroke("n", 45))
    until("newly mounted filter") {
      text("filter-value") == "in" && text("events") == beforeShortcuts + "j"
    }
    guard let filter = host.views[find("filter")!] as? SceneTextField,
      let editing = filter.activeEditor
    else { fatalError("missing painted filter") }
    guard let list = host.views[find("matches")!], list.isAccessibilityElement(),
      list.accessibilityRole() == .list,
      let match = host.views[find("match")!] as? SceneControlView,
      match.isDescendant(of: list), match.isAccessibilityElement(),
      match.accessibilityRole() == .button,
      match.accessibilityLabel() == "Inbox", match.isAccessibilitySelected(),
      match.accessibilityValue() as? Bool == true
    else { fatalError("missing filter choices or initial selection") }
    guard let filterEffect = material(filter) else { fatalError("missing filter backdrop") }
    // The cell uses Aqua and the effect uses the corresponding vibrant appearance.
    func checkScheme(_ expected: NSAppearance.Name) {
      for view: NSView in [filter, filterEffect] {
        precondition(view.effectiveAppearance.bestMatch(from: [.aqua, .darkAqua]) == expected)
      }
    }
    checkScheme(.aqua)
    checkEditor(filter, editing, inset: 11)
    checkCaret(editing, 0xcc22_88ff)
    editing.insertText("x", replacementRange: NSRange(location: 2, length: 0))
    until("update padding during typing") { text("filter-value") == "inx" }
    precondition(!match.isAccessibilitySelected() && match.accessibilityValue() as? Bool == false)
    precondition(material(filter) === filterEffect)
    checkScheme(.darkAqua)
    checkEditor(filter, editing, inset: 17)
    checkCaret(editing, 0x5773_dfff)
    guard filter.activeEditor === editing,
      editing.selectedRange() == NSRange(location: 3, length: 0)
    else { fatalError("updating the active box lost the insertion point") }
    editing.insertText("", replacementRange: NSRange(location: 2, length: 1))
    until("restore padding during typing") { text("filter-value") == "in" }
    precondition(match.isAccessibilitySelected() && match.accessibilityValue() as? Bool == true)
    checkEditor(filter, editing, inset: 11)
    checkCaret(editing, 0xcc22_88ff)
    func mark(_ view: NSTextView, _ value: String) {
      let end = NSRange(location: view.string.utf16.count, length: 0)
      let caret = NSRange(location: value.utf16.count, length: 0)
      view.setMarkedText("か", selectedRange: NSRange(location: 1, length: 0), replacementRange: end)
      view.setMarkedText(value, selectedRange: caret, replacementRange: view.markedRange())
      let range = view.markedRange()
      host.refreshAllAppearances()
      guard view.hasMarkedText(), view.markedRange() == range,
        (view.string as NSString).substring(with: range) == value, !host.commitActiveFieldDraft()
      else { fatalError("a refresh disturbed composition") }
    }
    guard let draft = (host.views[find("draft")!] as? SceneTextAreaScroll)?.textArea,
      window.makeFirstResponder(draft)
    else { fatalError("focus draft") }
    let prior = text("events")!
    mark(draft, "海")
    guard text("draft-value") == "", text("events") == prior else {
      fatalError("unconfirmed text reached the app")
    }
    guard window.makeFirstResponder(host) else { fatalError("blur draft") }
    until("blur draft") { text("events")?.last == "B" }
    guard text("events") == prior + "IB", text("draft-value") == "海", draft.string == "海",
      !draft.hasMarkedText()
    else {
      fatalError(
        "blur lost or repeated the edit, UI \(draft.string), app \(text("draft-value") ?? "-")")
    }
    guard window.makeFirstResponder(draft) else { fatalError("refocus draft") }
    mark(draft, "風")
    guard host.performKeyEquivalent(with: stroke("j", 38, .command)) else {
      fatalError("missing review shortcut")
    }
    until("review draft") { text("reviewed") != "" }
    guard text("reviewed") == "海風|in", text("events") == prior + "IBI",
      window.firstResponder === draft, !draft.hasMarkedText()
    else { fatalError("review read stale text \(text("reviewed") ?? "-")") }
    guard window.makeFirstResponder(filter), let input = filter.activeEditor else {
      fatalError("refocus filter")
    }
    mark(input, "語")
    let marked = input.markedRange()
    filter.applyMacAlignment(.right)
    host.refreshAllAppearances()
    guard filter.activeEditor === input, input.markedRange() == marked else {
      fatalError("alignment interrupted composition")
    }
    guard
      !filter.control(
        filter, textView: input, doCommandBy: #selector(NSResponder.insertNewline(_:))),
      input.hasMarkedText(), text("filter-value") == "in"
    else { fatalError("Return submitted marked text") }
    guard host.performKeyEquivalent(with: stroke("j", 38, .command)) else {
      fatalError("missing filter review shortcut")
    }
    until("review filter") { text("reviewed") != "海風|in" }
    guard text("reviewed") == "海風|in語", !input.hasMarkedText(), filter.activeEditor === input
    else { fatalError("review missed the single line edit") }
    // The edit disables the command. Use a second shortcut as a barrier
    // so a late worker press cannot make this check pass accidentally.
    let priorStep = text("current")
    mark(input, "止")
    guard host.performKeyEquivalent(with: stroke("j", 38, .command)),
      host.performKeyEquivalent(with: stroke("u", 32, .command))
    else { fatalError("missing review or step shortcut") }
    until("disable review") { text("filter-value") == "in語止" && text("current") != priorStep }
    guard text("reviewed") == "海風|in語", !input.hasMarkedText()
    else { fatalError("review ran after the edit disabled it") }
    // Two spellings of the same glyph compare equal in Swift. The app
    // must receive exactly what the editor committed and vice versa.
    let combined = "\u{e9}"
    let split = "e\u{301}"
    guard window.makeFirstResponder(host) else { fatalError("leave filter") }
    func resetFields() {
      press("reset")
      until("reset fields") { text("saved-subject")?.utf8.elementsEqual(combined.utf8) == true }
      guard field.stringValue.utf8.elementsEqual(combined.utf8) else {
        fatalError("subject refresh")
      }
      guard area.string.utf8.elementsEqual(combined.utf8) else { fatalError("note refresh") }
      guard secure.stringValue.utf8.elementsEqual(combined.utf8) else {
        fatalError("secure refresh")
      }
      let address = (copies.objectValue as? [String])?.first
      guard address?.utf8.elementsEqual((combined + "@example.test").utf8) == true else {
        fatalError("token refresh")
      }
    }
    resetFields()
    events = text("events")!
    func replace(_ control: NSView, _ replacement: String) {
      guard window.makeFirstResponder(control),
        let editor = window.firstResponder as? NSTextView
      else { fatalError("focus for replacement") }
      expect("F")
      editor.insertText(
        replacement, replacementRange: NSRange(location: 0, length: editor.string.utf16.count))
      guard editor.string.utf8.elementsEqual(replacement.utf8) else {
        fatalError("editor changed spelling")
      }
    }
    replace(field, split)
    guard let subjectEditor = field.activeEditor,
      field.control(
        field, textView: subjectEditor, doCommandBy: #selector(NSResponder.insertNewline(_:)))
    else { fatalError("submit subject") }
    until("submit replacement") { text("submitted") != "order" }
    guard text("submitted")?.utf8.elementsEqual(split.utf8) == true else {
      fatalError("submitted stale bytes \(Array((text("submitted") ?? "").utf8))")
    }
    guard window.makeFirstResponder(host) else { fatalError("leave subject") }
    expect("CSB")
    replace(area, split)
    guard window.makeFirstResponder(host) else { fatalError("leave note") }
    expect("CB")
    guard text("saved-note")?.utf8.elementsEqual(split.utf8) == true else {
      fatalError("lost saved-note spelling")
    }
    replace(secure, split)
    guard window.makeFirstResponder(host) else { fatalError("leave secure field") }
    expect("CB")
    guard text("code")?.utf8.elementsEqual(split.utf8) == true else {
      fatalError("lost code spelling")
    }
    let address = split + "@example.test"
    replace(copies, address)
    guard window.makeFirstResponder(host) else { fatalError("leave copies") }
    expect("CB")
    guard text("saved-copies")?.utf8.elementsEqual(address.utf8) == true else {
      fatalError("lost saved-copies spelling")
    }
    resetFields()
    func recent(_ prefix: String, _ index: Int) -> [String] {
      copies.delegate?.tokenField?(
        copies, completionsForSubstring: prefix, indexOfToken: index,
        indexOfSelectedItem: nil) as? [String] ?? []
    }
    guard window.makeFirstResponder(copies), let tokens = copies.currentEditor() as? NSTextView
    else { fatalError("return to copies") }
    guard recent("é@", 0).first?.utf8.elementsEqual(address.utf8) == true else {
      fatalError("refresh learned an address the user never entered")
    }
    tokens.selectAll(nil)
    tokens.insertText("team-typo@example.test", replacementRange: tokens.selectedRange())
    let draftSuggestions = recent("team", 0)
    tokens.selectAll(nil)
    tokens.deleteBackward(nil)
    guard recent("team", 0).isEmpty && draftSuggestions.isEmpty else {
      fatalError("completion learned an abandoned draft")
    }
    let red = "team-red@example.test"
    let blue = "team-blue@example.test"
    let green = "team-green@example.test"
    tokens.insertText(red + "; " + blue, replacementRange: tokens.selectedRange())
    tokens.insertNewline(nil)
    tokens.setSelectedRange(NSRange(location: 0, length: 0))
    tokens.insertText(green, replacementRange: tokens.selectedRange())
    tokens.insertText(",", replacementRange: tokens.selectedRange())
    guard copies.objectValue as? [String] == [green, red, blue],
      recent("team", 3).isEmpty, recent("TEAM", 0) == [green]
    else { fatalError("suggested a recipient from another position") }
    guard window.makeFirstResponder(host) else { fatalError("leave team") }
    until("team addresses") { text("saved-copies") == [green, red, blue].joined(separator: ", ") }
    guard window.makeFirstResponder(copies), let again = copies.currentEditor() as? NSTextView
    else { fatalError("return for completions") }
    again.selectAll(nil)
    again.deleteBackward(nil)
    let ordered = recent("team", 0)
    guard ordered == [green, blue, red] else {
      fatalError("blur changed the order of recent addresses \(ordered)")
    }
    let last = "team-last@example.test"
    again.insertText(blue, replacementRange: again.selectedRange())
    again.insertNewline(nil)
    again.setSelectedRange(NSRange(location: 0, length: 0))
    again.insertText(last, replacementRange: again.selectedRange())
    guard window.makeFirstResponder(host) else { fatalError("commit last on blur") }
    until("last recipient") { text("saved-copies") == last + ", " + blue }
    guard window.makeFirstResponder(copies), let review = copies.currentEditor() as? NSTextView
    else { fatalError("review recent addresses") }
    review.selectAll(nil)
    review.deleteBackward(nil)
    guard recent("team", 0) == [last, blue, green, red] else {
      fatalError("blur failed to remember only the unfinished recipient")
    }
    guard window.makeFirstResponder(host) else { fatalError("leave copies after review") }
    until("clear copies") { text("saved-copies") == "" }
    let typed = "海@example.test"
    func composeRecipient(updates: [String], expected: String) {
      guard window.makeFirstResponder(copies), let editor = copies.currentEditor() as? NSTextView
      else { fatalError("compose recipient") }
      mark(editor, typed)
      let range = editor.markedRange()
      for value in updates {
        guard host.deliverFieldText(nodeId: find("copies")!, value: value) else {
          fatalError("update recipients during composition")
        }
        until("refresh copies") { text("saved-copies") == value }
        guard editor.markedRange() == range,
          (editor.string as NSString).substring(with: range) == typed
        else { fatalError("refresh interrupted recipient composition") }
      }
      guard window.makeFirstResponder(host) else { fatalError("leave composing recipient") }
      guard copies.objectValue as? [String] == [expected] else {
        fatalError("expected \(expected) after blur, got \(String(describing: copies.objectValue))")
      }
      until("commit composed recipient") {
        text("saved-copies") == expected && text("events")?.last == "B"
      }
    }
    composeRecipient(updates: ["withdrawn@example.test", ""], expected: typed)
    composeRecipient(updates: ["kept@example.test"], expected: "kept@example.test")
    guard !draft.subviews.contains(where: { $0 is NSTextField }) else {
      fatalError("a draft without a placeholder mounted a label")
    }
    let noteSpelling = area.isContinuousSpellCheckingEnabled
    guard let scroll = draft.enclosingScrollView, let parent = scroll.superview,
      draft.isContinuousSpellCheckingEnabled
    else { fatalError("draft lost spelling on blur") }
    scroll.removeFromSuperview()
    parent.addSubview(scroll)
    guard draft.isContinuousSpellCheckingEnabled else {
      fatalError("moving the draft stopped spelling")
    }
    guard let to = host.views[find("draft-to")!] as? NSTokenField,
      window.makeFirstResponder(to), let addressEditor = to.currentEditor() as? NSTextView
    else { fatalError("focus draft recipients") }
    guard let cell = to.cell as? NSTokenFieldCell, !to.isBezeled, !to.isBordered,
      !to.drawsBackground, to.layer?.borderWidth == 1, to.layer?.cornerRadius == 6,
      to.layer?.backgroundColor == packedNSColor(0xeaf2_ffff).cgColor,
      to.textColor == packedNSColor(0x1837_5aff),
      to.font == resolveMacFont(size: 14, weight: 400, slant: 0, numeric: 0, family: 7),
      let hint = to.placeholderAttributedString, hint.string == "To",
      hint.attribute(.font, at: 0, effectiveRange: nil) as? NSFont == to.font,
      hint.attribute(.foregroundColor, at: 0, effectiveRange: nil) as? NSColor
        == packedNSColor(0x365a_b7ff)
    else { fatalError("recipient field ignored its border, colors or placeholder") }
    precondition(cell.drawingRect(forBounds: to.bounds).minX == 10)
    precondition(to.alignment == .right && addressEditor.alignment == .right, "address alignment")
    checkEditor(to, addressEditor, inset: 10)
    addressEditor.insertText(red, replacementRange: addressEditor.selectedRange())
    until("draft address") { text("addresses") == red }
    precondition(addressEditor.alignment == .center, "address editor ignored alignment change")
    checkEditor(to, addressEditor, inset: 14)
    window.layoutIfNeeded()
    func blueEdge() -> CAShapeLayer? {
      to.layer?.sublayers?.compactMap { $0 as? CAShapeLayer }.first {
        $0.fillColor == packedNSColor(0x0088_ffff).cgColor
      }
    }
    guard let outline = (to.layer?.mask as? CAShapeLayer)?.path,
      !outline.contains(CGPoint(x: 2, y: 2)),
      outline.contains(CGPoint(x: to.bounds.width - 2, y: 2)),
      let bottom = blueEdge()
    else { fatalError("missing edited recipient corner or bottom border") }
    host.refreshAllAppearances()
    guard blueEdge() === bottom else { fatalError("unchanged edge was replaced") }
    guard to.currentEditor() === addressEditor, addressEditor.string == red,
      addressEditor.selectedRange() == NSRange(location: red.utf16.count, length: 0)
    else { fatalError("insetting the recipient editor committed its draft or lost the selection") }
    addressEditor.insertNewline(nil)
    precondition(
      addressEditor.attributedString().attribute(.attachment, at: 0, effectiveRange: nil) != nil)
    guard window.makeFirstResponder(host) else { fatalError("leave draft address") }
    press("open-filter")
    until("close draft") { find("draft") == nil }
    precondition(filterEffect.window == nil)
    guard scroll.documentView == nil, (to.objectValue as? [String])?.isEmpty == true,
      to.delegate == nil, to.target == nil
    else { fatalError("detached controls still own draft state") }
    guard !draft.isContinuousSpellCheckingEnabled,
      area.isContinuousSpellCheckingEnabled == noteSpelling
    else { fatalError("text checking survived draft removal or changed another editor") }
    press("open-filter")
    if macCoreOffMain {
      // Take the new frame without running the wake for its focus command.
      let deadline = Date().addingTimeInterval(4)
      while find("draft") == nil {
        guard Date() < deadline else { fatalError("missing reopened draft") }
        host.take()
        Thread.sleep(forTimeInterval: 0.001)
      }
    }
    until("reopened draft settled") { find("draft") != nil && macEditsSettled(host) }
    guard let reopened = host.views[find("filter")!] as? SceneTextField,
      reopened.activeEditor != nil
    else { fatalError("draft settled before the filter received focus") }
    precondition(material(reopened) != nil && filterEffect.window == nil)
    guard let fresh = (host.views[find("draft")!] as? SceneTextAreaScroll)?.textArea,
      fresh !== draft, fresh.isContinuousSpellCheckingEnabled, fresh.string == draft.string
    else { fatalError("reopened draft lost text or spelling") }
    guard fresh.enclosingScrollView === scroll, draft.enclosingScrollView == nil,
      fresh.selectedRange().location == 0, !fresh.editorUndo.canUndo
    else { fatalError("expected the same scroll view around a clean editor") }
    guard host.views[find("draft-to")!] === to, window.makeFirstResponder(to),
      let entered = to.currentEditor() as? NSTextView, entered.string.isEmpty,
      entered.selectedRange() == NSRange(location: 0, length: 0), text("addresses") == ""
    else { fatalError("expected a reused token field with no prior draft") }
    let standard = NSTokenField(frame: to.bounds)
    guard bottom.superlayer == nil, to.layer?.mask == nil, blueEdge() == nil,
      to.isBezeled, to.bezelStyle == standard.bezelStyle,
      to.alignment == .natural, entered.alignment == .natural,
      to.drawsBackground == standard.drawsBackground,
      to.layer?.borderWidth == 0, to.layer?.cornerRadius == 0,
      to.layer?.backgroundColor == nil, to.textColor == .labelColor,
      to.placeholderAttributedString == nil, (to.placeholderString ?? "").isEmpty
    else { fatalError("recipient field kept the previous draft's appearance") }
    // The app replaces the recipients. Before AppKit takes that revision, the
    // user begins an address in the same field.
    if macCoreOffMain {
      // Drain prior focus changes so the next publication belongs to the reset.
      until("settle reopened draft") { macEditsSettled(host) }
      guard let session = host.session, let snapshot = host.snapshot, let id = find("reset"),
        let button = snapshot.node(id)
      else { fatalError("missing reset command") }
      let target = ExactSceneTarget(
        revision: snapshot.header.revision, node: id, generation: button.generation)
      precondition(postAppPress(session, target, snapshot))
      // Take without pumping the main run loop, which would apply the reset.
      let deadline = Date().addingTimeInterval(4)
      let reset: Revision
      while true {
        if let raw = exact_session_take(session) {
          reset = Revision(raw)
          break
        }
        guard Date() < deadline else {
          fatalError("missing recipient reset \(host.sessionError())")
        }
        Thread.sleep(forTimeInterval: 0.001)
      }
      entered.insertText(green, replacementRange: entered.selectedRange())
      try! host.apply(reset)
      precondition(text("addresses") == "older@example.test")
      precondition(entered.string == green, "the older frame rewrote the draft")
      var ack = ExactSceneAcknowledgement(
        session: reset.header.session, revision: reset.header.revision,
        generation: reset.header.generation)
      precondition(acknowledgeAppRevision(host, session, &ack))
    } else {
      entered.insertText(green, replacementRange: entered.selectedRange())
    }
    until("new recipient reached the new draft") { text("addresses") == green }
    guard to.currentEditor() === entered, entered.string == green,
      entered.selectedRange() == NSRange(location: green.utf16.count, length: 0)
    else { fatalError("a previous update turned the unfinished recipient into a token") }
    entered.insertText("x", replacementRange: entered.selectedRange())
    until("continue typing the recipient") { text("addresses") == green + "x" }
    press("reset")
    until("replace settled recipients") { text("addresses") == "older@example.test" }
    guard to.objectValue as? [String] == ["older@example.test"] else {
      fatalError("the app could not replace the settled address")
    }
    guard window.makeFirstResponder(fresh) else { fatalError("edit new draft") }
    fresh.selectAll(nil)
    fresh.deleteBackward(nil)
    until("show new placeholder") { text("draft-value") == "" }
    guard let label = fresh.subviews.compactMap({ $0 as? NSTextField }).first,
      !label.isHidden, label.stringValue == "New message"
    else { fatalError("missing placeholder after reopening the editor") }
    host.checkInterruptedEditor()
    print("Checked field transitions and Tab order, worker=\(macCoreOffMain)")
  }
}

extension SessionView {
  @MainActor func checkInterruptedEditor() {
    guard let window else { fatalError("field has no window") }
    let field = SceneTextField(nodeId: 0, frame: NSRect(x: 0, y: 0, width: 220, height: 24))
    addSubview(field)
    defer {
      window.makeFirstResponder(self)
      field.removeFromSuperview()
    }
    func enter() -> NSTextView {
      guard window.makeFirstResponder(field), let editor = field.activeEditor
      else { fatalError("could not enter the single-line field") }
      return editor
    }
    func interrupt() {
      field.isEnabled = false
      field.isEditable = false
      window.makeFirstResponder(self)
      field.isEnabled = true
      field.isEditable = true
    }
    let value = "Plan 🌊 meeting"
    let range = NSRange(location: 5, length: 2)
    let editor = enter()
    editor.insertText(value, replacementRange: editor.selectedRange())
    precondition(field.lastAuthoredValue == value)
    editor.setSelectedRange(range)
    interrupt()
    field.applyControlledValue(value)
    let resumed = enter()
    precondition(resumed.string == value, "disabling the field dropped its live edit")
    precondition(resumed.selectedRange() == range, "the panel changed the selection")
    resumed.insertText("the", replacementRange: resumed.selectedRange())
    precondition(resumed.string == "Plan the meeting")
    resumed.setSelectedRange(NSRange(location: 4, length: 0))
    interrupt()
    field.applyControlledValue("New")
    let reset = enter()
    precondition(reset.string == "New", "a suspended edit won over the new value")
  }
}
