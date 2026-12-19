private struct LeafState: Equatable {
  let frame, bounds: CGRect
  let role: NSAccessibility.Role?
  let subrole: NSAccessibility.Subrole?
  let label, identifier, value, help: String?
  let enabled, accessible, axHidden, hidden, hit, clipped: Bool
  let alpha, border, radius, depth: CGFloat
  let opacity: Float
  let borderColor: CGColor?
  let pixels: Data

  @MainActor init(_ view: NSView) {
    frame = view.frame
    bounds = view.bounds
    role = view.accessibilityRole()
    subrole = view.accessibilitySubrole()
    label = view.accessibilityLabel()
    identifier = view.accessibilityIdentifier()
    value = view.accessibilityValue() as? String
    help = view.accessibilityHelp()
    enabled = view.isAccessibilityEnabled()
    accessible = view.isAccessibilityElement()
    axHidden = view.isAccessibilityHidden()
    hidden = view.isHidden
    hit = view.hitTest(NSPoint(x: frame.midX, y: frame.midY)) === view
    alpha = view.alphaValue
    if view.wantsUpdateLayer { view.updateLayer() }
    let layer = view.layer!
    border = layer.borderWidth
    radius = layer.cornerRadius
    depth = layer.zPosition
    opacity = layer.opacity
    clipped = layer.masksToBounds
    borderColor = layer.borderColor
    precondition(layer.backgroundColor == nil)
    precondition(CATransform3DIsIdentity(layer.transform))
    precondition(layer.sublayers?.isEmpty != false)
    precondition(layer.mask == nil && layer.shadowOpacity == 0 && layer.animationKeys() == nil)
    precondition(
      view.toolTip == nil && view.trackingAreas.isEmpty && view.gestureRecognizers.isEmpty)
    precondition(view.constraints.isEmpty && view.subviews.isEmpty)
    let rep = view.bitmapImageRepForCachingDisplay(in: bounds)!
    view.cacheDisplay(in: bounds, to: rep)
    pixels = Data(bytes: rep.bitmapData!, count: rep.bytesPerRow * rep.pixelsHigh)
  }
}

