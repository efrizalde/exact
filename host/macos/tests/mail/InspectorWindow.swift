extension ExactMacAppDelegate {
  @MainActor func exerciseWindow() {
    applicationDidFinishLaunching(Notification(name: NSApplication.didFinishLaunchingNotification))
    guard let window, let host = sessionView, macCoreOffMain == expectsWorker else {
      fatalError("missing window")
    }
    func find(_ name: String) -> UInt32? { host.testIds.first { $0.value == name }?.key }
    func view(_ name: String) -> NSView? { find(name).flatMap { host.views[$0] } }
    func until(_ label: String, _ ready: () -> Bool) {
      let deadline = Date().addingTimeInterval(5)
      while !ready() {
        if Date() > deadline { fatalError(label) }
        RunLoop.main.run(until: Date().addingTimeInterval(0.01))
      }
    }
    func press(_ key: String) {
      until("mount " + key) { view(key)?.window != nil && !host.routeSheets.transitioning }
      precondition(host.performAccessiblePress(find(key)!))
    }
    func resize(_ width: CGFloat, _ height: CGFloat = 700) {
      window.setContentSize(NSSize(width: width, height: height))
      window.layoutIfNeeded()
    }
    resize(1024)
    press("enter")
    press("inspect")
    func attached() -> Bool {
      guard let id = find("panel"), let panel = host.views[id], let detail = view("detail"),
        let entry = host.snapshot?.entries.first(where: { $0.node == id })
      else { return false }
      return entry.column == 3 && entry.modal_group == 0 && panel.window === window
        && host.routeSheets.front == nil && detail.window === window
        && detail.convert(detail.bounds, to: host).maxX
          <= panel.convert(panel.bounds, to: host).minX
        && !host.routeSheets.transitioning
    }
    until("expected an attached inspector beside detail", attached)
    let panel = view("panel")!
    let pane = panel.superview!
    let native = NSSplitViewItem(inspectorWithViewController: NSViewController())
    precondition(abs(pane.bounds.width - native.minimumThickness) < 1)
    pane.additionalSafeAreaInsets = NSEdgeInsets(top: 13, left: 7, bottom: 17, right: 11)
    func checkPane() {
      window.layoutIfNeeded()
      until("inspector used document edges") {
        let expected = pane.safeAreaLayoutGuide.frame
        return abs(pane.bounds.height - window.contentLayoutRect.height) < 1
          && abs(panel.frame.minX - expected.minX) < 1
          && abs(panel.frame.minY - expected.minY) < 1
          && abs(panel.bounds.width - expected.width) < 1
          && abs(panel.frame.maxY - pane.bounds.maxY) < 1
      }
      if checksChain {
        until("native chain disagreed with inspector safe area") {
          let values = [pane.safeAreaInsets.top, window.contentView!.safeAreaInsets.top]
          return host.snapshot?.text(find("reported")!)
            == values.map { String(Int($0.rounded())) }.joined(separator: ",")
        }
      }
    }
    checkPane()
    let toolbar = window.toolbar
    window.toolbar = NSToolbar(identifier: "Inspector")
    checkPane()
    window.toolbar = toolbar
    checkPane()
    let choice = view("choose")!
    let point = choice.convert(
      CGPoint(x: choice.bounds.midX, y: choice.bounds.midY), to: host.superview)
    precondition(host.hitTest(point)?.isDescendant(of: choice) == true)
    press("choose")
    until("missing selection") { host.snapshot?.text(find("selection")!) == "Activities" }
    func checkSheet(_ page: NSView) {
      until("compact inspector did not move to a sheet") {
        guard let sheet = host.routeSheets.front else { return false }
        return sheet.sheetParent === window && page.window === sheet
          && !host.routeSheets.transitioning
      }
      until("sheet reused the old column width") {
        guard let sheet = host.routeSheets.front?.contentView else { return false }
        return abs(sheet.bounds.width - host.bounds.width) < 1
      }
    }
    guard
      let picker = view("mode")?.subviews.first(where: { $0 is NSSegmentedControl })
        as? NSSegmentedControl, picker.selectedSegment == 1,
      window.makeFirstResponder(picker), window.firstResponder === picker
    else { fatalError("cannot focus inspector picker") }
    func chooseWithArrow(_ owner: NSWindow, left: Bool) {
      until("lost inspector picker focus in \(owner === window ? "column" : "sheet")") {
        owner.firstResponder === picker
      }
      let key = left ? "\u{f702}" : "\u{f703}"
      let arrow = NSEvent.keyEvent(
        with: .keyDown, location: .zero, modifierFlags: [.numericPad, .function],
        timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: owner.windowNumber,
        context: nil, characters: key, charactersIgnoringModifiers: key,
        isARepeat: false, keyCode: left ? 123 : 124)!
      owner.sendEvent(arrow)
      until("inspector picker did not switch") {
        host.snapshot?.text(find("selection")!) == (left ? "Map" : "Activities")
      }
      for backward in [false, true] {
        let key = backward ? "\u{19}" : "\t"
        let event = NSEvent.keyEvent(
          with: .keyDown, location: .zero, modifierFlags: backward ? [.shift] : [],
          timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: owner.windowNumber,
          context: nil, characters: key, charactersIgnoringModifiers: key,
          isARepeat: false, keyCode: 48)!
        owner.sendEvent(event)
        let actual = host.activeFocusedMacNodeId()
        precondition(owner.makeFirstResponder(picker))
        if backward {
          owner.selectKeyView(preceding: picker)
        } else {
          owner.selectKeyView(following: picker)
        }
        let expected = host.activeFocusedMacNodeId()
        guard owner.firstResponder !== picker, let expected, actual == expected else {
          fatalError(
            "Picker Tab backward=\(backward), key \(String(describing: actual)), command \(String(describing: expected))"
          )
        }
        precondition(owner.makeFirstResponder(picker))
      }
    }
    resize(390, 430)
    checkSheet(panel)
    chooseWithArrow(host.routeSheets.front!, left: true)
    resize(1024)
    until("picker did not return", attached)
    chooseWithArrow(window, left: false)
    guard let draft = (view("draft") as? SceneTextAreaScroll)?.textArea,
      window.makeFirstResponder(draft)
    else { fatalError("cannot focus inspector editor") }
    draft.setSelectedRange(NSRange(location: 2, length: 1))
    draft.setMarkedText(
      "あ", selectedRange: NSRange(location: 1, length: 0),
      replacementRange: draft.selectedRange())
    let marked = draft.markedRange()
    let selection = draft.selectedRange()
    let value = draft.string
    precondition(draft.hasMarkedText())
    func checkEditor(_ owner: NSWindow) {
      until("lost inspector editing session") {
        owner.firstResponder === draft && draft.hasMarkedText() && draft.markedRange() == marked
          && draft.selectedRange() == selection && draft.string == value
      }
    }
    checkEditor(window)
    resize(390, 430)
    checkSheet(panel)
    checkEditor(host.routeSheets.front!)
    resize(1024)
    until("could not restore the editing column", attached)
    checkEditor(window)
    draft.insertText("愛", replacementRange: draft.markedRange())
    until("inspector did not commit the replacement") { draft.string == "ab愛d" }
    guard let title = view("title") as? NSTextField, window.makeFirstResponder(title),
      let editor = title.currentEditor() as? NSTextView
    else { fatalError("cannot focus inspector title") }
    func checkTitle(_ owner: NSWindow, _ range: NSRange) {
      until("lost inspector title or its selection") {
        guard let current = title.currentEditor() as? NSTextView else { return false }
        return owner.firstResponder === current && current.selectedRange() == range
          && current.string == "North"
      }
    }
    let span = NSRange(location: 1, length: 3)
    editor.setSelectedRange(span)
    resize(390, 430)
    checkSheet(panel)
    checkTitle(host.routeSheets.front!, span)
    let caret = NSRange(location: 4, length: 0)
    (title.currentEditor() as! NSTextView).setSelectedRange(caret)
    resize(1024)
    until("title did not return", attached)
    checkTitle(window, caret)
    precondition(window.makeFirstResponder(host))
    func reader() -> SceneScrollView { view("reader") as! SceneScrollView }
    func move(_ offset: CGFloat) {
      let scroll = reader()
      let clip = scroll.contentView
      clip.scroll(to: CGPoint(x: 0, y: clip.scrollRange.minY + offset))
      scroll.reflectScrolledClipView(clip)
      precondition(abs(distance() - offset) < 1)
    }
    func distance() -> CGFloat {
      let clip = reader().contentView
      return clip.bounds.minY - clip.scrollRange.minY
    }
    func changeInsets(_ owner: NSView, depth: CGFloat, initial: CGFloat, top: CGFloat = 0) {
      let list = reader()
      let clip = list.contentView
      let credit = padded ? min(depth, 20) : 0
      owner.additionalSafeAreaInsets = NSEdgeInsets(top: top, left: 0, bottom: depth, right: 0)
      owner.window!.layoutIfNeeded()
      until("incorrect inspector clearance at \(top)/\(depth)") {
        let port = list.convert(list.bounds, to: owner)
        return abs(port.maxY - owner.bounds.maxY) < 1 && list.safeAreaInsets.bottom == depth
          && list.automaticallyAdjustsContentInsets == !padded
          && clip.contentInsets.bottom == depth - credit && list.scrollerInsets.bottom == credit
          && abs(clip.scrollRange.height - max(0, initial + depth + top)) < 1
      }
    }
    func checkClearance(_ owner: NSView, at offset: CGFloat) {
      let list = reader()
      let clip = list.contentView
      let initial = clip.scrollRange.height
      move(offset)
      for depth: CGFloat in [34, 15, 0] {
        changeInsets(owner, depth: depth, initial: initial)
        guard abs(distance() - offset) < 1 else {
          fatalError("bottom inset \(depth) moved reader from \(offset) to \(distance())")
        }
        move(clip.scrollRange.height)
        let document = list.flippedDoc.convert(list.flippedDoc.bounds, to: owner)
        let end = owner.bounds.maxY - owner.safeAreaInsets.bottom + (padded ? min(depth, 20) : 0)
        guard abs(document.maxY - end) < 1 else {
          fatalError("document ended at \(document.maxY), expected \(end)")
        }
        move(offset)
      }
    }
    func compact() {
      resize(390, 430)
      checkSheet(panel)
      until("short sheet never settled") {
        reader().bounds.width > 300 && reader().contentView.scrollRange.height > 160
      }
    }
    func expand() {
      resize(1024)
      until("inspector did not return to the split", attached)
      until("expected a shorter range") {
        let range = reader().contentView.scrollRange
        return reader().bounds.width < 300 && range.height > 10 && range.height < 300
      }
    }
    compact()
    let list = reader()
    if !padded {
      let clip = list.contentView
      let initial = clip.scrollRange.height
      press("trade")
      until("missing native margin") { clip.contentInsets.bottom == 84 }
      let end = initial + 84
      move(end - 21)
      press("trade")
      until("spacing did not reach the document") {
        clip.contentInsets.bottom == 0 && abs(clip.scrollRange.height - end) < 1
      }
      precondition(abs(distance() - (end - 21)) < 1, "the sheet lost its reader at \(distance())")
      press("trade")
      until("spacing did not clear") { abs(clip.scrollRange.height - initial) < 1 }
    }
    checkClearance(host.routeSheets.front!.contentView!, at: 69)
    resize(1024)
    until("whole list did not fit") { attached() && list.contentView.scrollRange.height == 0 }
    compact()
    until("lost position through a zero range") { abs(distance() - 69) < 1 }
    // Resize the column without changing its width, in both directions.
    for heights: [CGFloat] in [[700, 430], [430, 700]] {
      move(69)
      for h in heights {
        resize(1024, h)
        let expected: CGFloat = h == 430 ? 69 : 0
        until("inspector height \(h) lost reader at \(distance())") {
          attached() && list.bounds.width < 300
            && (h == 430
              ? list.contentView.scrollRange.height > 69 : list.contentView.scrollRange.height == 0)
            && abs(distance() - expected) < 1
        }
      }
      compact()
      until("height change lost reader on return") { abs(distance() - 69) < 1 }
    }
    // A short list can touch both edges. Only the clamped reader has
    // a position to recover as clearance moves between the two edges.
    for (offset, moveToEnd) in [(CGFloat(0), false), (7, false), (7, true), (69, false)] {
      move(offset)
      resize(1024, 636)
      until("the column did not fit the list") {
        attached() && list.contentView.scrollRange.height == 0 && list.bounds.width < 300
      }
      let owner = panel.superview!
      let spare = list.contentView.bounds.height - list.flippedDoc.frame.height
      precondition(spare > 0 && spare < 34)
      for (top, depth): (CGFloat, CGFloat) in [
        (0, 34), (0, 15), (0, 34), (0, 100), (0, 0), (34, 0), (15, 0), (0, 0), (34, 0),
        (19, 15), (0, 34), (19, 15), (0, 34), (1, 33), (34, 0), (0, 34),
      ] {
        let expected = min(offset, max(0, top + depth - spare))
        // The final position can hide a trip to the end and back.
        let clip = list.contentView
        let furthest = max(distance(), expected)
        let observer = NotificationCenter.default.addObserver(
          forName: NSView.boundsDidChangeNotification, object: clip, queue: nil
        ) { _ in
          MainActor.assumeIsolated {
            let y = clip.bounds.minY - clip.scrollRange.minY
            precondition(y <= furthest + 0.5, "inspector overshot \(furthest) at \(y)")
          }
        }
        defer { NotificationCenter.default.removeObserver(observer) }
        changeInsets(owner, depth: depth, initial: -spare, top: top)
        until("expected \(expected) points from \(offset), got \(distance()) at \(top)/\(depth)") {
          abs(distance() - expected) < 1
        }
      }
      let restored = moveToEnd ? list.contentView.scrollRange.height : offset
      if moveToEnd {
        precondition(scriptAppScroll(host, find("reader")!, restored))
        precondition(scriptAppScrollSettle(host, find("reader")!))
        precondition(abs(distance() - restored) < 1)
        changeInsets(owner, depth: 0, initial: -spare, top: 34)
        until("lost the chosen row when clearance moved to the top") {
          abs(distance() - restored) < 1
        }
      }
      compact()
      until("expected \(restored) after the inspector fit") { abs(distance() - restored) < 1 }
    }
    // A local top inset can change while the pane and every row keep their size.
    resize(1024, 580)
    until("expected room to scroll in the column") {
      attached() && list.bounds.width < 300 && list.contentView.scrollRange.height > 10
    }
    let initialRange = list.contentView.scrollRange.height
    func changeEdges(_ top: CGFloat, _ bottom: CGFloat = 0) {
      list.additionalSafeAreaInsets = NSEdgeInsets(top: top, left: 0, bottom: bottom, right: 0)
      list.window!.layoutIfNeeded()
      until("incorrect list range at \(top)/\(bottom)") {
        abs(list.contentView.scrollRange.height - initialRange - top - bottom) < 1
      }
    }
    changeEdges(84)
    move(initialRange + 49)
    for (top, bottom): (CGFloat, CGFloat) in [(0, 0), (15, 0), (84, 0), (0, 84), (84, 0)] {
      changeEdges(top, bottom)
      let expected = initialRange + min(top + bottom, 49)
      until("insets \(top)/\(bottom) left the inspector at \(distance()), expected \(expected)") {
        abs(distance() - expected) < 1
      }
    }
    move(0)
    changeEdges(0)
    compact()

    // A request for the top still replaces the saved row when no scrolling is possible.
    move(0)
    press("jump")
    until("the sheet did not scroll to 69") { abs(distance() - 69) < 1 }
    for horizontal in [true, false] {
      resize(1024, 636)
      until("expected a fitting column") {
        attached() && list.contentView.scrollRange.height == 0 && list.bounds.width < 300
      }
      press(horizontal ? "shift" : "jump")
      let expected: CGFloat = horizontal ? 69 : 0
      until("missing position request") {
        let row: ExactSceneScrollPosition? = host.snapshot?.row(list.nodeId, .scrollposition)
        return row?.left == 14 && row?.top == Float(expected)
      }
      compact()
      until("expected \(expected) after the request, got \(distance())") {
        abs(distance() - expected) < 1
      }
    }
    // A reveal can move the clip without starting a live scroll.
    move(69)
    resize(1024, 636)
    until("expected a clamped reader") {
      attached() && list.contentView.scrollRange.height == 0 && list.bounds.width < 300
    }
    let owner = panel.superview!
    let spare = list.contentView.bounds.height - list.flippedDoc.frame.height
    changeInsets(owner, depth: 34, initial: -spare)
    until("expected partial recovery") { abs(distance() - (34 - spare)) < 1 }
    list.revealPosition(.zero)
    precondition(abs(distance()) < 1 && !list.isLiveScrolling)
    changeInsets(owner, depth: 0, initial: -spare)
    changeInsets(owner, depth: 34, initial: -spare)
    precondition(abs(distance()) < 1, "restored over a reveal in the column")
    compact()
    until("replayed a stale position after revealing the top") { abs(distance()) < 1 }
    press("append")
    until("expected overflow in both presentations") { list.contentView.scrollRange.height > 350 }
    precondition(scriptAppScroll(host, find("reader")!, 320))
    expand()
    precondition(scriptAppScrollSettle(host, find("reader")!))
    let released = distance()
    compact()
    until("restored a position from a live scroll") { abs(distance() - released) < 1 }
    for offset in [0, 26, 320, list.contentView.scrollRange.height] {
      move(offset)
      expand()
      let expected = min(offset, list.contentView.scrollRange.height)
      precondition(abs(distance() - expected) < 1)
      if padded && offset == 320 {
        let owner = panel.superview!
        let initial = list.contentView.scrollRange.height
        for depth: CGFloat in [34, 15, 0, 34] {
          changeInsets(owner, depth: depth, initial: initial)
          until("last row left the safe area at \(depth)") {
            abs(distance() - (initial + depth)) < 1
          }
        }
      }
      compact()
      precondition(reader() === list)
      until("lost inspector position at \(offset)") { abs(distance() - offset) < 1 }
    }
    expand()
    checkClearance(panel.superview!, at: 7)
    compact()
    until("restored over a user scroll") { abs(distance() - 7) < 1 }
    move(320)
    expand()
    let limit = list.contentView.scrollRange.height
    press("append")
    until("missing new row") { list.contentView.scrollRange.height > limit + 30 }
    move(list.contentView.scrollRange.height)
    let end = distance()
    compact()
    until("restored across an append") { abs(distance() - end) < 1 }
    move(320)
    expand()
    precondition(view("panel") === panel && host.snapshot?.text(find("selection")!) == "Activities")
    let previous = panel.superview!
    resize(900)
    until("split failed to follow the resized column") {
      abs(previous.convert(previous.bounds, to: host).maxX - host.bounds.maxX) < 1
    }
    press("close-panel")
    until("detail lost on close") { view("panel") == nil && view("detail")?.window === window }
    press("inspect")
    until("could not reopen", attached)
    let reopened = view("panel")!
    resize(390, 430)
    checkSheet(reopened)
    until("another visit inherited the reader") {
      reader().contentView.scrollRange.height > 350 && abs(distance()) < 1
    }
    precondition(host.performNavigationBack())
    until("compact Back should leave the detail") {
      view("panel") == nil && host.routeSheets.front == nil && view("detail")?.window === window
    }
    resize(1024)
    until("detail did not expand") {
      guard let id = find("detail") else { return false }
      return host.snapshot?.entries.contains { $0.node == id && $0.column == 1 } == true
    }
    press("inspect")
    until("could not attach after compact Back", attached)
    precondition(host.performNavigationBack())
    until("Back did not close detail and its inspector") {
      view("detail") == nil && view("panel") == nil && view("home")?.window === window
    }
  }
}
