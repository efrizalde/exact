// The shared Markdown wire and NSTextStorage both address UTF-16 code units.
private func macMarkdown(
  _ source: String, _ range: NSRange?, _ command: String = "", _ argument: String = ""
) -> [String: Any]? {
  let count = source.utf8.count
  let start = range.map { UInt32($0.location) } ?? .max
  let end = range.map { UInt32(NSMaxRange($0)) } ?? .max
  guard
    let json = source.withCString({
      exact_mac_markdown($0, count, start, end, command, argument)
    })
  else { return nil }
  defer { exact_mac_markdown_free(json) }
  let data = Data(bytesNoCopy: json, count: strlen(json), deallocator: .none)
  return try? JSONSerialization.jsonObject(with: data) as? [String: Any]
}

private func macMarkdownURL(_ href: String) -> URL? {
  guard let url = URL(string: href), let scheme = url.scheme?.lowercased(),
    ["$schemes"].contains(scheme)
  else { return nil }
  return url
}

private struct MacMarkdownStyle: Sendable {
  let paragraphs: [[Int]]
  let spans: [(NSRange, Int, String)]
  let hidden: [[Int]]

  init?(_ source: String, _ selection: NSRange?) {
    guard let result = macMarkdown(source, selection),
      let paragraphs = result["p"] as? [[Int]], let spans = result["s"] as? [[Any]],
      let hidden = result["h"] as? [[Int]]
    else { return nil }
    self.paragraphs = paragraphs
    self.hidden = hidden
    self.spans = spans.compactMap { row in
      guard row.count == 4, let start = row[0] as? Int, let end = row[1] as? Int,
        let flags = row[2] as? Int, let href = row[3] as? String
      else { return nil }
      return (NSRange(location: start, length: end - start), flags, href)
    }
  }
}

func macMarkdownCommand(_ key: String) -> String? {
  switch key {
  case "b": return "bold"
  case "i": return "italic"
  case "k": return "link"
  default: return nil
  }
}

func macEditsMarkdown(_ editor: NSTextView?) -> Bool {
  guard let area = editor as? SceneTextAreaView else { return false }
  return area.isEditable && area.formatting != nil
}

@MainActor final class MacMarkdownEditor: NSObject, SceneAreaFormatting {
  private weak var area: SceneTextAreaView?
  private var font: NSFont
  private var color: NSColor
  private var paragraphs = false
  private var pending = false
  private var generation = 0
  private var paragraph: NSRange?
  private var presented: (String, MacMarkdownStyle)?

  private init(_ area: SceneTextAreaView, _ font: NSFont, _ color: NSColor) {
    self.area = area
    self.font = font
    self.color = color
  }

  static func configure(
    _ area: SceneTextAreaView, _ font: NSFont, _ color: NSColor, enabled: Bool,
    paragraphs: Bool = false
  ) {
    // A binding can change the editor mode without moving the first responder.
    defer {
      if area.window?.firstResponder === area, let window = area.host?.window as? ExactWindow {
        syncAppEditorKeys(window)
      }
    }
    let current = area.formatting as? MacMarkdownEditor
    if enabled, let current {
      current.paragraphs = paragraphs
      if current.font != font || current.color != color {
        current.font = font
        current.color = color
        // Appearance changes must repaint the same frame, even before the parser runs again.
        if !area.hasMarkedText(), let (source, style) = current.presented,
          source.utf8.elementsEqual(area.string.utf8)
        {
          current.apply(style, to: area)
        } else {
          current.refresh()
        }
      }
      return
    }
    if current != nil {
      (area as? MacMarkdownArea)?.expandImages()
      area.delegate = nil
      area.formatting = nil
      let base: [NSAttributedString.Key: Any] = [.font: font, .foregroundColor: color]
      if let storage = area.textStorage {
        storage.setAttributes(base, range: NSRange(location: 0, length: storage.length))
      }
      area.typingAttributes = base
    }
    if area.font != font { area.font = font }
    if area.textColor != color { area.textColor = color }
    if enabled {
      let editor = MacMarkdownEditor(area, font, color)
      editor.paragraphs = paragraphs
      area.formatting = editor
      (area as? MacMarkdownArea)?.collapseImages()
      area.delegate = editor
      editor.refresh()
    }
  }

