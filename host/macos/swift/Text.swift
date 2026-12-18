import AppKit
import CoreText
import Foundation

func macTextWeight(_ css: UInt32) -> NSFont.Weight {
  let weights: [NSFont.Weight] = [
    .ultraLight, .thin, .light, .regular, .medium, .semibold, .bold, .heavy, .black,
  ]
  let clamped = min(8, max(0, CGFloat(css) / 100.0 - 1.0))
  let lo = Int(clamped)
  let hi = min(8, lo + 1)
  let frac = clamped - CGFloat(lo)
  return NSFont.Weight(
    rawValue: weights[lo].rawValue + (weights[hi].rawValue - weights[lo].rawValue) * frac)
}

func resolveMacFont(
  size: CGFloat, weight: UInt32, slant: UInt32, numeric: UInt32, family: UInt32 = 0
)
  -> NSFont
{
  let points = max(1, size)
  let w = weight == 0 ? NSFont.Weight.regular : macTextWeight(weight)
  var font: NSFont
  switch family {
  case 5, 6:
    font = NSFont.monospacedSystemFont(ofSize: points, weight: w)
  case 3, 4, 7:
    let sys = NSFont.systemFont(ofSize: points, weight: w)
    font =
      sys.fontDescriptor.withDesign(family == 7 ? .rounded : .serif)
      .flatMap { NSFont(descriptor: $0, size: points) } ?? sys
  default:
    font = NSFont.systemFont(ofSize: points, weight: w)
  }
  if slant != 0,
    let italic = NSFont(
      descriptor: font.fontDescriptor.withSymbolicTraits(
        font.fontDescriptor.symbolicTraits.union(.italic)), size: points)
  {
    font = italic
  }
  return macNumericFont(font, numeric)
}

func macNumericFont(_ font: NSFont, _ numeric: UInt32) -> NSFont {
  guard numeric == 1 else { return font }
  let settings: [[NSFontDescriptor.FeatureKey: Int]] = [
    [.typeIdentifier: kNumberSpacingType, .selectorIdentifier: kMonospacedNumbersSelector]
  ]
  let desc = font.fontDescriptor.addingAttributes([.featureSettings: settings])
  return NSFont(descriptor: desc, size: font.pointSize) ?? font
}

/// Plain text measurement callback used by `#![no_std]` minimal core products (`apps/hello`).
func measurePlainTextMac(
  _ bytes: UnsafePointer<UInt8>?, _ count: Int, _ size: Float, _ width: Float,
  _ out: UnsafeMutablePointer<ExactSceneMetrics>?
) {
  guard let out else { return }
  let text =
    bytes.map { String(decoding: UnsafeBufferPointer(start: $0, count: count), as: UTF8.self) }
    ?? ""
  let font = NSFont.systemFont(ofSize: CGFloat(max(1, size)))
  out.pointee = measureAttributedMac(
    NSAttributedString(string: text, attributes: [.font: font]),
    font: font, width: width, lineHeight: nil, clamp: 0)
}

/// Session-free CoreText measurement helper for `ExactStyledMeasure` (`LLP 1252` D4).
func measureStyledTextMac(
  _ runs: UnsafePointer<ExactSceneMeasureRun>?, _ count: Int,
  _ paragraph: UnsafePointer<ExactSceneMeasureParagraph>?, _ bytes: UnsafePointer<UInt8>?,
  _ byteCount: Int, _ width: Float, _ out: UnsafeMutablePointer<ExactSceneMetrics>?
) {
  guard let runs, let paragraph, let bytes, let out else { return }
  let runBuf = UnsafeBufferPointer(start: runs, count: count)
  let arena = UnsafeBufferPointer(start: bytes, count: byteCount)
  let p = paragraph.pointee
  let lineHeight: CGFloat? = p.strut.line_height_set == 0 ? nil : CGFloat(p.strut.line_height)
  let whitespace = p.whitespace
  let clamp = macWhitespaceIsNowrap(whitespace) ? 1 : Int(p.clamp)
  let effectiveWidth = macWhitespaceWraps(whitespace) ? width : Float.infinity

  func runFont(_ run: ExactSceneMeasureRun) -> NSFont {
    let s = run.style
    return resolveMacCustomFont(nil, s.family, CGFloat(s.size), s.weight, s.slant, s.numeric)
      ?? resolveMacFont(
        size: CGFloat(s.size), weight: s.weight, slant: s.slant, numeric: s.numeric,
        family: s.family)
  }

  if runBuf.count == 1 {
    let run = runBuf[0]
    let font = runFont(run)
    let text = normalizeMacWhitespace(
      sliceUTF8(arena, run.text_offset, run.text_count), whitespace: whitespace)
    var attrs: [CFString: Any] = [kCTFontAttributeName: font]
    if run.style.spacing != 0 { attrs[kCTKernAttributeName] = CGFloat(run.style.spacing) }
    let label = CFAttributedStringCreate(nil, text as CFString, attrs as CFDictionary)!
    out.pointee = measureMacLabel(
      text, label as NSAttributedString, font: font, spacing: run.style.spacing,
      width: CGFloat(effectiveWidth), clamp: clamp, lineHeight: lineHeight)
    return
  }

  let composed = NSMutableAttributedString()
  var leadFont = NSFont.systemFont(ofSize: CGFloat(max(1, p.strut.size)))
  let paragraphStyle = lineHeight.map(macParagraphStyle)
  for (idx, run) in runBuf.enumerated() {
    let font = runFont(run)
    if idx == 0 { leadFont = font }
    // The layout seam resolved spaces across the whole paragraph.
    let text = sliceUTF8(arena, run.text_offset, run.text_count)
    var attrs: [NSAttributedString.Key: Any] = [.font: font]
    if run.style.spacing != 0 { attrs[.kern] = CGFloat(run.style.spacing) }
    if let paragraphStyle { attrs[.paragraphStyle] = paragraphStyle }
    composed.append(NSAttributedString(string: text, attributes: attrs))
  }
  out.pointee = measureAttributedMac(
    composed, font: leadFont, width: effectiveWidth, lineHeight: lineHeight,
    clamp: clamp)
}

