import CoreText
import ObjectiveC
import UIKit

/// Native CoreText glyph renderer for Tier-2 inline text (`LLP 1186.003` D4).
///
/// Decodes `EXGL` v1 (fast raw stress path) and `EXGL` v2 (interactive glyph
/// runs with per-glyph advances, UTF-8 source ranges, and source text) emitted
/// by `exact-text` + `CoreTextShaper`, drawing directly with `CTFontDrawGlyphs`
/// using the exact session-owned `CTFont` handles (`P12`: zero process-wide caches).
/// Provides cluster-accurate hit-testing, BiDi-safe selection rectangles,
/// long-press word selection + Copy/Select All menu, VoiceOver accessibility,
/// and session-scoped Dynamic Type / Bold Text / locale cache invalidation.
class GlyphTextView: UIView, UIEditMenuInteractionDelegate {
  typealias GlyphRun = ExglWire.GlyphRun
  typealias DecodedLine = ExglWire.DecodedLine
  typealias DecodedDocument = ExglWire.DecodedDocument

  weak var host: SessionView?
  private struct Highlight: Equatable {
    let bytes: Range<Int>
    let light: UInt32
    let dark: UInt32
  }
  private var highlights: [Highlight] = []
  private var wireString: String = ""
  private var inkColor: UIColor = .label
  private(set) var decodedLines: [DecodedLine] = []
  private(set) var sourceText: String = ""
  private(set) var isRTL: Bool = false

  /// Selected UTF-8 byte range inside `sourceText`, or `nil` when nothing is selected.
  private(set) var selectedRange: Range<Int>? {
    didSet {
      if oldValue != selectedRange {
        accessibilityValue = selectedText()
        setNeedsDisplay()
      }
    }
  }
  private var selectionAnchor: Int?
  private var editMenu: UIEditMenuInteraction?