extension ExactMacAppDelegate {
  @MainActor func exerciseWindow() {
    applicationDidFinishLaunching(Notification(name: NSApplication.didFinishLaunchingNotification))
    guard let window, let host = sessionView else { fatalError("missing window") }
    func control(_ name: String) -> UInt32 {
      host.testIds.first { $0.value == name }!.key
    }
    // The unpainted row flattens into the host. Its field must follow the buttons.
    let button = host.views[control("show-5")]!
    let field = host.views[control("search")]!
    let order = host.subviews.filter { $0 === button || $0 === field }
    guard order == [button, field] else {
      fatalError("Expected button then field on cold mount, got \(order)")
    }
    let base = Set(host.views.keys)
    func show(_ stage: Int) {
      precondition(host.performAccessiblePress(control("show-\(stage)")))
      window.layoutIfNeeded()
      host.displayIfNeeded()
      CATransaction.flush()
    }
    func leaves() -> (SceneBoxView, MacGlyphTextView) {
      let views = host.views.filter { !base.contains($0.key) }.values
      precondition(views.count == 2)
      return (
        views.compactMap { $0 as? SceneBoxView }.first!,
        views.compactMap { $0 as? MacGlyphTextView }.first!
      )
    }
    func parity() {
      show(1)
      let (plainBox, plainText) = leaves()
      let boxState = LeafState(plainBox)
      let textState = LeafState(plainText)
      precondition(textState.pixels.contains { $0 != 0 } && textState.value == "Plain")
      show(0)
      show(2)
      let (box, text) = leaves()
      precondition(box.isDisabled && box.axHidden && box.axLabel == "Old" && box.alphaValue < 1)
      box.updateLayer()
      let fill = box.layer!.sublayers?.first ?? box.layer!
      precondition(fill.borderWidth > 0 && fill.backgroundColor != nil)
      precondition(text.axHidden && text.accessibilityLabel() == "Selected")
      text.selectAll(nil)
      precondition(text.selectedRange != nil)
      precondition(box.toolTip == "Previous" && text.toolTip == "Previous")
      box.setAccessibilityValue("old value")
      text.setAccessibilityHidden(true)
      text.layer!.borderColor = NSColor.red.cgColor
      text.layer!.borderWidth = 2
      text.layer!.backgroundColor = NSColor.orange.cgColor
      text.layer!.cornerRadius = 4
      text.layer!.masksToBounds = true
      text.layer!.mask = CALayer()
      text.layer!.transform = CATransform3DMakeScale(0.8, 0.8, 1)
      text.alphaValue = 0.6
      text.layer!.add(CABasicAnimation(keyPath: "opacity"), forKey: "old")
      box.listensHover = true
      box.isHoveringNode = true
      box.layer!.zPosition = 42
      box.layer!.shadowOpacity = 0.8
      box.isHidden = true
      let previousID = box.nodeId
      let backing = box.layer
      let glyphBacking = text.layer
      show(0)
      precondition(box.superview == nil && text.superview == nil)
      precondition(text.host == nil && text.decodedLines.isEmpty && text.selectedRange == nil)
      show(1)
      let (clean, glyph) = leaves()
      precondition(
        clean === box && glyph === text && clean.layer === backing, "leaves were discarded")
      precondition(clean.nodeId != previousID && !clean.isHoveringNode && !clean.listensHover)
      precondition(glyph.layer === glyphBacking && glyph.selectedRange == nil)
      precondition(LeafState(clean) == boxState, "box differs from a fresh mount")
      precondition(LeafState(glyph) == textState, "glyphs differ from a fresh mount")
      show(0)
    }
    func checkAdmission() {
      var pool = MacRetiredViews()
      func reject(_ configure: (SceneBoxView) -> Void) {
        let box = SceneBoxView(nodeId: 1, frame: host.bounds)
        box.translatesAutoresizingMaskIntoConstraints = false
        configure(box)
        pool.save(box)
        precondition(pool.isEmpty)
      }
      reject { $0.addSubview(NSView()) }
      reject { $0.addGestureRecognizer(NSClickGestureRecognizer()) }
      reject { $0.widthAnchor.constraint(equalToConstant: 20).isActive = true }
      reject { $0.frameRotation = 45 }
      reject { $0.isFocusableNode = true }
      reject { $0.layer!.addSublayer(CALayer()) }
      let label = SceneTextView(frame: host.bounds)
      label.axHidden = true
      label.setAccessibilityIdentifier("old")
      label.configure(
        text: "Old", font: .systemFont(ofSize: 14), lightInk: 0, darkInk: 0, hasInk: false,
        alignment: .left, decoration: 0, spacing: 0, lineHeight: nil, clamp: 1,
        ellipsis: false, whitespace: 0)
      label.updateLayer()
      precondition(label.layer?.contents != nil)
      pool.save(label)
      precondition(!pool.isEmpty && label.label == nil && label.layer?.contents == nil)
      precondition(!label.axHidden && label.accessibilityIdentifier().isEmpty)
    }
    func checkDeferredLabels() {
      let list = SceneScrollView(nodeId: 0, frame: NSMakeRect(0, 0, 240, 120))
      host.addSubview(list)
      defer { list.removeFromSuperview() }
      list.updateExtent(CGSize(width: 240, height: 1500))
      let row = NSView(frame: NSMakeRect(0, 1000, 240, 40))
      let label = SceneTextView(frame: row.bounds)
      row.addSubview(label)
      list.flippedDoc.addSubview(row)
      window.layoutIfNeeded()
      func check(_ valid: Bool, _ message: String) {
        if !valid { fatalError(message) }
      }
      func configure(_ text: String) {
        label.configure(
          text: text, font: .systemFont(ofSize: 14), lightInk: 0, darkInk: 0, hasInk: false,
          alignment: .left, decoration: 0, spacing: 0, lineHeight: nil, clamp: 1,
          ellipsis: false, whitespace: 0)
        label.updateLayer()
        label.needsDisplay = false
        check(label.layer?.contents == nil, "painted distant text")
      }
      configure("First")
      list.contentView.scrollToPosition(NSPoint(x: 0, y: 980))
      label.layer?.displayIfNeeded()
      check(label.layer?.contents != nil, "scrolled to a blank row")
      list.contentView.scrollToPosition(.zero)
      configure("Snapshot")
      let url = FileManager.default.temporaryDirectory.appendingPathComponent("labels.png")
      _ = try! host.captureSnapshotPNG(to: url)
      check(label.layer?.contents != nil, "snapshot skipped the deferred label")
      configure("Second")
      updateAppScrollExtent(list, list.flippedDoc.frame.size, extentDirty: true)
      row.setFrameOrigin(.zero)
      window.layoutIfNeeded()
      label.layer?.displayIfNeeded()
      check(label.layer?.contents != nil, "moving the row left its label blank")
    }
    autoreleasepool {
      checkDeferredLabels()
      checkAdmission()
      parity()

      for cycle in 0..<4 {
        let created = host.createdViewCount
        let reused = host.recycledViewCount
        show(3)
        let allocations = host.createdViewCount - created
        precondition(allocations + host.recycledViewCount - reused == 250)
        if cycle > 0 { precondition(allocations <= 50) }
        show(0)
      }

      show(5)
      let list = host.views.values.compactMap { $0 as? SceneScrollView }.first!
      for step in 0..<8 {
        let created = host.createdViewCount
        let reused = host.recycledViewCount
        list.contentView.scrollToPosition(NSPoint(x: 0, y: 2400 + 480 * step))
        list.reflectScrolledClipView(list.contentView)
        host.enqueueMacScroll(list, allowQuiet: false, interactive: false)
        host.flushMacScrollReports()
        if step >= 4 {
          precondition(host.createdViewCount == created && host.recycledViewCount - reused == 40)
        }
      }
      show(0)
    }
    let retired = NSHashTable<NSView>.weakObjects()
    autoreleasepool {
      show(4)
      for (key, view) in host.views where !base.contains(key) { retired.add(view) }
      precondition(retired.count == 1000)
      show(0)
    }
    let held = autoreleasepool { retired.allObjects.count }
    precondition(held == 128, "box retention limit: \(held)")
    host.teardownForTermination()
    precondition(retired.allObjects.isEmpty, "closed session retained boxes")
  }
}
