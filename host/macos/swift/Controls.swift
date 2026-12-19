import AppKit
import QuartzCore

/// Layer-backed box view (`wantsUpdateLayer = true` for uniform backgrounds, borders, and continuous
/// corner radii so AppKit allocates zero backing bitmaps on ordinary boxes; `LLP 1252` D3.4).
class SceneBoxView: SceneLayerNode {
  var backgroundTransition = MacBackground()
  var paint: ExactScenePaint?
  var hasAuthoredPaint: Bool { paint != nil }

  private var hasLayerExtras: Bool {
    NativeGradient.current(self) != nil || backgroundTransition.active || groupedLines.shape != nil
  }
  var canReusePaint: Bool { painted != nil && !headerFace.pinned && !hasLayerExtras }
  func invalidateLayer() { painted = nil }

  var headerFace = MacHeaderFace()
  var groupedLines = MacGroupedLines()
  var pointerEventsNone = false, isDisabled = false, isPressable = false, isFocusableNode = false
  private(set) var axRole: NSAccessibility.Role? = .group
  private var assignedSubrole: NSAccessibility.Subrole?
  var axLabel = ""
  private var axEnabled = true
  var axHidden = false
  private var borderLayers: [CALayer] = []
  private var fillLayer: CALayer? {
    willSet {
      if let fillLayer, fillLayer !== newValue {
        backgroundTransition.detach()
        fillLayer.removeFromSuperlayer()
      }
    }
  }
  private typealias BoxPaint = (
    dark: Bool, scale: CGFloat, clips: Bool, radius: CGFloat, paint: ExactScenePaint?,
    header: MacHeaderFace
  )
  private var painted: BoxPaint?
  private var clipMaskLayer: CAShapeLayer?
  private var paintedBounds = CGRect.null
  var isHoveringNode = false, listensHover = false, listensKey = false, listensContextMenu = false
  var pointerTarget = MacPointerTarget()
  var hitSlop = NSEdgeInsets()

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
    (nodeId, paint, headerFace) = (newId, nil, MacHeaderFace())
    incarnation &+= 1
    groupedLines.clear()
    (pointerEventsNone, isDisabled, isPressable, isFocusableNode) = (false, false, false, false)
    (isHoveringNode, listensHover, listensKey, listensContextMenu) = (false, false, false, false)
    (pointerTarget, hitSlop) = (MacPointerTarget(), NSEdgeInsets())
    syncAccessibility(role: .group, label: "", identifier: "", enabled: true)
    if appearance != nil { appearance = nil }
    removeAppMaterialFromBox(self)
    applyClip(nil)
    MacBoxBorder.clear(&borderLayers)
    (fillLayer, painted, paintedBounds) = (nil, nil, .null)
    if let layer {
      (layer.mask, layer.masksToBounds, layer.zPosition, layer.shadowOpacity, layer.shadowPath) = (
        nil, false, 0, 0, nil
      )
    }
    needsDisplay = true
  }

  private func attachFill<T: CALayer>(_ fill: T, in layer: CALayer, scale: CGFloat) -> T {
    if fill.frame != bounds { fill.frame = bounds }
    if fill.contentsScale != scale { fill.contentsScale = scale }
    if fill.superlayer !== layer { layer.insertSublayer(fill, at: 0) }
    fillLayer = fill
    return fill
  }

  private func plainFill(in layer: CALayer, scale: CGFloat) -> CALayer {
    attachFill(
      (fillLayer != nil && !(fillLayer is CAShapeLayer))
        ? fillLayer! : MacBoxBorder.suppress(CALayer()), in: layer, scale: scale)
  }

  private func resizeUniformLayer(_ radius: CGFloat) -> Bool {
    guard radius >= 0, borderLayers.isEmpty,
      min(radius, min(bounds.width, bounds.height) * 0.5)
        == min(radius, min(paintedBounds.width, paintedBounds.height) * 0.5)
    else { return false }
    if let fill = fillLayer {
      guard !(fill is CAShapeLayer) else { return false }
      if fill.frame != bounds { fill.frame = bounds }
    }
    paintedBounds = bounds
    return true
  }

  override func updateLayer() {
    guard let layer else { return }
    let dark = macViewIsDark(self)
    let scale = macRasterScale(
      self, window?.backingScaleFactor ?? NSScreen.main?.backingScaleFactor ?? 2.0)
    let clips = layer.masksToBounds || clipMaskLayer != nil
    if !hasLayerExtras, let prev = painted, prev.dark == dark, prev.clips == clips,
      prev.header == headerFace, macPaintMatches(prev.paint, paint),
      (paintedBounds == bounds
        && (prev.scale == scale || (fillLayer == nil && borderLayers.isEmpty)))
        || ((prev.scale == scale || fillLayer == nil) && resizeUniformLayer(prev.radius))
    {
      return
    }
    CATransaction.begin()
    CATransaction.setDisableActions(true)
    paintedBounds = bounds
    defer {
      NativeGradient.current(self)?.paint(fillLayer ?? layer, dark: dark)
      backgroundTransition.painted(fillLayer ?? layer)
      groupedLines.paint(layer, fillLayer, dark)
      CATransaction.commit()
    }
    guard let p = paint else {
      MacBoxBorder.paintUniform(layer, bg: headerFace.ground(dark))
      fillLayer = nil
      MacBoxBorder.clear(&borderLayers)
      if clipMaskLayer == nil && layer.mask != nil { layer.mask = nil }
      painted = (dark, scale, clips, 0, nil, headerFace)
      return
    }
    let bg = dark ? p.background_dark : p.background_light
    let bgColor: CGColor? = (bg & 255) == 0 ? nil : packedCGColor(bg)
    let border = MacBoxBorder(p, dark: dark)
    let t = border.widths[0]
    if border.uniform {
      MacBoxBorder.clear(&borderLayers)
      let clampedR = min(border.maxRadius, min(bounds.width, bounds.height) * 0.5)
      let bColor = t > 0 ? packedCGColor(border.sideRgba[0]) : nil
      if clampedR > 0 && !clips && (bgColor != nil || bColor != nil || hasLayerExtras) {
        MacBoxBorder.paintUniform(layer)
        MacBoxBorder.paintUniform(
          plainFill(in: layer, scale: scale), bg: bgColor, radius: clampedR, width: t,
          border: bColor)
      } else {
        fillLayer = nil
        MacBoxBorder.paintUniform(layer, bg: bgColor, radius: clampedR, width: t, border: bColor)
      }
      painted = (dark, scale, clips, border.maxRadius, p, headerFace)
      return
    }
    MacBoxBorder.paintUniform(layer)
    if bgColor != nil || backgroundTransition.active || NativeGradient.current(self) != nil,
      bounds.width > 0, bounds.height > 0
    {
      if border.anyRadius {
        let shape = attachFill(
          (fillLayer as? CAShapeLayer) ?? MacBoxBorder.suppress(CAShapeLayer()), in: layer,
          scale: scale)
        shape.path = border.outerPath(bounds.size)
        shape.fillColor = bgColor
        shape.strokeColor = nil
      } else {
        MacBoxBorder.paintUniform(plainFill(in: layer, scale: scale), bg: bgColor)
      }
    } else {
      fillLayer = nil
    }
    border.draw(on: layer, bounds: bounds, scale: scale, layers: &borderLayers)
    painted = (dark, scale, clips, -1, p, headerFace)
  }

  override func viewDidChangeEffectiveAppearance() {
    super.viewDidChangeEffectiveAppearance()
    painted = nil
    needsDisplay = true
  }

  override func viewDidChangeBackingProperties() {
    super.viewDidChangeBackingProperties()
    if let window {
      let scale = macRasterScale(self, window.backingScaleFactor)
      layer?.contentsScale = scale
      fillLayer?.contentsScale = scale
      for sub in borderLayers { sub.contentsScale = scale }
      clipMaskLayer?.contentsScale = scale
    }
  }

  static func clipPath(_ c: ExactSceneClipRect, paint: ExactScenePaint?) -> CGPath {
    let rect = CGRect(
      x: CGFloat(c.x), y: CGFloat(c.y), width: CGFloat(c.width), height: CGFloat(c.height))
    guard let p = paint,
      p.top_left_x > 0 || p.top_right_x > 0 || p.bottom_right_x > 0 || p.bottom_left_x > 0
    else { return CGPath(rect: rect, transform: nil) }
    func r(_ a: Float, _ b: Float) -> CGFloat { CGFloat(max(0, a - b)) }
    return MacBoxBorder.roundedBoxPath(
      rect.minX, rect.minY, rect.width, rect.height,
      [
        (r(p.top_left_x, p.left), r(p.top_left_y, p.top)),
        (r(p.top_right_x, p.right), r(p.top_right_y, p.top)),
        (r(p.bottom_right_x, p.right), r(p.bottom_right_y, p.bottom)),
        (r(p.bottom_left_x, p.left), r(p.bottom_left_y, p.bottom)),
      ])
  }

  func applyClip(_ clip: ExactSceneClipRect?) {
    guard clip != nil || clipMaskLayer != nil, let layer else { return }
    if let c = clip {
      if !layer.masksToBounds { layer.masksToBounds = true }
      let mask = clipMaskLayer ?? MacBoxBorder.suppress(CAShapeLayer())
      if clipMaskLayer == nil { painted = nil }
      if mask.frame != bounds { mask.frame = bounds }
      mask.path = Self.clipPath(c, paint: paint)
      if let backing = window?.backingScaleFactor {
        let scale = macRasterScale(self, backing)
        if mask.contentsScale != scale { mask.contentsScale = scale }
      }
      if layer.mask !== mask { layer.mask = mask }
      clipMaskLayer = mask
    } else if clipMaskLayer != nil {
      layer.mask = nil
      layer.masksToBounds = false
      clipMaskLayer = nil
      painted = nil
    }
  }

  // Serve role, subrole, label and enabled state directly without AppKit attribute storage.
  override func accessibilityRole() -> NSAccessibility.Role? { axRole }
  override func accessibilitySubrole() -> NSAccessibility.Subrole? { assignedSubrole }
  override func accessibilityLabel() -> String? { axLabel.isEmpty ? nil : axLabel }
  override func isAccessibilityEnabled() -> Bool { axEnabled }
  override func setAccessibilityRole(_ value: NSAccessibility.Role?) { axRole = value }
  override func setAccessibilitySubrole(_ value: NSAccessibility.Subrole?) {
    assignedSubrole = value
  }
  override func setAccessibilityLabel(_ value: String?) { axLabel = value ?? "" }
  override func setAccessibilityEnabled(_ value: Bool) { axEnabled = value }

  func syncAccessibility(
    role: NSAccessibility.Role, subrole: NSAccessibility.Subrole? = nil, label: String,
    identifier: String, enabled: Bool, hidden: Bool = false
  ) {
    axRole = role
    assignedSubrole = subrole
    axLabel = label
    syncMacIdentifier(identifier)
    syncAccessibilityState(enabled: enabled, hidden: hidden)
  }

  func syncAccessibilityState(enabled: Bool, hidden: Bool) {
    axHidden = hidden
    axEnabled = enabled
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
    for v in sequence(first: self as NSView, next: \.superview).dropFirst() {
      if let s = v as? SessionView { return s }
    }
    if let first = window?.sheetParent ?? window?.parent {
      for w in sequence(first: first, next: \.sheetParent) {
        if let s = w.contentView as? SessionView { return s }
      }
    }
    return NSApp?.windows.lazy.compactMap { $0.contentView as? SessionView }
      .first { $0.views[nodeId] === self }
  }

  override func layout() {
    super.layout()
    if let mask = clipMaskLayer, mask.frame != bounds { mask.frame = bounds }
    guard paintedBounds != bounds else { return }
    if !hasLayerExtras, let prev = painted, resizeUniformLayer(prev.radius) { return }
    if hasAuthoredPaint || NativeGradient.current(self) != nil { needsDisplay = true }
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
    let maskClipped =
      clipMaskLayer?.path.map { !$0.contains(layer?.convert(local, to: clipMaskLayer) ?? local) }
      ?? false
    // CSS `pointer-events: none` skips this view itself while still allowing descendants
    // with `pointer-events: auto` to receive hits (`apps/apple-appearance`).
    if !maskClipped && (!(layer?.masksToBounds ?? false) || bounds.contains(local)) {
      let kids = (macGlassContent(self) ?? self).subviews
      if kids.count > 1 && kids.contains(where: { ($0.layer?.zPosition ?? 0) != 0 }) {
        let ordered = kids.enumerated().sorted {
          let (za, zb) = ($0.element.layer?.zPosition ?? 0, $1.element.layer?.zPosition ?? 0)
          return za == zb ? $0.offset > $1.offset : za > zb
        }
        for entry in ordered { if let hit = entry.element.hitTest(local) { return hit } }
      } else {
        for child in kids.reversed() { if let hit = child.hitTest(local) { return hit } }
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
  private var cached: (size: CGSize, scale: CGFloat, appearance: NSAppearance)?

  override var wantsUpdateLayer: Bool { true }
  func invalidateCell() {
    cached = nil
    needsDisplay = true
  }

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

  override func viewDidChangeEffectiveAppearance() {
    super.viewDidChangeEffectiveAppearance()
    needsDisplay = true
  }

  override func viewDidChangeBackingProperties() {
    super.viewDidChangeBackingProperties()
    needsDisplay = true
  }

  override func updateLayer() {
    guard let layer else { return }
    let appearance = macViewAppearance(self)
    let scale = macRasterScale(
      self, window?.backingScaleFactor ?? NSScreen.main?.backingScaleFactor ?? 2)
    let key = (bounds.size, scale, appearance)
    if let cached, cached == key, layer.contents != nil { return }
    layer.contentsScale = scale
    layer.contents = macDrawBitmap(bounds.size, scale) { _ in
      appearance.performAsCurrentDrawingAppearance {
        self.cell.draw(withFrame: self.bounds, in: self)
      }
    }
    cached = key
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
      view.wantsLayer = true
      view.layerContentsRedrawPolicy = .onSetNeedsDisplay
      view.translatesAutoresizingMaskIntoConstraints = false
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
      if ink != nil || pressed {
        view.fitBezel()
      } else if font.pointSize > 14 || font.ascender - font.descender > 18
        || !title.utf8.allSatisfy({ (32...126).contains($0) })
      {
        cell.bezelStyle = bezels.bezel(title, font, in: view) {
          view.fitBezel()
          return cell.bezelStyle
        }
      }
    }
    view.invalidateCell()
    return view
  }

  func clearNativeButton() {
    face?.removeFromSuperview()
    face = nil
  }

  override var canReusePaint: Bool { super.canReusePaint && face == nil && !choiceSelected }

  override func layout() {
    super.layout()
    if let face {
      if face.frame != bounds { face.frame = bounds }
      face.needsDisplay = true
    }
  }

  override func updateLayer() {
    super.updateLayer()
    guard let face else { return }
    if face.cell.isHighlighted != pressed {
      face.cell.isHighlighted = pressed
      face.invalidateCell()
    }
    if face.selectedBezel, !hasAuthoredPaint, let layer {
      invalidateLayer()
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
    (onPress, pressed) = (nil, false)
    if choiceSelected { setAccessibilitySelected(false) }
    clearNativeButton()
    (isPressable, isFocusableNode) = (true, true)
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

  override var canReusePaint: Bool { false }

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
    if next == nil { indicator.startAnimation(nil) } else { indicator.stopAnimation(nil) }
    layoutIndicator()
    needsDisplay = true
  }

  private func layoutIndicator() {
    if let progressFraction {
      let h = max(4, min(bounds.height, 8))
      let r = h * 0.5
      CATransaction.begin()
      CATransaction.setDisableActions(true)
      trackLayer.frame = NSRect(
        x: 0, y: max(0, floor((bounds.height - h) * 0.5)), width: bounds.width, height: h)
      trackLayer.cornerRadius = r
      fillLayerBar.frame = NSRect(
        x: 0, y: 0, width: max(0, bounds.width * CGFloat(progressFraction)), height: h)
      fillLayerBar.cornerRadius = r
      CATransaction.commit()
    } else {
      let side = max(16, min(bounds.width, bounds.height))
      let target = NSRect(
        x: max(0, floor((bounds.width - side) * 0.5)),
        y: max(0, floor((bounds.height - side) * 0.5)), width: side, height: side)
      if indicator.frame != target { indicator.frame = target }
    }
  }

  override func updateLayer() {
    super.updateLayer()
    guard let layer else { return }
    CATransaction.begin()
    CATransaction.setDisableActions(true)
    defer { CATransaction.commit() }
    guard progressFraction != nil else {
      trackLayer.removeFromSuperlayer()
      return
    }
    if trackLayer.superlayer !== layer { layer.addSublayer(trackLayer) }
    if fillLayerBar.superlayer !== trackLayer { trackLayer.addSublayer(fillLayerBar) }
    trackLayer.masksToBounds = true
    trackLayer.backgroundColor =
      hasAuthoredPaint
      ? NSColor.clear.cgColor
      : NSColor(white: macViewIsDark(self) ? 1 : 0, alpha: macViewIsDark(self) ? 0.16 : 0.10)
        .cgColor
    fillLayerBar.backgroundColor = NSColor.controlAccentColor.cgColor
    layoutIndicator()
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
