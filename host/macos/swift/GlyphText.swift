import AppKit
import CoreText
import Foundation

/// AppKit gestures, ink and accessibility for Tier-2 glyphs (LLP 1186.003 D4).
final class MacGlyphTextView: NSView, MacAccessibilityLeaf {
  weak var host: SessionView?
  private var wireString: String = ""
  private var lightInk: UInt32 = 0
  private var darkInk: UInt32 = 0
  private var hasAuthoredInk = false
  private var document = ExglWire.DecodedDocument.empty
  var decodedLines: [ExglWire.DecodedLine] { document.lines }
  private var sourceText: String { document.sourceText }
  private(set) var selectedRange: Range<Int>? {
    didSet {
      if oldValue != selectedRange { needsDisplay = true }
    }
  }
  private var selectionAnchor: Int?
  var axHidden: Bool = false

  override init(frame: NSRect) {
    super.init(frame: frame)
    wantsLayer = true
    layerContentsRedrawPolicy = .onSetNeedsDisplay
  }

  required init?(coder: NSCoder) {
    preconditionFailure("create MacGlyphTextView programmatically")
  }

  override var isFlipped: Bool { true }
  override var isOpaque: Bool { false }
  /// Static text never enters the Tab key-view loop (`LLP 1252` D3.1).
  override var acceptsFirstResponder: Bool { false }

  private var isInsidePressableControl: Bool {
    var cur = superview
    while let v = cur {
      if let box = v as? SceneBoxView, box.isPressable && !box.isDisabled { return true }
      cur = v.superview
    }
    return false
  }

  override func hitTest(_ point: NSPoint) -> NSView? {
    // Pass clicks through inside pressable controls (`apps/shop` ProductCard/MiniCard titles)
    // and when hidden or empty.
    guard !isHidden, !sourceText.isEmpty, !isInsidePressableControl else { return nil }
    return super.hitTest(point)
  }

  func resetForRecycle() {
    selectedRange = nil
    selectionAnchor = nil
    wireString = ""
    document = .empty
    needsDisplay = true
    axHidden = false
    setAccessibilityIdentifier("")
    appearance = nil
  }

  func apply(wire: String, lightInk: UInt32, darkInk: UInt32, hasInk: Bool, host: SessionView) {
    self.host = host
    if wire == wireString && self.lightInk == lightInk && self.darkInk == darkInk
      && self.hasAuthoredInk == hasInk
    {
      return
    }
    self.lightInk = lightInk
    self.darkInk = darkInk
    self.hasAuthoredInk = hasInk
    if wire != wireString {
      let old = sourceText
      wireString = wire
      document = ExglWire.decodeWire(wire) ?? .empty
      if selectedRange != nil || selectionAnchor != nil, !old.utf8.elementsEqual(sourceText.utf8) {
        selectedRange = nil
        selectionAnchor = nil
      }
    }
    needsDisplay = true
  }

  override func mouseDown(with event: NSEvent) {
    let pt = convert(event.locationInWindow, from: nil)
    guard let offset = document.hitTestCharacter(at: pt) else {
      selectedRange = nil
      return
    }
    window?.makeFirstResponder(self)
    if event.clickCount >= 2 {
      selectedRange = 0..<sourceText.utf8.count
      selectionAnchor = nil
      return
    }
    selectionAnchor = offset
    selectedRange = nil
  }

  override func mouseDragged(with event: NSEvent) {
    guard let anchor = selectionAnchor else { return }
    let pt = convert(event.locationInWindow, from: nil)
    if let cur = document.hitTestCharacter(at: pt) {
      let lo = min(anchor, cur)
      let hi = max(anchor, cur)
      selectedRange = hi > lo ? lo..<hi : nil
    }
  }

  @objc func copy(_ sender: Any?) {
    guard let text = document.text(in: selectedRange), !text.isEmpty else { return }
    NSPasteboard.general.clearContents()
    NSPasteboard.general.setString(text, forType: .string)
  }

  override func selectAll(_ sender: Any?) {
    if !sourceText.isEmpty { selectedRange = 0..<sourceText.utf8.count }
  }

  override func viewDidChangeEffectiveAppearance() {
    super.viewDidChangeEffectiveAppearance()
    needsDisplay = true
  }

  override func viewDidChangeBackingProperties() {
    super.viewDidChangeBackingProperties()
    if let scale = window?.backingScaleFactor { layer?.contentsScale = scale }
    needsDisplay = true
  }

  override func draw(_ dirtyRect: NSRect) {
    guard !decodedLines.isEmpty, let session = host?.session,
      let ctx = NSGraphicsContext.current?.cgContext
    else { return }
    if let sel = selectedRange {
      let rects = document.selectionRects(for: sel)
      if !rects.isEmpty {
        ctx.saveGState()
        ctx.setFillColor(NSColor.selectedTextBackgroundColor.cgColor)
        for r in rects { ctx.fill(r) }
        ctx.restoreGState()
      }
    }
    let dark = macViewIsDark(self)
    var inkCG: CGColor = NSColor.labelColor.cgColor
    effectiveAppearance.performAsCurrentDrawingAppearance {
      inkCG =
        hasAuthoredInk
        ? packedNSColor(dark ? darkInk : lightInk).cgColor : NSColor.labelColor.cgColor
    }
    ExglWire.draw(
      decodedLines, in: ctx, origin: .zero, height: bounds.height,
      font: { macTier2FontRef(session, $0, $1) },
      ink: { $0 == 0 ? inkCG : packedNSColor($0).cgColor })
  }

  override func isAccessibilityElement() -> Bool { !axHidden }
  override func accessibilityRole() -> NSAccessibility.Role? { .staticText }
  override func accessibilityValue() -> Any? { sourceText }
  override func accessibilityLabel() -> String? { sourceText }
}
