import UIKit

@MainActor
class GrowingTextArea: SceneTextArea {
  #if TYPOGRAPHY
    private struct Line: Equatable {
      let font: UIFont
      let height: CGFloat
      let alignment: NSTextAlignment
    }
    private var line: Line?

    override func textInputApplyStyle(
      font: UIFont, adjustsFont: Bool, color: UIColor, alignment: NSTextAlignment?
    ) {
      super.textInputApplyStyle(
        font: font, adjustsFont: adjustsFont, color: color, alignment: alignment)
      guard markedTextRange == nil else { return }
      let id = UInt32(clamping: tag)
      let scene = textInputHost?.snapshot
      let hints: ExactSceneFieldHints? = scene?.row(id, .fieldhints)
      let row: ExactSceneTextStyle? = hints?.content_sizing == 1 ? scene?.row(id, .textstyle) : nil
      let next = row.flatMap { r in
        r.line_height_set == 0
          ? nil : Line(font: font, height: CGFloat(r.line_height), alignment: textAlignment)
      }
      if line != next {
        line = next
        applyLineMetrics()
        stylePlaceholder()
      }
    }

    override var text: String! {
      didSet { if line != nil && markedTextRange == nil { applyLineMetrics() } }
    }

    override func textInputSetPlaceholder(_ value: String, colour: UIColor?) {
      super.textInputSetPlaceholder(value, colour: colour)
      if line != nil { stylePlaceholder() }
    }

    private func applyLineMetrics() {
      guard let font else { return }
      applyEditorLineMetrics(self, font, line?.height)
    }

    private func stylePlaceholder() {
      let value = placeholderLabel.text ?? ""
      guard let line else {
        placeholderLabel.attributedText = nil
        placeholderLabel.text = value
        return
      }
      placeholderLabel.attributedText = NSAttributedString(
        string: value, attributes: lineAttributes(line.font, line.height, line.alignment))
    }
  #endif

  override func layoutSubviews() {
    super.layoutSubviews()
    let hints: ExactSceneFieldHints? = textInputHost?.snapshot?.row(
      UInt32(clamping: tag), .fieldhints)
    guard hints?.content_sizing == 1 else {
      if !isScrollEnabled { isScrollEnabled = true }
      return
    }
    let tolerance = 1 / max(1, traitCollection.displayScale)
    // A non-scrolling UITextView can retain its old contentSize after an assignment.
    let fitted = sizeThatFits(CGSize(width: bounds.width, height: .greatestFiniteMagnitude))
    let scroll = fitted.height - bounds.height > tolerance
    if isScrollEnabled != scroll { isScrollEnabled = scroll }
    if !scroll && contentOffset != .zero { contentOffset = .zero }
  }
}