private func sliceUTF8(
  _ arena: UnsafeBufferPointer<UInt8>, _ offset: UInt32, _ count: UInt32
) -> String {
  let start = Int(offset)
  let len = Int(count)
  guard len > 0, start >= 0, start + len <= arena.count else { return "" }
  return String(
    decoding: UnsafeBufferPointer(rebasing: arena[start..<(start + len)]), as: UTF8.self)
}

func normalizeMacWhitespace(_ input: String, whitespace: UInt32) -> String {
  if macWhitespaceIsPre(whitespace) {
    guard input.utf8.contains(13) else { return input }
    return input.replacingOccurrences(of: "\r\n", with: "\n")
      .replacingOccurrences(of: "\r", with: "\n")
  }
  return collapseWhitespace(input, preservingLines: macWhitespaceIsPreLine(whitespace))
}

func collapseWhitespace(_ input: String, preservingLines: Bool = false) -> String {
  // Already normalized labels can share their original UTF-8 storage.
  if input.utf8.withContiguousStorageIfAvailable({ bytes in
    var previous: UInt8 = 32
    for byte in bytes {
      if byte < 32 || (byte == 32 && previous == 32) { return false }
      previous = byte
    }
    return previous != 32
  }) == true {
    return input
  }
  // CRLF is one Swift Character. Match CSS whitespace bytes without splitting UTF-8 scalars.
  var out: [UInt8] = []
  out.reserveCapacity(input.utf8.count)
  var pendingSpace = false
  var afterCR = false
  for byte in input.utf8 {
    if preservingLines && (byte == 10 || byte == 13) {
      if byte != 10 || !afterCR { out.append(10) }
      pendingSpace = false
    } else if byte == 32 || byte == 9 || byte == 10 || byte == 12 || byte == 13 {
      pendingSpace = true
    } else {
      if pendingSpace, let last = out.last, last != 10 { out.append(32) }
      pendingSpace = false
      out.append(byte)
    }
    afterCR = byte == 13
  }
  return String(decoding: out, as: UTF8.self)
}

// Core Text breaks on the Unicode newline set. Scan normalized UTF-8 so a long
// single line needs no Character iteration or conversion to UTF-16.
private func macNeedsTextFrame(_ text: String) -> Bool {
  if let needsFrame = text.utf8.withContiguousStorageIfAvailable({ bytes in
    for i in bytes.indices {
      switch bytes[i] {
      case 9...13:
        return true
      case 0xC2 where i + 1 < bytes.count && bytes[i + 1] == 0x85:
        return true
      case 0xE2
      where i + 2 < bytes.count && bytes[i + 1] == 0x80
        && (bytes[i + 2] == 0xA8 || bytes[i + 2] == 0xA9):
        return true
      default:
        continue
      }
    }
    return false
  }) {
    return needsFrame
  }
  return text.rangeOfCharacter(from: .newlines) != nil || text.utf8.contains(9)
}

func clampBaseline(_ value: CGFloat, height: Float) -> Float {
  Float(min(CGFloat(height), max(0, value)))
}

private func macCanPreview(_ length: Int, _ clamp: Int) -> Bool {
  clamp > 0 && length >= 128 * (clamp + 2)
}

private func macPreviewPrefix(_ text: NSAttributedString, width: CGFloat, clamp: Int)
  -> NSAttributedString?
{
  guard macCanPreview(text.length, clamp), width.isFinite, width > 0 else { return nil }
  // Estimate only how much to try. Core Text must still confirm overflow and direction.
  var units = 64
  if let font = text.attribute(.font, at: 0, effectiveRange: nil),
    CFGetTypeID(font as CFTypeRef) == CTFontGetTypeID()
  {
    let ems = width / max(1, CTFontGetSize(font as! CTFont))
    guard ems < CGFloat(text.length) else { return nil }
    units = max(units, Int(min(512, ceil(2.75 * ems))))
  }
  let budget = min(text.length / 2, units * (clamp + 2))
  let string = text.string as NSString
  // In a series of short paragraphs the visible lines and both context
  // lines can end well before the estimate. Leave one more break for overflow.
  var start = 0
  for count in 1...(clamp + 3) {
    let next = string.range(
      of: "\n", options: .literal, range: NSRange(location: start, length: budget - start))
    if next.location == NSNotFound { break }
    start = NSMaxRange(next)
    if count == clamp + 3 {
      return text.attributedSubstring(from: NSRange(location: 0, length: start))
    }
  }
  var end = string.range(
    of: " ", options: .backwards, range: NSRange(location: budget / 2, length: budget / 2)
  ).location
  if end == NSNotFound {
    // Some scripts allow line breaks between characters without any spaces.
    guard
      let tokens = CFStringTokenizerCreate(
        nil, string, CFRange(location: 0, length: string.length), kCFStringTokenizerUnitLineBreak,
        nil),
      !CFStringTokenizerGoToTokenAtIndex(tokens, budget).isEmpty
    else { return nil }
    end = CFStringTokenizerGetCurrentTokenRange(tokens).location
    guard end >= budget / 2, end <= budget else { return nil }
  }
  return text.attributedSubstring(from: NSRange(location: 0, length: end))
}

