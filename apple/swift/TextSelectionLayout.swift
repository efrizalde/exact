import UIKit

// Use the attributed string the label shows, including the authored fixed
// line height, tab stops and run fonts. Coordinates are local to the label.
@MainActor
final class SelectionLayout {
  let storage: NSTextStorage
  let layout = NSLayoutManager()
  let container: NSTextContainer
  let offset: CGPoint

  private let original: NSString
  private let insertions: [Int]

  init(_ label: UILabel, _ source: NSAttributedString) {
    original = source.string as NSString
    var bounds = label.bounds
    var text = source
    var breaks = [Int]()
    var display = label
    #if TYPOGRAPHY
      if let styled = label as? PlainTypographyLabel {
        // The projected text can wrap to a different number of lines.
        if let projected = styled as? TypographyLabel, projected.projectsText {
          text = projected.layoutText(source) { breaks.append($0) }
          display = UILabel(frame: bounds)
          display.numberOfLines = label.numberOfLines
          display.attributedText = text
        }
        bounds = styled.selectionBounds(for: display)
      }
    #endif
    insertions = breaks
    storage = NSTextStorage(attributedString: text)
    let area = display.textRect(
      forBounds: bounds, limitedToNumberOfLines: label.numberOfLines)
    offset = CGPoint(x: bounds.minX, y: area.minY)
    container = NSTextContainer(
      size: CGSize(width: max(0, bounds.width), height: .greatestFiniteMagnitude))
    layout.delegate = label as? NSLayoutManagerDelegate
    container.lineFragmentPadding = 0
    container.maximumNumberOfLines = label.numberOfLines
    container.lineBreakMode = label.lineBreakMode
    layout.addTextContainer(container)
    storage.addLayoutManager(layout)
    layout.ensureLayout(for: container)
  }

  // Each layout-only hint adds one UTF-16 unit. Both edges of that unit
  // correspond to the same insertion point in the selectable document.
  private func displayed(_ position: Int) -> Int {
    position + insertions.prefix { $0 <= position }.count
  }

  private func source(_ position: Int) -> Int {
    var cursor = position
    for at in insertions {
      if at >= cursor { break }
      cursor -= 1
    }
    return cursor
  }

  func index(_ point: CGPoint) -> Int {
    var fraction: CGFloat = 0
    let position = layout.characterIndex(
      for: CGPoint(x: point.x - offset.x, y: point.y - offset.y),
      in: container, fractionOfDistanceBetweenInsertionPoints: &fraction)
    guard position < storage.length else { return original.length }
    let cluster = (storage.string as NSString).rangeOfComposedCharacterSequence(at: position)
    return source(fraction > 0.5 ? NSMaxRange(cluster) : cluster.location)
  }

  func direction(_ position: Int) -> NSWritingDirection {
    guard storage.length > 0 else { return .natural }
    let glyph = layout.glyphIndexForCharacter(at: min(displayed(position), storage.length - 1))
    var level: UInt8 = 0
    _ = layout.getGlyphs(
      in: NSRange(location: glyph, length: 1), glyphs: nil,
      properties: nil, characterIndexes: nil, bidiLevels: &level)
    return level & 1 == 0 ? .leftToRight : .rightToLeft
  }

  func rectangles(_ range: NSRange, firstIn clip: CGRect? = nil) -> [CGRect] {
    let mapped = NSRange(displayed(range.location)..<displayed(NSMaxRange(range)))
    let glyphs = layout.glyphRange(forCharacterRange: mapped, actualCharacterRange: nil)
    var pieces: [CGRect] = []
    // A newline fills the remaining width of a TextKit selection rectangle.
    // Bound each visual run by its own line's occupied width and type metrics.
    layout.enumerateLineFragments(forGlyphRange: glyphs) { line, used, _, row, stop in
      var cut = NSIntersectionRange(row, glyphs)
      // A tail ellipsis occupies space but belongs to none of the omitted runs.
      if self.container.lineBreakMode == .byTruncatingTail && row.length > 0 {
        let hidden = self.layout.truncatedGlyphRange(inLineFragmentForGlyphAt: row.location)
        if hidden.location != NSNotFound {
          cut = NSIntersectionRange(cut, NSRange(location: 0, length: hidden.location))
        }
      }
      guard cut.length > 0, used.width > 0 else { return }
      let index = self.layout.characterIndexForGlyph(at: cut.location)
      guard index < self.storage.length else { return }
      let font = self.storage.attribute(.font, at: index, effectiveRange: nil) as? UIFont
      let baseline = line.minY + self.layout.location(forGlyphAt: cut.location).y
      self.layout.enumerateEnclosingRects(
        forGlyphRange: cut,
        withinSelectedGlyphRange: NSRange(location: NSNotFound, length: 0), in: self.container
      ) { rect, done in
        var fragment = rect.intersection(used)
        guard !fragment.isEmpty else { return }
        if let font {
          fragment.origin.y = baseline - font.ascender
          fragment.size.height = font.ascender - font.descender
        }
        let local = fragment.offsetBy(dx: self.offset.x, dy: self.offset.y)
        let box = clip.map { $0.intersection(local) } ?? local
        if box.isEmpty { return }
        pieces.append(box)
        if clip != nil { done.pointee = true }
      }
      if clip != nil && !pieces.isEmpty { stop.pointee = true }
    }
    return pieces
  }

  func caret(_ position: Int) -> CGRect {
    guard storage.length > 0 else { return .zero }
    let atEnd = position == original.length
    let index = atEnd ? position - 1 : position
    let cluster = original.rangeOfComposedCharacterSequence(at: index)
    guard let rect = rectangles(cluster).first else { return .zero }
    let right = atEnd != (direction(index) == .rightToLeft)
    return CGRect(x: right ? rect.maxX : rect.minX, y: rect.minY, width: 1, height: rect.height)
  }
}
