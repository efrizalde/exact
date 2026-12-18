import UIKit

@MainActor
func markdownText(
  _ host: SessionView, _ id: UInt32, _ text: String, _ label: UILabel, _ height: CGFloat?,
  _ direction: NSWritingDirection, _ hyphenate: Bool, _ spacing: CGFloat,
  _ attributes: [NSAttributedString.Key: Any]
) -> NSAttributedString? {
  guard let snapshot = host.snapshot else { return nil }
  var content: NSMutableAttributedString?
  let valid = readMarkdownRuns(snapshot, id, text, host.refuse) { range, span in
    if content == nil { content = NSMutableAttributedString(string: text, attributes: attributes) }
    var style = ExactSceneResolvedStyle()
    style.size = span.size
    style.weight = span.weight
    style.family = span.family
    style.slant = span.slant
    style.numeric = span.numeric
    let font = StyledTextMeasurer.shared.font(style, UnsafeBufferPointer(start: nil, count: 0))
    let line = lineAttributes(
      font, height, label.textAlignment, label.lineBreakMode, spacing, direction,
      hyphenate: hyphenate)
    content?.addAttributes(line, range: range)
    content?.addAttributes(textDecoration(span.decoration), range: range)
  }
  return valid ? content : nil
}