enum MacTextFit {
  case line(CTLine)
  case frame(CTFrame)
}

func macTextFit(
  _ text: NSAttributedString, width: CGFloat, clamp: Int, lineHeight: CGFloat?, spacing: Float = 0
) -> MacTextFit {
  // Keep short labels on CTLine. For longer paragraphs without a preview,
  // reuse the fit probe's shaping if the whole line overflows.
  if width.isFinite, width >= 1, clamp != 1, text.length >= 64, !macCanPreview(text.length, clamp) {
    let styled = macPreviewLineHeight(text, lineHeight)
    let setter = CTTypesetterCreateWithAttributedString(styled)
    let line = CTTypesetterCreateLine(setter, CFRange(location: 0, length: styled.length))
    if CTLineGetTypographicBounds(line, nil, nil, nil) <= width { return .line(line) }
    let frame = macLayoutFrame(
      styled, width: width, clamp: clamp, maximum: 1_000_000, typesetter: setter)
    return .frame(frame.0)
  }
  guard spacing == 0, clamp > 0, width.isFinite, width >= 1,
    let part = macPreviewPrefix(text, width: width, clamp: clamp)
  else { return .line(CTLineCreateWithAttributedString(text)) }

  // Only a multiline preview can reuse the frame for measurement.
  if clamp > 1,
    let (frame, _) = macPreviewLayout(
      macPreviewLineHeight(part, lineHeight), width: width, clamp: clamp, maximum: 100_000)
  {
    var advance: CGFloat = 0
    for line in CTFrameGetLines(frame) as! [CTLine] {
      advance +=
        CGFloat(CTLineGetTypographicBounds(line, nil, nil, nil))
        - CTLineGetTrailingWhitespaceWidth(line)
      if advance > 2 * width { return .frame(frame) }
    }
  }

  // A prefix can rule out a fit. Only the full line may establish one.
  let line = CTLineCreateWithAttributedString(part)
  if macLineOverflows(line, width: width, text: part.string as NSString) { return .line(line) }
  return .line(CTLineCreateWithAttributedString(text))
}

private func macLineOverflows(_ line: CTLine, width: CGFloat, text: NSString) -> Bool {
  let advance = CGFloat(CTLineGetTypographicBounds(line, nil, nil, nil))
  return advance - CTLineGetTrailingWhitespaceWidth(line) > 2 * width
    && macStableDirection([line][...], text: text)
}

private func macParagraphStyle(_ height: CGFloat) -> NSMutableParagraphStyle {
  let style = NSMutableParagraphStyle()
  style.minimumLineHeight = height
  style.maximumLineHeight = height
  return style
}

private func macPreviewLineHeight(_ text: NSAttributedString, _ height: CGFloat?)
  -> NSAttributedString
{
  guard let height else { return text }
  let styled = NSMutableAttributedString(attributedString: text)
  styled.addAttribute(
    .paragraphStyle, value: macParagraphStyle(height),
    range: NSRange(location: 0, length: text.length))
  return styled
}

// Read through the first hidden line so truncation can distinguish a fit from overflow.
// Grow the path for large fonts and line heights until Core Text has answered that question.
private func macLayoutFrame(
  _ part: NSAttributedString, width: CGFloat, clamp: Int, maximum: CGFloat,
  typesetter: CTTypesetter? = nil
) -> (CTFrame, CGFloat) {
  let setter =
    typesetter.map(CTFramesetterCreateWithTypesetter)
    ?? CTFramesetterCreateWithAttributedString(part)
  var height = clamp > 0 ? min(maximum, 32 * (CGFloat(clamp) + 1)) : maximum
  while true {
    let path = CGPath(rect: CGRect(x: 0, y: 0, width: width, height: height), transform: nil)
    let frame = CTFramesetterCreateFrame(setter, CFRange(location: 0, length: 0), path, nil)
    if height == maximum || CFArrayGetCount(CTFrameGetLines(frame)) > clamp
      || CTFrameGetVisibleStringRange(frame).length == part.length
    {
      return (frame, height)
    }
    height = min(maximum, height * 2)
  }
}

private func macPreviewLayout(
  _ part: NSAttributedString, width: CGFloat, clamp: Int, maximum: CGFloat,
  leadingClip: Bool = false
) -> (CTFrame, CGFloat)? {
  let trial = macLayoutFrame(part, width: width, clamp: clamp, maximum: maximum)
  let lines = CTFrameGetLines(trial.0) as! [CTLine]
  // A left-aligned clipped line needs horizontal context in place of hidden lines.
  if leadingClip, clamp == 1, lines.count == 1, let line = lines.first,
    macLineOverflows(line, width: width, text: part.string as NSString)
  {
    return trial
  }
  guard lines.count >= clamp + 2,
    lines.count > clamp + 2 || CTFrameGetVisibleStringRange(trial.0).length < part.length,
    macPreviewHasContext(lines, clamp: clamp, text: part.string as NSString)
  else { return nil }
  return trial
}

