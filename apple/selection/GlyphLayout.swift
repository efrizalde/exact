import CoreText
import Foundation

// Visual order can differ from source order. Keep the original UTF-8 cluster
// bounds even when the advance is negative.
private struct GlyphSpan {
  let left, right: CGFloat
  let start, end: Int
}

extension ExglWire.DecodedLine {
  fileprivate func visitSpans(_ visit: (GlyphSpan) -> Void) {
    for run in runs {
      let count = min(
        run.positions.count, run.advances.count, run.sourceStarts.count, run.sourceEnds.count)
      for i in 0..<count {
        let x = run.positions[i].x
        let end = x + run.advances[i]
        guard x != end else { continue }
        visit(
          GlyphSpan(
            left: min(x, end), right: max(x, end),
            start: run.sourceStarts[i], end: run.sourceEnds[i]))
      }
    }
  }
}

extension ExglWire.DecodedDocument {
  static let empty = Self(version: 0, lines: [], sourceText: "", isRTL: false)

  func hitTestCharacter(at point: CGPoint, clampVertical: Bool = true) -> Int? {
    guard !sourceText.isEmpty, let first = lines.first else { return nil }
    let inside = lines.first { point.y >= $0.originY && point.y <= $0.originY + $0.height }
    let outside = point.y < first.originY ? first : lines.last
    guard let line = inside ?? (clampVertical ? outside : nil) else { return nil }
    var spans: [GlyphSpan] = []
    line.visitSpans { if $0.end > $0.start { spans.append($0) } }
    spans.sort { $0.left < $1.left }
    guard let last = spans.last else { return nil }

    func edge(_ i: Int, right: Bool) -> Int {
      let span = spans[i]
      let rtl: Bool
      if i + 1 < spans.count && spans[i + 1].start != span.start {
        rtl = spans[i + 1].start < span.start
      } else if i > 0 && spans[i - 1].start != span.start {
        rtl = spans[i - 1].start > span.start
      } else {
        rtl = isRTL
      }
      return right == rtl ? span.start : span.end
    }

    if point.x <= spans[0].left { return edge(0, right: false) }
    if point.x >= last.right { return edge(spans.count - 1, right: true) }
    var best = 0
    var distance = CGFloat.greatestFiniteMagnitude
    for (i, span) in spans.enumerated() {
      let gap = max(span.left - point.x, point.x - span.right)
      if gap < distance {
        distance = gap
        best = i
        if gap <= 0 { break }
      }
    }
    return edge(best, right: point.x >= (spans[best].left + spans[best].right) * 0.5)
  }

  func selectionRects(for range: Range<Int>) -> [CGRect] {
    guard !range.isEmpty else { return [] }
    var rects: [CGRect] = []
    for line in lines {
      var spans: [(CGFloat, CGFloat)] = []
      line.visitSpans { span in
        if span.end > range.lowerBound && span.start < range.upperBound {
          spans.append((span.left, span.right))
        }
      }
      spans.sort { $0.0 < $1.0 }
      guard var (left, right) = spans.first else { continue }
      for (lo, hi) in spans.dropFirst() {
        if lo > right + 1 {
          rects.append(CGRect(x: left, y: line.originY, width: right - left, height: line.height))
          left = lo
        }
        right = max(right, hi)
      }
      rects.append(CGRect(x: left, y: line.originY, width: right - left, height: line.height))
    }
    return rects
  }

  func text(in selection: Range<Int>?) -> String? {
    guard let selection, !selection.isEmpty else { return nil }
    let bytes = sourceText.utf8
    let range = selection.clamped(to: 0..<bytes.count)
    let lo = bytes.index(bytes.startIndex, offsetBy: range.lowerBound)
    let hi = bytes.index(lo, offsetBy: range.count)
    guard !range.isEmpty, let start = String.Index(lo, within: sourceText),
      let end = String.Index(hi, within: sourceText)
    else { return nil }
    return String(sourceText[start..<end])
  }
}

extension ExglWire {
  static func draw(
    _ lines: [DecodedLine], in ctx: CGContext, origin: CGPoint, height: CGFloat,
    font: (UInt32, UInt32) -> UnsafeRawPointer?, ink: (UInt32) -> CGColor
  ) {
    ctx.saveGState()
    ctx.translateBy(x: 0, y: height)
    ctx.scaleBy(x: 1, y: -1)
    ctx.textMatrix = .identity
    var positions: [CGPoint] = []
    for line in lines {
      for run in line.runs where !run.glyphs.isEmpty {
        guard let ref = font(run.faceIndex, run.sizeBits) else { continue }
        let face = Unmanaged<CTFont>.fromOpaque(ref).takeUnretainedValue()
        ctx.setFillColor(ink(run.colorRgba))
        positions.removeAll(keepingCapacity: true)
        positions.reserveCapacity(run.positions.count)
        for p in run.positions {
          positions.append(CGPoint(x: origin.x + p.x, y: height - (origin.y + p.y)))
        }
        CTFontDrawGlyphs(face, run.glyphs, positions, run.glyphs.count, ctx)
        guard run.decorations != 0 else { continue }
        var left = CGFloat.greatestFiniteMagnitude
        var right = -CGFloat.greatestFiniteMagnitude
        for (i, p) in positions.enumerated() {
          let end = p.x + (i < run.advances.count ? run.advances[i] : 0)
          left = min(left, p.x, end)
          right = max(right, p.x, end)
        }
        guard right > left else { continue }
        let size = CGFloat(Float(bitPattern: run.sizeBits))
        let thickness = max(1, (size / 16).rounded())
        let baseline = height - (origin.y + line.originY + line.baseline)
        func rule(_ y: CGFloat) {
          ctx.fill(CGRect(x: left, y: y - thickness * 0.5, width: right - left, height: thickness))
        }
        if run.decorations & decoUnderline != 0 { rule(baseline - max(1.8, size * 0.12)) }
        if run.decorations & decoLineThrough != 0 { rule(baseline + size * 0.30) }
      }
    }
    ctx.restoreGState()
  }
}
