import AppKit
import QuartzCore

/// Layer-backed box view (`wantsUpdateLayer = true` for uniform backgrounds, borders, and continuous
/// corner radii so AppKit allocates zero backing bitmaps on ordinary boxes; `LLP 1252` D3.4).
class SceneBoxView: SceneIdentifiedView {
  var nodeId: UInt32
  var incarnation: UInt64 = 1
  var backgroundTransition = MacBackground()
  var paint: ExactScenePaint?
  var hasAuthoredPaint: Bool { paint != nil }

  var reusablePaint: ExactScenePaint? {
    guard type(of: self) == SceneBoxView.self, !headerFace.pinned, layer?.masksToBounds == false,
      !backgroundTransition.active, NativeGradient.current(self) == nil
    else { return nil }
    return paint
  }

  var headerFace = MacHeaderFace()
  var groupedLines = MacGroupedLines()
  var pointerEventsNone: Bool = false
  var isDisabled: Bool = false
  var isPressable: Bool = false
  var isFocusableNode: Bool = false
  private(set) var axRole: NSAccessibility.Role? = .group
  private var assignedSubrole: NSAccessibility.Subrole?
  var axLabel: String = ""
  private var axEnabled = true
  var axHidden: Bool = false
  private var borderLayers: [CALayer] = []
  private var fillLayer: CALayer? {
    willSet {
      if let fillLayer, fillLayer !== newValue {
        backgroundTransition.detach()
        fillLayer.removeFromSuperlayer()
      }
    }
  }
  private var clipMaskLayer: CAShapeLayer?
  private var paintedBounds = CGRect.null
  var isHoveringNode: Bool = false
  var listensHover: Bool = false
  var pointerTarget = MacPointerTarget()
  var listensKey: Bool = false
  var listensContextMenu = false
  var hitSlop: NSEdgeInsets = NSEdgeInsets()

  init(nodeId: UInt32, frame: NSRect = .zero) {
    self.nodeId = nodeId
    super.init(frame: frame)
    wantsLayer = true
    layerContentsRedrawPolicy = .onSetNeedsDisplay
  }

  required init?(coder: NSCoder) {
    preconditionFailure("create SceneBoxView programmatically")
  }

  override var isFlipped: Bool { true }
  override var wantsUpdateLayer: Bool { true }
  override var acceptsFirstResponder: Bool { isFocusableNode && !isDisabled }

  // A click on a button leaves the editor alone, even when Tab can reach it.
  override var needsPanelToBecomeKey: Bool {
    guard acceptsFirstResponder, let snapshot = enclosingSessionView()?.snapshot else {
      return false
    }
    if isPressable {
      guard snapshot.node(nodeId)?.kind != SceneKind.button.rawValue,
        listensKey || macTabRank(snapshot, nodeId) != nil
      else { return false }
    }
    return !macRetainsFocus(snapshot, nodeId)
  }

  override var canBecomeKeyView: Bool {
    guard acceptsFirstResponder, window != nil, !isHiddenOrHasHiddenAncestor else { return false }
    if macHasTabRanks, let snapshot = enclosingSessionView()?.snapshot,
      let rank = macTabRank(snapshot, nodeId)
    {
      return rank >= 0
    }
    return listensKey || (isPressable ? NSApp.isFullKeyboardAccessEnabled : super.canBecomeKeyView)
  }

  override func keyDown(with event: NSEvent) {
    guard event.keyCode == 48, acceptsFirstResponder, let window, window.firstResponder === self,
      event.modifierFlags.isDisjoint(with: [.command, .control, .option])
    else {
      super.keyDown(with: event)
      return
    }
    if event.modifierFlags.contains(.shift) {
      window.selectKeyView(preceding: self)
    } else {
      window.selectKeyView(following: self)
    }
  }

  // A click on a control in the title bar must reach it without dragging the window.
  override var mouseDownCanMoveWindow: Bool {
    var cur: NSView? = self
    while let box = cur as? SceneBoxView {
      if (box.isPressable || box.isFocusableNode || box.pointerTarget.listens) && !box.isDisabled {
        return false
      }
      cur = box.superview
    }
    return true
  }