func macTextFrame(
  _ text: NSAttributedString, width: CGFloat, clamp: Int, maximum: CGFloat = 100_000,
  leadingClip: Bool = false
) -> (CTFrame, CGFloat) {
  // A framesetter shapes its entire input before seeing the path.
  if let part = macPreviewPrefix(text, width: width, clamp: clamp),
    let trial = macPreviewLayout(
      part, width: width, clamp: clamp, maximum: maximum, leadingClip: leadingClip)
  {
    return trial
  }
  return macLayoutFrame(text, width: width, clamp: clamp, maximum: maximum)
}

// A paragraph separator fixes the direction of everything before it. A soft
// wrap or line separator can still share direction with text beyond the cut.
private func macEndsParagraph(_ line: CTLine, in text: NSString) -> Bool {
  let range = CTLineGetStringRange(line)
  guard range.length > 0 else { return false }
  let last = text.character(at: range.location + range.length - 1)
  return last == 10 || last == 0x2029
}

private func macPreviewHasContext(_ lines: [CTLine], clamp: Int, text: NSString) -> Bool {
  if macStableDirection(lines[...], text: text) { return true }
  guard let end = lines.lastIndex(where: { macEndsParagraph($0, in: text) }) else { return false }
  return end >= clamp - 1 || macStableDirection(lines[(end + 1)...], text: text)
}

// A later word can determine the direction of a neutral prefix. Keep the full text
// for unresolved directions, paragraph boundaries, explicit changes and RTL runs.
private func macStableDirection(_ lines: ArraySlice<CTLine>, text: NSString) -> Bool {
  guard let first = lines.first, let last = lines.last else { return false }
  let start = CTLineGetStringRange(first).location
  let range = CTLineGetStringRange(last)
  let prefix = text.substring(
    with: NSRange(location: start, length: range.location + range.length - start))
  guard prefix.rangeOfCharacter(from: .letters) != nil,
    prefix.rangeOfCharacter(from: .newlines) == nil,
    !prefix.unicodeScalars.contains(where: { $0.properties.isBidiControl })
  else { return false }
  for line in lines {
    let runs = CTLineGetGlyphRuns(line) as! [CTRun]
    if runs.contains(where: { CTRunGetStatus($0).contains(.rightToLeft) }) { return false }
  }
  return true
}

// Leave enough shaped text for AppKit to tighten the line and choose its own break.
// A complete paragraph needs no more advances to decide its last visible line.
func macTruncationEnd(_ lines: [CTLine], from first: Int, width: CGFloat, text: NSString) -> Int {
  let length = text.length
  guard lines.count >= first + 3 else { return length }
  var advance: CGFloat = 0
  var complete = false
  for i in first..<lines.count {
    let line = lines[i]
    complete = complete || macEndsParagraph(line, in: text)
    advance +=
      CGFloat(CTLineGetTypographicBounds(line, nil, nil, nil))
      - CTLineGetTrailingWhitespaceWidth(line)
    if i >= first + 2 && (complete || advance >= 2 * width) {
      let range = CTLineGetStringRange(line)
      let end = range.location + range.length
      guard end < length else { return length }
      return complete || macStableDirection(lines[first...i], text: text) ? end : length
    }
  }
  return length
}

// Use the same half-leading for measurement, drawing and link fragments.
private func macLineMetrics(_ line: CTLine, _ lineHeight: CGFloat?)
  -> (width: CGFloat, height: CGFloat, baseline: CGFloat)
{
  var asc: CGFloat = 0
  var desc: CGFloat = 0
  var lead: CGFloat = 0
  let width = CGFloat(CTLineGetTypographicBounds(line, &asc, &desc, &lead))
  let height = lineHeight ?? ceil(asc + desc + lead)
  return (width, height, asc + (lineHeight.map { ($0 - asc - desc) / 2 } ?? 0))
}

// A single clamped line may use the whole offer for AppKit tightening.
// Its height and baseline come from the visible glyphs, including fallback fonts.
func measureMacLabel(
  _ text: String, _ label: NSAttributedString, font: CTFont, spacing: Float, width: CGFloat,
  clamp: Int, lineHeight: CGFloat?
) -> ExactSceneMetrics {
  let mandatory = macNeedsTextFrame(text)
  let title = clamp == 1 && width.isFinite && width > 0 && !mandatory
  // A taller fallback face may appear only in the hidden tail. Go straight
  // to the frame for titles likely to use more than one glyph run.
  let mayNeedFallback =
    title
    && text.utf8.withContiguousStorageIfAvailable { bytes in
      bytes.prefix(64).contains { $0 >= 128 }
    } == true
  if !mandatory && !mayNeedFallback {
    let fit = macTextFit(
      label, width: width, clamp: clamp, lineHeight: lineHeight, spacing: spacing)
    switch fit {
    case .frame(let frame):
      return measureMacLines(
        frame, font: font, maxW: width, lineHeight: lineHeight, clamp: clamp)
    case .line(let line):
      let (advance, height, base) = macLineMetrics(line, lineHeight)
      // Check the actual runs for later characters and gaps in a custom face.
      if !width.isFinite || advance <= width
        || (title && CFArrayGetCount(CTLineGetGlyphRuns(line)) == 1)
      {
        let h = Float(ceil(height))
        return ExactSceneMetrics(
          width: Float(min(width, advance)), height: h, baseline: clampBaseline(base, height: h))
      }
    }
  }
  let styled = macPreviewLineHeight(label, lineHeight)
  return measureAttributedMac(
    styled, font: font, width: Float(width), lineHeight: lineHeight, clamp: clamp,
    fillWrappedTitle: title)
}

