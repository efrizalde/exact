import CoreText
import UIKit

// NSString.size includes optical tracking for tabular figures. Exclude
// spaces because SF Pro Display kerns ". " and ", " at 20 pt and above.
private final class AsciiGlyphTable {
  let height: CGFloat
  private var widths = [CGFloat](repeating: .nan, count: 128)

  init(_ font: UIFont) {
    let attrs: [NSAttributedString.Key: Any] = [.font: font]
    height = ("0" as NSString).size(withAttributes: attrs).height
    var chars = Array("0123456789.,+-:%$".utf16)
    var glyphs = [CGGlyph](repeating: 0, count: chars.count)
    CTFontGetGlyphsForCharacters(font as CTFont, &chars, &glyphs, chars.count)
    for i in chars.indices where glyphs[i] != 0 {
      let size = (String(UnicodeScalar(chars[i])!) as NSString).size(withAttributes: attrs)
      if size.height == height { widths[Int(chars[i])] = size.width }
    }
  }

  func size(_ text: Slice<UnsafeBufferPointer<UInt8>>) -> CGSize? {
    var sum: CGFloat = 0
    for byte in text {
      guard byte < 128, !widths[Int(byte)].isNaN else { return nil }
      sum += widths[Int(byte)]
    }
    return CGSize(width: sum, height: height)
  }
}