  /// Bypass AppKit's sibling-searching `super.scrollWheel` inside scroll documents (`Exact2 Trap 1`).
  override func scrollWheel(with event: NSEvent) {
    if forwardBoxWheelToScrollOwner(self, event) { return }
    super.scrollWheel(with: event)
  }

  func resetForRecycle(newId: UInt32) {
    NativeGradient.clear(self)
    backgroundTransition.reset()
    nodeId = newId
    incarnation &+= 1
    paint = nil
    headerFace = MacHeaderFace()
    groupedLines.clear()
    pointerEventsNone = false
    isDisabled = false
    isPressable = false
    isFocusableNode = false
    isHoveringNode = false
    listensHover = false
    pointerTarget = MacPointerTarget()
    listensKey = false
    listensContextMenu = false
    hitSlop = NSEdgeInsets()
    syncAccessibility(role: .group, label: "", identifier: "", enabled: true)
    if appearance != nil { appearance = nil }
    removeAppMaterialFromBox(self)
    applyClip(nil)
    clearBorderLayers()
    fillLayer = nil
    paintedBounds = .null
    layer?.mask = nil
    layer?.masksToBounds = false
    layer?.zPosition = 0
    layer?.shadowOpacity = 0
    layer?.shadowPath = nil
    needsDisplay = true
  }

  private func clearBorderLayers() {
    for sub in borderLayers { sub.removeFromSuperlayer() }
    borderLayers.removeAll(keepingCapacity: true)
  }

  override func updateLayer() {
    guard let layer else { return }
    CATransaction.begin()
    CATransaction.setDisableActions(true)
    let dark = macViewIsDark(self)
    paintedBounds = bounds
    defer {
      NativeGradient.current(self)?.paint(fillLayer ?? layer, dark: dark)
      backgroundTransition.painted(fillLayer ?? layer)
      groupedLines.paint(layer, fillLayer, dark)
      CATransaction.commit()
    }
    guard let p = paint else {
      layer.backgroundColor = headerFace.ground(dark)
      layer.borderWidth = 0
      layer.borderColor = nil
      layer.cornerRadius = 0
      fillLayer = nil
      clearBorderLayers()
      if clipMaskLayer == nil {
        layer.mask = nil
      }
      return
    }
    let scale = window?.backingScaleFactor ?? NSScreen.main?.backingScaleFactor ?? 2.0
    let w = bounds.width
    let h = bounds.height
    let bg = dark ? p.background_dark : p.background_light
    let bgColor: CGColor? = (bg & 255) == 0 ? nil : packedNSColor(bg).cgColor

    let border = MacBoxBorder(p, dark: dark)
    let t = border.widths[0]
    let sideRgba = border.sideRgba
    let clips = layer.masksToBounds || clipMaskLayer != nil

    // Fast path 1: uniform circular corner radius & uniform border (zero extra shape layers).
    if border.uniform {
      clearBorderLayers()
      let clampedR = min(border.maxRadius, min(w, h) * 0.5)
      if clampedR > 0 && !clips {
        // Unclipped rounded box: paint fill+border on an underlying `fillLayer` so AppKit's
        // backing layer does not force `masksToBounds = true` on overflowing children (`Trap 20`).
        layer.backgroundColor = nil
        layer.borderWidth = 0
        layer.borderColor = nil
        layer.cornerRadius = 0
        let fill = (fillLayer != nil && !(fillLayer is CAShapeLayer)) ? fillLayer! : CALayer()
        MacBoxBorder.suppress(fill)
        fill.frame = bounds
        fill.backgroundColor = bgColor
        fill.cornerRadius = clampedR
        fill.cornerCurve = .continuous
        fill.borderWidth = t
        fill.borderColor = t > 0 ? packedNSColor(sideRgba[0]).cgColor : nil
        fill.contentsScale = scale
        if fill.superlayer !== layer { layer.insertSublayer(fill, at: 0) }
        fillLayer = fill
      } else {
        fillLayer = nil
        layer.backgroundColor = bgColor
        layer.cornerRadius = clampedR
        layer.cornerCurve = .continuous
        layer.borderWidth = t
        layer.borderColor = t > 0 ? packedNSColor(sideRgba[0]).cgColor : nil
      }
      return
    }

    // General path: per-corner radii and/or per-side border widths/colours (exact CSS border geometry).
    layer.backgroundColor = nil
    layer.borderWidth = 0
    layer.borderColor = nil
    layer.cornerRadius = 0
    clearBorderLayers()

    // Background fill (with exact per-corner rounded path when any radius is nonzero).
    if bgColor != nil || backgroundTransition.active || NativeGradient.current(self) != nil, w > 0,
      h > 0
    {
      if border.anyRadius {
        let shape = (fillLayer as? CAShapeLayer) ?? CAShapeLayer()
        MacBoxBorder.suppress(shape)
        shape.frame = bounds
        shape.contentsScale = scale
        shape.path = border.outerPath(bounds.size)
        shape.fillColor = bgColor
        shape.strokeColor = nil
        if shape.superlayer !== layer { layer.insertSublayer(shape, at: 0) }
        fillLayer = shape
      } else {
        let fill = (fillLayer != nil && !(fillLayer is CAShapeLayer)) ? fillLayer! : CALayer()
        MacBoxBorder.suppress(fill)
        fill.frame = bounds
        fill.backgroundColor = bgColor
        fill.cornerRadius = 0
        fill.borderWidth = 0
        fill.contentsScale = scale
        if fill.superlayer !== layer { layer.insertSublayer(fill, at: 0) }
        fillLayer = fill
      }
    } else {
      fillLayer = nil
    }

    border.draw(on: layer, bounds: bounds, scale: scale, layers: &borderLayers)
  }

