import UIKit

@MainActor
func markdownSelectionMenu(
  _ editor: UITextView, range: NSRange, suggested: [UIMenuElement],
  isCurrent: @escaping @MainActor () -> Bool
) -> UIMenu? {
  guard editor.isEditable, editor.markedTextRange == nil, range.length > 0,
    editor.selectedRange == range, let source = editor.text, isCurrent(),
    let status = runMarkdown(source, range, "selection"),
    let styles = status["formats"] as? String, let blocked = status["unavailable"] as? String
  else { return nil }

  let active = Set(styles.split(separator: " ").map(String.init))
  let unavailable = Set(blocked.split(separator: " ").map(String.init))
  let formats = [
    ("Bold", "bold"), ("Italic", "italic"), ("Strikethrough", "strike"),
    ("Inline Code", "code"), ("Toggle Link", "link"), ("Bulleted List", "bullet"),
    ("Numbered List", "ordered"), ("Checklist", "task"), ("Quote", "quote"),
    ("Code Block", "codeblock"),
  ]
  let items = formats.compactMap { title, command -> UIAction? in
    guard !unavailable.contains(command) else { return nil }
    return UIAction(title: title, state: active.contains(command) ? .on : .off) { [weak editor] _ in
      // The field may have been recycled or changed since the menu was presented.
      guard let editor, editor.isFirstResponder, editor.isEditable, editor.markedTextRange == nil,
        editor.selectedRange == range, editor.text.utf8.elementsEqual(source.utf8), isCurrent(),
        let edit = markdownEdit(editor.textStorage, range, command)
      else { return }
      editor.selectedRange = edit.span
      if edit.text.length == 0 {
        editor.deleteBackward()
      } else {
        editor.insertText(edit.text.string)
      }
      editor.selectedRange = edit.selection
    }
  }
  guard !items.isEmpty else { return nil }
  return UIMenu(children: suggested + [UIMenu(title: "Format", children: items)])
}

extension SessionView {
  func textView(
    _ textView: UITextView, editMenuForTextIn range: NSRange,
    suggestedActions: [UIMenuElement]
  ) -> UIMenu? {
    guard let area = textView as? SceneTextArea else { return nil }
    let id = UInt32(clamping: area.tag)
    guard let generation = snapshot?.node(id)?.generation else { return nil }
    return markdownSelectionMenu(area, range: range, suggested: suggestedActions) {
      [weak self, weak area] in
      guard let self, let area, self.views[id] === area,
        self.snapshot?.node(id)?.generation == generation,
        let hints: ExactSceneFieldHints = self.snapshot?.row(id, .fieldhints),
        hints.markdown != 0
      else { return false }
      return self.textInputPermitsEdit(area)
    }
  }

  @available(iOS 26.0, *)
  func textView(
    _ textView: UITextView, editMenuForTextInRanges ranges: [NSValue],
    suggestedActions: [UIMenuElement]
  ) -> UIMenu? {
    guard ranges.count == 1 else { return nil }
    return self.textView(
      textView, editMenuForTextIn: ranges[0].rangeValue, suggestedActions: suggestedActions)
  }
}