  override init(frame: CGRect) {
    super.init(frame: frame)
    backgroundColor = .clear
    isOpaque = false
    contentMode = .redraw
    isUserInteractionEnabled = true
    isAccessibilityElement = true
    accessibilityTraits = .staticText

    let longPress = UILongPressGestureRecognizer(
      target: self, action: #selector(handleLongPress(_:)))
    longPress.minimumPressDuration = 0.28
    addGestureRecognizer(longPress)

    let tap = UITapGestureRecognizer(target: self, action: #selector(handleTap(_:)))
    tap.cancelsTouchesInView = false
    addGestureRecognizer(tap)

    let menu = UIEditMenuInteraction(delegate: self)
    addInteraction(menu)
    editMenu = menu
  }

  required init?(coder: NSCoder) {
    preconditionFailure("create GlyphTextView programmatically")
  }

  override var canBecomeFirstResponder: Bool { true }

  static func packedColor(_ light: UInt32, _ dark: UInt32) -> UIColor {
    UIColor { traits in
      let n = traits.userInterfaceStyle == .dark ? dark : light
      return UIColor(
        red: CGFloat((n >> 24) & 255) / 255.0,
        green: CGFloat((n >> 16) & 255) / 255.0,
        blue: CGFloat((n >> 8) & 255) / 255.0,
        alpha: CGFloat(n & 255) / 255.0
      )
    }
  }

  func resetRecycledGlyphText() {
    highlights = []
    wireString = ""
    sourceText = ""
    decodedLines = []
    isRTL = false
    inkColor = .label
    selectedRange = nil
    selectionAnchor = nil
    editMenu?.dismissMenu()
  }

  // EXGL carries UTF-8 offsets, but a paint-only change can leave the wire unchanged.
  private static func inlineHighlights(_ snapshot: Snapshot, _ id: UInt32) -> [Highlight] {
    var result: [Highlight] = []
    #if APPEARANCE
      var offset = 0
      var stack = Array(snapshot.children(id).reversed())
      while let child = stack.popLast() {
        guard snapshot.node(child)?.kind == SceneKind.text.rawValue else { continue }
        let nested = snapshot.children(child)
        if !nested.isEmpty {
          stack.append(contentsOf: nested.reversed())
          continue
        }
        let start = offset
        offset += snapshot.text(child).utf8.count
        if offset > start, let paint: ExactScenePaint = snapshot.row(child, .paint),
          (paint.background_light | paint.background_dark) & 255 != 0
        {
          result.append(
            Highlight(
              bytes: start..<offset, light: paint.background_light, dark: paint.background_dark))
        }
      }
    #endif
    return result
  }

  func apply(wire: String, ink: UIColor, host: SessionView, snapshot: Snapshot, id: UInt32) {
    self.host = host
    host.ensureTier2EnvironmentObserver()
    let next = Self.inlineHighlights(snapshot, id)
    if wire == wireString && ink == inkColor && next == highlights { return }
    highlights = next
    let wireChanged = wire != wireString
    wireString = wire
    inkColor = ink
    if wireChanged {
      let doc = Self.decodeWireDocument(wire)
      decodedLines = doc.lines
      sourceText = doc.sourceText
      isRTL = doc.isRTL
      accessibilityLabel = sourceText.isEmpty ? nil : sourceText
      if sourceText.isEmpty {
        selectedRange = nil
      } else if let sel = selectedRange, sel.upperBound > sourceText.utf8.count {
        selectedRange = nil
      }
    }
    setNeedsDisplay()
  }

  /// Line index containing `point` in view coordinates, for hit-testing over `LineRecord` bounds.
  func hitTestLine(at point: CGPoint) -> Int? {
    for (index, line) in decodedLines.enumerated() {
      let rect = CGRect(x: line.originX, y: line.originY, width: line.used, height: line.height)
      if rect.contains(point) { return index }
    }
    return nil
  }

  /// Maps a point in view coordinates to the nearest UTF-8 byte offset inside
  /// `sourceText`, handling LTR, RTL, and BiDi visual glyph order cleanly.
  func hitTestCharacter(at point: CGPoint, clampVertical: Bool = true) -> Int? {
    guard !decodedLines.isEmpty, !sourceText.isEmpty else { return nil }
    var targetLine: DecodedLine?
    for line in decodedLines {
      if point.y >= line.originY && point.y <= line.originY + line.height {
        targetLine = line
        break
      }
    }
    if targetLine == nil && clampVertical {
      if point.y < decodedLines[0].originY {
        targetLine = decodedLines[0]
      } else {
        targetLine = decodedLines.last
      }
    }
    guard let line = targetLine else { return nil }

    // Flatten visual glyphs carrying valid source ranges on this line.
    struct VisualGlyph {
      let minX: CGFloat
      let maxX: CGFloat
      let srcStart: Int
      let srcEnd: Int
    }
    var glyphs: [VisualGlyph] = []
    for run in line.runs {
      let count = min(
        run.positions.count,
        min(run.advances.count, min(run.sourceStarts.count, run.sourceEnds.count)))
      for i in 0..<count {
        let s0 = run.sourceStarts[i]
        let s1 = run.sourceEnds[i]
        guard s1 > s0 else { continue }
        let x0 = run.positions[i].x
        let adv = run.advances[i]
        let lo = min(x0, x0 + adv)
        let hi = max(x0, x0 + adv)
        if hi > lo {
          glyphs.append(VisualGlyph(minX: lo, maxX: hi, srcStart: s0, srcEnd: s1))
        }
      }
    }
    guard !glyphs.isEmpty else { return nil }
    glyphs.sort { $0.minX < $1.minX }

    // Determine whether local visual progression runs right-to-left around `idx`.
    func isLocallyRTL(_ idx: Int) -> Bool {
      if idx + 1 < glyphs.count && glyphs[idx + 1].srcStart != glyphs[idx].srcStart {
        return glyphs[idx + 1].srcStart < glyphs[idx].srcStart
      }
      if idx > 0 && glyphs[idx - 1].srcStart != glyphs[idx].srcStart {
        return glyphs[idx - 1].srcStart > glyphs[idx].srcStart
      }
      return isRTL
    }

    // Left / right margin clamping.
    if point.x <= glyphs[0].minX {
      return isLocallyRTL(0) ? glyphs[0].srcEnd : glyphs[0].srcStart
    }
    if let last = glyphs.last, point.x >= last.maxX {
      return isLocallyRTL(glyphs.count - 1) ? last.srcStart : last.srcEnd
    }

    var bestIdx = 0
    var bestDist = CGFloat.greatestFiniteMagnitude
    for (idx, g) in glyphs.enumerated() {
      if point.x >= g.minX && point.x <= g.maxX {
        bestIdx = idx
        break
      }
      let dist = point.x < g.minX ? (g.minX - point.x) : (point.x - g.maxX)
      if dist < bestDist {
        bestDist = dist
        bestIdx = idx
      }
    }
    let g = glyphs[bestIdx]
    let mid = (g.minX + g.maxX) * 0.5
    let rightHalf = point.x >= mid
    if isLocallyRTL(bestIdx) {
      return rightHalf ? g.srcStart : g.srcEnd
    }
    return rightHalf ? g.srcEnd : g.srcStart
  }

  /// Computes visual selection highlight rectangles (one or more per line for
  /// BiDi runs) covering the UTF-8 byte range `range` in `sourceText`.
  func selectionRects(for range: Range<Int>) -> [CGRect] {
    guard !range.isEmpty, !decodedLines.isEmpty else { return [] }
    var rects: [CGRect] = []
    for line in decodedLines {
      var spans: [(CGFloat, CGFloat)] = []
      for run in line.runs {
        let count = min(
          run.positions.count,
          min(run.advances.count, min(run.sourceStarts.count, run.sourceEnds.count)))
        for i in 0..<count {
          let s0 = run.sourceStarts[i]
          let s1 = run.sourceEnds[i]
          if s1 > range.lowerBound && s0 < range.upperBound {
            let x0 = run.positions[i].x
            let adv = run.advances[i]
            let lo = min(x0, x0 + adv)
            let hi = max(x0, x0 + adv)
            if hi > lo {
              spans.append((lo, hi))
            }
          }
        }
      }
      guard !spans.isEmpty else { continue }
      spans.sort { $0.0 < $1.0 }
      var curLo = spans[0].0
      var curHi = spans[0].1
      for span in spans.dropFirst() {
        if span.0 <= curHi + 1.0 {
          curHi = max(curHi, span.1)
        } else {
          rects.append(CGRect(x: curLo, y: line.originY, width: curHi - curLo, height: line.height))
          curLo = span.0
          curHi = span.1
        }
      }
      rects.append(CGRect(x: curLo, y: line.originY, width: curHi - curLo, height: line.height))
    }
    return rects
  }

  /// Returns the selected UTF-8 substring, or `nil` when no range is selected.
  func selectedText() -> String? {
    guard let sel = selectedRange, !sel.isEmpty else { return nil }
    let utf8 = sourceText.utf8
    let lo = max(0, min(sel.lowerBound, utf8.count))
    let hi = max(lo, min(sel.upperBound, utf8.count))
    let startIdx = utf8.index(utf8.startIndex, offsetBy: lo)
    let endIdx = utf8.index(utf8.startIndex, offsetBy: hi)
    guard
      let s = String.Index(startIdx, within: sourceText),
      let e = String.Index(endIdx, within: sourceText),
      s < e
    else {
      return nil
    }
    return String(sourceText[s..<e])
  }

  /// Selects the Unicode word enclosing `byteOffset` in `sourceText`.
  func wordRange(around byteOffset: Int) -> Range<Int> {
    let utf8 = sourceText.utf8
    let total = utf8.count
    guard total > 0 else { return 0..<0 }
    let clamped = max(0, min(byteOffset, total))
    var result: Range<Int>?
    sourceText.enumerateSubstrings(
      in: sourceText.startIndex..<sourceText.endIndex,
      options: .byWords
    ) { _, subRange, _, stop in
      let lo = utf8.distance(
        from: utf8.startIndex, to: subRange.lowerBound.samePosition(in: utf8) ?? utf8.startIndex)
      let hi = utf8.distance(
        from: utf8.startIndex, to: subRange.upperBound.samePosition(in: utf8) ?? utf8.endIndex)
      if clamped >= lo && clamped <= hi {
        result = lo..<hi
        stop = true
      } else if lo > clamped && result == nil {
        result = lo..<hi
        stop = true
      }
    }
    if let r = result, !r.isEmpty { return r }
    return 0..<total
  }

  @objc private func handleTap(_ gr: UITapGestureRecognizer) {
    if selectedRange != nil {
      selectedRange = nil
      selectionAnchor = nil
      editMenu?.dismissMenu()
    }
  }

  @objc private func handleLongPress(_ gr: UILongPressGestureRecognizer) {
    let pt = gr.location(in: self)
    switch gr.state {
    case .began:
      guard let offset = hitTestCharacter(at: pt, clampVertical: false) else { return }
      let word = wordRange(around: offset)
      guard !word.isEmpty else { return }
      becomeFirstResponder()
      selectionAnchor = word.lowerBound
      selectedRange = word
      UIImpactFeedbackGenerator(style: .light).impactOccurred()
    case .changed:
      guard let anchor = selectionAnchor, let cur = hitTestCharacter(at: pt, clampVertical: true)
      else {
        return
      }
      let lo = min(anchor, cur)
      let hi = max(anchor, cur)
      if hi > lo {
        selectedRange = lo..<hi
      }
    case .ended:
      guard let sel = selectedRange, !sel.isEmpty else { return }
      let rects = selectionRects(for: sel)
      let targetPt: CGPoint
      if let first = rects.first {
        targetPt = CGPoint(x: first.midX, y: first.minY)
      } else {
        targetPt = pt
      }
      let config = UIEditMenuConfiguration(identifier: nil, sourcePoint: targetPt)
      editMenu?.presentEditMenu(with: config)
    case .cancelled, .failed:
      selectionAnchor = nil
    default:
      break
    }
  }

  override func canPerformAction(_ action: Selector, withSender sender: Any?) -> Bool {
    if action == #selector(copy(_:)) {
      return selectedText() != nil
    }
    if action == #selector(selectAll(_:)) {
      return !sourceText.isEmpty
    }
    return super.canPerformAction(action, withSender: sender)
  }