  override func viewDidChangeEffectiveAppearance() {
    super.viewDidChangeEffectiveAppearance()
    needsDisplay = true
  }

  override func viewDidChangeBackingProperties() {
    super.viewDidChangeBackingProperties()
    if let scale = window?.backingScaleFactor {
      layer?.contentsScale = scale
      fillLayer?.contentsScale = scale
      for sub in borderLayers { sub.contentsScale = scale }
      clipMaskLayer?.contentsScale = scale
    }
  }

  static func clipPath(_ c: ExactSceneClipRect, paint: ExactScenePaint?) -> CGPath {
    if let p = paint,
      p.top_left_x > 0 || p.top_right_x > 0 || p.bottom_right_x > 0 || p.bottom_left_x > 0
    {
      let radii: [(CGFloat, CGFloat)] = [
        (CGFloat(max(0, p.top_left_x - p.left)), CGFloat(max(0, p.top_left_y - p.top))),
        (CGFloat(max(0, p.top_right_x - p.right)), CGFloat(max(0, p.top_right_y - p.top))),
        (
          CGFloat(max(0, p.bottom_right_x - p.right)),
          CGFloat(max(0, p.bottom_right_y - p.bottom))
        ),
        (CGFloat(max(0, p.bottom_left_x - p.left)), CGFloat(max(0, p.bottom_left_y - p.bottom))),
      ]
      return MacBoxBorder.roundedBoxPath(
        CGFloat(c.x), CGFloat(c.y), CGFloat(c.width), CGFloat(c.height), radii)
    } else {
      return CGPath(
        rect: CGRect(
          x: CGFloat(c.x), y: CGFloat(c.y), width: CGFloat(c.width), height: CGFloat(c.height)),
        transform: nil)
    }
  }

  func applyClip(_ clip: ExactSceneClipRect?) {
    guard let layer else { return }
    if let c = clip {
      layer.masksToBounds = true
      let mask = clipMaskLayer ?? CAShapeLayer()
      MacBoxBorder.suppress(mask)
      mask.frame = bounds
      mask.path = Self.clipPath(c, paint: paint)
      if let scale = window?.backingScaleFactor { mask.contentsScale = scale }
      layer.mask = mask
      clipMaskLayer = mask
    } else if clipMaskLayer != nil {
      layer.mask = nil
      layer.masksToBounds = false
      clipMaskLayer = nil
    }
  }

