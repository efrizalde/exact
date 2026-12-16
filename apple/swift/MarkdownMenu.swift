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

extension SessionView {
  func textView(
    _ textView: UITextView, editMenuForTextIn range: NSRange,
    suggestedActions: [UIMenuElement]
  ) -> UIMenu? {
    let id = UInt32(clamping: textView.tag)
    guard let area = textView as? MarkdownTextArea, area.markdownMode != 0,
      let generation = snapshot?.node(id)?.generation, range.length > 0,
      area.selectedRange == range, let source = area.text,
      let status = runMarkdown(source, range, "selection"),
      let active = (status["formats"] as? String)?.split(separator: " "),
      let blocked = (status["unavailable"] as? String)?.split(separator: " ")
    else { return nil }

    let formats = [
      ("Bold", "bold"), ("Italic", "italic"), ("Strikethrough", "strike"),
      ("Inline Code", "code"), ("Toggle Link", "link"), ("Bulleted List", "bullet"),
      ("Numbered List", "ordered"), ("Checklist", "task"), ("Quote", "quote"),
      ("Code Block", "codeblock"),
    ]
    let items = formats.compactMap { title, command -> UIAction? in
      guard !blocked.contains(Substring(command)) else { return nil }
      let checked = active.contains(Substring(command))
      return UIAction(title: title, state: checked ? .on : .off) { [weak self, weak area] _ in
        // The field can be recycled or changed while the menu is visible.
        guard let self, let area, area.textInputHost === self, area.activeMode != 0,
          UInt32(exactly: area.tag) == id,
          self.snapshot?.node(id)?.generation == generation, area.selectedRange == range,
          area.text.utf8.elementsEqual(source.utf8)
        else { return }
        _ = area.applyMarkdown(command)
      }
    }
    guard !items.isEmpty else { return nil }
    return UIMenu(children: suggestedActions + [UIMenu(title: "Format", children: items)])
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

@MainActor
final class MarkdownTextArea: MarkdownTextAreaBase {
  fileprivate var markdownMode: UInt32 {
    guard isEditable, markedTextRange == nil, let host = textInputHost,
      host.textInputPermitsEdit(self),
      let row: ExactSceneFieldHints = host.snapshot?.row(UInt32(clamping: tag), .fieldhints)
    else { return 0 }
    return row.markdown
  }

  fileprivate var activeMode: UInt32 { isFirstResponder ? markdownMode : 0 }

  override var keyCommands: [UIKeyCommand]? {
    guard activeMode == 2 else { return super.keyCommands }
    let line = UIKeyCommand(
      input: "\r", modifierFlags: .shift, action: #selector(insertMarkdownLine))
    line.wantsPriorityOverSystemBehavior = true
    return (super.keyCommands ?? []) + [line]
  }

  @objc private func insertMarkdownLine() {
    guard activeMode == 2 else { return }
    if !applyMarkdown("newline") { super.insertText("\n") }
  }

  override func insertText(_ text: String) {
    if text == "\n" {
      let mode = activeMode
      if mode != 0 && applyMarkdown(mode == 2 ? "paragraph" : "newline") { return }
    }
    super.insertText(text)
  }

  // One replacement gives list renumbering a single Undo step. UIKit owns plain newlines.
  fileprivate func applyMarkdown(_ command: String) -> Bool {
    guard let result = runMarkdown(text, selectedRange, command),
      let edits = result["replacements"] as? [[Any]], let first = edits.first,
      let last = edits.last, let start = first[0] as? Int, let end = last[1] as? Int,
      let caret = result["selection"] as? [Int], caret.count == 2
    else { return false }
    let span = NSRange(location: start, length: end - start)
    let plain = edits.count == 1 && span == selectedRange && first[2] as? String == "\n"
    if plain, command == "paragraph" || command == "newline" { return false }
    let changed = NSMutableString(string: (text as NSString).substring(with: span))
    for part in edits.reversed() {
      guard let left = part[0] as? Int, let right = part[1] as? Int, let value = part[2] as? String
      else { return false }
      changed.replaceCharacters(
        in: NSRange(location: left - start, length: right - left), with: value)
    }
    guard let from = position(from: beginningOfDocument, offset: start),
      let to = position(from: beginningOfDocument, offset: end),
      let range = textRange(from: from, to: to)
    else { return false }
    replace(range, withText: changed as String)
    selectedRange = NSRange(location: caret[0], length: caret[1] - caret[0])
    return true
  }
}
