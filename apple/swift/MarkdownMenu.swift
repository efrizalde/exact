import UIKit

extension SessionView {
  func textView(
    _ view: UITextView, editMenuForTextIn range: NSRange, suggestedActions: [UIMenuElement]
  ) -> UIMenu? {
    guard let area = view as? MarkdownTextArea, let id = UInt32(exactly: area.tag),
      area.textInputHost === self, area.markdownMode != 0, range.length > 0,
      let generation = snapshot?.node(id)?.generation, area.selectedRange == range,
      let source = area.text
    else { return nil }
    let items = markdownFormats(source, range).map { title, command, checked in
      UIAction(title: title, state: checked ? .on : .off) { [weak self, weak area] _ in
        // The field can be recycled or changed while the menu is visible.
        guard let self, let area, area.textInputHost === self, area.activeMode != 0,
          area.tag == Int(id), self.snapshot?.node(id)?.generation == generation,
          area.selectedRange == range, area.text.utf8.elementsEqual(source.utf8)
        else { return }
        _ = area.applyMarkdown(command)
      }
    }
    guard !items.isEmpty else { return nil }
    return UIMenu(children: suggestedActions + [UIMenu(title: "Format", children: items)])
  }

  @available(iOS 26.0, *)
  func textView(
    _ view: UITextView, editMenuForTextInRanges ranges: [NSValue], suggestedActions: [UIMenuElement]
  ) -> UIMenu? {
    guard ranges.count == 1 else { return nil }
    return textView(
      view, editMenuForTextIn: ranges[0].rangeValue, suggestedActions: suggestedActions)
  }
}

final class MarkdownTextArea: MarkdownTextAreaBase {
  fileprivate var markdownMode: UInt32 {
    guard isEditable, markedTextRange == nil, let host = textInputHost,
      let id = UInt32(exactly: tag), host.textInputPermitsEdit(self),
      let row: ExactSceneFieldHints = host.snapshot?.row(id, .fieldhints)
    else { return 0 }
    return row.markdown
  }

  fileprivate var activeMode: UInt32 { isFirstResponder ? markdownMode : 0 }

  override var keyCommands: [UIKeyCommand]? {
    guard activeMode == 2 else { return super.keyCommands }
    let line = UIKeyCommand(input: "\r", modifierFlags: .shift, action: #selector(softReturn))
    line.wantsPriorityOverSystemBehavior = true
    return (super.keyCommands ?? []) + [line]
  }

  @objc private func softReturn() {
    if activeMode == 2 && !applyMarkdown("newline") { super.insertText("\n") }
  }

  override func insertText(_ text: String) {
    let mode = text == "\n" ? activeMode : 0
    if mode != 0 && applyMarkdown(mode == 2 ? "paragraph" : "newline") { return }
    super.insertText(text)
  }

  // One replacement gives list renumbering a single Undo step. UIKit owns plain newlines.
  fileprivate func applyMarkdown(_ command: String) -> Bool {
    guard let edit = markdownEdit(textStorage, selectedRange, command),
      let from = position(from: beginningOfDocument, offset: edit.span.location),
      let to = position(from: from, offset: edit.span.length),
      let range = textRange(from: from, to: to)
    else { return false }
    replace(range, withText: edit.text.string)
    selectedRange = edit.selection
    return true
  }
}
