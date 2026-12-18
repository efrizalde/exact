private final class RecycledChoice: SceneControlView {
  var reads = 0
  var writes = 0
  override func isAccessibilitySelected() -> Bool {
    reads += 1
    return super.isAccessibilitySelected()
  }
  override func accessibilityValue() -> Any? {
    reads += 1
    return super.accessibilityValue()
  }
  override func setAccessibilitySelected(_ selected: Bool) {
    writes += 1
    super.setAccessibilitySelected(selected)
  }
  override func setAccessibilityValue(_ value: Any?) {
    writes += 1
    super.setAccessibilityValue(value)
  }
}

extension ExactMacAppDelegate {
  @MainActor func exerciseWindow() {
    applicationDidFinishLaunching(Notification(name: NSApplication.didFinishLaunchingNotification))
    guard let window, let host = sessionView, let scene = host.snapshot else {
      fatalError("missing product window")
    }
    window.layoutIfNeeded()
    func choice(_ title: String) -> SceneControlView {
      let id = scene.order.first { scene.name($0) == title && host.views[$0] is SceneControlView }!
      return host.views[id] as! SceneControlView
    }
    func progress(_ title: String, _ role: NSAccessibility.Role) -> SceneProgressView {
      guard let id = scene.order.first(where: { scene.name($0) == title }),
        let view = host.views[id] as? SceneProgressView,
        view.isAccessibilityElement(), view.accessibilityRole() == role,
        view.accessibilityLabel() == title,
        !view.subviews.contains(where: { $0.isAccessibilityElement() })
      else { fatalError("expected one accessible progress indicator for \(title)") }
      return view
    }
    let spinner = progress("Loading reviews", .busyIndicator)
    precondition(spinner.accessibilityValue() == nil)
    let upload = progress("Upload", .progressIndicator)
    precondition(upload.accessibilityMinValue() as? Double == 0)
    precondition(upload.accessibilityMaxValue() as? Double == 1)
    precondition(upload.accessibilityValue() as? Double == 0.4)
    precondition(choice("Upload more").accessibilityPerformPress())
    precondition(progress("Upload", .progressIndicator).accessibilityValue() as? Double == 0.8)
    let all = choice("All")
    let open = choice("Open")
    let sort = choice("Sort by price")
    func checkChoice(_ view: SceneControlView, _ expected: Bool) {
      guard (view.accessibilityValue() as? NSNumber)?.boolValue == expected,
        view.isAccessibilitySelected() == expected
      else { fatalError("missing choice state for \(view.axLabel) when \(expected)") }
    }
    checkChoice(all, true)
    checkChoice(open, false)
    let recycled = RecycledChoice(nodeId: all.nodeId)
    func checkBezel(_ selected: Bool) {
      let bezels = MacButtonBezels()
      recycled.reads = 0
      recycled.writes = 0
      for _ in 0..<2 {
        let face = recycled.applyNativeButton(
          title: "Option", font: .systemFont(ofSize: 13), ink: nil, drawBezel: true, bezels: bezels)
        precondition(face.selectedBezel == selected && face.cell.isBordered != selected)
        recycled.updateLayer()
      }
      if recycled.reads != 0 || recycled.writes != 0 {
        fatalError(
          "painting a button queried AppKit \(recycled.reads) times and wrote \(recycled.writes) times"
        )
      }
    }
    for selected in [true, false] {
      syncMacChoice(recycled, scene)
      checkChoice(recycled, selected)
      checkBezel(selected)
      recycled.reads = 0
      recycled.writes = 0
      syncMacChoice(recycled, scene)
      precondition(recycled.reads == 0 && recycled.writes == 0, "unchanged choice queried AppKit")
      recycled.resetForRecycle(newId: open.nodeId)
      guard !recycled.isAccessibilitySelected(), recycled.accessibilityValue() == nil
      else { fatalError("recycled control exposed the previous choice") }
    }
    let reload = choice("Reload")
    recycled.setAccessibilitySelected(true)
    checkBezel(true)
    recycled.setAccessibilityValue("Previous")
    recycled.resetForRecycle(newId: reload.nodeId)
    checkBezel(false)
    precondition(!recycled.isAccessibilitySelected() && recycled.accessibilityValue() == nil)
    recycled.reads = 0
    recycled.writes = 0
    syncMacChoice(recycled, scene)
    precondition(recycled.reads == 0 && recycled.writes == 0, "ordinary control queried AppKit")
    precondition(!recycled.isAccessibilitySelected() && recycled.accessibilityValue() == nil)
    guard let group = all.superview,
      let filter = group.subviews.compactMap({ $0 as? NSSegmentedControl }).first,
      filter.accessibilityLabel() == "Filter", filter.segmentCount == 2,
      filter.selectedSegment == 0,
      filter.label(forSegment: 0) == "All", filter.label(forSegment: 1) == "Open",
      all.isHidden, open.isHidden
    else { fatalError("expected a native Filter radio group") }
    func checkIdentifiers(_ expected: [String]) {
      let actual = (filter.cell?.accessibilityChildren() ?? []).map {
        ($0 as? NSAccessibilityProtocol)?.accessibilityIdentifier() ?? ""
      }
      if !actual.elementsEqual(expected, by: { $0.utf8.elementsEqual($1.utf8) }) {
        fatalError("Expected filter identifiers \(expected), got \(actual)")
      }
    }
    all.setAccessibilityIdentifier("caf\u{e9}")
    open.setAccessibilityIdentifier("filter-open")
    syncMacTabs(host, scene, [all.nodeId, open.nodeId])
    checkIdentifiers(["caf\u{e9}", "filter-open"])
    all.setAccessibilityIdentifier("cafe\u{301}")
    open.setAccessibilityIdentifier(nil)
    syncMacTabs(host, scene, [open.nodeId])
    checkIdentifiers(["cafe\u{301}", ""])
    // The next scene supplies the original buttons without identifiers.
    filter.selectedSegment = 1
    precondition(filter.sendAction(filter.action, to: filter.target))
    precondition(filter.selectedSegment == 1 && filter.superview === group)
    checkIdentifiers(["", ""])
    checkChoice(all, false)
    checkChoice(open, true)
    precondition(sort.accessibilityPerformPress())
    checkChoice(sort, true)
    precondition(choice("Reload").accessibilityValue() == nil)
    let bar = scene.order.first { scene.role($0) == .tablist }!
    let ids = scene.children(bar)
    let sections = host.views[bar]!
    func segments(in view: NSView) -> [NSSegmentedControl] {
      if let control = view as? NSSegmentedControl { return [control] }
      return view.subviews.flatMap { segments(in: $0) }
    }
    let found = segments(in: host)
    guard found.count == 2, let control = found.first, control.segmentCount == 3 else {
      fatalError("expected one native segmented control for Sections")
    }
    precondition((0..<3).map { control.label(forSegment: $0) } == ["Details", "Reviews", "Stock"])
    precondition(control.selectedSegment == 0 && control.accessibilityLabel() == "Sections")
    precondition(window.makeFirstResponder(control))
    host.rebuildKeyViewLoopIfNeeded()
    precondition(
      host.nextKeyView === control && control.nextKeyView === filter && filter.nextKeyView === sort)
    control.selectedSegment = 1
    precondition(control.sendAction(control.action, to: control.target))
    precondition(
      host.snapshot!.order.contains { host.snapshot!.text($0) == "4.8 from 210 reviews." })
    precondition(segments(in: host).first === control && window.firstResponder === control)
    precondition(host.performAccessiblePress(ids[2]) && control.selectedSegment == 2)
    RunLoop.main.run(until: Date().addingTimeInterval(0.1))
    window.layoutIfNeeded()
    let frame = host.convert(control.bounds, from: control)
    let point = host.convert(NSPoint(x: frame.midX, y: frame.midY), to: host.superview)
    guard frame.width > 0 && frame.height > 0, !control.isHiddenOrHasHiddenAncestor,
      let hit = host.hitTest(point), hit === control || hit.isDescendant(of: control)
    else { fatalError("unhittable tab strip: \(String(describing:host.hitTest(point))), \(frame)") }
    host.layer?.backgroundColor = NSColor.windowBackgroundColor.cgColor
    // When the group wraps, the standalone radios must reappear with their selection intact.
    let openFrame = open.frame
    open.frame.origin.y += 4
    syncMacTabs(host, scene, [open.nodeId])
    precondition(window.firstResponder === control)
    precondition(filter.superview == nil && !all.isHidden && !open.isHidden)
    precondition(all.accessibilityPerformPress())
    checkChoice(all, true)
    precondition(open.accessibilityPerformPress())
    checkChoice(open, true)
    // AppKit can defer updates for a window that was never ordered front.
    for button in [all, open, sort, choice("Reload")] { button.updateLayer() }
    func bezel(_ button: SceneControlView, selected: Bool) -> Bool {
      let faces = button.subviews.compactMap { $0 as? MacButtonFace }
      return faces.count == 1 && faces[0].cell.isBordered == !selected
        && button.layer?.borderWidth == (selected ? 2 : 0)
    }
    guard bezel(open, selected: true), bezel(all, selected: false),
      bezel(sort, selected: true), bezel(choice("Reload"), selected: false)
    else { fatalError("selection did not follow the active controls") }
    open.frame = openFrame
    syncMacTabs(host, scene, [open.nodeId])
    precondition(window.firstResponder === control)
    let filters = segments(in: group)
    precondition(filters.count == 1 && filters[0].selectedSegment == 1)
    precondition(all.isHidden && open.isHidden)
    let bitmap = host.bitmapImageRepForCachingDisplay(in: host.bounds)!
    host.cacheDisplay(in: host.bounds, to: bitmap)
    try! bitmap.representation(using: .png, properties: [:])!.write(
      to: URL(fileURLWithPath: "tabs.png"))
    precondition(sort.accessibilityPerformPress())
    precondition(!sort.isAccessibilitySelected())
    sort.updateLayer()
    precondition(bezel(sort, selected: false))
    checkChoice(open, true)
    func arrow(left: Bool) {
      let key = left ? "\u{f702}" : "\u{f703}"
      let event = NSEvent.keyEvent(
        with: .keyDown, location: .zero,
        modifierFlags: [.numericPad, .function], timestamp: ProcessInfo.processInfo.systemUptime,
        windowNumber: window.windowNumber, context: nil, characters: key,
        charactersIgnoringModifiers: key,
        isARepeat: false, keyCode: left ? 123 : 124)!
      control.keyDown(with: event)
    }
    arrow(left: true)
    guard control.selectedSegment == 1,
      scene.order.contains(where: { scene.text($0) == "4.8 from 210 reviews." })
    else { fatalError("left arrow did not select Reviews") }
    arrow(left: false)
    precondition(control.selectedSegment == 2 && window.firstResponder === control)
    arrow(left: false)
    precondition(control.selectedSegment == 0)
    control.setEnabled(false, forSegment: 1)
    arrow(left: false)
    precondition(control.selectedSegment == 2)
    host.focusMacNodeById(ids[2], notifyEngine: false)
    precondition(window.firstResponder === control)
    guard host.activeFocusedMacNodeId() == ids[2] else {
      fatalError("focus belongs to the selected tab")
    }
    // A custom layout taking over the row must expose all original controls.
    let original = host.views[ids[0]]!.frame
    host.views[ids[0]]!.frame.origin.y += 8
    syncMacTabs(host, scene, [ids[0]])
    precondition(segments(in: sections).isEmpty && ids.allSatisfy { !host.views[$0]!.isHidden })
    guard window.firstResponder === host.views[ids[2]], host.activeFocusedMacNodeId() == ids[2]
    else {
      fatalError("lost Stock focus on wrap: \(String(describing: window.firstResponder))")
    }
    host.rebuildKeyViewLoopIfNeeded()
    precondition(host.nextKeyView === host.views[ids[0]])
    host.views[ids[0]]!.frame = original
    syncMacTabs(host, scene, [ids[0]])
    guard let joined = segments(in: sections).first, joined.selectedSegment == 2,
      window.firstResponder === joined, host.activeFocusedMacNodeId() == ids[2]
    else { fatalError("lost Stock focus when tabs rejoined") }
    host.rebuildKeyViewLoopIfNeeded()
    precondition(host.nextKeyView === joined && joined.nextKeyView === filters[0])
    let rejected = host.views[ids[1]] as! SceneControlView
    rejected.isDisabled = true
    syncMacTabs(host, scene, [ids[1]])
    let replacement = segments(in: sections)[0]
    precondition(!replacement.isEnabled(forSegment: 1))
    replacement.selectedSegment = 1
    precondition(replacement.sendAction(replacement.action, to: replacement.target))
    precondition(replacement.selectedSegment == 2)
    precondition(control !== replacement)
    control.selectedSegment = 0
    precondition(control.sendAction(control.action, to: control.target))
    precondition(replacement.selectedSegment == 2)
  }
}