  // Serve the initial group and enabled state without allocating AppKit attribute storage.
  override func accessibilityRole() -> NSAccessibility.Role? { axRole }
  override func isAccessibilityEnabled() -> Bool { axEnabled }

  override func setAccessibilityRole(_ value: NSAccessibility.Role?) {
    axRole = value
    super.setAccessibilityRole(value)
    assignedSubrole = accessibilitySubrole()
  }

  override func setAccessibilityEnabled(_ value: Bool) {
    axEnabled = value
    super.setAccessibilityEnabled(value)
  }

  override func setAccessibilitySubrole(_ value: NSAccessibility.Subrole?) {
    assignedSubrole = value
    super.setAccessibilitySubrole(value)
  }

  func syncAccessibility(
    role: NSAccessibility.Role, subrole: NSAccessibility.Subrole? = nil, label: String,
    identifier: String, enabled: Bool, hidden: Bool = false
  ) {
    if axRole != role { setAccessibilityRole(role) }
    if assignedSubrole != subrole { setAccessibilitySubrole(subrole) }
    if !axLabel.utf8.elementsEqual(label.utf8) {
      axLabel = label
      setAccessibilityLabel(label.isEmpty ? nil : label)
    }
    syncMacIdentifier(identifier)
    syncAccessibilityState(enabled: enabled, hidden: hidden)
  }

  func syncAccessibilityState(enabled: Bool, hidden: Bool) {
    axHidden = hidden
    if axEnabled != enabled { setAccessibilityEnabled(enabled) }
  }

  override func isAccessibilityElement() -> Bool {
    guard !axHidden else { return false }
    return isPressable || axRole == .list || axRole == .button || axRole == .checkBox
      || axRole == .radioButton
      || !axLabel.isEmpty
  }

  override func accessibilityPerformPress() -> Bool {
    guard isPressable && !isDisabled else { return false }
    return enclosingSessionView()?.performAccessiblePress(nodeId) ?? false
  }

  func enclosingSessionView() -> SessionView? {
    var cur: NSView? = superview
    while let v = cur {
      if let s = v as? SessionView { return s }
      cur = v.superview
    }
    var ancestor = window?.sheetParent ?? window?.parent
    while let parentWin = ancestor {
      if let s = parentWin.contentView as? SessionView { return s }
      ancestor = parentWin.sheetParent
    }
    if let app = NSApp {
      for win in app.windows {
        if let s = win.contentView as? SessionView, s.views[nodeId] === self {
          return s
        }
      }
    }
    return nil
  }

  override func layout() {
    super.layout()
    // A scene clip can arrive before placement sets the new frame.
    if let mask = clipMaskLayer, mask.frame != bounds { mask.frame = bounds }
    if paintedBounds != bounds && (hasAuthoredPaint || NativeGradient.current(self) != nil) {
      needsDisplay = true
    }
  }

  var expandedHitBounds: CGRect {
    CGRect(
      x: bounds.minX - hitSlop.left, y: bounds.minY - hitSlop.top,
      width: bounds.width + hitSlop.left + hitSlop.right,
      height: bounds.height + hitSlop.top + hitSlop.bottom)
  }