  override func copy(_ sender: Any?) {
    if let text = selectedText() {
      UIPasteboard.general.string = text
    }
    selectedRange = nil
    selectionAnchor = nil
    editMenu?.dismissMenu()
  }

  override func selectAll(_ sender: Any?) {
    let total = sourceText.utf8.count
    guard total > 0 else { return }
    selectedRange = 0..<total
    if let first = selectionRects(for: 0..<total).first {
      let config = UIEditMenuConfiguration(
        identifier: nil,
        sourcePoint: CGPoint(x: first.midX, y: first.minY)
      )
      editMenu?.presentEditMenu(with: config)
    }
  }

  func editMenuInteraction(
    _ interaction: UIEditMenuInteraction,
    targetRectFor configuration: UIEditMenuConfiguration
  ) -> CGRect {
    if let sel = selectedRange, let first = selectionRects(for: sel).first {
      return first
    }
    return CGRect(origin: configuration.sourcePoint, size: .zero)
  }

  override func traitCollectionDidChange(_ previous: UITraitCollection?) {
    super.traitCollectionDidChange(previous)
    if traitCollection.hasDifferentColorAppearance(comparedTo: previous) {
      setNeedsDisplay()
    }
  }

  override func draw(_ rect: CGRect) {
    var at = superview
    while let view = at {
      if view is UIButton || view is UITextField { return }
      at = view.superview
    }
    guard let ctx = UIGraphicsGetCurrentContext(), let session = host?.session else { return }
    for highlight in highlights {
      let color = Self.packedColor(highlight.light, highlight.dark)
      ctx.setFillColor(color.resolvedColor(with: traitCollection).cgColor)
      ctx.fill(selectionRects(for: highlight.bytes))
    }
    if let sel = selectedRange, !sel.isEmpty {
      let rects = selectionRects(for: sel)
      if !rects.isEmpty {
        ctx.saveGState()
        let tint = tintColor ?? UIColor.systemBlue
        ctx.setFillColor(tint.withAlphaComponent(0.24).cgColor)
        for r in rects {
          let path = UIBezierPath(roundedRect: r.insetBy(dx: -1, dy: 0), cornerRadius: 3)
          ctx.addPath(path.cgPath)
          ctx.fillPath()
        }
        // Leading & trailing selection caret bars.
        ctx.setFillColor(tint.cgColor)
        if let first = rects.first {
          ctx.fill(CGRect(x: first.minX - 1, y: first.minY, width: 2, height: first.height))
        }
        if let last = rects.last {
          ctx.fill(CGRect(x: last.maxX - 1, y: last.minY, width: 2, height: last.height))
        }
        ctx.restoreGState()
      }
    }
    Self.drawLines(
      decodedLines,
      in: ctx,
      session: session,
      originX: 0,
      originY: 0,
      canvasHeight: bounds.height,
      ink: inkColor.resolvedColor(with: traitCollection).cgColor
    )
  }