private func emptyMacMetrics(_ font: CTFont, _ lineHeight: CGFloat?) -> ExactSceneMetrics {
  let asc = CTFontGetAscent(font)
  let h = Float(ceil(lineHeight ?? (asc + CTFontGetDescent(font) + CTFontGetLeading(font))))
  return ExactSceneMetrics(width: 0, height: h, baseline: clampBaseline(asc, height: h))
}

private func measureAttributedMac(
  _ attributed: NSAttributedString, font: CTFont, width: Float, lineHeight: CGFloat?, clamp: Int,
  fillWrappedTitle: Bool = false
) -> ExactSceneMetrics {
  guard attributed.length > 0 else { return emptyMacMetrics(font, lineHeight) }
  let maxW: CGFloat = width.isFinite ? CGFloat(max(1, width)) : 1_000_000
  let (frame, _) = macTextFrame(attributed, width: maxW, clamp: clamp, maximum: 1_000_000)
  var result = measureMacLines(frame, font: font, maxW: maxW, lineHeight: lineHeight, clamp: clamp)
  if fillWrappedTitle && CFArrayGetCount(CTFrameGetLines(frame)) > 1 { result.width = width }
  return result
}

private func measureMacLines(
  _ frame: CTFrame, font: CTFont, maxW: CGFloat, lineHeight: CGFloat?, clamp: Int
) -> ExactSceneMetrics {
  let lines = CTFrameGetLines(frame) as! [CTLine]
  guard !lines.isEmpty else { return emptyMacMetrics(font, lineHeight) }
  let count = clamp > 0 ? min(clamp, lines.count) : lines.count
  var maxLineW: CGFloat = 0
  var totalH: CGFloat = 0
  var firstBaseline: CGFloat = 0
  for i in 0..<count {
    let metrics = macLineMetrics(lines[i], lineHeight)
    maxLineW = max(maxLineW, metrics.width)
    totalH += metrics.height
    if i == 0 { firstBaseline = metrics.baseline }
  }
  let h = Float(ceil(totalH))
  return ExactSceneMetrics(
    width: Float(min(maxW, maxLineW)), height: h, baseline: clampBaseline(firstBaseline, height: h))
}

// Preserve the exact spelling that supplies both the pixels and the accessibility label.
private struct MacLabelText: Hashable {
  let value: String

  static func == (lhs: Self, rhs: Self) -> Bool {
    lhs.value.utf8.elementsEqual(rhs.value.utf8)
  }

  func hash(into hasher: inout Hasher) {
    var text = value
    text.withUTF8 { hasher.combine(bytes: UnsafeRawBufferPointer($0)) }
  }
}

struct MacLabel: Hashable {
  fileprivate let source: MacLabelText
  let runs: MacInlineRuns
  var text: String { source.value }
  var font: NSFont
  let alignment: NSTextAlignment
  var decoration: UInt32
  var spacing: Float
  let lineHeight: CGFloat?
  let clamp: Int
  let clips: Bool
  let ellipsis: Bool
}

// Drawing uses the retained label so scrolling never needs a snapshot read.
final class SceneTextView: SceneTextLayerView, MacBorderSurface {
  var edgeLayers: MacBorderLayers?
  var backgroundTransition = MacBackground()
  private(set) var label: MacLabel?
  var inlineHits = MacInlineHits()
  private var lightInk: UInt32 = 0
  private var darkInk: UInt32 = 0
  private var hasAuthoredInk: Bool = false
  var axHidden: Bool = false

  // Only a painted label retains a scene paint row.
  private final class LabelPaint {
    var row: ExactScenePaint
    init(_ paint: ExactScenePaint) { row = paint }
  }

  private var boxPaint: LabelPaint?
  private var paintedBox = false

  override init(frame: NSRect) {
    super.init(frame: frame)
    translatesAutoresizingMaskIntoConstraints = false
  }

  required init?(coder: NSCoder) { preconditionFailure("create SceneTextView programmatically") }

  func resetForRecycle() {
    MacParagraph.reader(self)?.removeFromSuperview()
    backgroundTransition.reset()
    label = nil
    axHidden = false
    if !axIdentifier.isEmpty { setAccessibilityIdentifier("") }
    if appearance != nil { appearance = nil }
    boxPaint = nil
    inlineHits = MacInlineHits()
    clearBitmap(resetMetrics: true)
    clearBoxPaint()
  }

  private func clearBoxPaint() {
    guard paintedBox else { return }
    paintedBox = false
    applySurfacePaint(nil, dark: false)
  }