  override func hitTest(_ point: NSPoint) -> NSView? {
    // CSS `opacity: 0` stays hittable; only `isHidden` stops traversal.
    guard !isHidden else { return nil }
    let local = convert(point, from: superview)
    let maskClipped: Bool = {
      guard let mask = clipMaskLayer, let path = mask.path else { return false }
      let ptInMask = layer?.convert(local, to: mask) ?? local
      return !path.contains(ptInMask)
    }()
    // CSS `pointer-events: none` skips this view itself while still allowing descendants
    // with `pointer-events: auto` to receive hits (`apps/apple-appearance`).
    if !maskClipped && (!(layer?.masksToBounds ?? false) || bounds.contains(local)) {
      let kids = (macGlassContent(self) ?? self).subviews
      if kids.count > 1 && kids.contains(where: { ($0.layer?.zPosition ?? 0) != 0 }) {
        let ordered = kids.enumerated().sorted { a, b in
          let za = a.element.layer?.zPosition ?? 0
          let zb = b.element.layer?.zPosition ?? 0
          return za == zb ? a.offset > b.offset : za > zb
        }
        for entry in ordered {
          if let hit = entry.element.hitTest(local) { return hit }
        }
      } else {
        for child in kids.reversed() {
          if let hit = child.hitTest(local) { return hit }
        }
      }
    }
    guard !maskClipped, !pointerEventsNone, expandedHitBounds.contains(local),
      isPressable || isFocusableNode || listensHover || pointerTarget.hits || headerFace.pinned
        || (listensContextMenu && appContextClick(self)) || isLocalDropHit(self), !isDisabled
    else { return nil }
    return self
  }
}

@MainActor
final class MacButtonBezels {
  private typealias Context = (NSAppearance, NSAppearance, NSAppearance?, CGFloat)
  private var recent:
    [(title: String, font: NSFont, context: Context, style: NSButton.BezelStyle)] = []

  func bezel(
    _ title: String, _ font: NSFont, in view: NSView, measure: () -> NSButton.BezelStyle
  ) -> NSButton.BezelStyle {
    guard title.utf8.count <= 256 else { return measure() }
    let window = view.window
    // A window appearance can change before the view inherits it.
    let context = (
      view.effectiveAppearance, NSAppearance.currentDrawing(), window?.appearance,
      window?.backingScaleFactor ?? 0
    )
    if let i = recent.firstIndex(where: {
      $0.font === font && $0.context == context && $0.title.utf8.elementsEqual(title.utf8)
    }) {
      if i > 0 { recent.insert(recent.remove(at: i), at: 0) }
      return recent[0].style
    }
    let style = measure()
    if recent.count == 8 { recent.removeLast() }
    recent.insert((title, font, context, style), at: 0)
    return style
  }
}

/// AppKit owns caption layout and highlighting. The enclosing control stays
/// the only hit target, responder and accessibility element.
final class MacButtonFace: NSView {
  let cell = NSButtonCell(textCell: "")
  var reported: (UInt32, UInt32, String, NSSize)?
  var selectedBezel = false
  var titleInk: ExactSceneTextColour?

  // The push bezel has a fixed height even when the button has ample space.
  // Use the cell's own metrics so a later smaller caption can restore it.
  func fitBezel() {
    guard cell.isBordered else { return }
    if cell.bezelStyle != .push { cell.bezelStyle = .push }
    let bezel = NSRect(origin: .zero, size: cell.cellSize)
    func reachesEdge(_ rect: NSRect) -> Bool {
      !rect.isEmpty && (rect.minY <= 0 || rect.maxY >= bezel.maxY)
    }
    if reachesEdge(cell.titleRect(forBounds: bezel))
      || reachesEdge(cell.imageRect(forBounds: bezel))
    {
      cell.bezelStyle = .flexiblePush
    }
  }

  override func draw(_ dirtyRect: NSRect) { cell.draw(withFrame: bounds, in: self) }
  override func hitTest(_ point: NSPoint) -> NSView? { nil }
  override func isAccessibilityElement() -> Bool { false }
}

func macCaptionColor(_ light: UInt32, _ dark: UInt32) -> NSColor {
  NSColor(name: nil) { appearance in
    packedNSColor(appearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua ? dark : light)
  }
}

/// Interactive pressable control (`Kind::Pressable` / `Kind::Button`). Never installs per-node
/// tracking areas or cursor rects; hover/cursor come from `SessionView`'s single root tracker.
class SceneControlView: MacChoiceBox {
  var onPress: ((NSEvent?) -> Void)?
  private var pressed = false
  private var face: MacButtonFace?
  private(set) var choiceSelected = false

