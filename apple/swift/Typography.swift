import CoreText
import UIKit

// Size an explicit line in CSS pixels. Round the two font metrics separately,
// then put the smaller half of the leading above the baseline. The line itself
// keeps its fractional height, including when the leading is negative.
func typographyBaseline(_ font: UIFont, _ height: CGFloat?) -> CGFloat {
  guard let height else { return font.ascender }
  return floor((height + font.ascender.rounded() + font.descender.rounded()) / 2)
}

func lineAttributes(
  _ font: UIFont, _ height: CGFloat?, _ alignment: NSTextAlignment,
  _ mode: NSLineBreakMode = .byWordWrapping, _ spacing: CGFloat = 0,
  _ direction: NSWritingDirection = .natural, hyphenate: Bool = false
) -> [NSAttributedString.Key: Any] {
  let (p, tab) = (NSMutableParagraphStyle(), (" " as NSString).size(withAttributes: [.font: font]))
  (p.alignment, p.lineBreakMode, p.baseWritingDirection, p.tabStops, p.defaultTabInterval) = (
    alignment, mode, direction, [], 8 * tab.width
  )
  var attributes: [NSAttributedString.Key: Any] = [
    .font: font, .paragraphStyle: p, .baselineOffset: 0,
  ]
  if let height {
    (p.minimumLineHeight, p.maximumLineHeight) = (height, height)
    // UIKit places the baseline one unrounded descent above the line bottom.
    attributes[.baselineOffset] = height + font.descender - typographyBaseline(font, height)
  }
  p.lineBreakStrategy = []
  if hyphenate { p.hyphenationFactor = 1 }
  // A zero kern disables the font's own kerning; normal leaves that attribute absent.
  if spacing != 0 { attributes[.kern] = spacing }
  return attributes
}

@MainActor
func applyEditorLineMetrics(_ editor: UITextView, _ font: UIFont, _ height: CGFloat?) {
  let attributes = lineAttributes(font, height, editor.textAlignment)
  let range = NSRange(location: 0, length: editor.textStorage.length)
  if let paragraph = attributes[.paragraphStyle] {
    editor.textStorage.addAttribute(.paragraphStyle, value: paragraph, range: range)
    editor.typingAttributes[.paragraphStyle] = paragraph
  }
  // A baseline offset shortens TextKit's editor line fragment even with a fixed paragraph height.
  editor.textStorage.removeAttribute(.baselineOffset, range: range)
  editor.typingAttributes.removeValue(forKey: .baselineOffset)
}

// Keep soft break hints in the layout copy. The published string still owns
// accessibility, inline attributes, selection and copy offsets.
func prewrappedLayout(
  _ text: NSAttributedString, insertedAt: (Int) -> Void = { _ in }
) -> NSAttributedString {
  var result: NSMutableAttributedString?
  var start = 0
  var previous: UInt16 = 0
  var before: UInt16 = 0
  for (offset, unit) in text.string.utf16.enumerated() {
    defer { (before, previous) = (previous, unit) }
    guard (0x21...0x7E).contains(unit) else { continue }
    let hint: String
    switch previous {
    case 0x2F:
      // Keep ASCII path segments together until they need an emergency break.
      hint = "\u{2060}"
    case 0x3A where unit == 0x2B:
      // A colon and plus sign in an option such as -X:+trace stay together.
      hint = "\u{2060}"
    case 0x2D:
      // Permit a break in release-123, but leave a negative number whole.
      func letter(_ value: UInt16) -> Bool { (0x61...0x7A).contains(value | 0x20) }
      func digit(_ value: UInt16) -> Bool { (0x30...0x39).contains(value) }
      guard letter(unit) || (digit(unit) && (letter(before) || digit(before))) else { continue }
      hint = "\u{200B}"
    default:
      continue
    }
    if result == nil { result = NSMutableAttributedString() }
    result?.append(text.attributedSubstring(from: NSRange(start..<offset)))
    let attributes = text.attributes(at: offset - 1, effectiveRange: nil)
    result?.append(NSAttributedString(string: hint, attributes: attributes))
    insertedAt(offset)
    start = offset
  }
  guard let result else { return text }
  result.append(text.attributedSubstring(from: NSRange(start..<text.length)))
  return result
}