final class TextMeasurementResources {
  var breaks: CFStringTokenizer?
  private struct Style: Hashable {
    let font: MeasurementFont, height: CGFloat?, alignment: UInt32, mode: NSLineBreakMode
    let spacing: Float, direction: UInt32, useBounds: Bool, hyphenate: Bool
  }
  private var attributes: [Style: [NSAttributedString.Key: Any]] = [:]
  private var ascii: [UIFont: AsciiGlyphTable] = [:]
  private var configured: TypographyLabel?
  private var projection: UILabel?
  func measure(
    _ runs: UnsafeBufferPointer<ExactSceneMeasureRun>, _ p: ExactSceneMeasureParagraph,
    _ bytes: UnsafeBufferPointer<UInt8>, _ width: Float,
    _ resolveFont: (ExactSceneResolvedStyle) -> UIFont
  ) -> ExactSceneMetrics {
    var baseline: CGFloat = 0
    var height: CGFloat? = p.strut.line_height_set == 0 ? nil : CGFloat(p.strut.line_height)
    #if DEVELOPMENT
      if ProcessInfo.processInfo.arguments.contains("line-height-drawn-not-measured") {
        height = nil
      }
    #endif
    // Keep authored line boxes fractional through layout. Rounding each paragraph
    // before stacking it would move every following baseline.
    func fittedHeight(_ value: CGFloat) -> Float {
      if height != nil { return Float(value) }
      let scale = max(1, UITraitCollection.current.displayScale)
      return Float(ceil(value * scale) / scale)
    }
    let settings = paragraphSettings(p.clamp, p.overflow, p.whitespace)
    let rtl = p.direction == SceneKernelDirection.rtl.rawValue
    let minimum = width == 0 && width.sign == .minus
    let simple = runs.count == 1 && runs[0].style.spacing == 0 && !rtl
    if simple, let run = runs.first, run.text_count > 0,
      Int(run.text_offset) + Int(run.text_count) <= bytes.count
    {
      let font = resolveFont(run.style)
      var size: CGSize?
      if run.style.numeric == SceneKernelFontVariantNumeric.tabularnums.rawValue,
        MeasurementFont(run.style, bytes).usesPlainSystemFont
      {
        if ascii[font] == nil {
          if ascii.count == 64 { ascii.removeAll(keepingCapacity: true) }
          ascii[font] = AsciiGlyphTable(font)
        }
        size = ascii[font]?.size(
          bytes[Int(run.text_offset)..<Int(run.text_offset + run.text_count)])
      }
      if size == nil {
        let text = measurementText(run, bytes)
        let spaceExceedsOffer = minimum && run.style.family <= 2
        if !text.utf8.contains(where: { $0 == 9 || $0 == 10 || ($0 == 32 && spaceExceedsOffer) })
          && isCleanParagraph(text, SceneKernelWhiteSpace(rawValue: p.whitespace)!)
        {
          size = (text as NSString).size(withAttributes: [.font: font])
        }
      }
      if let s = size, height.map({ (s.height / $0).rounded() <= 1 }) ?? true,
        !width.isFinite || layoutAdvance(s.width) <= width
      {
        let h = fittedHeight(height ?? s.height)
        return ExactSceneMetrics(
          width: layoutAdvance(s.width), height: h,
          baseline: clampBaseline(typographyBaseline(font, height), height: h))
      }
    }
    let hyphenate = p.hyphens == SceneKernelHyphens.auto.rawValue
    // Let the same label choose discretionary breaks in measurement and display.
    let useBounds = simple && !hyphenate && settings.0 == 0 && settings.1 == .byWordWrapping
    func buildRun(_ run: ExactSceneMeasureRun) -> NSAttributedString {
      let font = resolveFont(run.style)
      baseline = max(baseline, typographyBaseline(font, height))
      let style = Style(
        font: MeasurementFont(run.style, bytes), height: height, alignment: p.alignment,
        mode: settings.1, spacing: run.style.spacing, direction: p.direction, useBounds: useBounds,
        hyphenate: hyphenate)
      let text = measurementText(run, bytes)
      if let hit = attributes[style] { return NSAttributedString(string: text, attributes: hit) }
      var built = lineAttributes(
        font, height, textAlignment(p.alignment), settings.1, CGFloat(run.style.spacing),
        rtl ? .rightToLeft : .leftToRight, hyphenate: hyphenate)
      // boundingRect shortens line fragments for a positive offset. The
      // baseline is measured separately. Keep UILabel's attributes intact.
      if useBounds, height != nil { built[.baselineOffset] = 0 }
      if attributes.count == 64 { attributes.removeAll(keepingCapacity: true) }
      attributes[style] = built
      return NSAttributedString(string: text, attributes: built)
    }
    let content: NSAttributedString =
      runs.count == 1
      ? buildRun(runs[0])
      : runs.reduce(into: NSMutableAttributedString()) { $0.append(buildRun($1)) }
    let paragraph = paragraphText(content, p.whitespace)
    let prewrap = p.whitespace == SceneKernelWhiteSpace.prewrap.rawValue
    let final = prewrap ? prewrappedLayout(paragraph) : paragraph
    let width = fittingWidth(width, final, p.wrap, self)
    if useBounds {
      let box = CGSize(
        width: width.isFinite ? CGFloat(width) : .greatestFiniteMagnitude,
        height: .greatestFiniteMagnitude)
      let m = final.boundingRect(
        with: box, options: [.usesLineFragmentOrigin, .usesFontLeading], context: nil
      ).size
      let h =
        height.flatMap { $0 > 0 && m.height > 0 ? $0 * max(1, (m.height / $0).rounded()) : nil }
        ?? m.height
      let mh = fittedHeight(h)
      // TextKit keeps the inline advance of preserved editor lines between physical pixels.
      return ExactSceneMetrics(
        width: minimum || prewrap ? layoutAdvance(m.width) : Float(ceil(m.width)), height: mh,
        baseline: clampBaseline(baseline, height: mh))
    }
    let label = configured ?? TypographyLabel()
    let measuring = projection ?? makeSizingLabel()
    (configured, projection, label.numberOfLines, label.lineBreakMode, label.attributedText) = (
      label, measuring, settings.0, settings.1, final
    )
    let measured = label.sizeThatFits(
      CGSize(width: CGFloat(width), height: .greatestFiniteMagnitude), projection: measuring)
    measuring.attributedText = nil
    label.attributedText = nil
    let mh = Float(measured.height)
    return ExactSceneMetrics(
      width: Float(ceil(measured.width)), height: mh,
      baseline: clampBaseline(baseline, height: mh))
  }
}