  // Native selection also affects the bezel of an ordinary button.
  override func setAccessibilitySelected(_ value: Bool) {
    choiceSelected = value
    super.setAccessibilitySelected(value)
  }

  override init(nodeId: UInt32, frame: NSRect = .zero) {
    super.init(nodeId: nodeId, frame: frame)
    isPressable = true
    isFocusableNode = true
    focusRingType = .exterior
  }

  override var focusRingMaskBounds: NSRect { bounds }

  override func drawFocusRingMask() {
    NSBezierPath(roundedRect: bounds, xRadius: 5, yRadius: 5).fill()
  }

  required init?(coder: NSCoder) {
    preconditionFailure("create SceneControlView programmatically")
  }

  func applyNativeButton(
    title: String, font: NSFont, ink: ExactSceneTextColour?, drawBezel: Bool,
    bezels: MacButtonBezels
  ) -> MacButtonFace {
    let selected = drawBezel && choiceSelected
    let bordered = drawBezel && !selected
    if let face, face.selectedBezel == selected, face.cell.isBordered == bordered,
      face.cell.isHighlighted == pressed, face.cell.font == font,
      face.cell.title?.utf8.elementsEqual(title.utf8) == true,
      face.titleInk?.light == ink?.light, face.titleInk?.dark == ink?.dark
    {
      return face
    }
    let view = face ?? MacButtonFace(frame: bounds)
    if face == nil {
      view.autoresizingMask = [.width, .height]
      addSubview(view)
      face = view
    }
    let cell = view.cell
    cell.bezelStyle = .push
    view.selectedBezel = selected
    view.titleInk = ink
    cell.isBordered = bordered
    cell.lineBreakMode = .byTruncatingTail
    cell.font = font
    if let ink {
      cell.attributedTitle = NSAttributedString(
        string: title,
        attributes: [.font: font, .foregroundColor: macCaptionColor(ink.light, ink.dark)])
    } else {
      cell.title = title
    }
    cell.isHighlighted = pressed
    if bordered, cell.image == nil {
      if ink == nil && !pressed {
        cell.bezelStyle = bezels.bezel(title, font, in: view) {
          view.fitBezel()
          return cell.bezelStyle
        }
      } else {
        view.fitBezel()
      }
    }
    view.needsDisplay = true
    return view
  }

  func clearNativeButton() {
    face?.removeFromSuperview()
    face = nil
  }

  override func updateLayer() {
    super.updateLayer()
    guard let face else { return }
    if face.cell.isHighlighted != pressed {
      face.cell.isHighlighted = pressed
      face.needsDisplay = true
    }
    if face.selectedBezel, !hasAuthoredPaint, let layer {
      layer.cornerRadius = min(6, min(bounds.width, bounds.height) * 0.5)
      paintMacChoice(self, layer, pressed)
    }
  }

  func setPressed(_ value: Bool) {
    pressed = value
    needsDisplay = true
  }

  override func mouseDown(with event: NSEvent) {
    guard !isDisabled && !pointerEventsNone else { return }
    enclosingSessionView()?.flushPendingFocusOut()
    setPressed(true)
  }

  override func mouseUp(with event: NSEvent) {
    let wasPressed = pressed
    setPressed(false)
    if wasPressed && acceptsPointerPress(at: event.locationInWindow) {
      onPress?(event)
    }
  }

  override func keyDown(with event: NSEvent) {
    guard !isDisabled else {
      super.keyDown(with: event)
      return
    }
    let modifiers = event.modifierFlags.intersection([.command, .shift, .control, .option])
    let enter = event.keyCode == 36 || event.keyCode == 76
    if modifiers.isEmpty
      && (event.keyCode == 49 || (enter && (axRole == .link || macReturnPresses(self))))
    {
      enclosingSessionView()?.flushPendingFocusOut()
      onPress?(nil)
      return
    }
    super.keyDown(with: event)
  }
  override func resetForRecycle(newId: UInt32) {
    super.resetForRecycle(newId: newId)
    bindDragLink(self, nil, nil)
    onPress = nil
    pressed = false
    if choiceSelected { setAccessibilitySelected(false) }
    clearNativeButton()
    isPressable = true
    isFocusableNode = true
  }
}

