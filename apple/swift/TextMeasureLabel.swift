import UIKit

func typographyFont(_ base: UIFont, _ slant: UInt32, _: UInt32) -> UIFont {
  if slant == SceneKernelFontStyle.italic.rawValue,
    let descriptor = base.fontDescriptor.withSymbolicTraits(.traitItalic)
  {
    return UIFont(descriptor: descriptor, size: base.pointSize)
  }
  return base
}

final class TextMeasurementResources {
  var breaks: CFStringTokenizer?
  private var label: UILabel?
  private var paragraphs = [NSParagraphStyle?](repeating: nil, count: 10)

  func measure(
    _ runs: UnsafeBufferPointer<ExactSceneMeasureRun>, _ paragraph: ExactSceneMeasureParagraph,
    _ bytes: UnsafeBufferPointer<UInt8>, _ width: Float,
    _ resolveFont: (ExactSceneResolvedStyle) -> UIFont
  ) -> ExactSceneMetrics {
    let rtl = paragraph.direction == SceneKernelDirection.rtl.rawValue
    if runs.count == 1 && !rtl {
      let r = runs[0]
      let slice = UnsafeBufferPointer(
        rebasing: bytes[Int(r.text_offset)..<Int(r.text_offset + r.text_count)])
      if let fast = measureSingleLineCoreText(slice, resolveFont(r.style), width) { return fast }
    }
    let content = NSMutableAttributedString(string: "")
    let alignment = textAlignment(paragraph.alignment)
    let key = 2 * alignment.rawValue + (rtl ? 1 : 0)
    let style: NSParagraphStyle
    if let held = paragraphs[key] {
      style = held
    } else {
      let made = NSMutableParagraphStyle()
      made.alignment = alignment
      made.baseWritingDirection = rtl ? .rightToLeft : .leftToRight
      paragraphs[key] = made
      style = made
    }
    var baseline: CGFloat = 0
    for run in runs {
      let font = resolveFont(run.style)
      baseline = max(baseline, font.ascender)
      content.append(
        NSAttributedString(
          string: measurementText(run, bytes), attributes: [.font: font, .paragraphStyle: style]))
    }
    let sizing = label ?? makeSizingLabel()
    label = sizing
    sizing.numberOfLines = Int(paragraph.clamp)
    sizing.attributedText = content
    let width = fittingWidth(width, content, paragraph.wrap, self)
    let measured = sizing.sizeThatFits(
      CGSize(width: CGFloat(width), height: .greatestFiniteMagnitude))
    sizing.attributedText = nil
    let h = Float(measured.height)
    return ExactSceneMetrics(
      width: Float(ceil(measured.width)), height: h,
      baseline: clampBaseline(baseline, height: h))
  }
}
