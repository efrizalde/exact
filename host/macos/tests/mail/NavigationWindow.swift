extension ExactMacAppDelegate {
  @MainActor func exerciseWindow() {
    applicationDidFinishLaunching(Notification(name: NSApplication.didFinishLaunchingNotification))
    guard let window, let host = sessionView else { fatalError("missing window") }
    func find(_ name: String) -> UInt32? { host.testIds.first { $0.value == name }?.key }
    func until(_ label: String, _ ready: () -> Bool) {
      let deadline = Date().addingTimeInterval(10)
      while true {
        window.layoutIfNeeded()
        if ready() { return }
        if Date() > deadline {
          let entries =
            host.snapshot?.entries.map { "\($0.node):\(host.testIds[$0.node] ?? "-")" } ?? []
          let events = find("sheet-edges").flatMap { host.snapshot?.text($0) } ?? ""
          fatalError(
            "waiting for \(label), pointer \(events), entries \(entries), nodes \(host.testIds.values.sorted())"
          )
        }
        RunLoop.main.run(until: Date().addingTimeInterval(0.01))
      }
    }
    until("inbox") { find("open-0") != nil }
    guard let session = host.session, let rows = find("rows"),
      let list = host.views[rows] as? SceneScrollView
    else { fatalError("inbox missing list") }
    guard macCoreOffMain == expectsWorker else { fatalError("wrong session owner") }
    func clearance(_ rev: UInt64, _ id: UInt32) -> ExactNavigationClearance? {
      var value = ExactNavigationClearance()
      return exact_session_navigation_clearance(session, rev, id, &value) ? value : nil
    }
    func checkProjection(_ name: String) {
      guard let id = find(name), let view = host.views[id],
        let header = UInt32(exactly: host.snapshot!.parent(id)),
        let root = host.views[header], root.window != nil, root.isHidden,
        view.isDescendant(of: root), view.isHiddenOrHasHiddenAncestor,
        !view.isAccessibilityElement()
      else { fatalError("Toolbar control still paints in content: \(name)") }
    }
    checkProjection("inbox-layout")
    let layout = host.views[find("inbox-layout")!]!
    precondition(host.performAccessiblePress(find("move-header")!))
    until("inline header") {
      !layout.isHiddenOrHasHiddenAncestor && layout.window === window
        && layout.isAccessibilityElement()
    }
    for fullSize in [true, false] {
      precondition(layout.accessibilityPerformPress())
      until("inline button action") { window.styleMask.contains(.fullSizeContentView) == fullSize }
    }
    precondition(host.performAccessiblePress(find("move-header")!))
    until("projected header") { layout.isHiddenOrHasHiddenAncestor }
    checkProjection("inbox-layout")
    let first = host.snapshot!.header.revision
    guard clearance(first, rows) != nil else { fatalError("missing primary list clearance") }
    guard host.performAccessiblePress(find("cover")!) else { fatalError("cover refused") }
    until("window cover") { window.styleMask.contains(.fullSizeContentView) }
    guard clearance(first, rows) == nil else { fatalError("stale clearance") }
    guard scriptAppScroll(host, rows, 1200), scriptAppScrollSettle(host, rows) else {
      fatalError("scroll refused")
    }
    until("message row") { find("open-30") != nil }
    func backToInbox(from child: String) {
      let back = NSEvent.keyEvent(
        with: .keyDown, location: .zero, modifierFlags: .command,
        timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
        context: nil, characters: "[", charactersIgnoringModifiers: "[", isARepeat: false,
        keyCode: 33)!
      guard host.performKeyEquivalent(with: back) else { fatalError("Back refused") }
      until("back to inbox") { find(child) == nil && !list.isHiddenOrHasHiddenAncestor }
      guard host.views[rows] === list, find("open-30") != nil,
        abs(list.mainAxis().offset - 1200) < 1
      else { fatalError("lost list position \(list.mainAxis().offset)") }
    }
    for visit in 0..<2 {
      guard host.performAccessiblePress(find("open-30")!) else { fatalError("link refused") }
      until("conversation") {
        guard let body = find("body") else { return false }
        return host.snapshot?.text(body) == "Message body" && list.isHiddenOrHasHiddenAncestor
      }
      let size = host.bounds.size
      let detail = find("contents")!
      let safe = ExactSafeAreaInsets(top: 32, right: 0, bottom: 0, left: 0)
      guard
        exact_session_resize_with_insets(
          session, Float(size.width), Float(size.height),
          Float(NSFont.systemFontSize), safe) >= 0
      else { fatalError("resize refused") }
      host.take()
      until("toolbar clearance") {
        guard let measured = clearance(host.snapshot!.header.revision, detail) else { return false }
        return measured.credit.top == 32 && measured.padding.top == 32
      }
      guard let pane = host.views[detail] as? SceneScrollView,
        !pane.automaticallyAdjustsContentInsets
      else { fatalError("missing padding") }
      pane.contentView.scroll(to: NSPoint(x: 0, y: 120))
      pane.reflectScrolledClipView(pane.contentView)
      window.layoutIfNeeded()
      let position = pane.flippedDoc.convert(NSPoint.zero, to: nil).y
      guard abs(pane.contentView.bounds.minY - 120) <= 0.5 else {
        fatalError("detail did not scroll")
      }
      let rev = host.snapshot!.header.revision
      let pauseButton = host.views[find("pause")!]!
      let editButton = host.views[find("edit")!]!
      func checkTabClearance() {
        let top = pane.safeAreaInsets.top
        let saved = pane.contentView.bounds.origin
        let y = pauseButton.convert(pauseButton.bounds, to: pane.flippedDoc).minY
        pane.moveClip(to: CGPoint(x: 0, y: y - top / 2))
        func edge() -> CGFloat { pauseButton.convert(pauseButton.bounds, to: pane).minY }
        guard top > 0, edge() < top else { fatalError("Pause should start under the toolbar") }
        for live in [true, false] {
          pane.isLiveScrolling = live
          precondition(window.makeFirstResponder(editButton))
          let before = edge()
          window.selectKeyView(preceding: editButton)
          guard window.firstResponder === pauseButton, abs(edge() - (live ? before : top)) <= 0.5
          else { fatalError("Shift-Tab left Pause at \(edge()) under \(top) points of toolbar") }
        }
        let visible = pane.contentView.bounds.origin
        window.selectKeyView(following: pauseButton)
        precondition(
          window.firstResponder === editButton && pane.contentView.bounds.origin == visible)
        window.selectKeyView(preceding: editButton)
        window.selectKeyView(preceding: pauseButton)
        guard let draft = host.views[find("draft")!] as? SceneTextAreaScroll,
          window.firstResponder === draft.textArea,
          abs(draft.convert(draft.bounds, to: pane).minY - top) <= 0.5
        else { fatalError("Shift-Tab did not expose the draft below the toolbar") }
        func draftTop() -> CGFloat { draft.convert(draft.bounds, to: pane).minY }
        func send(_ command: String) {
          precondition(host.performAccessiblePress(find(command)!))
          until(command) { window.firstResponder === draft.textArea && macEditsSettled(host) }
        }
        for command in ["focus-draft", "select-draft"] {
          precondition(window.makeFirstResponder(host))
          pane.moveClip(to: saved)
          precondition(draftTop() < top)
          send(command)
          guard abs(draftTop() - top) <= 0.5 else {
            fatalError("\(command) left the draft at \(draftTop()) under a \(top) point toolbar")
          }
          pane.moveClip(to: saved)
          send("focus-draft")
          precondition(pane.contentView.bounds.origin == saved, "repeat focus reclaimed a scroll")
        }
        precondition(window.makeFirstResponder(host))
        pane.moveClip(to: saved)
      }
      for fixed in [true, false] {
        guard host.performAccessiblePress(find("toggle")!) else { fatalError("toggle refused") }
        until("change padding source") {
          pane.automaticallyAdjustsContentInsets == fixed
        }
        guard host.snapshot!.header.revision == rev, host.views[detail] === pane,
          let reading = clearance(rev, detail), reading.padding.top == 32,
          reading.credit.top == (fixed ? 0 : 32),
          abs(pane.flippedDoc.convert(NSPoint.zero, to: nil).y - position) <= 0.5
        else { fatalError("padding change replaced the scene, scroll view or row position") }
        checkTabClearance()
      }
      if visit == 1 {
        guard host.performAccessiblePress(find("hold")!) else { fatalError("minimum refused") }
        until("minimum padding") {
          clearance(host.snapshot!.header.revision, detail)?.padding.top == 140
        }
        let fixedRev = host.snapshot!.header.revision
        let original = host.additionalSafeAreaInsets
        let initial = host.safeAreaInsets.top
        let anchor = pane.flippedDoc.convert(NSPoint.zero, to: nil).y
        for depth: CGFloat in [16, 32, 0] {
          var extra = original
          extra.top += depth
          host.additionalSafeAreaInsets = extra
          until("window clearance at +\(depth)") {
            guard let measured = clearance(fixedRev, detail) else { return false }
            return host.safeAreaInsets.top == initial + depth
              && pane.safeAreaInsets.top == host.safeAreaInsets.top
              && measured.credit.top == Float(host.safeAreaInsets.top)
              && pane.scrollerInsets.top == pane.safeAreaInsets.top && pane.contentInsets.top == 0
          }
          let y = pane.flippedDoc.convert(NSPoint.zero, to: nil).y
          guard host.snapshot!.header.revision == fixedRev, host.views[detail] === pane,
            abs(y - anchor) <= 0.5
          else { fatalError("window inset moved row from \(anchor) to \(y) at +\(depth)") }
        }
      }
      guard let previous = find("previous"), let edit = find("edit"),
        let item = window.toolbar?.items.first(where: {
          $0.itemIdentifier.rawValue == "exact.nav.back"
        }), item.isEnabled
      else { fatalError("missing native Back") }
      checkProjection("previous")
      let origin = pane.flippedDoc.convert(NSPoint.zero, to: nil).y
      guard let pause = find("pause"), let header = find("detail-header")
      else { fatalError("missing header") }
      for (control, target, flag) in [
        (edit, previous, SceneFlag.disabled), (pause, header, SceneFlag.authoredInert),
      ] {
        for disabled in [true, false] {
          guard host.performAccessiblePress(control) else { fatalError("change refused") }
          until("authored Back state") {
            guard let node = host.snapshot?.node(target) else { return false }
            return (node.flags & flag != 0) == disabled
          }
          window.toolbar?.validateVisibleItems()
          guard item.isEnabled != disabled else {
            fatalError(
              "Back did not follow disabled=\(disabled) \(String(describing: appToolbarBack(host)))"
            )
          }
          guard window.toolbar?.items.contains(where: { $0 === item }) == true
          else { fatalError("replaced native Back on edit") }
          let movement = pane.flippedDoc.convert(NSPoint.zero, to: nil).y - origin
          guard abs(movement) <= 0.5 else { fatalError("Back moved the viewport by \(movement)") }
          if disabled {
            guard !host.performAccessiblePress(previous), !host.performNavigationBack()
            else { fatalError("disabled Back left editor") }
          }
        }
      }
      if visit == 0 {
        guard let draft = (host.views[find("draft")!] as? SceneTextAreaScroll)?.textArea,
          window.makeFirstResponder(draft)
        else { fatalError("cannot focus draft") }
        draft.setMarkedText(
          "海", selectedRange: NSRange(location: 1, length: 0),
          replacementRange: NSRange(location: 0, length: 0))
        precondition(draft.hasMarkedText())
        _ = host.performAccessiblePress(previous)
        guard !draft.hasMarkedText() else { fatalError("Back skipped composition") }
        guard !host.performNavigationBack() else { fatalError("Back overtook the edit") }
        guard window.makeFirstResponder(host), !host.performNavigationBack()
        else { fatalError("Back overtook the edit after blur") }
        until("commit blocked Back") { find("done") != nil && !item.isEnabled }
        checkProjection("done")
        guard host.performAccessiblePress(edit)
        else { fatalError("finish editing") }
        until("enable Back after editing") { find("done") == nil && item.isEnabled }
        guard host.performAccessiblePress(previous) else { fatalError("authored Back refused") }
        until("authored Back") { find("body") == nil && !list.isHiddenOrHasHiddenAncestor }
      } else {
        backToInbox(from: "body")
      }
    }
    guard host.performAccessiblePress(find("open-map")!) else { fatalError("map refused") }
    until("map") { find("badge") != nil && list.isHiddenOrHasHiddenAncestor }
    func mounted(_ name: String) -> NSView? { find(name).flatMap { host.views[$0] } }
    guard let surface = mounted("map") as? SceneControlView, let safe = mounted("safe"),
      let hero = mounted("hero"), let badge = mounted("badge") as? SceneControlView
    else { fatalError("missing map controls") }
    func frame(_ view: NSView) -> NSRect { view.convert(view.bounds, to: host) }
    let size = host.bounds.size
    let original = host.additionalSafeAreaInsets
    let openingSafe = host.safeAreaInsets
    var taps = ""
    func click(_ control: SceneControlView, _ name: String, at point: NSPoint) {
      let location = host.convert(point, to: nil)
      guard host.contentHit(at: location) === control else {
        fatalError("wrong hit for \(name) at \(point), badge \(frame(badge))")
      }
      func mouse(_ type: NSEvent.EventType) -> NSEvent {
        NSEvent.mouseEvent(
          with: type, location: location, modifierFlags: [], timestamp: 0,
          windowNumber: window.windowNumber, context: nil, eventNumber: 1, clickCount: 1,
          pressure: 1)!
      }
      control.mouseDown(with: mouse(.leftMouseDown))
      control.mouseUp(with: mouse(.leftMouseUp))
      taps += name
      until("map taps \(taps)") { find("taps").flatMap { host.snapshot?.text($0) } == taps }
    }
    var previous: NSPoint?
    for extra in [
      NSEdgeInsets(top: 0, left: 0, bottom: 0, right: 84),
      NSEdgeInsets(top: 0, left: 0, bottom: 34, right: 84),
      NSEdgeInsets(top: 16, left: 0, bottom: 34, right: 84),
      NSEdgeInsets(top: 16, left: 84, bottom: 34, right: 84),
      NSEdgeInsets(top: 16, left: 84, bottom: 34, right: 0),
      NSEdgeInsets(top: 16, left: 84, bottom: 96, right: 0),
      original,
    ] {
      host.additionalSafeAreaInsets = extra
      until("overlay inside \(extra)") {
        let rect = host.safeAreaRect
        return host.safeAreaInsets.right == extra.right && host.safeAreaInsets.left == extra.left
          && host.safeAreaInsets.bottom == extra.bottom
          && host.safeAreaInsets.top == openingSafe.top + extra.top - original.top
          && frame(safe) == rect
          && frame(badge) == NSRect(x: rect.maxX - 77, y: rect.maxY - 62, width: 48, height: 46)
          && abs(frame(hero).height - (size.height - host.safeAreaInsets.top) / 2) <= 0.5
      }
      guard host.bounds.size == size, frame(surface) == host.bounds,
        mounted("map") === surface, mounted("badge") === badge,
        surface.isAccessibilityElement(), surface.accessibilityLabel() == "Map",
        badge.isAccessibilityElement(), badge.accessibilityLabel() == "Badges"
      else { fatalError("map moved or lost its controls at \(extra)") }
      let current = NSPoint(x: frame(badge).midX, y: frame(badge).midY)
      let center = NSPoint(x: size.width / 2, y: size.height / 2)
      click(surface, "M", at: previous == current ? center : previous ?? center)
      click(badge, "B", at: current)
      previous = current
    }
    backToInbox(from: "badge")
    if !window.isKeyWindow { window.becomeKey() }
    func conversation() {
      precondition(host.performAccessiblePress(find("open-30")!))
      until("inline Back") { mounted("inline-back") != nil && list.isHiddenOrHasHiddenAncestor }
    }
    conversation()
    guard let back = mounted("inline-back") as? SceneControlView, window.makeFirstResponder(back)
    else {
      fatalError("explicit focus on Back refused")
    }
    host.rebuildKeyViewLoopIfNeeded()
    let location = back.convert(NSPoint(x: back.bounds.midX, y: back.bounds.midY), to: nil)
    guard host.contentHit(at: location) === back else { fatalError("Back is covered") }
    func backEvent(_ type: NSEvent.EventType) -> NSEvent {
      NSEvent.mouseEvent(
        with: type, location: location, modifierFlags: [],
        timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
        context: nil, eventNumber: 1, clickCount: 1, pressure: type == .leftMouseDown ? 1 : 0)!
    }
    back.mouseDown(with: backEvent(.leftMouseDown))
    back.mouseUp(with: backEvent(.leftMouseUp))
    until("click Back") { find("inline-back") == nil && !list.isHiddenOrHasHiddenAncestor }
    guard host.views[rows] === list, find("open-30") != nil, abs(list.mainAxis().offset - 1200) < 1,
      window.firstResponder === host
    else {
      fatalError(
        "Back left offset \(list.mainAxis().offset), responder \(String(describing: window.firstResponder))"
      )
    }

    conversation()
    guard let order = mounted("reorder"), let first = mounted("first"), let last = mounted("last"),
      let inline = mounted("inline-back")
    else { fatalError("missing Tab controls") }
    func stroke(
      _ text: String, _ code: UInt16, _ target: NSWindow, _ modifiers: NSEvent.ModifierFlags = []
    ) -> NSEvent {
      NSEvent.keyEvent(
        with: .keyDown, location: .zero, modifierFlags: modifiers,
        timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: target.windowNumber,
        context: nil, characters: text, charactersIgnoringModifiers: text, isARepeat: false,
        keyCode: code)!
    }
    func sendKey(
      _ text: String, code: UInt16, to target: NSWindow, modifiers: NSEvent.ModifierFlags = []
    ) {
      target.sendEvent(stroke(text, code, target, modifiers))
    }
    func checkOrder(_ ranked: Bool) {
      // A new window or a removed editor can leave either responder at the root.
      for origin in [host, nil] {
        precondition(window.makeFirstResponder(origin))
        sendKey(ranked ? "\t" : "\u{19}", code: 48, to: window, modifiers: ranked ? [] : .shift)
        let target = ranked ? first : last
        precondition(window.firstResponder === target, "wrong Tab destination from the root")
        precondition(window.makeFirstResponder(origin))
        if ranked {
          window.selectNextKeyView(nil)
        } else {
          window.selectPreviousKeyView(nil)
        }
        precondition(window.firstResponder === target)
      }
      let expected = ranked ? [first, order, last] : [order, first, last]
      if ranked {
        precondition(host.nextKeyView === first)
      } else {
        precondition(window.makeFirstResponder(host))
        window.selectKeyView(preceding: host)
        precondition(window.firstResponder === last)
      }
      for (left, right) in zip(expected, expected.dropFirst()) {
        guard left.nextKeyView === right && right.previousKeyView === left else {
          fatalError("wrong Tab order with ranked=\(ranked)")
        }
      }
      precondition(window.makeFirstResponder(inline))
      window.selectKeyView(following: inline)
      guard window.firstResponder === first else { fatalError("Tab stuck on Back") }
      precondition(window.makeFirstResponder(inline))
      window.selectKeyView(preceding: inline)
      guard window.firstResponder === order else { fatalError("Shift-Tab stuck on Back") }
      precondition(window.makeFirstResponder(inline))
      window.selectNextKeyView(nil)
      guard window.firstResponder === first else { fatalError("next stuck on Back") }
      precondition(window.makeFirstResponder(inline))
      window.selectPreviousKeyView(nil)
      guard window.firstResponder === order else { fatalError("previous stuck on Back") }
    }
    checkOrder(false)
    for ranked in [true, false] {
      let before = host.keyLoopRebuildCount
      precondition(host.performAccessiblePress(find("reorder")!))
      until("tab ranks") {
        find("order").flatMap { host.snapshot?.text($0) } == (ranked ? "Ranked" : "Natural")
      }
      precondition(host.keyLoopRebuildCount == before)
      checkOrder(ranked)
      precondition(host.keyLoopRebuildCount == before + 1)
    }
    backToInbox(from: "detail")
    let originalAppearance = window.appearance
    window.appearance = NSAppearance(named: .darkAqua)
    let invoker = mounted("compose")!
    let tracker = host.trackingAreas.first { $0.owner as? SessionView === host }!
    func checkTracking(_ active: NSView, covered: NSView) {
      let areas = active.trackingAreas.filter { $0.owner as? SessionView === host }
      precondition(areas.count == 1 && areas.first === tracker)
      precondition(!covered.trackingAreas.contains(where: { $0.owner as? SessionView === host }))
    }
    precondition(window.makeFirstResponder(invoker), "Compose focus refused")
    let documentToolbar = window.toolbar
    let documentItems = documentToolbar?.items.map(\.label)
    precondition(documentItems == ["Layout"], "Inbox needs a document toolbar")
    precondition(host.performAccessiblePress(find("compose")!))
    until("compose sheet") { mounted("editor") != nil }
    let editor = mounted("editor")!
    let owner = ExactContentOwnerId(
      node: find("editor")!, generation: host.snapshot!.node(find("editor")!)!.generation)
    let allocation = NSRect(x: 0, y: 0, width: 438, height: 312)
    guard let paneWindow = editor.window, paneWindow.sheetParent === window,
      let pane = editor.superview as? AppRoutePane
    else { fatalError("Compose stayed in the document") }
    let parentInsets = host.additionalSafeAreaInsets
    precondition(!host.attachRoute(owner, to: AppRoutePane(frame: allocation)))
    precondition(
      window.toolbar === documentToolbar && window.toolbar?.items.map(\.label) == documentItems)
    precondition(macInputWindow(host) === paneWindow && paneWindow.title == "Compose")
    paneWindow.setContentSize(allocation.size)
    func checkEdges(_ top: CGFloat, _ size: CGSize) {
      until("local top \(top) in \(size)") {
        guard let local = host.snapshot?.node(find("local-top")!),
          let global = host.snapshot?.node(find("window-top")!)
        else { return false }
        return CGFloat(local.height) == top && CGFloat(global.height) == host.safeAreaInsets.top
          && editor.bounds.size == size
      }
    }
    for (local, parent) in [(CGFloat(22), CGFloat(0)), (22, 84), (0, 84), (35, 0)] {
      pane.additionalSafeAreaInsets = NSEdgeInsets(top: local, left: 0, bottom: 0, right: 0)
      paneWindow.layoutIfNeeded()
      var value = parentInsets
      value.top += parent
      host.additionalSafeAreaInsets = value
      window.layoutIfNeeded()
      precondition(pane.safeAreaInsets.top == local)
      checkEdges(local, allocation.size)
      precondition(editor.superview === pane && editor.window === paneWindow)
      let revision = host.snapshot!.header.revision
      precondition(host.routeOwners.update(host, owner, content: pane) == nil)
      host.take()
      precondition(host.snapshot!.header.revision == revision)
    }
    for cover in [false, true] {
      precondition(host.performAccessiblePress(find("sheet-fit")!))
      until("sheet follows cover \(cover)") {
        window.styleMask.contains(.fullSizeContentView) == cover
          && editor.frame == (cover ? pane.bounds : pane.safeAreaRect)
      }
      precondition(editor.window === paneWindow && pane.safeAreaInsets.top == 35)
    }
    // Drive the mounted report manually for one withdrawal. Otherwise a queued
    // layout can supply a fresh measurement before the worker publishes the clear.
    let automatic = pane.onLayout
    pane.onLayout = nil
    until("finish pending sheet measurements") { !host.routeSheets.probePending }
    host.reportRoute(owner, content: nil)
    checkEdges(host.safeAreaInsets.top, host.bounds.size)
    precondition(editor.superview === pane && editor.window === paneWindow)
    pane.onLayout = automatic
    pane.needsLayout = true
    paneWindow.layoutIfNeeded()
    checkEdges(pane.safeAreaInsets.top, allocation.size)

    // On release, detach before clearing so a deferred report loses its owner.
    precondition(host.detachRoute(owner, from: pane))
    host.reportRoute(owner, content: nil)
    checkEdges(host.safeAreaInsets.top, host.bounds.size)
    precondition(editor.window === window)
    precondition(host.attachRoute(owner, to: pane))
    host.reportRoute(owner, content: pane)
    checkEdges(pane.safeAreaInsets.top, allocation.size)
    precondition(editor.window === paneWindow)
    var stale = owner
    stale.generation &+= 1
    precondition(!host.detachRoute(stale, from: pane))
    precondition(!host.attachRoute(stale, to: pane))
    precondition(host.routeOwners.update(host, stale, content: nil) == nil)
    host.take()
    checkEdges(pane.safeAreaInsets.top, allocation.size)
    precondition(editor.superview === pane)
    // Hit the row in the sheet's own content coordinates after the two top insets diverge.
    let row = mounted("picker-row")!
    precondition(pane.bounds.height != host.bounds.height)
    let origin = row.convert(NSPoint(x: 18, y: 12), to: nil)
    precondition(pane.convert(origin, from: nil) == NSPoint(x: 238, y: 180))
    func mouse(_ type: NSEvent.EventType, dx: CGFloat = 0) {
      let event = NSEvent.mouseEvent(
        with: type, location: NSPoint(x: origin.x + dx, y: origin.y), modifierFlags: [],
        timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: paneWindow.windowNumber,
        context: nil, eventNumber: 1, clickCount: 1, pressure: type == .leftMouseUp ? 0 : 0.5)!
      precondition(
        event.windowNumber == paneWindow.windowNumber,
        "wrong receiver \(event.windowNumber) versus \(paneWindow.windowNumber)")
      paneWindow.sendEvent(event)
    }
    // Each check adds the next events to the ordered log.
    var observed = ""
    func expectMore(_ suffix: String) {
      observed += suffix
      until("sheet pointer \(observed)") {
        find("sheet-edges").flatMap { host.snapshot?.text($0) } == observed
      }
    }
    mouse(.leftMouseDown)
    mouse(.leftMouseUp)
    expectMore("DUP")
    mouse(.leftMouseDown)
    window.resignKey()
    let foreignUp = NSEvent.mouseEvent(
      with: .leftMouseUp, location: origin, modifierFlags: [],
      timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
      context: nil, eventNumber: 1, clickCount: 1, pressure: 0)!
    precondition(!host.pointerInput.route(host, foreignUp))
    mouse(.leftMouseDragged, dx: 180)
    expectMore("DMS")
    mouse(.leftMouseUp, dx: 180)
    expectMore("U")
    mouse(.leftMouseDown)
    mouse(.leftMouseDragged, dx: 180)
    paneWindow.resignKey()
    expectMore("DMSKU")
    paneWindow.becomeKey()
    func labels() -> [String] { paneWindow.toolbar?.items.map(\.label) ?? [] }
    func checkKeys(_ expected: String) {
      until("sheet keys \(expected)") {
        find("sheet-keys").flatMap { host.snapshot?.text($0) } == expected
      }
    }
    guard let field = (mounted("sheet-draft") as? SceneTextAreaScroll)?.textArea,
      paneWindow.makeFirstResponder(field)
    else { fatalError("cannot focus message") }
    let draft = field.string
    field.setSelectedRange(NSRange(location: (draft as NSString).length, length: 0))
    precondition(paneWindow.makeFirstResponder(nil))
    if macCoreOffMain {
      // Post without draining so X is still waiting when the sheet resigns.
      guard let session = host.session, let snapshot = host.snapshot else { fatalError() }
      let target = ExactSceneTarget(
        revision: snapshot.header.revision, node: owner.node, generation: owner.generation)
      precondition(
        host.shortcutInput.postKey(host, session, target, snapshot, stroke("/", 44, paneWindow)))
      sendKey("x", code: 7, to: paneWindow)
      precondition(host.shortcutInput.hasPendingKey)
      paneWindow.resignKey()
      precondition(!host.shortcutInput.hasPendingKey)
      paneWindow.becomeKey()
      until("discard typing when the sheet resigns") {
        paneWindow.firstResponder === field && macEditsSettled(host)
      }
      precondition(field.string == draft && paneWindow.makeFirstResponder(nil))
    }
    // The first characters can arrive before the worker focuses the editor.
    sendKey("/", code: 44, to: paneWindow)
    sendKey("j", code: 38, to: paneWindow)
    sendKey("k", code: 40, to: paneWindow)
    until("focus the sheet editor") { paneWindow.firstResponder === field }
    until("type into the sheet editor") {
      let keys = find("sheet-keys").flatMap { host.snapshot?.text($0) } ?? ""
      if !keys.isEmpty { fatalError("typing reached the sheet command handler: \(keys)") }
      return field.string == draft + "jk"
    }
    sendKey("\u{1B}", code: 53, to: paneWindow)
    sendKey("j", code: 38, to: paneWindow)
    checkKeys("Ej")
    precondition(paneWindow.firstResponder !== field && field.string == draft + "jk")
    checkProjection("save")
    precondition(labels().contains("Save"), "missing sheet action \(labels())")
    func button(_ owner: NSWindow, _ label: String) -> NSButton {
      owner.layoutIfNeeded()
      guard let toolbar = owner.toolbar, toolbar.isVisible,
        let control = toolbar.visibleItems?.first(where: { $0.label == label })?.view as? NSButton,
        control.window === owner, !control.isHiddenOrHasHiddenAncestor, !control.visibleRect.isEmpty
      else { fatalError("unreachable toolbar control \(label)") }
      return control
    }
    mouse(.leftMouseDown)
    expectMore("D")
    precondition(host.performAccessiblePress(find("review-send")!))
    until("background confirmation") { appOpenDialogsCount(host) == 1 }
    guard let overlay = mounted("review-dialog")?.superview?.superview,
      overlay.superview === pane, overlay.frame == pane.bounds,
      macInputWindow(host) === paneWindow
    else { fatalError("dialog covered the document") }
    precondition(host.performAccessiblePress(find("cancel-send")!))
    until("background confirmation dismissed") { appOpenDialogsCount(host) == 0 }
    precondition(overlay.superview == nil)
    // An intervening modal invalidates capture even when it shares the pane.
    mouse(.leftMouseUp)
    mouse(.leftMouseDown)
    mouse(.leftMouseUp)
    expectMore("DUP")
    if !macCoreOffMain {
      // The last pan delta opens a dialog synchronously during mouse up.
      mouse(.leftMouseDown)
      mouse(.leftMouseDragged, dx: 180)
      mouse(.leftMouseUp, dx: 201)
      until("pan confirmation") { appOpenDialogsCount(host) == 1 }
      precondition(host.performAccessiblePress(find("cancel-send")!))
      until("pan confirmation dismissed") { appOpenDialogsCount(host) == 0 }
      mouse(.leftMouseDown)
      mouse(.leftMouseUp)
      expectMore("DMSADUP")
    }
    func checkPresentation(_ ok: Bool, _ line: Int = #line) {
      if !ok {
        fatalError(
          "Presentation failed at \(line), sheet toolbar \(labels()), title \(paneWindow.title), focus \(String(describing: paneWindow.firstResponder))"
        )
      }
    }
    mouse(.leftMouseDown)
    expectMore("D")
    let opener = mounted("open-proof")!
    checkPresentation(paneWindow.makeFirstResponder(opener))
    checkPresentation(host.performAccessiblePress(find("open-proof")!))
    until("full pane proof") {
      guard let id = find("proof-top") else { return false }
      return mounted("proof")?.bounds.size == allocation.size
        && host.snapshot?.node(id)?.height == Float(pane.safeAreaInsets.top)
    }
    let proof = mounted("proof")!
    checkPresentation(proof.superview === pane && paneWindow.sheetParent === window)
    checkPresentation(editor.isHidden && !proof.isHidden && !list.isHiddenOrHasHiddenAncestor)
    checkPresentation(labels() == ["Finish"] && paneWindow.title == "Proof")
    let proofSize = NSSize(width: 412, height: 301)
    paneWindow.setContentSize(proofSize)
    pane.additionalSafeAreaInsets = NSEdgeInsets(top: 23, left: 0, bottom: 0, right: 0)
    paneWindow.layoutIfNeeded()
    until("resize while covering compose") {
      proof.bounds.size == proofSize && host.snapshot?.node(find("proof-top")!)?.height == 23
    }
    checkPresentation(host.performAccessiblePress(find("open-page")!))
    until("push within proof") { mounted("page")?.bounds.size == proofSize }
    checkPresentation(proof.isHidden && editor.isHidden && mounted("page")?.superview === pane)
    checkPresentation(labels() == ["Back"] && appToolbarBack(host)?.id == find("proof-back"))
    checkPresentation(host.performAccessiblePress(find("open-options")!))
    until("options over proof page") { mounted("options")?.window?.sheetParent === paneWindow }
    let options = mounted("options")!.window!
    checkPresentation(
      options.title == "Options" && options.toolbar?.items.map(\.label) == ["Close"])
    checkPresentation(!mounted("page")!.isHidden && macInputWindow(host) === options)
    func checkSheetScroll() {
      guard let content = options.contentView as? AppRoutePane,
        let choices = mounted("options-list") as? SceneScrollView, let id = find("options-list")
      else { fatalError("missing sheet scroll view") }
      until("options list at rest") {
        options.layoutIfNeeded()
        return choices.bounds.size == content.bounds.size
          && clearance(host.snapshot!.header.revision, id)?.padding.top == 96
      }
      precondition(!choices.automaticallyAdjustsContentInsets)
      choices.contentView.scroll(to: NSPoint(x: 0, y: 160))
      choices.reflectScrolledClipView(choices.contentView)
      options.layoutIfNeeded()
      let origin = choices.contentView.bounds.origin
      precondition(origin.y == 160)
      let stable = host.snapshot!.header.revision
      for depth in [CGFloat(18), 46, 12, 0] {
        content.additionalSafeAreaInsets = NSEdgeInsets(top: depth, left: 0, bottom: 0, right: 0)
        options.layoutIfNeeded()
        precondition(choices.contentView.bounds.origin == origin, "sheet moved before measurement")
        // Check the scheduled measurement before a later scroll report
        // can take another turn and apply clearance as a side effect.
        var checked = false
        if !macCoreOffMain {
          DispatchQueue.main.async {
            let value = clearance(stable, id)
            guard value?.credit.top == Float(depth), choices.scrollerInsets.top == depth,
              choices.contentInsets.top == 0
            else { fatalError("stale sheet insets at \(depth)") }
            checked = true
          }
        }
        until("sheet scroll credit at \(depth)") {
          options.layoutIfNeeded()
          return (macCoreOffMain || checked) && choices.safeAreaInsets.top == depth
            && clearance(host.snapshot!.header.revision, id)?.credit.top == Float(depth)
            && choices.scrollerInsets.top == depth && choices.contentInsets.top == 0
        }
        precondition(host.snapshot!.header.revision == stable, "sheet padding moved the rows")
        precondition(
          choices.contentView.bounds.origin == origin, "sheet moved the reading position")
      }
      // Keep the row in place across the padding minimum. Only a reader
      // already at the end follows the end as the window changes height.
      let clip = choices.contentView
      let end = clip.scrollRange.maxY
      let initial = content.bounds.size
      for start in [CGFloat(0), end - 4, end, origin.y] {
        clip.scroll(to: CGPoint(x: 0, y: start))
        choices.reflectScrolledClipView(clip)
        for (depth, shrink) in [(CGFloat(124), CGFloat(0)), (160, 48), (82, 16), (0, 0)] {
          let size = CGSize(width: initial.width, height: initial.height - shrink)
          options.setContentSize(size)
          content.additionalSafeAreaInsets = NSEdgeInsets(top: depth, left: 0, bottom: 0, right: 0)
          let padding = max(96, depth)
          until("sheet top padding \(padding) for \(depth)") {
            options.layoutIfNeeded()
            let value = clearance(host.snapshot!.header.revision, id)
            return choices.bounds.size == size && value?.padding.top == Float(padding)
              && value?.credit.top == Float(depth)
              && choices.scrollerInsets.top == depth && choices.contentInsets.top == 0
          }
          let shift = padding - 96
          precondition(
            clip.scrollRange.maxY == end + shift + shrink,
            "sheet range \(clip.scrollRange) at \(depth)")
          let expected = start == end ? clip.scrollRange.maxY : start == 0 ? 0 : start + shift
          precondition(
            clip.bounds.minY == expected,
            "sheet at \(depth) moved \(start) to \(clip.bounds.minY), expected \(expected)")
        }
      }
      let windowTop = host.safeAreaInsets.top
      for visible in [false, true] {
        documentToolbar?.isVisible = visible
        until("document toolbar visibility \(visible) under nested sheet") {
          guard let global = find("options-window-top").flatMap({ host.snapshot?.node($0) })
          else { return false }
          let top = host.safeAreaInsets.top
          return (visible ? top == windowTop : top < windowTop) && CGFloat(global.height) == top
        }
        precondition(window.toolbar === documentToolbar && options.sheetParent === paneWindow)
        precondition(choices.contentView.bounds.origin == origin && choices.scrollerInsets.top == 0)
        precondition(pane.safeAreaInsets.top == 23)
      }
    }
    checkSheetScroll()
    let child = options.contentView!
    let nestedEdges = NSEdgeInsets(top: 31, left: 17, bottom: 9, right: 13)
    child.additionalSafeAreaInsets = nestedEdges
    options.layoutIfNeeded()
    until("nested sheet clearance") {
      (mounted("options-list") as? SceneScrollView)?.scrollerInsets.top == 31
    }
    precondition(NSEdgeInsetsEqual(child.safeAreaInsets, nestedEdges))
    precondition(pane.safeAreaInsets.top == 23)
    for cover in [false, true] {
      precondition(host.performAccessiblePress(find("options-fit")!))
      until("nested sheets follow cover \(cover)") {
        options.layoutIfNeeded()
        return window.styleMask.contains(.fullSizeContentView) == cover
          && mounted("page")?.frame == (cover ? pane.bounds : pane.safeAreaRect)
          && mounted("options")?.frame == (cover ? child.bounds : child.safeAreaRect)
      }
      precondition(options.sheetParent === paneWindow && paneWindow.sheetParent === window)
      let scroll = mounted("options-list") as! SceneScrollView
      let button = mounted("options-fit")!
      let screenFrame = options.convertToScreen(button.convert(button.bounds, to: nil))
      let hit = host.contentHit(
        at: button.convert(NSPoint(x: button.bounds.midX, y: button.bounds.midY), to: nil))
      precondition(
        scroll.contentView.scrollRange.width == 0, "vertical sheet gained sideways travel")
      precondition(scroll.contentView.scrollPosition.y == 160, "fit moved the reader")
      precondition(scroll.scrollerInsets.left == (cover ? nestedEdges.left : 0))
      precondition(scroll.scrollerInsets.right == (cover ? nestedEdges.right : 0))
      precondition(button.accessibilityFrame() == screenFrame)
      precondition(hit === button)
    }
    // With no side clearance, only the viewport resizes. The document
    // stays the same size, even while the legal end moves twice.
    child.additionalSafeAreaInsets = NSEdgeInsets(top: 31, left: 0, bottom: 9, right: 0)
    let reader = mounted("options-list") as! SceneScrollView
    let clip = reader.contentView
    until("vertical sheet clearance") {
      options.layoutIfNeeded()
      return reader.scrollerInsets.left == 0 && clip.scrollRange.width == 0
        && reader.documentView?.frame.width == child.bounds.width
    }
    let document = reader.documentView!.frame.size
    let end = clip.scrollRange.maxY
    for start in [end - 4, end] {
      clip.scroll(to: CGPoint(x: 0, y: start))
      reader.reflectScrolledClipView(clip)
      precondition(clip.bounds.minY == start)
      for cover in [false, true] {
        precondition(host.performAccessiblePress(find("options-fit")!))
        until("vertical fit \(cover)") {
          options.layoutIfNeeded()
          return reader.frame.size == (cover ? child.bounds : child.safeAreaRect).size
            && reader.contentInsets.bottom == (cover ? 9 : 0)
        }
        precondition(
          mounted("options-list") === reader && reader.documentView!.frame.size == document)
        precondition(clip.scrollRange.maxY == (cover ? end : end + 31))
        let expected = start == end ? clip.scrollRange.maxY : start
        precondition(
          clip.bounds.minY == expected,
          "fit moved \(start) to \(clip.bounds.minY), expected \(expected)")
      }
    }
    options.cancelOperation(nil)
    until("proof page restored") {
      options.sheetParent == nil && macInputWindow(host) === paneWindow
    }
    checkPresentation(host.performNavigationBack())
    until("proof restored") { find("page") == nil && !proof.isHidden && labels() == ["Finish"] }
    button(paneWindow, "Finish").performClick(nil)
    until("editor after proof") { find("proof") == nil && !editor.isHidden && labels() == ["Save"] }
    checkPresentation(editor.superview === pane && paneWindow.title == "Compose")
    checkEdges(23, proofSize)
    checkPresentation(paneWindow.firstResponder === opener)
    paneWindow.setContentSize(allocation.size)
    paneWindow.layoutIfNeeded()
    checkEdges(23, allocation.size)
    // Restoring the same row after a fullscreen route cannot revive the old press.
    mouse(.leftMouseUp)
    mouse(.leftMouseDown)
    mouse(.leftMouseUp)
    expectMore("DUP")
    let save = button(paneWindow, "Save")
    precondition(host.performAccessiblePress(find("choose")!))
    until("address") { mounted("address") != nil }
    guard editor.isHidden, !labels().contains("Save"), labels().contains("Accept") else {
      fatalError("covered modal page hidden=\(editor.isHidden), toolbar \(labels())")
    }
    let address = mounted("address")!
    let addressKey = ExactContentOwnerId(
      node: find("address")!, generation: host.snapshot!.node(find("address")!)!.generation)
    let pixel = mounted("pixel")!
    precondition(address.window === paneWindow && address.superview === pane)
    precondition(paneWindow.title == "Address")
    let attached = pixel.frame
    precondition(host.detachRoute(addressKey, from: pane))
    let beforeMove = pixel.frame
    let scale = PixelGrid(scale: host.textScale)
    let localX = scale.snap(0.3125)
    precondition(
      beforeMove.minX != localX,
      "need fractional offset \(address.frame) \(beforeMove) \(host.textScale)")
    precondition(host.attachRoute(addressKey, to: pane))
    precondition(pixel.frame.minX == localX, "old pixel origin after attach")
    precondition(attached == pixel.frame, "wrong initial sheet origin")
    until("address allocation") { address.bounds.size == pane.bounds.size }
    precondition(editor.isHidden && editor.superview === pane)
    precondition(labels().contains("Back"))
    let lock = mounted("lock")!
    precondition(paneWindow.makeFirstResponder(lock), "Lock focus refused")
    sendKey("j", code: 38, to: paneWindow)
    checkKeys("EjAj")
    func checkCapture(_ content: NSView, dark: Bool? = nil) {
      let url = FileManager.default.temporaryDirectory.appendingPathComponent(
        "\(UUID().uuidString).png")
      defer { try? FileManager.default.removeItem(at: url) }
      do {
        // Sample the authored red and blue in sRGB regardless of the display profile.
        let original = content.window?.colorSpace
        if dark != nil { content.window?.colorSpace = .sRGB }
        defer { if dark != nil { content.window?.colorSpace = original } }
        _ = try host.captureSnapshotPNG(to: url)
        let data = try Data(contentsOf: url)
        let size = content.convertToBacking(content.bounds).integral.size
        guard let image = NSBitmapImageRep(data: data),
          image.pixelsWide == Int(size.width), image.pixelsHigh == Int(size.height)
        else { fatalError("snapshot did not capture the active content at \(size)") }
        if let dark {
          guard
            let pixel = image.colorAt(x: image.pixelsWide / 2, y: image.pixelsHigh / 2)?
              .usingColorSpace(.sRGB),
            pixel.alphaComponent > 0.9,
            (dark ? pixel.blueComponent : pixel.redComponent) > 0.9,
            (dark ? pixel.redComponent : pixel.blueComponent) < 0.1
          else { fatalError("confirmation did not render the active window appearance") }
        }
      } catch { fatalError("navigation capture failed \(error)") }
    }
    let oldBack = paneWindow.toolbar!.items.first!
    var opened = false
    host.runProbeScriptAsync("press:confirm-link") { _ in
      guard let page = mounted("confirmation"), let content = page.superview as? AppRoutePane,
        content.bounds.size == allocation.size, page.bounds.size == content.bounds.size
      else {
        fatalError(
          "script saw the sheet before local placement \(String(describing: mounted("confirmation")?.bounds))"
        )
      }
      checkCapture(content, dark: true)
      opened = true
    }
    until("nested sheet") { opened }
    let confirmation = mounted("confirmation")!
    guard let inner = confirmation.window, inner.sheetParent === paneWindow,
      let nested = confirmation.superview as? AppRoutePane
    else { fatalError("Missing nested sheet") }
    precondition(macInputWindow(host) === inner && inner.title == "Confirm address")
    precondition(inner.toolbar?.items.map(\.label) == ["Close"])
    checkTracking(nested, covered: pane)
    precondition(inner.makeFirstResponder(nil))
    sendKey("j", code: 38, to: paneWindow)
    sendKey("j", code: 38, to: inner)
    checkKeys("EjAjCj")
    let beforeHandled = host.keyLoopRebuildCount
    sendKey("\t", code: 48, to: inner)
    checkKeys("EjAjCjCTab")
    precondition(inner.firstResponder === inner && host.keyLoopRebuildCount == beforeHandled)
    checkProjection("close-confirmation")
    inner.setContentSize(NSSize(width: 272, height: 172))
    inner.layoutIfNeeded()
    until("nested allocation") { confirmation.bounds.size == NSSize(width: 272, height: 172) }
    guard pane.effectiveAppearance.name == .darkAqua, nested.effectiveAppearance.name == .darkAqua
    else { fatalError("route sheet lost the document appearance") }
    checkCapture(nested, dark: true)
    window.appearance = NSAppearance(named: .aqua)
    guard pane.effectiveAppearance.name == .aqua, nested.effectiveAppearance.name == .aqua
    else { fatalError("open sheets missed the appearance change") }
    checkCapture(nested, dark: false)
    window.appearance = nil
    precondition(paneWindow.appearance == nil && inner.appearance == nil)
    precondition(!host.attachRoute(owner, to: nested))
    precondition(!host.detachRoute(owner, from: nested))
    precondition(address.superview === pane && editor.superview === pane)
    precondition(labels().contains("Accept") && !labels().contains("Close"))
    _ = button(inner, "Close")
    _ = NSApp.sendAction(oldBack.action!, to: oldBack.target, from: oldBack)
    precondition(macInputWindow(host) === inner)
    sendKey("\u{1B}", code: 53, to: inner)
    var captured = false
    host.runProbeScriptAsync("") { _ in
      precondition(inner.sheetParent == nil && macInputWindow(host) === paneWindow)
      checkCapture(pane)
      captured = true
    }
    until("restore address") {
      guard captured else { return false }
      return find("confirmation") == nil && inner.sheetParent == nil
        && macInputWindow(host) === paneWindow
    }
    precondition(address.superview === pane && editor.superview === pane)
    window.appearance = NSAppearance(named: .darkAqua)
    precondition(pane.effectiveAppearance.name == .darkAqua && inner.appearance == nil)
    window.appearance = originalAppearance
    checkTracking(pane, covered: nested)
    precondition(paneWindow.firstResponder === lock, "Lost focus after nested sheet")
    sendKey("j", code: 38, to: paneWindow)
    checkKeys("EjAjCjCTabAj")
    precondition(mounted("address") === address && labels().contains("Accept") && editor.isHidden)
    let visit = host.snapshot!.entries.first { $0.node == addressKey.node }!.visit

    // A generation-only replacement retains its entry and removes the old node.
    // Supply the prior attachment and the removal that precedes this snapshot.
    let prior = addressKey.generation &- 1
    let key = UInt64(prior) << 32 | UInt64(addressKey.node)
    func applyRemoval(_ table: SceneTable, _ value: UInt64) {
      let removal = ExactSceneRemoval(key: value, table: table.rawValue)
      _ = [removal].withUnsafeBufferPointer { rows in
        host.routeRoots.update(host, host.snapshot!, entriesChanged: false, removals: rows)
      }
    }
    applyRemoval(.paint, UInt64(addressKey.node))
    applyRemoval(.node, UInt64(find("lock")!))
    precondition(!host.routeSheets.transitioning, "unrelated removal reconciled sheets")
    host.routeOwners.mounts[addressKey.node] = .init(generation: prior, pane: pane)
    address.removeFromSuperview()
    applyRemoval(.node, key)
    host.routeSheets.settle(host)
    guard host.routeOwners.pane(addressKey.node, addressKey.generation) === pane,
      address.superview === pane, address.window === paneWindow
    else { fatalError("replacement without an entry delta lost its sheet") }
    let resized = NSSize(width: 410, height: 285)
    paneWindow.setContentSize(resized)
    paneWindow.layoutIfNeeded()
    until("replacement allocation") { address.bounds.size == resized }
    paneWindow.setContentSize(allocation.size)
    paneWindow.layoutIfNeeded()
    until("restore replacement allocation") { address.bounds.size == allocation.size }
    precondition(paneWindow.makeFirstResponder(lock))
    sendKey(" ", code: 49, to: paneWindow)
    until("disabled modal Back") { appToolbarBack(host)?.enabled == false }
    paneWindow.toolbar?.validateVisibleItems()
    guard let item = paneWindow.toolbar?.items.first, item.label == "Back", !item.isEnabled,
      appToolbarBack(host)?.id == find("cancel"), !host.performNavigationBack()
    else { fatalError("disabled modal Back left the address picker") }
    precondition(host.performAccessiblePress(find("lock")!))
    until("enabled modal Back") { appToolbarBack(host)?.enabled == true }
    checkKeys("EjAjCjCTabAj")
    paneWindow.toolbar?.validateVisibleItems()
    precondition(paneWindow.toolbar?.items.first === item && item.isEnabled)
    let retiredAccept = button(paneWindow, "Accept")
    precondition(host.performAccessiblePress(find("use-recent")!))
    until("replace the address page") {
      mounted("recent")?.bounds.size == allocation.size && find("address") == nil
    }
    let recent = mounted("recent")!
    let recentID = find("recent")!
    guard let replacement = host.snapshot!.entries.first(where: { $0.visit == visit }),
      recentID != addressKey.node, replacement.node == recentID, recent.superview === pane,
      recent.window === paneWindow,
      address.window == nil, host.routeOwners.pane(addressKey.node, addressKey.generation) == nil,
      paneWindow.title == "Recent", labels().contains("All"), !labels().contains("Accept")
    else { fatalError("same visit failed to transfer the address page") }
    precondition(
      host.routeOwners.pane(recentID, host.snapshot!.node(recentID)!.generation) === pane)
    precondition(host.routeOwners.update(host, addressKey, content: nil) == nil)
    _ = NSApp.sendAction(retiredAccept.action!, to: retiredAccept.target, from: retiredAccept)
    paneWindow.setContentSize(resized)
    pane.additionalSafeAreaInsets = NSEdgeInsets(top: 17, left: 0, bottom: 0, right: 0)
    paneWindow.layoutIfNeeded()
    until("resize the new page in the original sheet") {
      guard let top = find("recent-top") else { return false }
      return recent.bounds.size == resized && host.snapshot?.node(top)?.height == 17
    }
    let orderButton = mounted("recent-order")!
    let skipped = mounted("recent-skip")!
    let choose = mounted("recent-first")!
    let done = mounted("recent-last")!
    func checkSheetOrder(_ ranked: Bool) {
      let head = ranked ? choose : orderButton
      let middle = ranked ? orderButton : choose
      let rebuilds = host.keyLoopRebuildCount
      precondition(paneWindow.makeFirstResponder(nil))
      sendKey("\t", code: 48, to: paneWindow)
      precondition(paneWindow.firstResponder === head, "Tab did not enter the sheet in order")
      sendKey("\t", code: 48, to: paneWindow)
      precondition(paneWindow.firstResponder === middle, "wrong second Tab (ranked=\(ranked))")
      sendKey("\u{19}", code: 48, to: paneWindow, modifiers: .shift)
      precondition(paneWindow.firstResponder === head)
      precondition(paneWindow.makeFirstResponder(nil))
      let strip = mounted("sheet-strip") as! SceneScrollView
      let list = mounted("sheet-list") as! SceneScrollView
      strip.moveClip(to: .zero)
      list.moveClip(to: .zero)
      precondition(done.convert(done.bounds, to: strip).minX >= strip.bounds.maxX)
      precondition(done.convert(done.bounds, to: list).minY >= list.bounds.maxY)
      // A focus change must not move one list under a gesture in the other.
      for moving in [list, strip] {
        let center = NotificationCenter.default
        center.post(name: NSScrollView.willStartLiveScrollNotification, object: moving)
        precondition(moving.isLiveScrolling)
        let stripOrigin = strip.contentView.bounds.origin
        let listOrigin = list.contentView.bounds.origin
        sendKey("\u{19}", code: 48, to: paneWindow, modifiers: .shift)
        precondition(paneWindow.firstResponder === done, "a live scroll blocked focus")
        precondition(
          strip.contentView.bounds.origin == stripOrigin
            && list.contentView.bounds.origin == listOrigin,
          "Shift-Tab moved a nested sheet list during live scrolling")
        center.post(name: NSScrollView.didEndLiveScrollNotification, object: moving)
        precondition(!moving.isLiveScrolling && paneWindow.makeFirstResponder(nil))
      }
      sendKey("\u{19}", code: 48, to: paneWindow, modifiers: .shift)
      precondition(paneWindow.firstResponder === done, "Shift-Tab missed the last control")
      for port in [strip, list] {
        guard port.bounds.contains(done.convert(done.bounds, to: port)) else {
          fatalError("Shift-Tab left Done outside its scroll view")
        }
      }
      let point = done.convert(NSPoint(x: done.bounds.midX, y: done.bounds.midY), to: nil)
      guard let hit = host.contentHit(at: point), hit.isDescendant(of: done) else {
        fatalError("Done must receive the pointer after Shift-Tab")
      }
      let center = NotificationCenter.default
      center.post(name: NSScrollView.willStartLiveScrollNotification, object: list)
      host.currentCursor = .crosshair
      host.updatePointerTarget(windowPoint: point, resting: true)
      precondition(
        host.currentCursor == .crosshair, "moving the outer list changed a resting cursor")
      host.updatePointerTarget(windowPoint: point)
      precondition(host.currentCursor != .crosshair, "motion did not update the cursor")
      center.post(name: NSScrollView.didEndLiveScrollNotification, object: list)
      host.currentCursor = .crosshair
      host.updatePointerTarget(windowPoint: point, resting: true)
      precondition(host.currentCursor != .crosshair, "a settled list kept the old cursor")
      paneWindow.selectNextKeyView(nil)
      precondition(paneWindow.firstResponder === head)
      paneWindow.selectPreviousKeyView(nil)
      precondition(paneWindow.firstResponder === done)
      precondition(paneWindow.makeFirstResponder(nil))
      paneWindow.selectNextKeyView(nil)
      precondition(paneWindow.firstResponder === head)
      precondition(paneWindow.makeFirstResponder(nil))
      paneWindow.selectPreviousKeyView(nil)
      precondition(paneWindow.firstResponder === done)
      precondition(paneWindow.makeFirstResponder(skipped))
      paneWindow.selectNextKeyView(nil)
      precondition(paneWindow.firstResponder === choose)
      precondition(paneWindow.makeFirstResponder(skipped))
      paneWindow.selectPreviousKeyView(nil)
      precondition(paneWindow.firstResponder === orderButton)
      precondition(host.keyLoopRebuildCount == rebuilds + 1)
    }
    checkSheetOrder(false)
    let beforeRank = host.keyLoopRebuildCount
    precondition(host.performAccessiblePress(find("recent-order")!))
    until("changed sheet ranks") {
      find("recent-mode").flatMap { host.snapshot?.text($0) } == "Ranked"
    }
    precondition(host.keyLoopRebuildCount == beforeRank)
    checkSheetOrder(true)
    let pad = mounted("sheet-pad")!
    let point = pad.convert(NSPoint(x: 14, y: 9), to: nil)
    func checkPointer(_ expected: String) {
      until("sheet pointer sequence \(expected)") {
        find("sheet-pointer").flatMap { host.snapshot?.text($0) } == expected
      }
    }
    guard host.contentHit(at: point) === pad else { fatalError("Sheet hit tested the document") }
    checkTracking(pane, covered: host)
    let motion = NSEvent.mouseEvent(
      with: .mouseMoved, location: point, modifierFlags: [],
      timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: paneWindow.windowNumber,
      context: nil, eventNumber: 1, clickCount: 0, pressure: 0)!
    (tracker.owner as? SessionView)?.mouseMoved(with: motion)
    precondition(host.hoveredNode == find("sheet-pad"))
    checkPointer("E")
    precondition(host.currentCursor == .resizeLeftRight)
    for type in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
      let event = NSEvent.mouseEvent(
        with: type, location: point, modifierFlags: [],
        timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: paneWindow.windowNumber,
        context: nil, eventNumber: 1, clickCount: 1, pressure: type == .leftMouseDown ? 0.5 : 0)!
      paneWindow.sendEvent(event)
    }
    let y = Int(pane.convert(point, from: nil).y)
    checkPointer("ED14/9/\(y)U")
    host.updatePointerTarget(windowPoint: .zero)
    checkPointer("ED14/9/\(y)UL")
    button(paneWindow, "All").performClick(nil)
    until("return to all addresses") {
      mounted("address")?.bounds.size == resized && find("recent") == nil
    }
    guard let restored = find("address"), restored != addressKey.node,
      host.snapshot!.entries.first(where: { $0.visit == visit })?.node == restored,
      let current = host.snapshot!.node(restored),
      host.routeOwners.pane(restored, current.generation) === pane,
      mounted("address")?.window === paneWindow, recent.window == nil
    else { fatalError("returning to all addresses lost the sheet") }
    precondition(paneWindow.title == "Address" && labels().contains("Accept"))
    paneWindow.setContentSize(allocation.size)
    paneWindow.layoutIfNeeded()
    until("restore allocation for all addresses") {
      mounted("address")?.bounds.size == allocation.size
    }
    paneWindow.cancelOperation(nil)
    until("restore sheet") { find("address") == nil && !editor.isHidden }
    precondition(mounted("editor") === editor && labels().contains("Save"))
    precondition(editor.superview === pane && editor.window === paneWindow)
    checkEdges(pane.safeAreaInsets.top, allocation.size)
    let currentSave = button(paneWindow, "Save")
    precondition(currentSave.isEnabled, "Covered header disabled its own Save action")
    currentSave.performClick(nil)
    until("close sheet") {
      find("editor") == nil && !list.isHiddenOrHasHiddenAncestor && paneWindow.sheetParent == nil
        && macInputWindow(host) === window
    }
    precondition(
      window.toolbar === documentToolbar && window.toolbar?.items.map(\.label) == documentItems)
    precondition(window.firstResponder === invoker, "Lost focus on sheet return")
    checkCapture(host)
    precondition(host.performAccessiblePress(find("compose")!))
    until("new sheet") { mounted("editor")?.window?.sheetParent === window }
    let dialogs = MacDialogHost(background: false)
    dialogs.host = host
    host.dialogHostStorage = dialogs
    let reopened = mounted("editor")!.window!
    precondition(reopened !== paneWindow)
    save.performClick(nil)
    paneWindow.cancelOperation(nil)
    precondition(macInputWindow(host) === reopened)
    precondition(host.performAccessiblePress(find("review-send")!))
    until("dialog on the reopened sheet") {
      mounted("send-message")?.window?.sheetParent === reopened
    }
    let review = mounted("send-message")!.window!
    precondition(macInputWindow(host) === review)
    precondition(host.performAccessiblePress(find("send-message")!))
    until("replace after confirmation") {
      if review.sheetParent === reopened {
        guard reopened.sheetParent === window else {
          fatalError("presenter dismissed before dialog")
        }
      }
      return mounted("receipt")?.window?.sheetParent === window
    }
    let receipt = mounted("receipt")!.window!
    guard review.sheetParent == nil && reopened.sheetParent == nil && receipt !== reopened else {
      fatalError("replacement appeared before the native dialog and its presenter closed")
    }
    precondition(macInputWindow(host) === receipt && receipt.title == "Sent")
    receipt.cancelOperation(nil)
    until("dismiss new sheet") { find("receipt") == nil && macInputWindow(host) === window }
    checkTracking(host, covered: pane)
    let previewLink = mounted("open-preview")!
    checkPresentation(window.makeFirstResponder(previewLink))
    checkPresentation(host.performAccessiblePress(find("open-preview")!))
    until("document preview") { mounted("preview")?.window === window }
    let preview = mounted("preview")!
    checkPresentation(host.performAccessiblePress(find("open-tools")!))
    until("tools presented") { mounted("tools")?.window != nil }
    guard let tools = mounted("tools"), let sheet = tools.window,
      sheet.sheetParent === window, macInputWindow(host) === sheet,
      let content = sheet.contentView as? AppRoutePane
    else { fatalError("Sheet over a fullscreen route lost its native window") }
    checkPresentation(!preview.isHiddenOrHasHiddenAncestor && list.isHiddenOrHasHiddenAncestor)
    checkPresentation(window.toolbar?.items.map(\.label) == ["Finish"])
    checkPresentation(sheet.toolbar?.items.map(\.label) == ["Close"])
    sheet.setContentSize(allocation.size)
    content.additionalSafeAreaInsets = NSEdgeInsets(top: 19, left: 0, bottom: 0, right: 0)
    sheet.layoutIfNeeded()
    until("local tools safe area") {
      tools.bounds.size == allocation.size && host.snapshot?.node(find("tool-top")!)?.height == 19
    }
    sheet.cancelOperation(nil)
    until("back to preview") { sheet.sheetParent == nil && macInputWindow(host) === window }
    checkPresentation(mounted("preview") === preview && list.isHiddenOrHasHiddenAncestor)
    button(window, "Finish").performClick(nil)
    until("back to inbox") { find("preview") == nil && !list.isHiddenOrHasHiddenAncestor }
    checkPresentation(window.toolbar?.items.map(\.label) == documentItems)
    checkPresentation(window.firstResponder === previewLink)
    checkPresentation(host.performAccessiblePress(find("open-preview")!))
    until("second preview") { mounted("preview")?.window === window }
    checkPresentation(host.performAccessiblePress(find("ask-finish")!))
    until("confirm finish") { mounted("confirm-finish")?.window?.sheetParent === window }
    let dialog = mounted("confirm-finish")!.window!
    checkPresentation(host.performAccessiblePress(find("confirm-finish")!))
    until("return after native dialog") {
      find("preview") == nil && dialog.sheetParent == nil && !host.routeSheets.transitioning
    }
    guard window.firstResponder === previewLink else {
      fatalError("Dialog dismissal lost focus on the preview link")
    }
    print("Checked list navigation, window cover, toolbar clearance, overlay hits and Back")
  }
}