/// The box owns one accessible element for both the painted bar and the native spinner.
final class SceneProgressView: SceneBoxView {
  private let indicator = NSProgressIndicator(frame: .zero)
  private let trackLayer = CALayer()
  private let fillLayerBar = CALayer()
  private var progressFraction: Double?

  override init(nodeId: UInt32, frame: NSRect = .zero) {
    super.init(nodeId: nodeId, frame: frame)
    indicator.style = .spinning
    indicator.isIndeterminate = true
    indicator.setAccessibilityElement(false)
    addSubview(indicator)
  }

  required init?(coder: NSCoder) {
    preconditionFailure("create SceneProgressView programmatically")
  }

  override func isAccessibilityElement() -> Bool { !axHidden }
  override func accessibilityMinValue() -> Any? { progressFraction == nil ? nil : 0.0 }
  override func accessibilityMaxValue() -> Any? { progressFraction == nil ? nil : 1.0 }

  func configureProgress(_ fraction: Double?) {
    let next = fraction.map { max(0, min(1, $0)) }
    if progressFraction != next {
      progressFraction = next
      setAccessibilityValue(next)
    }
    indicator.isHidden = next != nil
    if next == nil {
      indicator.startAnimation(nil)
    } else {
      indicator.stopAnimation(nil)
    }
    layoutIndicator()
    needsDisplay = true
  }

  private func layoutIndicator() {
    if let progressFraction {
      let h = max(4, min(bounds.height, 8))
      let y = floor((bounds.height - h) * 0.5)
      let r = h * 0.5
      let trackFrame = NSRect(x: 0, y: max(0, y), width: bounds.width, height: h)
      let fillW = max(0, bounds.width * CGFloat(progressFraction))
      CATransaction.begin()
      CATransaction.setDisableActions(true)
      trackLayer.frame = trackFrame
      trackLayer.cornerRadius = r
      fillLayerBar.frame = NSRect(x: 0, y: 0, width: fillW, height: h)
      fillLayerBar.cornerRadius = r
      CATransaction.commit()
    } else {
      let side = max(16, min(bounds.width, bounds.height))
      let x = floor((bounds.width - side) * 0.5)
      let y = floor((bounds.height - side) * 0.5)
      let target = NSRect(x: max(0, x), y: max(0, y), width: side, height: side)
      if indicator.frame != target { indicator.frame = target }
    }
  }

  override func updateLayer() {
    super.updateLayer()
    guard let layer else { return }
    CATransaction.begin()
    CATransaction.setDisableActions(true)
    defer { CATransaction.commit() }
    if progressFraction != nil {
      let dark = macViewIsDark(self)
      if trackLayer.superlayer !== layer {
        layer.addSublayer(trackLayer)
      }
      if fillLayerBar.superlayer !== trackLayer {
        trackLayer.addSublayer(fillLayerBar)
      }
      trackLayer.masksToBounds = true
      trackLayer.backgroundColor =
        hasAuthoredPaint
        ? NSColor.clear.cgColor
        : (dark
          ? NSColor(white: 1, alpha: 0.16).cgColor
          : NSColor(white: 0, alpha: 0.10).cgColor)
      fillLayerBar.backgroundColor = NSColor.controlAccentColor.cgColor
      layoutIndicator()
    } else {
      trackLayer.removeFromSuperlayer()
    }
  }

  override func layout() {
    super.layout()
    layoutIndicator()
  }

  override func resetForRecycle(newId: UInt32) {
    super.resetForRecycle(newId: newId)
    indicator.stopAnimation(nil)
    trackLayer.removeFromSuperlayer()
    progressFraction = nil
    setAccessibilityValue(nil)
  }
}