  private func selection(_ area: SceneTextAreaView) -> NSRange? {
    area.isEditable && area.window?.firstResponder === area ? area.selectedRange() : nil
  }

  func textViewDidChangeSelection(_ notification: Notification) {
    guard let area, !area.hasMarkedText(), !area.writingValue else { return }
    let next = selection(area).map { (area.string as NSString).paragraphRange(for: $0) }
    if next != paragraph { refresh() }
  }

  // Coalesce typing and selection notifications. Keep only one parser job in flight.
  func refresh() {
    generation &+= 1
    guard !pending else { return }
    pending = true
    Task { @MainActor [weak self] in
      guard let self else { return }
      defer { self.pending = false }
      while let area = self.area, area.formatting === self, !area.hasMarkedText() {
        let version = self.generation
        let source = area.string
        let selection = self.selection(area)
        self.paragraph = selection.map { (source as NSString).paragraphRange(for: $0) }
        let result = await Task.detached(priority: .userInitiated) {
          MacMarkdownStyle(source, selection)
        }.value
        guard area.formatting === self, !area.hasMarkedText(), let style = result else { return }
        if version != self.generation || !source.utf8.elementsEqual(area.string.utf8) { continue }
        self.presented = (source, style)
        self.apply(style, to: area)
        return
      }
    }
  }

  private func apply(_ style: MacMarkdownStyle, to area: SceneTextAreaView) {
    guard let storage = area.textStorage else { return }
    paint(style, storage)
    area.typingAttributes = [.font: font, .foregroundColor: color]
  }

  func renderedSelection(_ range: NSRange) -> NSAttributedString? {
    guard let storage = area?.textStorage,
      let style = MacMarkdownStyle(storage.string, nil)
    else { return nil }
    let copy = NSMutableAttributedString(attributedString: storage)
    paint(style, copy)
    return copy.attributedSubstring(from: range)
  }

  private func paint(_ style: MacMarkdownStyle, _ storage: NSMutableAttributedString) {
    let base: [NSAttributedString.Key: Any] = [.font: font, .foregroundColor: color]
    let mono = NSFont.monospacedSystemFont(ofSize: font.pointSize, weight: .regular)
    storage.beginEditing()
    // Clear the attributes we own without disturbing attachments or input services.
    let whole = NSRange(location: 0, length: storage.length)
    storage.removeAttribute(.link, range: whole)
    storage.removeAttribute(.strikethroughStyle, range: whole)
    storage.addAttributes(base, range: whole)
    for p in style.paragraphs where p.count == 6 && p[1] > p[0] {
      let range = NSRange(location: p[0], length: p[1] - p[0])
      if p[5] > 0 {
        storage.addAttribute(.foregroundColor, value: NSColor.secondaryLabelColor, range: range)
      }
      switch p[2] {
      case 1:
        let size = font.pointSize * max(1, 1.7 - CGFloat(p[3]) * 0.15)
        storage.addAttribute(.font, value: NSFont.boldSystemFont(ofSize: size), range: range)
      case 4 where p[3] == 1:
        storage.addAttribute(
          .strikethroughStyle, value: NSUnderlineStyle.single.rawValue, range: range)
      case 6, 7, 9:
        storage.addAttribute(.font, value: mono, range: range)
      default: break
      }
    }
    for (range, bits, href) in style.spans where range.length > 0 {
      if bits & 7 != 0 {
        var face =
          storage.attribute(.font, at: range.location, effectiveRange: nil) as? NSFont ?? font
        if bits & 4 != 0 { face = mono }
        if bits & 1 != 0 { face = NSFontManager.shared.convert(face, toHaveTrait: .boldFontMask) }
        if bits & 2 != 0 { face = NSFontManager.shared.convert(face, toHaveTrait: .italicFontMask) }
        storage.addAttribute(.font, value: face, range: range)
      }
      if bits & 8 != 0 {
        storage.addAttribute(
          .strikethroughStyle, value: NSUnderlineStyle.single.rawValue, range: range)
      }
      if bits & 16 != 0, let url = macMarkdownURL(href) {
        storage.addAttribute(.link, value: url, range: range)
      }
      if bits & 64 != 0 {
        storage.addAttribute(.foregroundColor, value: NSColor.secondaryLabelColor, range: range)
      }
    }
    for pair in style.hidden where pair.count == 2 {
      let range = NSRange(location: pair[0], length: pair[1] - pair[0])
      storage.addAttributes(
        [.font: NSFont.systemFont(ofSize: 0.01), .foregroundColor: NSColor.clear], range: range)
    }
    storage.endEditing()
  }