  func configure(
    text: String, font: NSFont, lightInk: UInt32, darkInk: UInt32, hasInk: Bool,
    alignment: NSTextAlignment, decoration: UInt32, spacing: Float, lineHeight: CGFloat?,
    clamp: Int, ellipsis: Bool, whitespace: UInt32, paint: ExactScenePaint? = nil,
    runs: MacInlineRuns = MacInlineRuns()
  ) {
    let displayed = runs.joined ?? normalizeMacWhitespace(text, whitespace: whitespace)
    let effectiveClamp = macWhitespaceIsNowrap(whitespace) ? 1 : clamp
    let next = MacLabel(
      source: MacLabelText(value: displayed), runs: runs, font: font, alignment: alignment,
      decoration: decoration, spacing: spacing,
      lineHeight: lineHeight, clamp: effectiveClamp,
      clips: !macWhitespaceWraps(whitespace) && !(ellipsis && effectiveClamp == 1),
      ellipsis: ellipsis)
    if label == next && lightInk == self.lightInk && darkInk == self.darkInk
      && hasInk == hasAuthoredInk && (boxPaint == nil) == (paint == nil)
    {
      if let paint, let boxPaint, !macPaintMatches(boxPaint.row, paint) {
        boxPaint.row = paint
        needsDisplay = true
      }
      return
    }
    label = next
    self.lightInk = lightInk
    self.darkInk = darkInk
    self.hasAuthoredInk = hasInk
    boxPaint = paint.map(LabelPaint.init)
    invalidateBitmap()
  }

  override func invalidateBitmap() {
    inlineHits = MacInlineHits()
    super.invalidateBitmap()
  }

  func refreshAppearance(font: NSFont, decoration: UInt32, spacing: Float) {
    label?.font = font
    label?.decoration = decoration
    label?.spacing = spacing
    invalidateBitmap()
  }

  private var isDark: Bool { macViewIsDark(self) }

  func readerText(_ label: MacLabel, dark: Bool? = nil) -> NSAttributedString {
    let color =
      hasAuthoredInk ? packedNSColor((dark ?? isDark) ? darkInk : lightInk) : NSColor.labelColor
    return makeAttributed(label, color, dark: dark)
  }

  private func makeAttributed(_ label: MacLabel, _ color: Any, dark: Bool? = nil)
    -> NSAttributedString
  {
    let style = label.lineHeight.map(macParagraphStyle) ?? NSMutableParagraphStyle()
    style.alignment = label.alignment
    if label.clips { style.lineBreakMode = .byClipping }
    if label.runs.joined != nil,
      let styled = label.runs.attributed(style, color, dark ?? isDark)
    {
      return styled
    }
    var attrs: [NSAttributedString.Key: Any] = [
      .font: label.font,
      .foregroundColor: color,
      .paragraphStyle: style,
    ]
    if label.spacing != 0 { attrs[.kern] = CGFloat(label.spacing) }
    if macosHasTypography && label.decoration != 0 {
      for (k, v) in macTextDecoration(label.decoration) { attrs[k] = v }
    }
    return NSAttributedString(string: label.text, attributes: attrs)
  }

  override func hitTest(_ point: NSPoint) -> NSView? {
    if let link = inlineHits.link(in: self, at: point) { return link }
    guard MacParagraph.reader(self)?.isSelectable == true else { return nil }
    let hit = super.hitTest(point)
    return hit === self ? nil : hit
  }

  override func layout() {
    super.layout()
    if MacParagraph.reader(self) != nil {
      edgeLayers?.layout(self)
      return
    }
    let scale = window?.backingScaleFactor ?? NSScreen.main?.backingScaleFactor ?? 2.0
    if cachedImage == nil || cachedSize != bounds.size || cachedScale != scale {
      needsDisplay = true
    }
  }

  // Scrolling can move the cached image without drawing the glyphs again.
  override func updateLayer() {
    guard let layer else { return }
    let drawing = macViewAppearance(self)
    let dark = drawing.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
    if let boxPaint {
      applySurfacePaint(boxPaint.row, dark: dark, clampRadius: true)
      paintedBox = true
    } else {
      clearBoxPaint()
    }
    backgroundTransition.painted(layer)
    let reader = MacParagraph.reader(self)
    guard !isHiddenOrHasHiddenAncestor, let label, reader == nil, !label.text.isEmpty,
      bounds.width > 0.5, bounds.height > 0.5
    else {
      clearBitmap()
      if let reader, let label { MacParagraph.display(reader, readerText(label, dark: dark)) }
      return
    }
    guard let (scale, space) = redrawTarget(drawing) else { return }
    let ink =
      hasAuthoredInk ? packedNSColor(dark ? darkInk : lightInk).cgColor : macLabelInk(drawing)
    let draw = { self.drawText(label, ink, scale, space) }
    guard let img = boxPaint == nil ? appRowImage(self, label, ink, scale, space, draw) : draw()
    else { return clearBitmap() }
    storeBitmap(img, scale: scale, appearance: drawing)
  }

  func textLines(_ label: MacLabel, _ resolvedAttr: NSAttributedString) -> ([CTLine], [CGPoint]) {
    let leading = label.alignment == .left || label.alignment == .natural
    let (frame, pathHeight) = macTextFrame(
      resolvedAttr, width: max(1, bounds.width), clamp: label.clamp,
      leadingClip: label.clips && leading)
    let lines = CTFrameGetLines(frame) as! [CTLine]
    let limit = label.clamp > 0 ? min(label.clamp, lines.count) : lines.count
    var origins = [CGPoint](repeating: .zero, count: limit)
    CTFrameGetLineOrigins(frame, CFRange(location: 0, length: limit), &origins)

    var content = CGSize.zero
    for i in origins.indices {
      origins[i].y = pathHeight - origins[i].y
      if label.lineHeight != nil || boxPaint != nil {
        let metrics = macLineMetrics(lines[i], label.lineHeight)
        if let height = label.lineHeight { origins[i].y = CGFloat(i) * height + metrics.baseline }
        content.width = max(content.width, metrics.width)
        content.height += metrics.height
      }
    }
    // Center the glyphs inside a painted label's padding.
    if boxPaint != nil {
      let dx = bounds.width - content.width
      let dy = bounds.height - content.height
      for i in origins.indices {
        if dy > 0.5 { origins[i].y += floor(dy / 2) }
        if dx > 1 && leading { origins[i].x += floor(dx / 2) }
      }
    }
    return (lines, origins)
  }