private func needsPrewrapHints(_ text: String) -> Bool {
  text.utf8.contains { $0 == 0x2F || $0 == 0x2D || $0 == 0x3A }
}

private struct TextInsets: Equatable {
  init() {}
  #if NATIVE_HINTS
    private var edges = UIEdgeInsets.zero
    @MainActor init(_ host: SessionView, _ id: UInt32) {
      if let row: ExactSceneFieldInsets = host.snapshot?.row(id, .fieldinsets) {
        edges = UIEdgeInsets(
          top: CGFloat(row.top), left: CGFloat(row.left),
          bottom: CGFloat(row.bottom), right: CGFloat(row.right))
      }
    }
    var isEmpty: Bool { edges == .zero }
    func inset(_ bounds: CGRect) -> CGRect { bounds.inset(by: edges) }
  #else
    init(_: SessionView, _: UInt32) {}
    var isEmpty: Bool { true }
    func inset(_ bounds: CGRect) -> CGRect { bounds }
  #endif
}

@MainActor private func firstParagraph(_ label: UILabel) -> NSParagraphStyle? {
  guard let text = label.attributedText, text.length > 0 else { return nil }
  return text.attribute(.paragraphStyle, at: 0, effectiveRange: nil) as? NSParagraphStyle
}

// UIKit centers a label's text in extra block height. Keep the original
// hit area but draw from the top of the content box, like a CSS paragraph.
// A fitted single line does not need another text layout.
@MainActor private func fitParagraph(
  _ label: UILabel, _ content: inout CGRect
) -> CGFloat? {
  let scale = label.traitCollection.displayScale
  guard scale > 0, content.width > 0 else { return nil }
  let paragraph = firstParagraph(label)
  let line = paragraph?.maximumLineHeight ?? 0
  let tolerance = 1 / scale + 1.0 / 64
  if content.height > (line > 0 ? line : label.font.lineHeight) + tolerance {
    let fit = label.textRect(forBounds: content, limitedToNumberOfLines: label.numberOfLines).height
    if fit > 0, content.height - fit > tolerance {
      let height = line > 0 ? max(1, (fit / line).rounded()) * line : fit
      content.size.height = min(content.height, ceil(height * scale) / scale)
    }
  }
  // UIKit rounds the last line's descent on the display grid, then rounds
  // each baseline up. Undo the first rounding and move the second threshold
  // from the next pixel to the nearest one. Keep ties on the next pixel by
  // stopping half a layout unit short of the halfway point.
  guard line > 0, paragraph?.minimumLineHeight == line else { return nil }
  let height = (content.height / line).rounded() * line
  guard height > 0, abs(content.height - height) <= tolerance else { return nil }
  let bottom = (height + label.font.descender) * scale
  return (bottom - bottom.rounded() - (0.5 - 1.0 / 128)) / scale
}