  static func drawLines(
    _ lines: [DecodedLine],
    in ctx: CGContext,
    session: UnsafeMutableRawPointer,
    originX: CGFloat,
    originY: CGFloat,
    canvasHeight: CGFloat,
    ink: CGColor
  ) {
    ctx.saveGState()
    ctx.setFillColor(ink)
    ctx.translateBy(x: 0, y: canvasHeight)
    ctx.scaleBy(x: 1, y: -1)
    ctx.textMatrix = .identity

    var flipped: [CGPoint] = []
    for line in lines {
      for run in line.runs where !run.glyphs.isEmpty {
        guard let rawFont = exact_session_font_ref(session, run.faceIndex, run.sizeBits) else {
          continue
        }
        let ctFont = Unmanaged<CTFont>.fromOpaque(rawFont).takeUnretainedValue()
        let runInk: CGColor
        if run.colorRgba != 0 {
          let c = run.colorRgba
          runInk =
            UIColor(
              red: CGFloat((c >> 24) & 255) / 255.0,
              green: CGFloat((c >> 16) & 255) / 255.0,
              blue: CGFloat((c >> 8) & 255) / 255.0,
              alpha: CGFloat(c & 255) / 255.0
            ).cgColor
        } else {
          runInk = ink
        }
        ctx.setFillColor(runInk)
        flipped.removeAll(keepingCapacity: true)
        flipped.reserveCapacity(run.positions.count)
        for p in run.positions {
          flipped.append(CGPoint(x: originX + p.x, y: canvasHeight - (originY + p.y)))
        }
        CTFontDrawGlyphs(ctFont, run.glyphs, flipped, run.glyphs.count, ctx)
        if run.decorations != 0 && !flipped.isEmpty {
          var minX = CGFloat.greatestFiniteMagnitude
          var maxX = -CGFloat.greatestFiniteMagnitude
          for i in 0..<run.positions.count {
            let x0 = originX + run.positions[i].x
            let adv = i < run.advances.count ? run.advances[i] : 0
            minX = min(minX, min(x0, x0 + adv))
            maxX = max(maxX, max(x0, x0 + adv))
          }
          if maxX > minX {
            let fontSize = CGFloat(Float(bitPattern: run.sizeBits))
            let thickness = max(1.0, (fontSize / 16.0).rounded(.toNearestOrAwayFromZero))
            let baseY = canvasHeight - (originY + line.originY + line.baseline)
            if (run.decorations & 1) != 0 {
              let uy = baseY - max(1.8, fontSize * 0.12) - thickness * 0.5
              ctx.fill(CGRect(x: minX, y: uy, width: maxX - minX, height: thickness))
            }
            if (run.decorations & 2) != 0 {
              let sy = baseY + fontSize * 0.30 - thickness * 0.5
              ctx.fill(CGRect(x: minX, y: sy, width: maxX - minX, height: thickness))
            }
          }
        }
      }
    }
    ctx.restoreGState()
  }

