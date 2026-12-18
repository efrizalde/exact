import Foundation

// Rust and NSTextStorage both address UTF-16 offsets.
func runMarkdown(_ source: String, _ range: NSRange?, _ command: String = "") -> [String: Any]? {
  let bytes = source.utf8.count
  let from = range.map { UInt32($0.location) } ?? .max
  let to = range.map { UInt32(NSMaxRange($0)) } ?? .max
  let arg = command == "heading" ? "1" : ""
  guard let json = source.withCString({ exact_mac_markdown($0, bytes, from, to, command, arg) })
  else { return nil }
  defer { exact_mac_markdown_free(json) }
  let data = Data(bytesNoCopy: json, count: strlen(json), deallocator: .none)
  return try? JSONSerialization.jsonObject(with: data) as? [String: Any]
}

func markdownFormats(_ source: String, _ range: NSRange) -> [(String, String, Bool)] {
  guard let status = runMarkdown(source, range, "selection"),
    let active = (status["formats"] as? String)?.split(separator: " "),
    let blocked = (status["unavailable"] as? String)?.split(separator: " ")
  else { return [] }
  return [
    ("Bold", "bold"), ("Italic", "italic"), ("Strikethrough", "strike"),
    ("Inline Code", "code"), ("Toggle Link", "link"), ("Bulleted List", "bullet"),
    ("Numbered List", "ordered"), ("Checklist", "task"), ("Quote", "quote"),
    ("Code Block", "codeblock"),
  ].compactMap { title, key in
    let name = Substring(key)
    return blocked.contains(name) ? nil : (title, key, active.contains(name))
  }
}

// Keep untouched runs, including AppKit attachments, in a single undoable edit.
func markdownEdit(_ storage: NSAttributedString, _ selected: NSRange, _ command: String)
  -> (span: NSRange, text: NSAttributedString, selection: NSRange)?
{
  guard let result = runMarkdown(storage.string, selected, command),
    let edits = result["replacements"] as? [[Any]], let start = edits.first?.first as? Int,
    start >= 0, let caret = result["selection"] as? [Int], caret.count == 2
  else { return nil }
  let text = NSMutableAttributedString(string: "")
  var end = start
  for edit in edits {
    guard edit.count == 3, let lo = edit[0] as? Int, let hi = edit[1] as? Int,
      let value = edit[2] as? String, end <= lo, lo <= hi, hi <= storage.length
    else { return nil }
    if end < lo { text.append(storage.attributedSubstring(from: NSRange(end..<lo))) }
    text.append(NSAttributedString(string: value))
    end = hi
  }
  let span = NSRange(start..<end)
  let plain = edits.count == 1 && span == selected && text.string == "\n"
  if plain, command == "paragraph" || command == "newline" { return nil }
  guard 0 <= caret[0], caret[0] <= caret[1], caret[1] <= storage.length - span.length + text.length
  else { return nil }
  return (span, text, NSRange(caret[0]..<caret[1]))
}
