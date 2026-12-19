import AppKit
import CoreText
import Foundation

/// AppKit gestures, ink and accessibility for Tier-2 glyphs (LLP 1186.003 D4).
final class MacGlyphTextView: SceneTextLayerView, MacAccessibilityLeaf {
  weak var host: SessionView?
  private var wireString: String = ""
  private var ink: (UInt32, UInt32)?
  private var document = ExglWire.DecodedDocument.empty
  var decodedLines: [ExglWire.DecodedLine] { document.lines }
  private var sourceText: String { document.sourceText }
  private(set) var selectedRange: Range<Int>? {
    didSet { if oldValue != selectedRange { invalidateBitmap() } }
  }
  private var selectionAnchor: Int?
  var axHidden: Bool = false

  /// Static text never enters the Tab key-view loop (`LLP 1252` D3.1).
  override var acceptsFirstResponder: Bool { false }

  private var isInsidePressableControl: Bool {
    superview.map {
      sequence(first: $0, next: \.superview).contains {
        ($0 as? SceneBoxView).map { $0.isPressable && !$0.isDisabled } ?? false
      }
    } ?? false
  }

  override func hitTest(_ point: NSPoint) -> NSView? {
    guard !isHidden, !sourceText.isEmpty, !isInsidePressableControl else { return nil }
    return super.hitTest(point)
  }

  func resetForRecycle(keeping wire: String? = nil) {
    selectedRange = nil
    selectionAnchor = nil
    if wire == nil {
      host = nil
      ink = nil
    }
    // The wire includes font, positions and run paint. Only the selection belongs to the old row.
    if wire != wireString {
      wireString = ""
      document = .empty
      clearBitmap()
      needsDisplay = true
    }
    axHidden = false
    if !axIdentifier.isEmpty { setAccessibilityIdentifier("") }
    if appearance != nil { appearance = nil }
  }

  func apply(wire: String, lightInk: UInt32, darkInk: UInt32, hasInk: Bool, host: SessionView) {
    let nextInk = hasInk ? (lightInk, darkInk) : nil
    let sameGlyphs = wire == wireString
    if sameGlyphs && ink?.0 == nextInk?.0 && ink?.1 == nextInk?.1 && self.host === host { return }
    self.host = host
    ink = nextInk
    if !sameGlyphs {
      let old = sourceText
      wireString = wire
      document = ExglWire.decodeWire(wire) ?? .empty
      if selectedRange != nil || selectionAnchor != nil, !old.utf8.elementsEqual(sourceText.utf8) {
        selectedRange = nil
        selectionAnchor = nil
      }
    }
    invalidateBitmap()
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
    guard let anchor = selectionAnchor,
      let cur = document.hitTestCharacter(at: convert(event.locationInWindow, from: nil))
    else { return }
    let lo = min(anchor, cur)
    let hi = max(anchor, cur)
    selectedRange = hi > lo ? lo..<hi : nil
  }

  @objc func copy(_ sender: Any?) {
    guard let text = document.text(in: selectedRange), !text.isEmpty else { return }
    NSPasteboard.general.clearContents()
    NSPasteboard.general.setString(text, forType: .string)
  }

  override func selectAll(_ sender: Any?) {
    if !sourceText.isEmpty { selectedRange = 0..<sourceText.utf8.count }
  }

  override func layout() {
    super.layout()
    layoutBitmap()
  }

  private func renderGlyphs(in ctx: CGContext, drawing: NSAppearance) {
    guard !decodedLines.isEmpty, let session = host?.session else { return }
    if let sel = selectedRange {
      let rects = document.selectionRects(for: sel)
      if !rects.isEmpty {
        ctx.saveGState()
        drawing.performAsCurrentDrawingAppearance {
          ctx.setFillColor(NSColor.selectedTextBackgroundColor.cgColor)
        }
        for r in rects { ctx.fill(r) }
        ctx.restoreGState()
      }
    }
    let dark = drawing.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
    let inkCG = ink.map { packedNSColor(dark ? $0.1 : $0.0).cgColor } ?? macLabelInk(drawing)
    ExglWire.draw(
      decodedLines, in: ctx, origin: .zero, height: bounds.height,
      font: { macTier2FontRef(session, $0, $1) },
      ink: { $0 == 0 ? inkCG : packedNSColor($0).cgColor })
  }

  private func glyphEdge(_ session: UnsafeMutableRawPointer) -> CGFloat {
    let full = bounds.width
    guard selectedRange == nil else { return full }
    var right: CGFloat = 0
    for line in decodedLines {
      if line.originX + line.used >= bounds.width { return full }
      for run in line.runs where !run.glyphs.isEmpty {
        guard run.decorations == 0,
          let ref = macTier2FontRef(session, run.faceIndex, run.sizeBits)
        else { return full }
        // A glyph can overhang its advance. Bound the ink at the rightmost origin in each run.
        let face = Unmanaged<CTFont>.fromOpaque(ref).takeUnretainedValue()
        let ink = CTFontGetBoundingRectsForGlyphs(
          face, .horizontal, run.glyphs, nil, run.glyphs.count)
        let origin = run.positions.reduce(CGFloat.zero) { max($0, $1.x) }
        right = max(right, origin + ink.maxX)
      }
    }
    return right
  }

  override func updateLayer() {
    guard layer != nil else { return }
    guard !isHiddenOrHasHiddenAncestor, !decodedLines.isEmpty, let session = host?.session,
      bounds.width > 0.5, bounds.height > 0.5
    else { return clearBitmap() }
    let drawing = macViewAppearance(self)
    guard let (scale, space) = redrawTarget(drawing) else { return }
    guard let ctx = textBitmap(glyphEdge(session), scale, space) else { return clearBitmap() }
    ctx.translateBy(x: 0, y: CGFloat(ctx.height))
    ctx.scaleBy(x: scale, y: -scale)
    renderGlyphs(in: ctx, drawing: drawing)
    guard let img = ctx.makeImage() else { return clearBitmap() }
    storeBitmap(img, scale: scale, appearance: drawing)
  }

  override func draw(_ dirtyRect: NSRect) {
    guard let ctx = NSGraphicsContext.current?.cgContext else { return }
    renderGlyphs(in: ctx, drawing: macViewAppearance(self))
  }

  override func isAccessibilityElement() -> Bool { !axHidden }
  override func accessibilityRole() -> NSAccessibility.Role? { .staticText }
  override func accessibilityValue() -> Any? { sourceText }
  override func accessibilityLabel() -> String? { sourceText }
}
