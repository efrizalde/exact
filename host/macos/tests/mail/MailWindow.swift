extension ExactMacAppDelegate {
  @MainActor func exerciseWindow() {
    let visible = !ProcessInfo.processInfo.arguments.contains("--exact-background")
    precondition((Bundle.main.infoDictionary?["LSBackgroundOnly"] as? Bool ?? false) == !visible)
    precondition(!visible || !NSScreen.screens.isEmpty)
    applicationDidFinishLaunching(Notification(name: NSApplication.didFinishLaunchingNotification))
    guard let window, let host = sessionView else { preconditionFailure("missing window") }
    // Boot must keep the same worker and its outstanding mount request.
    guard let opening = host.callsStorage else { preconditionFailure("missing worker") }
    precondition(startMacCalls(host, planData) && host.callsStorage === opening)
    func find(_ name: String) -> UInt32? { host.testIds.first { $0.value == name }?.key }
    func text(_ name: String) -> String {
      guard let id = find(name) else { return "" }
      return host.snapshot?.text(id) ?? ""
    }
    var materials = MailMaterials()
    func expect(_ name: String, _ value: String) {
      if text(name) != value {
        fatalError("\(name) expected \(value), got \(text(name))")
      }
    }
    func until(_ label: String, _ ready: () -> Bool) {
      let timeout = Date().addingTimeInterval(30)
      while !ready() {
        if Date() > timeout {
          fatalError(
            "timed out waiting for \(label) at \(text("cursor")), \(text("count")), \(text("mode"))"
          )
        }
        _ = RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.01))
      }
    }
    func layout() {
      window.layoutIfNeeded()
      if visible { window.displayIfNeeded() }
    }
    layout()
    until("first rows") {
      text("cursor") == "Thread 0" && text("count") == "200 loaded" && find("thread-0") != nil
    }
    layout()
    let processStart = exact_process_start()
    precondition(processStart > 0)
    func launchMilliseconds() -> Double {
      (CFAbsoluteTimeGetCurrent() + kCFAbsoluteTimeIntervalSince1970 - processStart) * 1000
    }
    let launch = launchMilliseconds()
    if !visible { materials.checkHelp(host, find, open: false, deferred: true) }
    let rows = host.testIds.values.filter { $0.hasPrefix("thread-") }.count
    precondition((1..<200).contains(rows), "expected a virtualized window, got \(rows)")
    let list = find("rows")!
    let scroll = host.views[list] as! SceneScrollView
    let first = host.snapshot!.node(find("thread-0")!)!
    precondition(first.height == 36)
    let required = Int(ceil(scroll.contentSize.height / CGFloat(first.height)))
    let coversViewport = (0..<required).allSatisfy { find("thread-\($0)") != nil }
    if !visible { window.becomeKey() }
    precondition(window.makeFirstResponder(host))

    let observeEdit = ProcessInfo.processInfo.environment["EXACT_MAIL_EDIT_TURN"] == "1"
    var firstPaletteEditTurn: [String: Double] = [:]
    var cursor = 0
    var richTransfer = false
    var samples = [String: [Double]]()
    var counts = [String: [String: Int]]()
    func measure(
      _ label: String, awaitRow: Int? = nil, expecting: (String, String)? = nil,
      _ action: () -> Void
    ) {
      var labels = [label]
      if label == "escape" {
        labels.append("escape_" + text("mode"))
      } else if label == "palette" || label == "palette_focus" {
        labels.append((samples[label] == nil ? "first_" : "warm_") + label)
      }
      let previous = host.snapshot!.header.revision
      let created = host.createdViewCount
      let recycled = host.recycledViewCount
      let loops = host.keyLoopRebuildCount
      let postsBefore = host.scrollReports.postedCount
      let start = DispatchTime.now().uptimeNanoseconds
      action()
      let dispatched = DispatchTime.now().uptimeNanoseconds
      if let row = awaitRow {
        until("\(label) row \(row)") {
          text("cursor") == "Thread \(row)" && text("count") == "200 loaded"
            && selectionVisible(row)
        }
      }
      let isScroll = ["scroll", "flick", "sweep"].contains(label)
      if macCoreOffMain && !isScroll && label != "f13" && !label.hasSuffix("_focus") {
        until(label) {
          // A pending focus or selection change can publish first.
          guard host.snapshot?.header.revision != previous else { return false }
          if let (field, value) = expecting { return text(field) == value }
          switch label {
          case "first_j", "j": return text("cursor") == "Thread 1"
          case "first_k", "k": return text("cursor") == "Thread 0"
          case "repeat_j_30ms", "repeat_j_60hz":
            // The worker acknowledges the clip movement after the cursor label arrives.
            return text("cursor") == "Thread \(cursor + 1)" && selectionVisible(cursor + 1)
          case "escape": return text("mode") == "list"
          case "palette", "search", "compose": return text("mode") == label
          case "palette_insert", "search_insert": return text("filter-value") == "i"
          case "compose_insert": return text("body-value") == "a"
          case "enter": return text("mode") == "conversation"
          default: return true
          }
        }
      }
      layout()
      let elapsed = Double(DispatchTime.now().uptimeNanoseconds - start) / 1_000_000
      if isScroll {
        labels.append(
          label + (host.scrollReports.postedCount == postsBefore ? "_quiet" : "_posted"))
      } else {
        samples[label + "_dispatch", default: []].append(Double(dispatched - start) / 1e6)
      }
      let changed = host.snapshot!.header.revision != previous
      for label in labels {
        samples[label, default: []].append(elapsed)
        counts[label, default: [:]]["published", default: 0] += changed ? 1 : 0
        counts[label]!["created", default: 0] += host.createdViewCount - created
        counts[label]!["recycled", default: 0] += host.recycledViewCount - recycled
        counts[label]!["key_loops", default: 0] += host.keyLoopRebuildCount - loops
        counts[label]!["last_placements", default: 0] += changed ? host.lastApplyPlacementCount : 0
      }
    }
    func selectionVisible(_ index: Int) -> Bool {
      guard let id = find("thread-\(index)"), let row = host.views[id] else { return false }
      let frame = scroll.flippedDoc.convert(row.bounds, from: row)
      let clip = scroll.contentView.documentVisibleRect
      let room = min(72, max(0, (clip.height - frame.height) / 2))
      let top = max(0, frame.minY - room)
      let bottom = min(scroll.flippedDoc.bounds.height, frame.maxY + room)
      return frame.height == 36 && top >= clip.minY && bottom <= clip.maxY
    }
    func key(
      _ label: String, _ value: String, _ code: UInt16, command: Bool = false,
      repeated: Bool = false, awaitRow: Int? = nil, expecting: (String, String)? = nil
    ) {
      let event = NSEvent.keyEvent(
        with: .keyDown, location: .zero, modifierFlags: command ? .command : [],
        timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
        context: nil, characters: value, charactersIgnoringModifiers: value, isARepeat: repeated,
        keyCode: code)!
      measure(label, awaitRow: awaitRow, expecting: expecting) {
        if command {
          precondition(host.performKeyEquivalent(with: event), "shortcut not delivered")
        } else {
          host.keyDown(with: event)
        }
      }
      if let (field, value) = expecting { expect(field, value) }
      // A changed cursor alone cannot prove that recycled views show the new mailbox.
      if label == "tab_rows" || label == "first_tab", let first = awaitRow {
        for index in first..<(first + required) {
          let children = host.snapshot!.children(find("thread-\(index)")!)
          let avatar = host.views[children[1]] as! SceneImageView
          let sender = host.views[children[2]] as! SceneTextView
          precondition(avatar.accessibilityLabel() == sender.accessibilityLabel())
          precondition(avatar.nodeId == find("avatar-\(index)"))
          precondition(avatar.layer?.sublayers?.first?.contents != nil)
          let subject = host.views[children[3]] as! SceneTextView
          precondition(subject.accessibilityLabel()?.hasSuffix(" #\(index)") == true)
        }
      }
    }
    func escape() {
      precondition(window.makeFirstResponder(host))
      key("escape", "\u{1b}", 53)
      expect("mode", "list")
    }
    key("first_j", "j", 38, awaitRow: 1)
    let usable = launchMilliseconds()
    until("40 by 20 natural image and first sender bitmap") {
      guard let id = find("natural"), let natural = host.snapshot?.node(id),
        let avatar = find("avatar-0"), let view = host.views[avatar] as? SceneImageView
      else { return false }
      return natural.width == 40 && natural.height == 20 && view.bounds.width == 24
        && view.layer?.sublayers?.first?.contents != nil && !macImagesPending(host)
    }
    expect("cursor", "Thread 1")
    precondition(selectionVisible(1))
    let ready = launchMilliseconds()
    key("first_k", "k", 40)
    expect("cursor", "Thread 0")
    // Let AppKit finish menu setup and one-time service lookups between cold and steady runs.
    let menuStart = ProcessInfo.processInfo.systemUptime
    RunLoop.main.run(until: Date().addingTimeInterval(0.2))
    let settleTime = (ProcessInfo.processInfo.systemUptime - menuStart) * 1000
    if !visible {
      until("idle field editor") { window.fieldEditor(false, for: nil) != nil }
      materials.checkHelp(host, find, open: false)
    }
    checkMailLabels(host, find, selected: false)
    let checkHeader = mailHeader(host)
    // Switch before any row edits can warm another image size.
    key("first_tab", "\t", 48, awaitRow: 50_000)
    checkHeader()
    key("first_tab", "\t", 48, awaitRow: 0)
    for cycle in 0..<24 {
      key("x", "x", 7, expecting: ("checked", "1 selected"))
      if cycle == 0 { checkMailLabels(host, find, selected: true) }
      key("j", "j", 38)
      expect("cursor", "Thread 1")
      if cycle == 0 { checkHeader() }
      key("x", "x", 7, expecting: ("checked", "2 selected"))
      key("e", "e", 14, expecting: ("done", "2 done"))
      expect("count", "198 loaded")
      expect("cursor", "Thread 3")
      key("z", "z", 6, expecting: ("done", "0 done"))
      expect("count", "200 loaded")
      expect("cursor", "Thread 1")
      key("x", "x", 7, expecting: ("checked", "1 selected"))
      key("k", "k", 40)
      expect("cursor", "Thread 0")
      key("x", "x", 7, expecting: ("checked", "0 selected"))
      key("f13", "\u{f710}", 105)
      expect("cursor", "Thread 0")
      key("tab_rows", "\t", 48, awaitRow: 50_000)
      key("tab_rows", "\t", 48, awaitRow: 0)
      key("enter", "\r", 36)
      expect("mode", "conversation")
      if cycle == 0 { checkHeader() }
      precondition(!text("subject").isEmpty)
      escape()
      for mode in ["palette", "search"] {
        let firstEdit = observeEdit && mode == "palette" && firstPaletteEditTurn.isEmpty
        let startOfEdit = firstEdit ? DispatchTime.now().uptimeNanoseconds : 0
        let startCPU = firstEdit ? clock() : 0
        if mode == "palette" {
          key(mode, "k", 40, command: true)
        } else {
          key(mode, "/", 44)
        }
        expect("mode", mode)
        let field = host.views[find("query")!] as! SceneTextField
        func editingFilter() -> Bool {
          guard let editor = field.currentEditor() else { return false }
          return window.firstResponder === editor
        }
        measure(mode + "_focus") { until(mode + " editor focus", editingFilter) }
        let editor = field.currentEditor() as! NSTextView
        measure(mode + "_insert") {
          editor.insertText("i", replacementRange: NSRange(location: 0, length: 0))
        }
        if firstEdit {
          // Stop the timer at the first idle boundary. Measure synchronous dispatch,
          // focus, insertion and any queued work that runs before AppKit waits.
          let observer = CFRunLoopObserverCreateWithHandler(
            nil, CFRunLoopActivity.beforeWaiting.rawValue, false, CFIndex.max
          ) { _, _ in
            firstPaletteEditTurn = [
              "wall_ms": Double(DispatchTime.now().uptimeNanoseconds - startOfEdit) / 1e6,
              "cpu_ms": Double(clock() - startCPU) * 1e3 / Double(CLOCKS_PER_SEC),
            ]
          }
          CFRunLoopAddObserver(CFRunLoopGetMain(), observer, .commonModes)
          until("first edit run-loop turn") { !firstPaletteEditTurn.isEmpty }
        }
        expect("filter-value", "i")
        if mode == "search" && cycle == 0 {
          precondition(host.performAccessiblePress(find("leave")!))
          until("command-only blur and dark scheme") {
            window.firstResponder === host && window.appearance?.name == .darkAqua
          }
          precondition(host.performAccessiblePress(find("resume")!))
          until("command-only focus and system scheme") {
            editingFilter() && window.appearance == nil
          }
          expect("filter-value", "i")
        }
        if mode == "search" { precondition(text("count") != "200 loaded") }
        if cycle < 2 {
          materials.check(mode, cycle, host, find)
        }
        escape()
        if cycle < 2 {
          materials.dismissed(host, find)
        }
      }
      key("compose", "c", 8)
      expect("mode", "compose")
      if cycle == 0 { checkHeader() }
      let editor = (host.views[find("body")!] as! SceneTextAreaScroll).textArea
      if cycle == 0 {
        guard let to = host.views[find("to")!] as? NSTokenField,
          window.makeFirstResponder(to), let draft = to.currentEditor() as? NSTextView
        else { fatalError("multiple email did not install a token editor") }
        func enter(_ value: String) {
          draft.insertText(value, replacementRange: draft.selectedRange())
        }
        func tokenCount() -> Int {
          var count = 0
          let content = draft.attributedString()
          content.enumerateAttribute(.attachment, in: NSRange(location: 0, length: content.length))
          {
            value, _, _ in if value is NSTextAttachment { count += 1 }
          }
          return count
        }
        enter("editor@example.test")
        until("draft echo") { text("to-value") == "editor@example.test" }
        precondition(tokenCount() == 0, "an input echo committed an unfinished recipient")
        enter(",")
        enter("news@example.test")
        enter(";")
        until("two recipients") { text("to-value") == "editor@example.test, news@example.test" }
        precondition(tokenCount() == 2, "delimiters lost an address token")
        draft.setSelectedRange(NSRange(location: 0, length: 1))
        draft.deleteBackward(nil)
        until("remove one token") { text("to-value") == "news@example.test" }
        precondition(tokenCount() == 1 && window.firstResponder === draft)
        func completions(_ prefix: String) -> [String] {
          to.delegate?.tokenField?(
            to, completionsForSubstring: prefix, indexOfToken: 1,
            indexOfSelectedItem: nil) as? [String] ?? []
        }
        precondition(completions("ED") == ["editor@example.test"], "missing recent address")
        precondition(completions("news").isEmpty, "suggested an existing recipient")
        enter("press@example.test")
        draft.insertNewline(nil)
        until("replacement") { text("to-value") == "press@example.test, news@example.test" }
        precondition(tokenCount() == 2, "Return did not commit the replacement")
        draft.setSelectedRange(NSRange(location: 2, length: 0))
        enter("other@example.test")
        precondition(window.makeFirstResponder(editor))
        until("commit on blur") {
          text("to-value") == "press@example.test, news@example.test, other@example.test"
        }
        guard window.makeFirstResponder(to), let reentered = to.currentEditor() as? NSTextView
        else {
          fatalError("could not refocus recipients")
        }
        precondition(reentered.string == String(repeating: "\u{fffc}", count: 3))
        // Replacing a selected attachment must keep the neighboring addresses and their order.
        reentered.setSelectedRange(NSRange(location: 1, length: 1))
        reentered.insertText("list@example.test", replacementRange: reentered.selectedRange())
        reentered.insertNewline(nil)
        until("edit middle address") {
          text("to-value") == "press@example.test, list@example.test, other@example.test"
        }
        reentered.setSelectedRange(NSRange(location: 3, length: 0))
        reentered.deleteBackward(nil)
        until("backspace a whole address") {
          text("to-value") == "press@example.test, list@example.test"
        }
        guard let cc = host.views[find("cc")!] as? NSTokenField,
          window.makeFirstResponder(cc), let copy = cc.currentEditor() as? NSTextView
        else { fatalError("missing copy field") }
        let suggestions = cc.delegate?.tokenField?(
          cc, completionsForSubstring: "ed", indexOfToken: 0, indexOfSelectedItem: nil)
        precondition(suggestions == nil, "autocomplete off offered another field's history")
        copy.insertText("copy@example.test", replacementRange: copy.selectedRange())
        copy.insertNewline(nil)
        precondition(window.makeFirstResponder(to))
        until("commit change-only copy") { text("cc-value") == "copy@example.test" }
        precondition(completions("copy").isEmpty, "autocomplete off recorded an address")
      }
      precondition(window.makeFirstResponder(editor))
      measure("compose_insert") {
        editor.insertText("a", replacementRange: NSRange(location: 0, length: 0))
      }
      expect("body-value", "a")
      if cycle == 0 {
        let italic = NSEvent.keyEvent(
          with: .keyDown, location: .zero, modifierFlags: .command,
          timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
          context: nil, characters: "i", charactersIgnoringModifiers: "i", isARepeat: false,
          keyCode: 34)!
        let link = NSEvent.keyEvent(
          with: .keyDown, location: .zero, modifierFlags: .command,
          timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
          context: nil, characters: "k", charactersIgnoringModifiers: "k", isARepeat: false,
          keyCode: 40)!
        editor.setMarkedText(
          "あ", selectedRange: NSRange(location: 1, length: 0),
          replacementRange: editor.selectedRange())
        precondition(editor.hasMarkedText() && !editor.performKeyEquivalent(with: italic))
        precondition(!dispatchAppMenuKeyEquivalent(host, link))
        precondition(!editor.performKeyEquivalent(with: link) && editor.hasMarkedText())
        expect("body-value", "a")
        editor.insertText("海🌊", replacementRange: editor.markedRange())
        until("committed composition") { text("body-value") == "a海🌊" }
        let selection = NSRange(location: 1, length: 3)
        editor.setSelectedRange(selection)
        if !visible {
          func sendColor(_ active: Bool) -> Bool {
            guard let id = find("send"), let box = host.views[id] as? SceneBoxView,
              let layer = box.layer, let paint = box.paint
            else { return false }
            let expected: UInt32 = active ? 0x1F6F_EBFF : 0x6768_6AFF
            let actual = macViewIsDark(box) ? paint.background_dark : paint.background_light
            guard actual == expected else { return false }
            // An offscreen window has no display pass to flush the pending AppKit repaint.
            box.displayIfNeeded()
            let layers = [layer] + (layer.sublayers ?? [])
            guard layers.contains(where: { $0.backgroundColor == packedNSColor(expected).cgColor })
            else {
              fatalError(
                "Paint \(String(expected, radix: 16)) missing from \(layers.map { String(describing: $0.backgroundColor) })"
              )
            }
            return true
          }
          until("key Send color") { sendColor(true) }
          window.resignKey()
          until("inactive Send color") { sendColor(false) }
          precondition(window.firstResponder === editor && editor.selectedRange() == selection)
          window.becomeKey()
          until("restored Send color") { sendColor(true) }
          precondition(window.firstResponder === editor && editor.selectedRange() == selection)
          expect("body-value", "a海🌊")
          print("Send followed key changes without losing the selection")
        }
        func checkPaletteKey(_ available: Bool) {
          guard
            let item = NSApp.mainMenu?.items.compactMap(\.submenu).flatMap(\.items)
              .first(where: { $0.title == "Commands" }),
            item.keyEquivalent == (available ? "k" : ""), item.isEnabled
          else { fatalError("palette key availability should be \(available)") }
        }
        checkPaletteKey(false)
        guard host.performKeyEquivalent(with: link), editor.string == "a[海🌊]()",
          editor.selectedRange() == NSRange(location: 7, length: 0)
        else { fatalError("the app took the composer link shortcut: \(editor.string)") }
        until("link syntax") { text("body-value") == "a[海🌊]()" }
        expect("mode", "compose")
        editor.undo(nil)
        until("undo link") { text("body-value") == "a海🌊" }
        editor.setSelectedRange(selection)
        precondition(host.performKeyEquivalent(with: link))
        editor.insertText("https://example.test", replacementRange: editor.selectedRange())
        until("link destination") { text("body-value") == "a[海🌊](https://example.test)" }
        editor.setSelectedRange(NSRange(location: 2, length: 0))
        precondition(host.performKeyEquivalent(with: link))
        until("remove link") { text("body-value") == "a海🌊" }
        editor.setSelectedRange(selection)
        precondition(host.performKeyEquivalent(with: italic), "italic not routed to composer")
        let source = editor.string
        precondition(source == "a*海🌊*", "italic changed the wrong UTF-16 range")
        until("formatted source") { text("body-value") == source }
        func isItalic() -> Bool {
          let font = editor.textStorage!.attribute(.font, at: 2, effectiveRange: nil) as! NSFont
          return NSFontManager.shared.traits(of: font).contains(.italicFontMask)
        }
        until("styled text") { isItalic() }
        let selected = editor.selectedRange()
        precondition(host.performAccessiblePress(find("format")!))
        until("plain text") { editor.formatting == nil && !isItalic() }
        precondition(window.firstResponder === editor)
        checkPaletteKey(true)
        precondition(!editor.readablePasteboardTypes.contains(MacMarkdownPaste.markdown))
        precondition(editor.selectedRange() == selected && editor.string == source)
        precondition(host.performAccessiblePress(find("format")!))
        until("restyled text") { isItalic() }
        checkPaletteKey(false)
        print("Composer took and released the palette shortcut without moving focus")
        precondition(editor.selectedRange() == selected && editor.string == source)
        precondition(window.makeFirstResponder(editor))
        editor.undo(nil)
        until("undo markup") { text("body-value") == "a海🌊" }
        @MainActor func checkHTML(_ fragment: String, _ expected: String?) {
          let result = MacMarkdownPaste.decode(Data(fragment.utf8), type: .html)
          guard result == expected else { fatalError("HTML produced \(result ?? "nil")") }
        }
        checkHTML(
          #"<h2>Inbox</h2><ol start="7"><li><span style="font-weight: 700">Read</span></li><li><s>Done</s></li></ol>"#,
          "## Inbox\n\n7. **Read**\n8. ~~Done~~")
        checkHTML(
          #"<script>ignored</script><p style="display:none">ignored</p><a href="file:///ignored">Name</a><img src="https://example.test/pic" alt="🍊">"#,
          "Name🍊")
        checkHTML(
          #"<a href="https://example.test/a(b)">[Look]</a> <code>a`b</code>"#,
          #"[\[Look\]](https://example.test/a%28b%29) ``a`b``"#)
        checkHTML("<div><img src='https://example.test/pic'></div>", nil)
        checkHTML(String(repeating: "<div>", count: 65) + "deep", nil)
        precondition(MacMarkdownPaste.decode(Data("plain".utf8), type: .rtf) == nil)
        let types = editor.readablePasteboardTypes
        guard let html = types.firstIndex(of: .html), let rtf = types.firstIndex(of: .rtf),
          let plain = types.firstIndex(of: .string), html < plain, rtf < plain
        else { fatalError("formatted clipboard text is lost to the plain alternative") }
        let pasteboard = NSPasteboard.withUniqueName()
        defer { pasteboard.releaseGlobally() }
        if pasteboard.clearContents() > 0 {
          let html = """
            <p>Meet <strong>海🌊</strong> &amp; <em>review</em><br><a href="https://example.test/a">Plan</a></p>
            <table><tr><th>Time</th><th>Place</th></tr><tr><td>9</td><td>Bay</td></tr></table>
            <ul><li>Bring<ul><li>Map</li></ul></li></ul>
            """
          precondition(pasteboard.setString("plain alternative", forType: .string))
          precondition(pasteboard.setString(html, forType: .html))
          editor.setSelectedRange(NSRange(location: 1, length: 3))
          precondition(editor.readSelection(from: pasteboard))
          let expected =
            "aMeet **海🌊** & *review*\n[Plan](https://example.test/a)"
            + "\n\n| Time | Place |\n| --- | --- |\n| 9 | Bay |\n\n- Bring\n  - Map"
          guard editor.string == expected else {
            fatalError("rich paste produced \(editor.string)")
          }
          until("HTML paste") { text("body-value") == expected }
          editor.undo(nil)
          until("undo HTML paste") { text("body-value") == "a海🌊" }
          editor.redo(nil)
          until("redo HTML paste") { text("body-value") == expected }
          editor.undo(nil)
          until("restore draft") { text("body-value") == "a海🌊" }
          let source = "# Friday 🌊\n**Plan** with [link](https://example.test)\n"
          pasteboard.clearContents()
          let rtf = Data(#"{\rtf1\ansi Meet \b here\b0  right \i now\i0 .}"#.utf8)
          precondition(pasteboard.setData(rtf, forType: .rtf))
          precondition(pasteboard.setString("plain alternative", forType: .string))
          editor.selectAll(nil)
          precondition(editor.readSelection(from: pasteboard))
          until("RTF paste") { text("body-value") == "Meet **here** right *now*." }
          editor.selectAll(nil)
          precondition(editor.readSelection(from: pasteboard, type: .string))
          until("paste as plain text") { text("body-value") == "plain alternative" }
          pasteboard.clearContents()
          precondition(pasteboard.setString("<script>ignored</script>", forType: .html))
          precondition(pasteboard.setString("readable fallback", forType: .string))
          editor.selectAll(nil)
          precondition(editor.readSelection(from: pasteboard))
          until("empty rich fragment") { text("body-value") == "readable fallback" }
          editor.selectAll(nil)
          editor.insertText(source, replacementRange: editor.selectedRange())
          until("source before copy") { text("body-value") == source }
          editor.selectAll(nil)
          pasteboard.clearContents()
          precondition(editor.writeSelection(to: pasteboard, types: editor.writablePasteboardTypes))
          precondition(pasteboard.string(forType: .string) == source)
          precondition(pasteboard.string(forType: .html)?.contains("Friday") == true)
          editor.setSelectedRange(NSRange(location: source.utf16.count, length: 0))
          precondition(editor.readSelection(from: pasteboard))
          until("exact Markdown round trip") { text("body-value") == source + source }
          pasteboard.clearContents()
          precondition(pasteboard.setString("<b>stay</b>", forType: .html))
          editor.setMarkedText(
            "かな", selectedRange: NSRange(location: 1, length: 0),
            replacementRange: editor.selectedRange())
          precondition(!editor.readSelection(from: pasteboard, type: .html))
          precondition(editor.hasMarkedText())
          editor.insertText("", replacementRange: editor.markedRange())
          editor.selectAll(nil)
          editor.insertText("a海🌊", replacementRange: editor.selectedRange())
          until("original draft after transfer") { text("body-value") == "a海🌊" }
          richTransfer = true
        }
        func checkInlineJPEG() {
          guard
            let attachment = editor.textStorage?.attribute(
              .attachment, at: 4, effectiveRange: nil) as? NSTextAttachment,
            let cg = attachment.image?.cgImage(forProposedRect: nil, context: nil, hints: nil),
            cg.width == 2, cg.height == 1
          else { fatalError("missing inline JPEG") }
          let pixels = NSBitmapImageRep(cgImage: cg)
          guard let dark = pixels.colorAt(x: 0, y: 0)?.usingColorSpace(.sRGB),
            let light = pixels.colorAt(x: 1, y: 0)?.usingColorSpace(.sRGB),
            dark.redComponent < 0.4, light.redComponent > 0.6
          else { fatalError("inline JPEG lost its dark and light pixels") }
        }
        let tile = NSBitmapImageRep(
          bitmapDataPlanes: nil, pixelsWide: 2, pixelsHigh: 1, bitsPerSample: 8,
          samplesPerPixel: 3, hasAlpha: false, isPlanar: false, colorSpaceName: .deviceRGB,
          bytesPerRow: 0, bitsPerPixel: 0)!
        for (x, gray) in [51, 204].enumerated() {
          var rgb = [gray, gray, gray]
          tile.setPixel(&rgb, atX: x, y: 0)
        }
        let jpeg = tile.representation(using: .jpeg, properties: [:])!
        let image = "![](data:image/jpeg;base64," + jpeg.base64EncodedString() + ")"
        editor.setSelectedRange(NSRange(location: 4, length: 0))
        editor.insertText(image, replacementRange: editor.selectedRange())
        precondition(editor.string == "a海🌊\u{fffc}", "inline JPEG")
        until("image source") { text("body-value") == "a海🌊" + image }
        checkInlineJPEG()
        editor.setSelectedRange(NSRange(location: 4, length: 1))
        precondition(host.performAccessiblePress(find("format")!))
        until("plain source") { editor.formatting == nil && editor.string == "a海🌊" + image }
        precondition(editor.selectedRange().length == image.utf16.count)
        precondition(host.performAccessiblePress(find("format")!))
        until("inline again") { editor.string == "a海🌊\u{fffc}" }
        precondition(editor.selectedRange() == NSRange(location: 4, length: 1))
        precondition(editor.editSource == text("body-value"))
        checkInlineJPEG()
      }
      escape()
    }
    key("tab_rows", "\t", 48, awaitRow: 50_000)
    key("end_rows", "\u{f72b}", 119, awaitRow: 99_999)
    checkHeader()
    key("home_rows", "\u{f729}", 115, awaitRow: 50_000)
    key("tab_rows", "\t", 48, awaitRow: 0)

    var missed = 0
    func paced(_ count: Int, hz: Double, keys: Bool = false, _ action: (Int) -> Void) -> Double {
      let clock = ProcessInfo.processInfo
      let start = clock.systemUptime
      var due = start
      for i in 0..<count {
        // Keep key deadlines fixed. A delayed scroll tick cannot replay
        // missed frames in one turn before AppKit can apply a refill.
        if !keys && clock.systemUptime - due >= 1 / hz { due = clock.systemUptime }
        autoreleasepool { action(i) }
        due += 1 / hz
        let wait = due - clock.systemUptime
        if wait > 0 { RunLoop.main.run(until: Date().addingTimeInterval(wait)) }
      }
      return clock.systemUptime - start
    }
    func moveList(to point: Double) {
      precondition(scriptAppScroll(host, list, point))
    }
    func covered() -> Bool {
      let clip = scroll.contentView.bounds
      let mounted = Set(host.testIds.values)
      let lo = max(0, Int(floor(clip.minY / 36)))
      let hi = min(200, Int(ceil(clip.maxY / 36)))
      return lo < hi && (lo..<hi).allSatisfy { mounted.contains("thread-\($0)") }
    }
    func settle() {
      precondition(scriptAppScrollSettle(host, list))
      if macCoreOffMain {
        until("scroll settlement") { covered() }
      }
    }
    var late = 0
    var maxLag = 0.0
    func repeatKeys(_ count: Int, period: Double, label: String) -> Double {
      let start = ProcessInfo.processInfo.systemUptime
      // Include worker refills that arrive between keys.
      let before = (created: host.createdViewCount, recycled: host.recycledViewCount)
      let seconds = paced(count, hz: 1 / period, keys: true) { i in
        let lateness = ProcessInfo.processInfo.systemUptime - start - Double(i) * period
        maxLag = max(maxLag, lateness)
        if lateness > period { late += 1 }
        key(label, "j", 38, repeated: true)
        cursor += 1
        if text("cursor") != "Thread \(cursor)" { missed += 1 }
        precondition(selectionVisible(cursor), "selection \(cursor) outside the viewport")
      }
      counts[label]!["created"] = host.createdViewCount - before.created
      counts[label]!["recycled"] = host.recycledViewCount - before.recycled
      return seconds
    }
    func cpuPercent(_ start: clock_t, _ duration: Double) -> Double {
      100 * Double(clock() - start) / (Double(CLOCKS_PER_SEC) * duration)
    }
    let postedBeforeKeys = host.scrollReports.postedCount
    let quietBeforeKeys = host.scrollReports.quietHitCount
    let normalStart = clock()
    let normalSeconds = repeatKeys(40, period: 0.03, label: "repeat_j_30ms")
    let normalCPU = cpuPercent(normalStart, normalSeconds)
    let repeatStart = clock()
    let repeatSeconds = repeatKeys(120, period: 1 / 60, label: "repeat_j_60hz")
    let repeatCPU = cpuPercent(repeatStart, repeatSeconds)
    let followPosted = host.scrollReports.postedCount - postedBeforeKeys
    let followQuiet = host.scrollReports.quietHitCount - quietBeforeKeys
    moveList(to: 0)
    settle()
    let posted = host.scrollReports.postedCount
    let quiet = host.scrollReports.quietHitCount
    let scrollStart = clock()
    let scrollSeconds = paced(240, hz: 120) { i in
      measure("scroll") { moveList(to: Double((i + 1) * 12)) }
    }
    let scrollCPU = cpuPercent(scrollStart, scrollSeconds)
    settle()
    let axis = scroll.mainAxis()
    if abs(axis.offset - 2880) > 1 || find("thread-80") == nil || find("thread-0") != nil {
      fatalError("scroll offset \(axis.offset), maximum \(axis.maximum)")
    }
    let scrollQuiet = host.scrollReports.quietHitCount - quiet
    let scrollPosted = host.scrollReports.postedCount - posted
    moveList(to: 0)
    settle()
    // Full-height, paced travel in both directions. Count coverage before
    // the next input so enqueue time alone cannot pass for presentation.
    var gaps = 0
    var lateTicks = 0
    var lastTick = ProcessInfo.processInfo.systemUptime
    let sweepCPUStart = clock()
    let sweepSeconds = paced(400, hz: 60) { i in
      let now = ProcessInfo.processInfo.systemUptime
      if now - lastTick > 1.5 / 60 { lateTicks += 1 }
      lastTick = now
      if !covered() { gaps += 1 }
      let step = (i + 1) % 200
      let offset = Double(min(step, 200 - step)) * axis.maximum / 100
      measure("sweep") { moveList(to: offset) }
    }
    settle()
    let sweepCPU = cpuPercent(sweepCPUStart, sweepSeconds)
    precondition(abs(scroll.mainAxis().offset) <= 1 && covered())
    let steps = Int(ceil(axis.maximum / 54))
    precondition(steps > 40 && steps < 200)
    for i in 1...steps {
      measure("flick") { moveList(to: min(axis.maximum, Double(i * 54))) }
      if i % 8 == 0 { RunLoop.main.run(until: Date().addingTimeInterval(0.005)) }
    }
    settle()
    precondition(find("thread-199") != nil, "flick failed to reach last row")
    // A burst on one displayed revision must retain the order of all
    // delivered keys. Reading after every event would hide dropped input.
    for (direction, row) in [("k", 144), ("j", 160)] {
      let code: UInt16 = direction == "k" ? 40 : 38
      for _ in 0..<16 {
        let event = NSEvent.keyEvent(
          with: .keyDown, location: .zero, modifierFlags: [],
          timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
          context: nil, characters: direction, charactersIgnoringModifiers: direction,
          isARepeat: true, keyCode: code)!
        host.keyDown(with: event)
      }
      until("burst " + direction) {
        text("cursor") == "Thread \(row)" && selectionVisible(row)
      }
    }
    func showHelp() -> NSPanel {
      precondition(host.performAccessiblePress(find("help")!))
      until("acknowledged showModal") { appOpenDialogsCount(host) == 1 }
      let panel = host.views[find("shortcuts")!]!.window as! NSPanel
      precondition(panel.title == "Keyboard Shortcuts" && panel.canBecomeKey)
      materials.checkHelp(host, find, open: true)
      if visible { until("attached help panel") { panel.sheetParent === window } }
      return panel
    }
    let help = showHelp()
    func helpKey(_ character: String, code: UInt16) -> Bool {
      host.dispatchMacKeyEvent(
        NSEvent.keyEvent(
          with: .keyDown, location: .zero, modifierFlags: [],
          timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: help.windowNumber,
          context: nil, characters: character, charactersIgnoringModifiers: character,
          isARepeat: false, keyCode: code)!)
    }
    guard !helpKey("j", code: 38) else { fatalError("key leaked into the covered inbox") }
    guard helpKey("\u{1B}", code: 53) else { fatalError("dialog missed Escape") }
    until("preventDefault") { text("hint") == "Press Escape to dismiss" }
    precondition(appOpenDialogsCount(host) == 1 && macInputWindow(host) === help)
    materials.checkHelp(host, find, open: true)
    help.cancelOperation(nil)
    until("close without a cancel edit") {
      appOpenDialogsCount(host) == 0 && text("help-closes") == "Closed 1"
    }
    let reopened = showHelp()
    help.cancelOperation(nil)
    if macCoreOffMain {
      let node = find("shortcuts")!
      let dialogs = host.dialogHostStorage as! MacDialogHost
      dialogs.resolveClose(
        node, request: 2, generation: host.snapshot!.node(node)!.generation, allowed: true)
    }
    precondition(macInputWindow(host) === reopened && reopened !== help)
    precondition(host.performAccessiblePress(find("done-help")!))
    until("acknowledged close") {
      appOpenDialogsCount(host) == 0 && text("help-closes") == "Closed 2"
    }
    materials.checkHelp(host, find, open: false)
    print("Checked dialog commands, cancel veto, dismissal and reopen on the mail window")
    // A layout may produce different characters at the same physical key position.
    // Check this after the cold shortcut measurement to avoid initializing keyboard services.
    let chords: [(String, String, NSEvent.ModifierFlags, String)] = [
      ("k", "k", .command, "Meta+K"),
      ("ä", "ä", .command, "Meta+ä"),
      ("+", "+", [.command, .shift], "Meta+Shift+Plus"),
      ("", "e", [.command, .option], "Meta+Option+E"),
    ]
    for (characters, logicalKey, flags, chord) in chords {
      let event = NSEvent.keyEvent(
        with: .keyDown, location: .zero, modifierFlags: flags,
        timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
        context: nil, characters: characters, charactersIgnoringModifiers: logicalKey,
        isARepeat: false, keyCode: 40)!
      precondition(
        MacKeyChord.from(event) == MacKeyChord.parse(chord),
        "shortcut retranslated the event using the physical key code")
    }
    var timings = [String: [String: Any]]()
    for (label, values) in samples {
      let sorted = values.sorted()
      func percentile(_ p: Double) -> Double {
        sorted[Int(ceil(p * Double(sorted.count))) - 1]
      }
      timings[label] = [
        "n": sorted.count, "p50_ms": percentile(0.5), "p95_ms": percentile(0.95),
        "max_ms": sorted.last!, "over_8_33ms": sorted.filter { $0 > 1000 / 120 }.count,
        "over_16ms": sorted.filter { $0 > 16 }.count,
        "over_100ms": sorted.filter { $0 > 100 }.count, "work": counts[label] ?? [:],
      ]
    }
    var report: [String: Any] = [
      "rich_transfer": richTransfer,
      "worker": macCoreOffMain, "sweep_late": lateTicks, "sweep_gaps": gaps,
      "sweep_cpu_pct": sweepCPU,
      "startup_settle_ms": settleTime, "visible": visible, "launch_rows_ms": launch,
      "launch_first_key_ms": usable, "launch_ready_ms": ready, "initial_mounted": rows,
      "repeat_30ms_cpu_pct": normalCPU, "repeat_60hz_cpu_pct": repeatCPU,
      "scroll_cpu_pct": scrollCPU,
      "follow_posted": followPosted, "follow_quiet": followQuiet,
      "viewport_rows": required, "covers_viewport": coversViewport,
      "repeat_30ms_seconds": normalSeconds, "late_keys": late, "max_key_lag_ms": maxLag * 1000,
      "missed_moves": missed, "repeat_seconds": repeatSeconds, "scroll_seconds": scrollSeconds,
      "scroll_quiet": scrollQuiet,
      "scroll_posted": scrollPosted,
      "actions": timings,
      "tab_rows_ms": samples["tab_rows"]!,
    ]
    if observeEdit { report["first_palette_edit_turn"] = firstPaletteEditTurn }
    report["tracking_areas"] = ownedTrackingAreas(host)
    report["key_loop_rebuilds"] = host.keyLoopRebuildCount
    var usage = rusage()
    precondition(getrusage(RUSAGE_SELF, &usage) == 0)
    report["peak_rss_bytes"] = usage.ru_maxrss
    if visible {
      let cpu = clock()
      let start = ProcessInfo.processInfo.systemUptime
      RunLoop.main.run(until: Date().addingTimeInterval(5))
      report["idle_cpu_pct"] = cpuPercent(cpu, ProcessInfo.processInfo.systemUptime - start)
    }
    checkClampedFrames()
    checkTruncatedSubjects(in: scroll.flippedDoc)

    if !visible {
      window.resignKey()
      func point(_ name: String) {
        guard let id = find(name), let view = host.views[id] else { fatalError("missing \(name)") }
        let center = NSPoint(x: view.bounds.midX, y: view.bounds.midY)
        host.updatePointerTarget(windowPoint: view.convert(center, to: nil))
      }
      // The key bursts followed the selection away from the last row.
      moveList(to: axis.maximum)
      settle()
      until("last row ready for hover") { selectionVisible(199) }
      point("thread-199")
      until("archive action on row 199") { find("archive-199") != nil }
      layout()
      point("archive-199")
      precondition(host.hoveredNode == find("thread-199"), "button lost its parent hover")
      precondition(host.currentCursor == .pointingHand)
      point("thread-198")
      until("move to previous row") { find("archive-198") != nil && find("archive-199") == nil }
      checkAvatarReuse(host) {
        moveList(to: 0)
        precondition(host.hoveredNode == nil)
        settle()
        until("retire hovered row") { find("thread-198") == nil }
      }
      moveList(to: axis.maximum)
      settle()
      until("return to previously hovered row") { find("thread-198") != nil }
      precondition(find("archive-198") == nil, "recycled row kept a hover action")
      moveList(to: axis.maximum - 1)
      if macCoreOffMain && host.rowRecycleAllowed {
        let doc = scroll.flippedDoc
        let rows = doc.subviews.sorted { $0.frame.minY < $1.frame.minY }
        guard let last = rows.last as? SceneBoxView, last.listensHover, last.listensContextMenu,
          last.subviews.contains(where: isMacImageView)
        else { fatalError("missing illustrated hover row") }
        guard deferAppScrollOrder(doc, rows) else {
          fatalError("illustrated mail rows forced a live sort")
        }
      }
      point("thread-199")
      precondition(host.hoveredNode == nil, "moving rows should wait for scroll settlement")
      settle()
      point("thread-199")
      until("second entry") { find("archive-199") != nil }
      host.updatePointerTarget(windowPoint: NSPoint(x: -1, y: -1))
      until("pointer exit") { find("archive-199") == nil }
      point("thread-199")
      until("archive after pointer exit") { find("archive-199") != nil }
      layout()
      let button = host.views[find("archive-199")!]!
      let center = NSPoint(x: button.bounds.midX, y: button.bounds.midY)
      let location = button.convert(center, to: nil)
      host.updatePointerTarget(windowPoint: location)
      let target = host.hitTest(host.superview!.convert(location, from: nil))
      precondition(target === button)
      for kind in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
        let event = NSEvent.mouseEvent(
          with: kind, location: location, modifierFlags: [],
          timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
          context: nil, eventNumber: 1, clickCount: 1, pressure: 1)!
        if kind == .leftMouseDown {
          button.mouseDown(with: event)
        } else {
          button.mouseUp(with: event)
        }
      }
      until("archive clicked row") { text("done") == "1 done" && find("thread-199") == nil }
      window.becomeKey()
      key("undo_click", "z", 6)
      until("restore clicked row") { text("done") == "0 done" && find("thread-199") != nil }
      print("Checked row hover, nested click, undo and leave across recycling")

      window.resignKey()
      host.updatePointerTarget(windowPoint: NSPoint(x: -1, y: -1))
      func showMenu(_ row: Int) {
        let id = find("thread-\(row)")!
        guard host.triggerContextMenu(for: id, at: .zero) else { fatalError("missing menu \(row)") }
        until("menu for \(row)") { !host.lastContextMenuItems.isEmpty }
        let items = host.lastContextMenuItems
        guard items.map(\.title) == ["Archive \(row)", "Select thread"],
          items[0].enabled == (row != 198), items[1].checked == (row == 198)
        else { fatalError("row \(row) received \(items)") }
      }
      let menus = host.menuHostStorage as! MacMenuHost
      showMenu(198)
      let earlier = menus.activeContextMenu!
      precondition(!earlier.items[0].isEnabled && earlier.items[1].state == .on)
      precondition(host.triggerContextMenu(for: find("avatar-198")!, at: .zero))
      showMenu(199)
      showMenu(199)
      let current = menus.activeContextMenu!
      precondition(current.items[0].isEnabled && current.items[1].state == .off)
      earlier.performActionForItem(at: 1)
      current.performActionForItem(at: 0)
      until("archive from the menu") { find("thread-199") == nil && text("done") == "1 done" }
      expect("checked", "0 selected")
      key("undo_menu", "z", 6)
      until("restore menu row") { text("done") == "0 done" && find("thread-199") != nil }
      print("Checked context menu titles, checkmarks, disabled items and archive target")
      key("select_mode", "s", 1)
      until("selection controls") { find("folder") != nil && find("check-199") != nil }
      expect("batch-info", "later unread 10")
      func rightClick(_ name: String) {
        guard let view = host.views[find(name)!] else { fatalError("missing view \(name)") }
        let point = view.convert(NSPoint(x: view.bounds.midX, y: view.bounds.midY), to: nil)
        let event = NSEvent.mouseEvent(
          with: .rightMouseDown, location: point, modifierFlags: [], timestamp: 0,
          windowNumber: window.windowNumber, context: nil, eventNumber: 2, clickCount: 1,
          pressure: 1)!
        host.rightMouseDown(with: event)
      }
      let plain = host.views[find("batch-menu")!]!
      let plainCenter = NSPoint(x: plain.bounds.midX, y: plain.bounds.midY)
      precondition(plain.hitTest(plain.convert(plainCenter, to: plain.superview)) == nil)
      rightClick("batch-info")
      guard menus.activeContextMenu !== current else { fatalError("missed plain menu target") }
      until("right click on plain menu target") {
        host.lastContextMenuItems.first?.title == "Archive 197"
      }
      rightClick("secondary")
      until("parent context handler") { text("aim-result") == "More 196" }
      precondition(menus.activeContextMenu == nil && host.lastContextMenuItems.isEmpty)
      print("Checked right click on a plain row and a nested button")
      func checkbox(_ index: Int) -> SceneCheckboxView {
        let name = "check-\(index)"
        guard let id = find(name), let box = host.views[id] as? SceneCheckboxView,
          box.nodeId == id, box.button.accessibilityIdentifier() == name
        else { fatalError("missing or stale checkbox \(index)") }
        return box
      }
      let probe = SceneCheckboxView(nodeId: 0, frame: .zero)
      for mixed in [true, false] {
        probe.updateState(false, mixed: mixed)
        precondition(probe.button.state == (mixed ? .mixed : .off))
        probe.button.performClick(nil)
        precondition(probe.button.state == .on)
      }
      var opened: [String] = []
      host.externalLinks.open = { url in
        opened.append(url.absoluteString)
        return true
      }
      func link(_ name: String) -> SceneControlView {
        guard let id = find(name), let view = host.views[id] as? SceneControlView,
          view.nodeId == id, view.accessibilityRole() == .link,
          view.accessibilityIdentifier() == name
        else { fatalError("missing or stale link \(name)") }
        return view
      }
      func mouse(_ view: NSView, _ type: NSEvent.EventType) -> NSEvent {
        let point = view.convert(NSPoint(x: view.bounds.midX, y: view.bounds.midY), to: nil)
        if type == .leftMouseDown {
          guard host.hitTest(host.superview!.convert(point, from: nil)) === view else {
            fatalError("missed link at \(point)")
          }
        }
        return NSEvent.mouseEvent(
          with: type, location: point, modifierFlags: [], timestamp: 0,
          windowNumber: window.windowNumber, context: nil, eventNumber: 3, clickCount: 1,
          pressure: 1)!
      }
      layout()
      let contact = link("contact")
      precondition(contact.accessibilityURL()?.absoluteString == "mailto:team@example.test")
      precondition(contact.accessibilityPerformPress())
      precondition(opened == ["mailto:team@example.test"])
      moveList(to: scroll.mainAxis().maximum)
      settle()
      layout()
      let lastLink = link("open-199")
      precondition(lastLink.accessibilityURL()?.absoluteString == "https://example.test/thread/199")
      lastLink.mouseDown(with: mouse(lastLink, .leftMouseDown))
      lastLink.mouseUp(with: mouse(lastLink, .leftMouseUp))
      precondition(opened.last == "https://example.test/thread/199")
      let last = checkbox(199)
      precondition(last.button.state == .off)
      last.button.performClick(nil)
      precondition(last.button.state == .on, "first click should check the row")
      until("select last thread") { text("checked") == "1 selected" }
      precondition(last.button.state == .on && checkbox(198).button.state == .off)
      showMenu(199)
      let beforeScroll = menus.activeContextMenu!
      moveList(to: 0)
      settle()
      until("top checkboxes") { find("check-0") != nil && find("check-199") == nil }
      beforeScroll.performActionForItem(at: 0)
      let top = checkbox(0)
      precondition(top.button.state == .off)
      top.button.performClick(nil)
      until("select first thread") { text("checked") == "2 selected" }
      expect("done", "0 done")
      top.button.performClick(nil)
      until("deselect first thread") { text("checked") == "1 selected" }
      precondition(top.button.state == .off)
      layout()
      let previousLinks = host.views.values.compactMap { $0 as? SceneLinkTextView }
      let down = link("open-1")
      down.mouseDown(with: mouse(down, .leftMouseDown))
      let previousBoxes = host.views.values.compactMap { $0 as? SceneCheckboxView }
      key("switch_selection", "\t", 48, awaitRow: 50_000)
      until("new selection") { find("check-50000") != nil }
      let newLink = link("open-50001")
      if host.rowRecycleAllowed {
        precondition(previousLinks.contains { $0 === newLink }, "expected link reuse")
      }
      precondition(
        newLink.accessibilityURL()?.absoluteString == "https://example.test/thread/50001")
      down.mouseUp(with: mouse(down, .leftMouseUp))
      precondition(opened.count == 2, "mouse release opened a recycled link")
      let enter = NSEvent.keyEvent(
        with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0,
        windowNumber: window.windowNumber, context: nil, characters: "\r",
        charactersIgnoringModifiers: "\r", isARepeat: false, keyCode: 36)!
      newLink.keyDown(with: enter)
      precondition(opened.count == 3 && opened.last == "https://example.test/thread/50001")
      print("Checked external mail and thread links by accessibility, click and Return after reuse")
      let replacement = checkbox(50_001)
      if host.rowRecycleAllowed {
        precondition(previousBoxes.contains { $0 === replacement }, "expected checkbox reuse")
      }
      precondition(replacement.button.state == .off)
      expect("checked", "0 selected")
      replacement.button.performClick(nil)
      until("select a recycled row") { text("checked") == "1 selected" }
      key("archive_selected", "e", 14)
      until("archive only the recycled thread") {
        find("thread-50000") != nil && find("thread-50001") == nil && text("done") == "1 done"
      }
      let folder = (host.views[find("folder")!] as! SceneSelectView).popup
      precondition(folder.itemTitles == ["Read later", "Reference"], "unexpected folder titles")
      folder.selectItem(at: 1)
      precondition(folder.sendAction(folder.action, to: folder.target))
      until("menu option value") { text("batch-info") == "saved unread 10" }
      let include = (host.views[find("include")!] as! SceneSwitchView).toggle
      include.state = .on
      precondition(include.sendAction(include.action, to: include.target))
      until("switch value") { text("batch-info") == "saved all 10" }
      let slider = (host.views[find("batch")!] as! SceneRangeView).slider
      slider.doubleValue = 24.95.nextUp
      precondition(slider.sendAction(slider.action, to: slider.target))
      until("slider step") { text("batch-info") == "saved all 25" }
      precondition(
        slider.doubleValue == 25 && folder.indexOfSelectedItem == 1 && include.state == .on)
      key("leave_selection", "s", 1)
      until("remove controls") { find("folder") == nil && find("check-50000") == nil }
      precondition(contact.accessibilityURL() == nil && newLink.accessibilityURL() == nil)
      key("return_inbox", "\t", 48, awaitRow: 0)
      until("original inbox") { find("thread-0") != nil && text("checked") == "0 selected" }
      report["archive_first_ms"] = checkMailArchive(host, find) { value, code, expected in
        key("archive_step", value, code, expecting: expected)
      }
      key("tab_rows", "\t", 48, awaitRow: 50_000)
      key("tab_rows", "\t", 48, awaitRow: 0)
      moveList(to: scroll.mainAxis().maximum)
      settle()
      window.becomeKey()
    }

    // Exercise cache invalidation after collecting timing and memory samples.
    let sample = SceneTextView(frame: NSRect(x: 0, y: 0, width: 72.1, height: 24))
    sample.setFrameOrigin(scroll.contentView.documentVisibleRect.origin)
    scroll.flippedDoc.addSubview(sample)
    defer { sample.removeFromSuperview() }
    func bitmap(_ spacing: Float = 0, text: String = "Sample") -> CGImage {
      sample.configure(
        text: text, font: .systemFont(ofSize: 13), lightInk: 0xff00_00ff,
        darkInk: 0x0000_ffff, hasInk: true, alignment: .left, decoration: 0,
        spacing: spacing, lineHeight: nil, clamp: 1, ellipsis: false, whitespace: 0)
      sample.updateLayer()
      return sample.layer!.contents! as! CGImage
    }
    sample.appearance = NSAppearance(named: .aqua)
    let light = bitmap()
    precondition(bitmap() === light)
    sample.appearance = NSAppearance(named: .darkAqua)
    let dark = bitmap()
    precondition(!CFEqual(light.dataProvider!.data!, dark.dataProvider!.data!), "stale ink")
    sample.setFrameSize(NSSize(width: 72.2, height: 24))
    let wider = bitmap()
    precondition(wider !== dark, "fractional size change reused the old layout")
    precondition(bitmap(2) !== wider, "stale letter spacing")
    sample.resetForRecycle()
    precondition(sample.layer!.contents == nil && sample.accessibilityLabel() == "")
    sample.appearance = NSAppearance(named: .aqua)
    sample.setFrameSize(NSSize(width: 72.1, height: 24))
    let restored = bitmap()
    precondition(sample.accessibilityLabel() == "Sample")
    if macCoreOffMain {
      precondition(restored === light)
      // Keep the backing scale and text fixed while the window changes profile.
      let original = window.colorSpace
      func checkProfile(_ profile: NSColorSpace) {
        window.colorSpace = profile
        let image = bitmap()
        precondition(image.colorSpace == profile.cgColorSpace, "stale row color profile")
        precondition(bitmap() === image)
        let expected = packedNSColor(0xff00_00ff).usingColorSpace(profile)!
        let data = image.dataProvider!.data! as Data
        let pixel = stride(from: 0, to: data.count, by: 4).max { data[$0 + 3] < data[$1 + 3] }!
        let alpha = CGFloat(data[pixel + 3])
        precondition(alpha > 200)
        for (index, channel) in [
          expected.blueComponent, expected.greenComponent, expected.redComponent,
        ].enumerated() {
          precondition(abs(CGFloat(data[pixel + index]) - alpha * channel) <= 2, "wrong row ink")
        }
        sample.resetForRecycle()
        sample.appearance = NSAppearance(named: .aqua)
        precondition(bitmap() === image, "missed same-profile row reuse")
      }
      checkProfile(.sRGB)
      checkProfile(.displayP3)
      checkProfile(.sRGB)
      window.colorSpace = original
      // Use small images to reach the entry limit before the pixel budget.
      sample.setFrameSize(NSSize(width: 32, height: 14))
      scroll.rowImages = nil
      let oldest = bitmap(text: "0")
      let second = bitmap(text: "1")
      for n in 2...128 { _ = bitmap(text: String(n)) }
      precondition(bitmap(text: "1") === second)
      precondition(bitmap(text: "0") !== oldest)
      // One-off subjects must not displace a frequently drawn sender.
      let sender = bitmap(text: "Sender")
      for n in 0..<384 {
        _ = bitmap(text: "Subject \(n)")
        if n % 5 == 4 {
          precondition(bitmap(text: "Sender") === sender, "redrew a recurring sender")
        }
      }
      // A label that stops recurring must lose its second chance.
      for n in 0..<256 { _ = bitmap(text: "New \(n)") }
      precondition(bitmap(text: "Sender") !== sender, "held a stale sender indefinitely")
      // Hit every slot, then force a replacement with no cold slot left.
      scroll.rowImages = nil
      let full = (0..<128).map { bitmap(text: "Full \($0)") }
      for n in full.indices { precondition(bitmap(text: "Full \(n)") === full[n]) }
      _ = bitmap(text: "Another")
      precondition(bitmap(text: "Full 1") === full[1])
      precondition(bitmap(text: "Full 0") !== full[0])
      func checkBypass(_ text: String) {
        let image = bitmap(text: text)
        _ = bitmap(text: "other")
        precondition(bitmap(text: text) !== image)
      }
      let preview = String(repeating: "é", count: 32)
      let saved = bitmap(text: preview)
      _ = bitmap(text: "other")
      precondition(bitmap(text: preview) === saved)
      checkBypass(preview + "a")
      sample.setFrameSize(NSSize(width: 750, height: 32))
      let compact = bitmap(text: "Status #42")
      let fullWidth = Int(ceil(sample.bounds.width * sample.layer!.contentsScale))
      precondition(compact.width < fullWidth / 2, "short label allocated a full row")
      precondition(bitmap(text: "Status ✓").width == fullWidth)
      sample.setFrameSize(NSSize(width: 750, height: 320))
      checkBypass("oversized label")
    }
    if macCoreOffMain {
      let probe = SceneScrollView(nodeId: list, frame: scroll.frame)
      probe.host = host
      let doc = probe.flippedDoc
      let top = SceneBoxView(nodeId: 1, frame: NSRect(x: 0, y: 0, width: 100, height: 30))
      let bottom = SceneBoxView(nodeId: 2, frame: NSRect(x: 0, y: 30, width: 100, height: 30))
      let caption = SceneTextView(frame: top.bounds)
      top.addSubview(caption)
      doc.addSubview(bottom)
      doc.addSubview(top)
      let rows = [top, bottom]
      precondition(!deferAppScrollOrder(doc, rows))
      probe.isLiveScrolling = true
      top.isPressable = true
      precondition(!deferAppScrollOrder(doc, rows))
      top.isPressable = false
      bottom.setFrameOrigin(NSPoint(x: 0, y: 29))
      precondition(!deferAppScrollOrder(doc, rows))
      bottom.setFrameOrigin(NSPoint(x: 0, y: 30))
      caption.setFrameOrigin(NSPoint(x: 0, y: 1))
      precondition(!deferAppScrollOrder(doc, rows))
      caption.setFrameOrigin(.zero)
      if host.rowRecycleAllowed {
        let avatar = SceneImageView(nodeId: 3, frame: NSRect(x: 1, y: 2, width: 24, height: 24))
        top.addSubview(avatar)
        top.listensHover = true
        top.listensContextMenu = true
        avatar.layer?.masksToBounds = true
        top.hitSlop.bottom = 1
        precondition(!deferAppScrollOrder(doc, rows))
        top.hitSlop.bottom = 0
        avatar.setFrameOrigin(NSPoint(x: 1, y: 7))
        precondition(!deferAppScrollOrder(doc, rows))
        avatar.setFrameOrigin(NSPoint(x: 1, y: 2))
        avatar.layer?.masksToBounds = false
        precondition(!deferAppScrollOrder(doc, rows))
        avatar.layer?.masksToBounds = true
        avatar.imageEdges = 1
        avatar.layer?.masksToBounds = true
        precondition(!deferAppScrollOrder(doc, rows))
        avatar.imageEdges = 0
        avatar.layer?.masksToBounds = true
        let action = SceneControlView(nodeId: 4, frame: top.bounds)
        top.addSubview(action)
        precondition(!deferAppScrollOrder(doc, rows))
        action.removeFromSuperview()
        doc.setFrameSize(NSSize(width: 100, height: 60))
        bottom.listensHover = true
        precondition(deferAppScrollOrder(doc, rows) && doc.subviews.first === bottom)
        for (y, expected) in [(29.5, top), (30.0, bottom)] {
          let point = doc.convert(NSPoint(x: 16, y: y), to: doc.superview)
          guard doc.hitTest(point) === expected else { fatalError("wrong row at \(y)") }
        }
        _ = doc.accessibilityChildren()
        precondition(doc.subviews.first === top)
        bottom.setFrameOrigin(.zero)
        top.setFrameOrigin(NSPoint(x: 0, y: 30))
        precondition(deferAppScrollOrder(doc, [bottom, top]))
        probe.isLiveScrolling = false
        precondition(doc.subviews.first === bottom)
      }

      // Pin the quiet interval in viewports from the end, independent of worker timing.
      let end = scroll.mainAxis().maximum
      let port = scroll.contentView.bounds.height
      moveList(to: end)
      host.enqueueMacScroll(scroll, allowQuiet: false, interactive: false)
      host.flushMacScrollReports()
      let before = host.scrollReports.postedCount
      func back(_ fraction: Double, within quiet: ClosedRange<Double> = 0...0.35) {
        host.scrollReports.quiet[list] = (
          host.snapshot!.header.revision, scroll.bounds.size,
          end - quiet.upperBound * port, end - quiet.lowerBound * port
        )
        scroll.contentView.scroll(to: NSPoint(x: 0, y: end - fraction * port))
        host.enqueueMacScroll(scroll, allowQuiet: true, interactive: true)
      }
      for step in [0.08, 0.16, 0.24, 0.32, 0.16, 0.0, 0.17] {
        back(step, within: 0...0.42)
        host.flushMacScrollReports()
      }
      precondition(host.scrollReports.postedCount == before, "ordinary travel should stay quiet")
      back(0.34)
      precondition(host.scrollReports.pending[list]?.offset == scroll.mainAxis().offset)
      // A reversal in the same run-loop turn must replace the queued offset.
      back(0.18)
      precondition(host.scrollReports.pending[list]?.offset == scroll.mainAxis().offset)
      host.flushMacScrollReports()
      precondition(host.scrollReports.postedCount == before + 1)

      // A jump widens the quiet interval. Four small steps should trigger a
      // report before a fifth would look like another jump in either direction.
      back(0.70)
      host.flushMacScrollReports()
      for direction in [1.0, -1.0] {
        let start = direction > 0 ? 0.70 : 1.10
        let quiet = direction > 0 ? 0.35...1.55 : 0.25...1.45
        for step in 1...3 {
          back(start + direction * Double(step) * 0.10, within: quiet)
          precondition(host.scrollReports.pending[list] == nil)
        }
        back(start + direction * 0.40, within: quiet)
        guard host.scrollReports.pending[list]?.offset == scroll.mainAxis().offset else {
          fatalError("expected an early refill inside the widened quiet interval")
        }
        host.flushMacScrollReports()
      }
      // A projected exit below the jump threshold only needs a head start
      // when there are no rows behind the moving clip to recycle.
      for (origin, direction) in [(end, -1.0), (0.0, 1.0), (end / 2, 1.0)] {
        moveList(to: origin)
        host.enqueueMacScroll(scroll, allowQuiet: false, interactive: false)
        host.flushMacScrollReports()
        let low = origin == 0 ? 0 : origin - 0.36 * port
        let high = origin == end ? end : origin + 0.36 * port
        for tick in 1...4 {
          host.scrollReports.quiet[list] = (
            host.snapshot!.header.revision, scroll.bounds.size, low, high
          )
          let y = origin + direction * Double(tick) * 0.08 * port
          scroll.contentView.scroll(to: NSPoint(x: 0, y: y))
          host.enqueueMacScroll(scroll, allowQuiet: true, interactive: true)
          let queued = host.scrollReports.pending[list]?.offset
          if tick == 4 && (origin == end || origin == 0) {
            guard queued == scroll.mainAxis().offset else { fatalError("late edge refill at \(y)") }
          } else {
            precondition(queued == nil, "premature refill")
          }
        }
        host.flushMacScrollReports()
      }
      moveList(to: end - 0.70 * port)
      host.enqueueMacScroll(scroll, allowQuiet: false, interactive: false)
      host.flushMacScrollReports()
      // Nothing needs refilling when the quiet interval reaches the end.
      back(0.30, within: 0...1.05)
      precondition(host.scrollReports.pending[list] == nil)
      settle()
    }
    // Exercise actual traversal after the non-Tab work counters have been read.
    key("compose", "c", 8)
    guard let to = host.views[find("to")!] as? NSTokenField,
      let cc = host.views[find("cc")!] as? NSTokenField, window.makeFirstResponder(to),
      let editor = to.currentEditor() as? NSTextView
    else { fatalError("missing recipient editors on reopen") }
    precondition(editor.string.isEmpty, "a previous draft survived reset")
    for address in ["one@example.test", "two@example.test"] {
      editor.insertText(address, replacementRange: editor.selectedRange())
      editor.insertNewline(nil)
    }
    until("address order") { text("to-value") == "one@example.test, two@example.test" }
    var order = "one@example.test, two@example.test"
    // A headless host may have no pasteboard server. Use a private board for this transfer.
    let board = NSPasteboard.withUniqueName()
    defer { board.releaseGlobally() }
    let canTransfer = board.clearContents() > 0
    report["recipient_transfer"] = canTransfer
    if canTransfer {
      editor.setSelectedRange(NSRange(location: 0, length: 1))
      precondition(editor.writeSelection(to: board, types: editor.writablePasteboardTypes))
      precondition(board.string(forType: .string) == "one@example.test")
      editor.deleteBackward(nil)
      editor.setSelectedRange(NSRange(location: 1, length: 0))
      precondition(editor.readSelection(from: board))
      order = "two@example.test, one@example.test"
      until("move selected address to end") { text("to-value") == order }
      precondition(editor.string == "\u{fffc}\u{fffc}")
    }
    editor.setSelectedRange(NSRange(location: 2, length: 0))
    editor.insertText("three@example.test", replacementRange: editor.selectedRange())
    let tab = NSEvent.keyEvent(
      with: .keyDown, location: .zero, modifierFlags: [],
      timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
      context: nil, characters: "\t", charactersIgnoringModifiers: "\t", isARepeat: false,
      keyCode: 48)!
    editor.keyDown(with: tab)
    until("Tab commit") { text("to-value") == order + ", three@example.test" }
    guard let next = cc.currentEditor(), window.firstResponder === next else {
      fatalError("Tab missed Cc")
    }
    precondition((to.objectValue as? [String])?.count == 3, "Tab lost the pending address")
    let back = NSEvent.keyEvent(
      with: .keyDown, location: .zero, modifierFlags: .shift,
      timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
      context: nil, characters: "\u{19}", charactersIgnoringModifiers: "\u{19}",
      isARepeat: false, keyCode: 48)!
    next.keyDown(with: back)
    guard let previous = to.currentEditor(), window.firstResponder === previous else {
      fatalError("Shift-Tab missed To")
    }
    try! JSONSerialization.data(withJSONObject: report, options: [.prettyPrinted, .sortedKeys])
      .write(
        to: URL(fileURLWithPath: "report.json"))
  }

  private func checkClampedFrames() {
    let preview = NSAttributedString(
      string: String(repeating: "Preview for a meeting. 🏔️ Next week at 10. ", count: 100),
      attributes: [.font: NSFont.systemFont(ofSize: 13)])
    for (width, limit): (CGFloat, Int) in [(280, 256), (800, 768)] {
      let fit = macTextFit(preview, width: width, clamp: 2, lineHeight: 16)
      guard case .frame(let short) = fit else { fatalError("discarded layout at \(width)") }
      precondition(CTFrameGetStringRange(short).length <= limit, "shaped the whole preview")
    }
    for (content, width) in [
      (String(repeating: "Word", count: 400), 130.0),
      (String(repeating: "Word ", count: 400), 20_000),
      (String(repeating: "123.456 ", count: 400) + "متابعة", 130),
      (String(repeating: "امتداد النص ", count: 400), 130),
    ] {
      let text = NSAttributedString(
        string: content, attributes: [.font: NSFont.systemFont(ofSize: 13)])
      let fit = macTextFit(text, width: width, clamp: 2, lineHeight: nil)
      guard case .line(let probe) = fit else { fatalError("lost preview context") }
      precondition(CTLineGetStringRange(probe).length == text.length)
      let (frame, _) = macTextFrame(text, width: width, clamp: 2)
      precondition(CTFrameGetStringRange(frame).length == text.length, "cut off needed context")
    }
    for (size, width): (CGFloat, CGFloat) in [(13, 130.5), (93, 930.5), (13, 800)] {
      let text = NSAttributedString(
        string: String(repeating: "Preview 🏔️ for the next meeting. ", count: 600),
        attributes: [.font: NSFont.systemFont(ofSize: size)])
      let (full, fullHeight) = macTextFrame(text, width: width, clamp: 0)
      let reference = CTFrameGetLines(full) as! [CTLine]
      precondition(reference.count > 100)
      for clamp in 1...3 {
        let (frame, height) = macTextFrame(text, width: width, clamp: clamp)
        let lines = CTFrameGetLines(frame) as! [CTLine]
        precondition(lines.count > clamp, "missed overflow after the last visible line")
        precondition(lines.count <= 12, "laid out \(lines.count) lines for a \(clamp)-line preview")
        if size == 13 {
          let limit = width == 800 ? 960 : 512
          precondition(CTFrameGetStringRange(frame).length < limit, "preview too long")
          let end = macTruncationEnd(
            lines, from: clamp - 1, width: width, text: text.string as NSString)
          precondition(end < (width == 800 ? limit : 250), "unbounded tail")
          let hidden = CTLineGetStringRange(lines[clamp])
          precondition(end >= hidden.location + hidden.length, "lost the tightening context")
        }
        for i in 0..<clamp {
          let range = CTLineGetStringRange(lines[i])
          let expected = CTLineGetStringRange(reference[i])
          precondition(range.location == expected.location && range.length == expected.length)
          var a = CGPoint.zero
          var b = CGPoint.zero
          CTFrameGetLineOrigins(frame, CFRange(location: i, length: 1), &a)
          CTFrameGetLineOrigins(full, CFRange(location: i, length: 1), &b)
          precondition(a.x == b.x && height - a.y == fullHeight - b.y, "moved a visible line")
        }
      }
    }
  }

  @MainActor private func checkTruncatedSubjects(in document: NSView) {
    let label = SceneTextView(frame: NSRect(x: 0, y: 0, width: 308, height: 28))
    document.addSubview(label)
    defer { label.removeFromSuperview() }
    let subject = "Customer escalation: missing recurring events in the shared calendar"
    let cases: [(String, CGFloat, CGFloat, NSTextAlignment)] = [
      ("Inbox", 308, 13, .left),
      (subject, 308, 13, .left),
      (String(repeating: subject, count: 100), 308, 13, .left),
      (String(repeating: "123.456 789 :- 111 ", count: 80) + "متابعة", 129, 13, .natural),
      (String(repeating: "عربي", count: 80), 7, 11, .left),
      (String(repeating: "المواعيد 📆 القادمة غدًا.", count: 80), 165.5, 13, .right),
      (String(repeating: "明日の予定について。", count: 120), 169, 12, .center),
      ("Résumé · Project milestones and follow-up dates", 169.5, 12, .right),
      ("UninterruptedStringOfLettersThatDoesNotFit", 163, 16, .center),
      ("🗓️ Planning next week's handoff and release", 164, 13, .left),
      ("Inbox\n" + subject, 308, 13, .left),
      ("Inbox\n" + String(repeating: subject + " ", count: 99) + subject, 308, 13, .left),
    ]
    for (text, width, size, alignment) in cases {
      let twoLines = text.contains("\n")
      let font = NSFont.systemFont(ofSize: size, weight: .semibold)
      label.setFrameSize(NSSize(width: width, height: twoLines ? 32 : 28))
      label.configure(
        text: text, font: font, lightInk: 0x0000_00ff, darkInk: 0x0000_00ff, hasInk: true,
        alignment: alignment, decoration: 0, spacing: 0, lineHeight: twoLines ? 16 : nil,
        clamp: twoLines ? 2 : 1, ellipsis: true, whitespace: SceneKernelWhiteSpace.preline.rawValue)
      label.updateLayer()
      let image = label.layer!.contents! as! CGImage
      let scale = label.layer!.contentsScale
      func reference(_ tighten: Bool) -> Data {
        let context = CGContext(
          data: nil, width: image.width, height: image.height, bitsPerComponent: 8,
          bytesPerRow: 0, space: CGColorSpaceCreateDeviceRGB(),
          bitmapInfo: CGImageAlphaInfo.premultipliedFirst.rawValue
            | CGBitmapInfo.byteOrder32Little.rawValue)!
        context.scaleBy(x: scale, y: scale)
        NSGraphicsContext.saveGraphicsState()
        defer { NSGraphicsContext.restoreGraphicsState() }
        NSGraphicsContext.current = NSGraphicsContext(cgContext: context, flipped: false)
        let paragraph = NSMutableParagraphStyle()
        paragraph.alignment = alignment
        paragraph.lineBreakMode = .byTruncatingTail
        paragraph.allowsDefaultTighteningForTruncation = tighten
        (text as NSString).draw(
          with: label.bounds, options: [.usesLineFragmentOrigin, .usesFontLeading],
          attributes: [.font: font, .paragraphStyle: paragraph, .foregroundColor: NSColor.black])
        return context.makeImage()!.dataProvider!.data! as Data
      }
      let expected = reference(true)
      let loose = reference(false)
      if text == subject { precondition(expected != loose, "reference lost its truncation case") }
      if text == "Inbox" { precondition(expected == loose) }
      let actual = image.dataProvider!.data! as Data
      guard actual == expected else {
        let changed = zip(actual, expected).filter(!=).count
        fatalError("\(text): \(changed) bytes differ from AppKit, loose match \(actual == loose)")
      }
      precondition(label.accessibilityLabel() == text)
      label.updateLayer()
      precondition((label.layer!.contents as! CGImage) === image, "redrew a cached subject")
    }
  }
}
