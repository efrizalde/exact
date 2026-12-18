import CoreText
import UIKit

struct ButtonFace: Hashable {
  let style, size: UInt32
}

/// No control, attributed UIKit string or trait collection travels with the snapshot.
final class ButtonSnapshot {
  private struct Caption {
    let horizontal, vertical, baseline: CGFloat
  }

  private struct Metrics {
    let font: CTFont
    let minimum: CGSize
    let paragraph: NSParagraphStyle
    let lineHeight, leading: CGFloat
    let captions: [Data: Caption]
    let images: [Dimensions: Symbol]
  }

  private struct Dimensions: Hashable {
    let width, height: Int
    init(_ size: CGSize) {
      width = Int((size.width * 64).rounded())
      height = Int((size.height * 64).rounded())
    }
  }

  private struct Symbol {
    let alone: CGSize
    let captions: [Data: Caption]
  }

  let symbols: [String: CGSize]
  private let scale: CGFloat
  private let faces: [ButtonFace: Metrics]

  @MainActor
  init?(
    faces requested: [ButtonFace: [String]], traits: UITraitCollection,
    symbols: [String: UIImage] = [:]
  ) {
    self.symbols = symbols.mapValues(\.size)
    let scale = traits.displayScale
    guard scale > 0 else { return nil }
    var captured: [ButtonFace: Metrics] = [:]
    traits.performAsCurrent {
      for (face, titles) in requested {
        captured[face] = Self.capture(
          face, traits: traits, scale: scale, titles: titles, symbols: symbols)
      }
    }
    guard captured.count == requested.count else { return nil }
    self.scale = scale
    faces = captured
  }

  @MainActor
  private static func capture(
    _ face: ButtonFace, traits: UITraitCollection, scale: CGFloat, titles: [String],
    symbols: [String: UIImage]
  )
    -> Metrics?
  {
    let glass = (9...12).contains(face.style)
    guard face.size <= 3, glass || [1, 6, 8].contains(face.style) else { return nil }
    if #unavailable(iOS 26.0), glass, face.size != 0 { return nil }
    let button = UIButton(type: .system)
    if #available(iOS 17.0, *) {
      button.traitOverrides.preferredContentSizeCategory = traits.preferredContentSizeCategory
      button.traitOverrides.legibilityWeight = traits.legibilityWeight
      button.traitOverrides.displayScale = scale
    }
    var configuration = buttonConfiguration(style: face.style, size: face.size, traits: traits)
    let offer = CGSize(width: 4096, height: 4096)
    func fit() -> CGSize {
      button.configuration = configuration
      let size = button.sizeThatFits(offer)
      button.bounds = CGRect(origin: .zero, size: size)
      button.setNeedsLayout()
      button.layoutIfNeeded()
      return size
    }

    let minimum = fit()
    configuration.title = "M"
    guard fit().height > 0, let label = button.titleLabel, let font = label.font else { return nil }
    let paragraph = NSMutableParagraphStyle()
    paragraph.lineBreakStrategy = label.lineBreakStrategy
    let lineHeight = CTFontGetAscent(font) + CTFontGetDescent(font)
    guard lineHeight.isFinite, lineHeight > 0 else { return nil }