  func handle(_ event: NSEvent) -> Bool {
    guard !event.modifierFlags.contains(.shift), let key = event.charactersIgnoringModifiers,
      let command = macMarkdownCommand(key.lowercased())
    else { return false }
    return edit(command)
  }

  func textView(_ textView: NSTextView, doCommandBy selector: Selector) -> Bool {
    guard selector == #selector(NSResponder.insertNewline(_:)),
      (textView as? MacMarkdownArea)?.markedOnEntry != true
    else { return false }
    let shifted = NSApp.currentEvent?.modifierFlags.contains(.shift) == true
    return edit(paragraphs && !shifted ? "paragraph" : "newline")
  }

  func textView(_ view: NSTextView, menu: NSMenu, for event: NSEvent, at index: Int) -> NSMenu? {
    guard view.isEditable, !view.hasMarkedText() else { return menu }
    let formats = NSMenu(title: "Format")
    for (title, command) in [
      ("Bold", "bold"), ("Italic", "italic"), ("Toggle Link", "link"), ("Strikethrough", "strike"),
      ("Inline Code", "code"),
      ("Heading", "heading"), ("Bulleted List", "bullet"), ("Numbered List", "ordered"),
      ("Checklist", "task"), ("Toggle Task", "toggleTask"), ("Quote", "quote"),
      ("Code Block", "codeblock"), ("Indent", "indent"), ("Outdent", "outdent"),
    ] {
      let item = formats.addItem(
        withTitle: title, action: #selector(formatText(_:)), keyEquivalent: "")
      item.target = self
      item.representedObject = command
    }
    menu.addItem(.separator())
    menu.addItem(withTitle: formats.title, action: nil, keyEquivalent: "").submenu = formats
    return menu
  }

  @objc private func formatText(_ item: NSMenuItem) {
    if let name = item.representedObject as? String { _ = edit(name) }
  }

  // Apply even a multi-line list renumbering as one native edit and one undo step.
  private func edit(_ command: String) -> Bool {
    guard let area, area.isEditable, !area.hasMarkedText(), !area.writingValue,
      area.window?.firstResponder === area, area.selectedRanges.count == 1,
      let result = macMarkdown(
        area.string, area.selectedRange(), command, command == "heading" ? "1" : ""),
      let edits = result["replacements"] as? [[Any]], let first = edits.first,
      let last = edits.last,
      let start = first[0] as? Int, let end = last[1] as? Int,
      let selection = result["selection"] as? [Int], selection.count == 2
    else { return false }
    let range = NSRange(location: start, length: end - start)
    let plain = edits.count == 1 && range == area.selectedRange() && first[2] as? String == "\n"
    if plain, command == "paragraph" || command == "newline" { return false }
    guard let storage = area.textStorage else { return false }
    let replacement = NSMutableAttributedString(
      attributedString: storage.attributedSubstring(from: range))
    for edit in edits.reversed() {
      guard let from = edit[0] as? Int, let to = edit[1] as? Int, let text = edit[2] as? String
      else {
        return false
      }
      replacement.replaceCharacters(
        in: NSRange(location: from - start, length: to - from),
        with: NSAttributedString(string: text))
    }
    area.breakUndoCoalescing()
    area.insertText(replacement, replacementRange: range)
    area.setSelectedRange(NSRange(location: selection[0], length: selection[1] - selection[0]))
    area.breakUndoCoalescing()
    return true
  }
}