  /// Decodes EXGL v1-v3 via the table-generated fail-closed `ExglWire` reader
  /// (`LLP 1236.000` D2).
  static func decodeRawDocument(
    _ buf: UnsafeRawBufferPointer,
    start: Int,
    length: Int
  ) -> DecodedDocument {
    ExglWire.decodeRaw(buf, start: start, length: length)
      ?? DecodedDocument(version: 0, lines: [], sourceText: "", isRTL: false)
  }

  static func decodeRawEXGL(
    _ buf: UnsafeRawBufferPointer,
    start: Int,
    length: Int
  ) -> [DecodedLine] {
    ExglWire.decodeRaw(buf, start: start, length: length)?.lines ?? []
  }

  private static func decodeWireDocument(_ b64: String) -> DecodedDocument {
    ExglWire.decodeWire(b64)
      ?? DecodedDocument(version: 0, lines: [], sourceText: "", isRTL: false)
  }
}

/// Session-owned observer invalidating Tier-2 CoreText caches and layout
/// `EnvRevision` on Dynamic Type, Bold Text, locale, or font changes (`P12`).
private final class Tier2EnvironmentObserver {
  private var tokens: [NSObjectProtocol] = []

  init(host: SessionView) {
    let names: [Notification.Name] = [
      Notification.Name(kCTFontManagerRegisteredFontsChangedNotification as String),
      NSLocale.currentLocaleDidChangeNotification,
      UIContentSizeCategory.didChangeNotification,
      UIAccessibility.boldTextStatusDidChangeNotification,
    ]
    tokens = names.map { name in
      NotificationCenter.default.addObserver(forName: name, object: nil, queue: .main) {
        [weak host] _ in
        guard let host, let session = host.session else { return }
        _ = exact_session_tier2_invalidate_env(session)
        host.setNeedsLayout()
        host.take()
        for view in host.views.values {
          if let g = view as? GlyphTextView {
            g.setNeedsDisplay()
          }
        }
      }
    }
  }