  private func drawText(
    _ label: MacLabel, _ ink: CGColor, _ scale: CGFloat, _ colorSpace: CGColorSpace
  ) -> CGImage? {
    let resolvedAttr =
      label.runs.joined == nil
      ? makeAttributed(label, ink)
      : makeAttributed(label, NSColor(cgColor: ink) ?? NSColor.labelColor)
    let (lines, origins) = textLines(label, resolvedAttr)
    let limit = origins.count
    var pw = max(1, Int(ceil(bounds.width * scale)))
    let ph = max(1, Int(ceil(bounds.height * scale)))
    let truncates =
      label.ellipsis && limit > 0
      && (limit < lines.count
        || CTLineGetTypographicBounds(lines[limit - 1], nil, nil, nil) > Double(bounds.width))
    // The layer pins row 0 to the left edge. Omit trailing transparent pixels on non-truncating ASCII.
    if limit > 0, boxPaint == nil, !truncates, label.decoration == 0,
      label.text.utf8.allSatisfy({ (32...126).contains($0) }),
      (0..<limit).allSatisfy({ origins[$0].x == 0 })
    {
      let edge = (0..<limit).reduce(CGFloat(0)) {
        max($0, CTLineGetImageBounds(lines[$1], nil).maxX)
      }
      if edge > 0 && edge < bounds.width { pw = min(pw, Int(ceil(edge * scale)) + 2) }
    }
    guard let ctx = macTextBitmap(width: pw, height: ph, space: colorSpace) else { return nil }
    ctx.scaleBy(x: scale, y: scale)
    ctx.textMatrix = .identity

    for i in 0..<limit {
      let line = lines[i]
      let baseline = bounds.height - origins[i].y
      if i == limit - 1 && truncates {
        let start = CTLineGetStringRange(line).location
        let end = macTruncationEnd(
          lines, from: i, width: bounds.width, text: resolvedAttr.string as NSString)
        drawTruncatedTail(
          resolvedAttr, from: start, to: end, label: label, ink: ink, baseline: baseline, in: ctx)
      } else {
        ctx.textPosition = CGPoint(x: origins[i].x, y: baseline)
        CTLineDraw(line, ctx)
      }
    }
    return ctx.makeImage()
  }

  private func drawTruncatedTail(
    _ text: NSAttributedString, from start: Int, to end: Int, label: MacLabel, ink: CGColor,
    baseline: CGFloat, in context: CGContext
  ) {
    guard start >= 0 && start < text.length else { return }
    let paragraph = NSMutableParagraphStyle()
    paragraph.alignment = label.alignment
    paragraph.lineBreakMode = .byTruncatingTail
    paragraph.allowsDefaultTighteningForTruncation = label.spacing == 0
    func lineRect(_ ascent: CGFloat, _ descent: CGFloat, _ leading: CGFloat) -> CGRect {
      let height = ceil(ascent) + ceil(descent) + ceil(leading)
      return CGRect(
        x: 0, y: baseline + ascent.rounded() - height, width: bounds.width, height: height)
    }
    let range = NSRange(location: start, length: end - start)
    NSGraphicsContext.saveGraphicsState()
    defer { NSGraphicsContext.restoreGraphicsState() }
    NSGraphicsContext.current = NSGraphicsContext(cgContext: context, flipped: false)
    let options: NSString.DrawingOptions = [
      .usesLineFragmentOrigin, .usesFontLeading, .truncatesLastVisibleLine,
    ]
    if label.runs.joined != nil {
      let tail = NSMutableAttributedString(attributedString: text.attributedSubstring(from: range))
      let all = NSRange(location: 0, length: tail.length)
      // AppKit positions the baseline using every font before the first
      // hard break, even those it later replaces with the ellipsis.
      let first = (tail.string as NSString).lineRange(for: NSRange(location: 0, length: 0))
      var ascent: CGFloat = 0
      var descent: CGFloat = 0
      var leading: CGFloat = 0
      tail.enumerateAttributes(in: first) { attrs, _, _ in
        if attrs[.kern] != nil { paragraph.allowsDefaultTighteningForTruncation = false }
        guard let font = attrs[.font] as? NSFont else { return }
        ascent = max(ascent, font.ascender)
        descent = max(descent, -font.descender)
        leading = max(leading, font.leading)
      }
      tail.addAttribute(.paragraphStyle, value: paragraph, range: all)
      tail.draw(with: lineRect(ascent, descent, leading), options: options)
      return
    }
    let font = label.font
    let rect = lineRect(font.ascender, -font.descender, font.leading)
    var attributes = text.attributes(at: start, effectiveRange: nil)
    attributes[.paragraphStyle] = paragraph
    attributes[.foregroundColor] = NSColor(cgColor: ink)
    let tail = (text.string as NSString).substring(with: range) as NSString
    tail.draw(with: rect, options: options, attributes: attributes)
  }

