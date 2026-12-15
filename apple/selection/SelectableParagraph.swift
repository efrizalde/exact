import UIKit

@MainActor final class SelectableParagraph: UITextView {
  override init(frame: CGRect, textContainer: NSTextContainer?) {
    super.init(frame: frame, textContainer: textContainer)
    isAccessibilityElement = true
    accessibilityTraits = .staticText
    isEditable = false
    isSelectable = true
    isScrollEnabled = false
    backgroundColor = .clear
    contentInsetAdjustmentBehavior = .never
    textContainerInset = .zero
    self.textContainer.lineFragmentPadding = 0
  }

  required init?(coder: NSCoder) { preconditionFailure("create the paragraph from scene text") }

  func display(_ content: NSAttributedString) {
    if let range = replaceParagraph(content, in: textStorage, keeping: selectedRange) {
      selectedRange = range
    }
  }
}

@MainActor func selectableParagraphType(_ host: SessionView, _ id: UInt32, _ type: UIView.Type)
  -> UIView.Type
{
  guard type is UILabel.Type, let text: ExactSceneText = host.snapshot?.row(id, .text),
    text.selectable != 0
  else { return type }
  return SelectableParagraph.self
}

@MainActor func applySelectableParagraph(_ host: SessionView, _ id: UInt32, _ view: UIView) {
  guard let paragraph = view as? SelectableParagraph, let snapshot = host.snapshot else { return }
  let row = host.textStyle(id)
  let font = host.platformFont(id)
  let a = row?.alignment ?? 0
  let alignment: NSTextAlignment = a == 0 ? .natural : textAlignment(a - 1)
  let text = snapshot.text(id)
  let links = ParagraphLinks(snapshot, id)
  func linked(_ attributes: [NSAttributedString.Key: Any]) -> NSAttributedString {
    links.applying(.link, to: NSAttributedString(string: text, attributes: attributes))
  }
  let ink: ExactSceneTextColour? = snapshot.row(id, .textcolour)
  #if TYPOGRAPHY
    let white = row?.whitespace ?? 0
    let height = row.flatMap { $0.line_height_set == 0 ? nil : CGFloat($0.line_height) }
    let (lines, mode) = paragraphSettings(row?.clamp ?? 0, row?.overflow ?? 0, white)
    let container = paragraph.textContainer
    if container.maximumNumberOfLines != lines { container.maximumNumberOfLines = lines }
    if container.lineBreakMode != mode { container.lineBreakMode = mode }
    var attributes = lineAttributes(
      font, height, alignment, mode, CGFloat(row?.spacing ?? 0),
      host.writingDirection(id), hyphenate: row?.hyphens == SceneKernelHyphens.auto.rawValue)
    attributes.merge(textDecoration(row?.decoration ?? 0)) { _, new in new }
    attributes[.foregroundColor] = host.labelInk(ink)
    paragraph.display(paragraphText(linked(attributes), white))
  #else
    let style = NSMutableParagraphStyle()
    style.alignment = alignment
    style.lineBreakStrategy = []
    paragraph.display(
      linked([.font: font, .paragraphStyle: style, .foregroundColor: host.labelInk(ink)]))
  #endif
}

@MainActor func resetRecycledParagraph(_ host: SessionView, _ view: UIView) {
  guard let paragraph = view as? SelectableParagraph else { return }
  if paragraph.isFirstResponder { paragraph.resignFirstResponder() }
  paragraph.isAccessibilityElement = true
  paragraph.accessibilityTraits = .staticText
  paragraph.selectedRange = NSRange(location: 0, length: 0)
}