  deinit {
    for token in tokens {
      NotificationCenter.default.removeObserver(token)
    }
  }
}

private let tier2EnvObserverKey = UnsafeRawPointer(bitPattern: 0x5432_454E)!

extension SessionView {
  func ensureTier2EnvironmentObserver() {
    if objc_getAssociatedObject(self, tier2EnvObserverKey) != nil { return }
    let observer = Tier2EnvironmentObserver(host: self)
    objc_setAssociatedObject(
      self,
      tier2EnvObserverKey,
      observer,
      .OBJC_ASSOCIATION_RETAIN_NONATOMIC
    )
  }

  func resetRecycledGlyphText(_ view: UIView) {
    (view as? GlyphTextView)?.resetRecycledGlyphText()
  }

  func syncGlyphTextFace(_ id: UInt32) {
    guard let view = views[id] as? GlyphTextView, let s = snapshot else { return }
    let wire = stringBytes {
      exact_snapshot_side_text(s.raw, SceneTable.glyphlines.rawValue, UInt64(id), $0)
    }
    let ink: UIColor
    if let colour: ExactSceneTextColour = s.row(id, .textcolour) {
      ink = GlyphTextView.packedColor(colour.light, colour.dark)
    } else {
      ink = .label
    }
    view.apply(wire: wire, ink: ink, host: self, snapshot: s, id: id)
    bringTier2OverlayToFront()
  }
}