class PlainTypographyLabel: UILabel {
  fileprivate var applied: (ObjectIdentifier, String, TypographyAttrKey, UInt32)?
  var textContentBounds: CGRect { bounds }
  func selectionBounds(for display: UILabel) -> CGRect {
    var content = textContentBounds
    _ = fitParagraph(display, &content)
    return content
  }
  override func drawText(in rect: CGRect) {
    drawParagraph(nil, in: rect)
  }
  fileprivate func drawParagraph(_ projected: UILabel?, in rect: CGRect) {
    var content = rect
    let offset = fitParagraph(projected ?? self, &content)
    let context = offset == nil ? nil : UIGraphicsGetCurrentContext()
    if let offset, let context {
      context.saveGState()
      context.translateBy(x: 0, y: offset)
    }
    defer { context?.restoreGState() }
    if let projected {
      projected.drawText(in: content)
    } else {
      super.drawText(in: content)
    }
  }
}
class TypographyLabel: PlainTypographyLabel {
  fileprivate var hadTracking = false, suppressedDraw = false, skipKernScan = false
  fileprivate var wrapHints = false {
    didSet { if wrapHints != oldValue { setNeedsDisplay() } }
  }
  func layoutText(_ source: NSAttributedString, insertedAt: (Int) -> Void) -> NSAttributedString {
    wrapHints ? prewrappedLayout(source, insertedAt: insertedAt) : source
  }
  override var textContentBounds: CGRect { contentInsets.inset(bounds) }
  var projectsText: Bool { hadTracking || wrapHints }
  fileprivate var contentInsets = TextInsets() {
    didSet {
      if oldValue != contentInsets { setNeedsDisplay() }
    }
  }
  private var inSelfDrawingControl = false
  override var attributedText: NSAttributedString? {
    willSet {
      guard !hadTracking && !skipKernScan, let t = newValue, t.length > 0 else { return }
      t.enumerateAttribute(.kern, in: NSRange(location: 0, length: t.length)) { v, _, stop in
        if v != nil { (hadTracking, stop.pointee) = (true, true) }
      }
    }
  }
  // UIKit retains private tracking after removing its public attribute. A projection
  // of the whole current string has no history and keeps the mounted view's identity.
  private func projection(_ label: UILabel, paint: Bool = false) -> UILabel {
    if paint { label.textColor = textColor.resolvedColor(with: traitCollection) }
    let content = wrapHints ? attributedText.map { prewrappedLayout($0) } : attributedText
    (label.attributedText, label.numberOfLines) = (content, numberOfLines)
    return label
  }
  override func didMoveToSuperview() {
    super.didMoveToSuperview()
    #if BUTTON || FIELD || SELECT_CONTROL
      var at = superview
      while let view = at, !drawsItsOwnText(view) {
        at = view.superview
      }
      inSelfDrawingControl = at != nil
    #endif
    if suppressedDraw && !inSelfDrawingControl {
      suppressedDraw = false
      setNeedsDisplay()
    }
  }
  override func drawText(in rect: CGRect) {
    if inSelfDrawingControl {
      suppressedDraw = true
      return
    }
    let content = projectsText ? textContentBounds : contentInsets.inset(rect)
    guard !content.isEmpty else { return }
    drawParagraph(projectsText ? projection(UILabel(frame: bounds), paint: true) : nil, in: content)
  }
  var lineHeight: CGFloat? {
    guard let h = firstParagraph(self)?.maximumLineHeight, h > 0 else { return nil }
    return h
  }
  override func sizeThatFits(_ size: CGSize) -> CGSize {
    sizeThatFits(size, projection: UILabel(frame: bounds))
  }
  func sizeThatFits(_ size: CGSize, projection label: UILabel) -> CGSize {
    let s = projection(label).sizeThatFits(size)
    guard let h = lineHeight, s.height > 0 else { return s }
    return CGSize(width: s.width, height: h * max(1, (s.height / h).rounded()))
  }
}
private struct TypographyFontKey: Hashable {
  let base: UIFont
  let weight, slant, numeric: UInt32
}
private struct TypographyAttrKey: Hashable {
  let font: UIFont
  let height, spacing, packed: UInt64
}
private final class TypographyCache {
  var fonts: [TypographyFontKey: UIFont] = [:],
    attrs: [TypographyAttrKey: [NSAttributedString.Key: Any]] = [:]
}
extension SessionView {
  private var typoCache: TypographyCache {
    if let held = typographyCache as? TypographyCache { return held }
    let created = TypographyCache()
    typographyCache = created
    return created
  }
  func cachedTypographyFont(_ base: UIFont, _ weight: UInt32, _ slant: UInt32, _ numeric: UInt32)
    -> UIFont
  {
    guard weight != 0 || slant != 0 || numeric != 0 else { return base }
    let (cache, key) = (
      typoCache, TypographyFontKey(base: base, weight: weight, slant: slant, numeric: numeric)
    )
    if let held = cache.fonts[key] { return held }
    let resolved = typographyFont(
      weight == 0 ? base : .systemFont(ofSize: base.pointSize, weight: textWeight(weight)), slant,
      numeric)
    if cache.fonts.count == 64 { cache.fonts.removeAll(keepingCapacity: true) }
    cache.fonts[key] = resolved
    return resolved
  }
  func writingDirection(_ id: UInt32) -> NSWritingDirection {
    guard let raw = textStyle(id)?.direction, raw != 0 else { return .natural }
    return raw - 1 == SceneKernelDirection.rtl.rawValue ? .rightToLeft : .leftToRight
  }
  func needsTypographyDraw(_ id: UInt32) -> Bool {
    let style = textStyle(id)
    if style?.whitespace == SceneKernelWhiteSpace.prewrap.rawValue || (style?.spacing ?? 0) != 0 {
      return true
    }
    if views[id] is TypographyLabel || !TextInsets(self, id).isEmpty { return true }
    var at = snapshot?.parent(id) ?? -1
    while at >= 0 {
      if let k = snapshot?.node(at)?.kind,
        k == SceneKind.button.rawValue || k == SceneKind.field.rawValue
          || k == SceneKind.select.rawValue
      {
        return true
      }
      at = snapshot?.parent(at) ?? -1
    }
    return false
  }
  func clearAttributedWithoutKernScan(_ label: UILabel) {
    // Reading attributedText can make UIKit construct it from plain text.
    label.attributedText = nil
    (label as? PlainTypographyLabel)?.applied = nil
  }
  func applyTypography(_ label: UILabel, _ id: UInt32, text rawText: String? = nil) {
    // Insets can change while the attributes and outer frame stay the same.
    let typo = label as? TypographyLabel
    let cached = label as? PlainTypographyLabel
    typo?.contentInsets = TextInsets(self, id)
    let row = textStyle(id)
    let height = row.flatMap { $0.line_height_set == 0 ? nil : CGFloat($0.line_height) }
    let (text, white) = (rawText ?? label.text ?? "", row?.whitespace ?? 0)
    let (lines, mode) = paragraphSettings(row?.clamp ?? 0, row?.overflow ?? 0, white)
    if label.numberOfLines != lines { label.numberOfLines = lines }
    if label.lineBreakMode != mode {
      clearAttributedWithoutKernScan(label)
      label.lineBreakMode = mode
    }
    let (spacing, dir, dec) = (
      CGFloat(row?.spacing ?? 0), writingDirection(id), row?.decoration ?? 0
    )
    let hyphenate = row?.hyphens == SceneKernelHyphens.auto.rawValue
    let prewrap = white == SceneKernelWhiteSpace.prewrap.rawValue
    if let paragraph = inlineParagraph(self, id, label, height, dir, hyphenate, white)
      ?? markdownText(self, id, text, label, height, dir, hyphenate, spacing, [:])
      .map({ paragraphText($0, white) })
    {
      typo?.wrapHints = prewrap && needsPrewrapHints(paragraph.string)
      cached?.applied = nil
      if label.attributedText?.isEqual(to: paragraph) != true { label.attributedText = paragraph }
      return
    }
    let packed =
      UInt64(label.textAlignment.rawValue & 0xff) | (UInt64(mode.rawValue & 0xff) << 8)
      | (UInt64(dir.rawValue & 0xff) << 16) | (UInt64(dec) << 24)
      | (height != nil ? 1 << 56 : 0) | (hyphenate ? 1 << 57 : 0)
    let (key, cache) = (
      TypographyAttrKey(
        font: label.font, height: Double(height ?? 0).bitPattern,
        spacing: Double(spacing).bitPattern, packed: packed), typoCache
    )
    let next = (ObjectIdentifier(cache), text, key, white)
    if let prev = cached?.applied, prev == next { return }
    cached?.applied = next
    typo?.wrapHints = prewrap && needsPrewrapHints(text)
    // Uniform runs already tell us whether they use tracking. Inline runs still need the scan.
    if spacing != 0 { typo?.hadTracking = true }
    typo?.skipKernScan = true
    defer { typo?.skipKernScan = false }
    if !hyphenate && height == nil && spacing == 0 && dec == 0 && dir == .natural
      && typo?.projectsText != true && !text.contains("\t")
      && isCleanParagraph(text, SceneKernelWhiteSpace(rawValue: white)!)
    {
      if label.attributedText != nil { label.attributedText = nil }
      label.text = text
      return
    }
    let attributes =
      cache.attrs[key]
      ?? {
        var built = lineAttributes(
          label.font, height, label.textAlignment, mode, spacing, dir, hyphenate: hyphenate)
        built.merge(textDecoration(dec)) { _, new in new }
        if cache.attrs.count == 128 { cache.attrs.removeAll(keepingCapacity: true) }
        cache.attrs[key] = built
        return built
      }()
    let content = NSAttributedString(string: text, attributes: attributes)
    label.attributedText = paragraphText(content, white)
  }
  func resetRecycledTypography(_ view: UIView) {
    guard let label = view as? UILabel else { return }
    if let typo = label as? TypographyLabel {
      typo.contentInsets = TextInsets()
      typo.wrapHints = false
    }
    clearAttributedWithoutKernScan(label)
  }
}
@inline(__always) func markdownText<T: UIView>(
  _: T, _: UInt32, _: String, _: UILabel, _: CGFloat?, _: NSWritingDirection, _: Bool, _: CGFloat,
  _: [NSAttributedString.Key: Any]
) -> NSAttributedString? { nil }
@inline(__always) private func inlineParagraph<T: UIView>(
  _: T, _: UInt32, _: UILabel?, _: CGFloat?, _: NSWritingDirection, _: Bool, _: UInt32
)
  -> NSAttributedString?
{
  nil
}
func paragraphSettings(_ clamp: UInt32, _ overflow: UInt32, _ whitespace: UInt32) -> (
  Int, NSLineBreakMode
) {
  let white = SceneKernelWhiteSpace(rawValue: whitespace)!
  let lines = white == .nowrap ? 1 : Int(clamp)
  let wrap: NSLineBreakMode = white == .nowrap || white == .pre ? .byClipping : .byWordWrapping
  return (
    lines,
    lines > 0 && overflow == SceneKernelTextOverflow.ellipsis.rawValue ? .byTruncatingTail : wrap
  )
}
func isCleanParagraph(_ text: String, _ white: SceneKernelWhiteSpace) -> Bool {
  let utf16 = text.utf16
  if white == .pre || white == .prewrap { return !utf16.contains(0x0D) }
  var prev: UInt16 = 0x0A
  for u in utf16 {
    let bad =
      u == 0x20
      ? (prev == 0x20 || prev == 0x0A)
      : u == 0x0A ? (white != .preline || prev == 0x20) : (u == 0x09 || u == 0x0C || u == 0x0D)
    if bad { return false }
    prev = u
  }
  return prev != 0x20
}
func paragraphText(_ source: NSAttributedString, _ whitespace: UInt32) -> NSAttributedString {
  let white = SceneKernelWhiteSpace(rawValue: whitespace)!
  if isCleanParagraph(source.string, white) { return source }
  let result = NSMutableAttributedString(attributedString: source)
  func replace(_ pattern: String, _ text: String, _ options: NSRegularExpression.Options = []) {
    let re = try! NSRegularExpression(pattern: pattern, options: options)
    for m in re.matches(in: result.string, range: NSRange(location: 0, length: result.length))
      .reversed()
    {
      result.replaceCharacters(in: m.range, with: text)
    }
  }
  replace("\\r\\n?", "\n")
  if white == .normal || white == .nowrap {
    replace("[ \\t\\n\\r\\f]+", " ")
    replace("^ | $", "")
  } else if white == .preline {
    replace("[ \\t\\f]+", " ")
    replace("^ | $", "", .anchorsMatchLines)
  }
  return result
}
func typographyFont(_ base: UIFont, _ slant: UInt32, _ numeric: UInt32) -> UIFont {
  guard slant != 0 || numeric != 0 else { return base }
  let traits = base.fontDescriptor.symbolicTraits.union(
    slant == SceneKernelFontStyle.italic.rawValue ? .traitItalic : [])
  guard var descriptor = base.fontDescriptor.withSymbolicTraits(traits) else {
    preconditionFailure("platform font has no requested traits; provide a matching descriptor")
  }
  if numeric == SceneKernelFontVariantNumeric.tabularnums.rawValue {
    let t: [UIFontDescriptor.FeatureKey: Int] = [
      .type: kNumberSpacingType, .selector: kMonospacedNumbersSelector,
    ]
    descriptor = descriptor.addingAttributes([.featureSettings: [t]])
  }
  return UIFont(descriptor: descriptor, size: base.pointSize)
}
