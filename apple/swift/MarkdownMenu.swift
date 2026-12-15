import UIKit

private func runMarkdown(_ source: String, _ range: NSRange, _ op: String) -> [String: Any]? {
  let end = UInt32(NSMaxRange(range))
  let start = UInt32(range.location)
  let bytes = source.utf8.count
  guard let result = source.withCString({ exact_mac_markdown($0, bytes, start, end, op, "") })
  else { return nil }
  defer { exact_mac_markdown_free(result) }
  let data = Data(bytesNoCopy: result, count: strlen(result), deallocator: .none)
  return try? JSONSerialization.jsonObject(with: data) as? [String: Any]
}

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
        let result = runMarkdown(source, range, command)
      else { return }
      applyMarkdownEdit(result, to: editor)
    }
  }
  guard !items.isEmpty else { return nil }
  return UIMenu(children: suggested + [UIMenu(title: "Format", children: items)])
}

// Build one replacement for UITextView so even list renumbering undoes in a single step.
@MainActor
private func applyMarkdownEdit(_ result: [String: Any], to editor: UITextView) {
  guard let edits = result["replacements"] as? [[Any]], let first = edits.first,
    let last = edits.last, let start = first[0] as? Int, let end = last[1] as? Int,
    let caret = result["selection"] as? [Int], caret.count == 2
  else { return }
  let span = NSRange(location: start, length: end - start)
  let changed = NSMutableString(string: (editor.text as NSString).substring(with: span))
  for part in edits.reversed() {
    guard let left = part[0] as? Int, let right = part[1] as? Int, let text = part[2] as? String
    else { return }
    changed.replaceCharacters(in: NSRange(location: left - start, length: right - left), with: text)
  }
  editor.selectedRange = span
  if changed.length == 0 {
    editor.deleteBackward()
  } else {
    editor.insertText(changed as String)
  }
  editor.selectedRange = NSRange(location: caret[0], length: caret[1] - caret[0])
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