  override func isAccessibilityElement() -> Bool { !axHidden && MacParagraph.reader(self) == nil }
  override func accessibilityRole() -> NSAccessibility.Role? { .staticText }
  override func accessibilityValue() -> Any? { label?.text ?? "" }
  override func accessibilityLabel() -> String? { label?.text ?? "" }
}

// The control owns input, focus and accessibility for pressable text.
final class SceneLinkTextView: SceneControlView {
  let textView = SceneTextView(frame: .zero)

  override init(nodeId: UInt32, frame: NSRect = .zero) {
    super.init(nodeId: nodeId, frame: frame)
    addSubview(textView)
  }

  required init?(coder: NSCoder) {
    preconditionFailure("create SceneLinkTextView programmatically")
  }

  override func layout() {
    super.layout()
    if textView.frame != bounds { textView.frame = bounds }
  }

  override func resetForRecycle(newId: UInt32) {
    super.resetForRecycle(newId: newId)
    textView.resetForRecycle()
  }
}

// An ancestor’s colour scope takes precedence over the window appearance.
func macViewAppearance(_ view: NSView) -> NSAppearance {
  sequence(first: view, next: \.superview).compactMap(\.appearance).first
    ?? view.window?.appearance ?? view.effectiveAppearance
}

// Vibrant surfaces can use different label opacity within the same light or dark scheme.
func macLabelInk(_ drawing: NSAppearance) -> CGColor {
  var ink: CGColor?
  drawing.performAsCurrentDrawingAppearance { ink = NSColor.labelColor.cgColor }
  return ink ?? NSColor.labelColor.cgColor
}

private let macAppearanceNames: [NSAppearance.Name] = [.darkAqua, .aqua]

func macViewIsDark(_ view: NSView) -> Bool {
  macViewAppearance(view).bestMatch(from: macAppearanceNames) == .darkAqua
}

// Returns the window's standard-range RGB profile so Core Animation avoids per-layer copies.
func macOutputColorSpace(_ window: NSWindow?) -> CGColorSpace {
  guard let rgb = window?.colorSpace?.cgColorSpace, rgb.model == .rgb, rgb.supportsOutput,
    !CGColorSpaceUsesExtendedRange(rgb)
  else { return CGColorSpaceCreateDeviceRGB() }
  return rgb
}

func macTextBitmap(width: Int, height: Int, space: CGColorSpace) -> CGContext? {
  CGContext(
    data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: 0, space: space,
    bitmapInfo: CGImageAlphaInfo.premultipliedFirst.rawValue
      | CGBitmapInfo.byteOrder32Little.rawValue)
}

class SceneTextLayerView: SceneIdentifiedView {
  private(set) var cachedImage: CGImage?
  private(set) var cachedSize: CGSize = .zero
  private var cachedAppearance: NSAppearance?
  private(set) var cachedScale: CGFloat = 0

  override init(frame: NSRect) {
    super.init(frame: frame)
    wantsLayer = true
    layerContentsRedrawPolicy = .onSetNeedsDisplay
  }

  required init?(coder: NSCoder) { preconditionFailure("create text view programmatically") }

  override var isFlipped: Bool { true }
  override var isOpaque: Bool { false }
  override var wantsUpdateLayer: Bool { true }

  func invalidateBitmap() {
    cachedImage = nil
    needsDisplay = true
  }

  func clearBitmap(resetMetrics: Bool = false) {
    cachedImage = nil
    layer?.contents = nil
    if resetMetrics { (cachedSize, cachedAppearance, cachedScale) = (.zero, nil, 0) }
  }

  func redrawTarget(_ appearance: NSAppearance) -> (scale: CGFloat, space: CGColorSpace)? {
    let scale = window?.backingScaleFactor ?? NSScreen.main?.backingScaleFactor ?? 2.0
    let space = macOutputColorSpace(window)
    guard cachedSize == bounds.size, cachedScale == scale, cachedAppearance === appearance,
      let img = cachedImage, img.colorSpace == space
    else { return (scale, space) }
    if let layer, layer.contents == nil {
      (layer.contentsScale, layer.contents) = (scale, img)
    }
    return nil
  }

  func storeBitmap(_ img: CGImage, scale: CGFloat, appearance: NSAppearance) {
    (cachedImage, cachedSize, cachedScale, cachedAppearance) = (img, bounds.size, scale, appearance)
    guard let layer else { return }
    // On flipped `NSView`, `.bottomLeft` pins row 0 (top of the `CGImage`) to `y = 0`.
    (layer.contentsScale, layer.contentsGravity, layer.contents) = (scale, .bottomLeft, img)
  }

  override func viewDidHide() {
    super.viewDidHide()
    clearBitmap()
  }

  override func viewDidUnhide() {
    super.viewDidUnhide()
    needsDisplay = true
  }

  override func viewDidMoveToWindow() {
    super.viewDidMoveToWindow()
    invalidateBitmap()
  }

  override func viewDidChangeEffectiveAppearance() {
    super.viewDidChangeEffectiveAppearance()
    invalidateBitmap()
  }

  override func viewDidChangeBackingProperties() {
    super.viewDidChangeBackingProperties()
    let next = window?.backingScaleFactor ?? 2.0
    if next != cachedScale { layer?.contentsScale = next }
    if next != cachedScale || cachedImage?.colorSpace != macOutputColorSpace(window) {
      invalidateBitmap()
    }
  }
}