    // Even identical fonts and line metrics can have different vertical
    // allowances (e.g. pointed and unpointed text). Capture the actual
    // product's caption parts. Layout joins text nodes with a space.
    // Key by bytes: canonical equivalents need not have the same insets.
    func captureTitles() -> [Data: Caption]? {
      var captions: [Data: Caption] = [:]
      for title in titles {
        configuration.title = title
        let size = fit()
        guard let label = button.titleLabel, label.bounds.height > 0 else { return nil }
        let first = label.convert(CGPoint.zero, to: button).y + font.ascender
        guard size.height.isFinite, first.isFinite, first > 0 else { return nil }
        // Both bounds are pixel-aligned. Keep their difference on the same
        // grid so a later width offer cannot round a floating-point residue up.
        captions[Data(title.utf8)] = Caption(
          horizontal: ((size.width - label.bounds.width) * scale).rounded() / scale,
          vertical: size.height - label.bounds.height, baseline: first)
      }
      return captions
    }
    guard let captions = captureTitles() else { return nil }
    var images: [Dimensions: Symbol] = [:]
    for image in symbols.values {
      configuration.image = image
      configuration.preferredSymbolConfigurationForImage = UIImage.SymbolConfiguration(font: font)
      configuration.title = nil
      let dimensions = Dimensions(image.size)
      if images[dimensions] != nil { continue }
      let alone = fit()
      guard let mixed = captureTitles() else { return nil }
      images[dimensions] = Symbol(alone: alone, captions: mixed)
    }
    return Metrics(
      font: font, minimum: minimum, paragraph: paragraph.copy() as! NSParagraphStyle,
      lineHeight: lineHeight, leading: CTFontGetLeading(font),
      captions: captions, images: images)
  }

  private static func minimumWidth(_ string: NSAttributedString) -> CGFloat? {
    guard
      let tokens = CFStringTokenizerCreate(
        nil, string.string as CFString, CFRange(location: 0, length: string.length),
        kCFStringTokenizerUnitLineBreak, nil)
    else { return nil }
    let setter = CTTypesetterCreateWithAttributedString(string)
    var widest: CGFloat = 0
    while !CFStringTokenizerAdvanceToNextToken(tokens).isEmpty {
      let line = CTTypesetterCreateLine(setter, CFStringTokenizerGetCurrentTokenRange(tokens))
      let advance =
        CTLineGetTypographicBounds(line, nil, nil, nil)
        - CTLineGetTrailingWhitespaceWidth(line)
      widest = max(widest, CGFloat(advance))
    }
    return widest
  }

  /// Widths cross in 1/64 pt. A negative offer means max-content and zero means min-content.
  func measure(_ face: ButtonFace, title: String, symbol: CGSize, width: Int32)
    -> (size: CGSize, baseline: CGFloat)?
  {
    guard let metrics = faces[face] else { return nil }
    func snap(_ value: CGFloat) -> CGFloat { ceil(value * scale) / scale }
    let hasImage = symbol.width > 0 && symbol.height > 0
    let image = metrics.images[Dimensions(symbol)]
    if hasImage && image == nil { return nil }
    if title.isEmpty {
      let size = image?.alone ?? metrics.minimum
      return (size, size.height)
    }
    let captions = image?.captions ?? metrics.captions
    var extra: CGFloat = 0
    var vertical: CGFloat = 0
    var baseline: CGFloat = 0
    for part in title.utf8.split(separator: UInt8(ascii: " ")) {
      guard let caption = captions[Data(part)] else { return nil }
      extra = max(extra, caption.horizontal)
      vertical = max(vertical, caption.vertical)
      baseline = max(baseline, caption.baseline)
    }
    let string = NSAttributedString(
      string: title, attributes: [.font: metrics.font, .paragraphStyle: metrics.paragraph])
    let widest: CGFloat
    let block: CGFloat
    if width == 0 {
      guard let minimum = Self.minimumWidth(string) else { return nil }
      widest = minimum
      block = metrics.lineHeight
    } else {
      // The paragraph engine accounts for trailing whitespace in visual
      // order and applies last-line push-out before measuring the widest line.
      let contentWidth = CGFloat(width) / 64 - extra
      // UIKit fits the label to a whole number of pixels. When its chrome
      // consumes the offer, it measures the natural title.
      let limit = contentWidth > 0 ? snap(contentWidth) : CGFloat.greatestFiniteMagnitude
      let bounds = string.boundingRect(
        with: CGSize(width: limit, height: .greatestFiniteMagnitude),
        options: [.usesLineFragmentOrigin, .usesFontLeading], context: nil)
      widest = bounds.width
      // UILabel keeps leading between lines and omits it below the last.
      block = max(metrics.lineHeight, bounds.height - metrics.leading)
    }
    let height = max(metrics.minimum.height, snap(block) + vertical)
    let size = CGSize(width: max(metrics.minimum.width, snap(widest) + extra), height: height)
    return (size, max(0, min(size.height, baseline)))
  }
}
