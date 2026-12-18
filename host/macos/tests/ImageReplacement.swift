// Supply image spans for the fixture. AppKit and the editor own the attachments and undo.
@MainActor final class MacMarkdownEditor: NSObject, SceneAreaFormatting {
  func refresh() {}
  func handle(_ event: NSEvent) -> Bool { false }
  func renderedSelection(_ range: NSRange) -> NSAttributedString? { nil }
}

enum MacMarkdownPaste {
  static let markdown = NSPasteboard.PasteboardType("text/markdown")
  static func read(_ board: NSPasteboard, type: NSPasteboard.PasteboardType) -> String? { nil }
}

struct MacMarkdownStyle {
  let spans: [(NSRange, Int)]
  init?(_ text: String, _ other: Any?) {
    let matches = try! NSRegularExpression(pattern: #"!\[i\]\(image\)"#)
    spans = matches.matches(in: text, range: NSRange(location: 0, length: text.utf16.count))
      .map { (NSRange(location: $0.range.location + 2, length: 1), 32) }
  }
}

MainActor.assumeIsolated {
  let bitmap = NSBitmapImageRep(
    bitmapDataPlanes: nil, pixelsWide: 1, pixelsHigh: 1, bitsPerSample: 8,
    samplesPerPixel: 4, hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB,
    bytesPerRow: 0, bitsPerPixel: 0)!
  bitmap.setColor(NSColor(deviceRed: 0, green: 0, blue: 1, alpha: 1), atX: 0, y: 0)
  let bytes = bitmap.representation(using: .png, properties: [:])!
  let image = "![Sea](data:image/png;base64," + bytes.base64EncodedString() + ")"
  let area = MacMarkdownArea(nodeId: 1, frame: NSMakeRect(0, 0, 400, 200))
  area.host = host
  window.contentView = area
  area.formatting = MacMarkdownEditor()
  let prefix = image + "🪶" + image
  area.applyControlledValue(prefix + "Tail")
  window.makeFirstResponder(area)
  let rendered = "\u{fffc}🪶\u{fffc}"
  precondition(area.string == rendered + "Tail", "fixture must compact images")
  let index = UInt32(prefix.utf16.count)
  @MainActor func replace(_ start: UInt32, _ end: UInt32, _ text: String, _ mode: UInt32) {
    var pending: TextReplacement?
    let before: [(UInt32, UInt32)] = [(61, 1), (62, start), (63, end)]
    let words = before + text.unicodeScalars.map { (64, $0.value) } + [(65, mode)]
    for (kind, arg) in words {
      TextReplacement.consume(&pending, kind, arg) { $0.apply(to: area) }
    }
  }
  let prior = host.changes.count
  replace(index, index + 3, "Sea", 1)
  precondition(area.string == rendered + "Seal", "source offsets after two images")
  precondition(area.editSource == prefix + "Seal")
  precondition(area.selectedRange() == NSRange(location: 4, length: 3))
  precondition(Array(host.changes.dropFirst(prior)) == [prefix + "Seal"])
  area.undo(nil)
  precondition(area.editSource == prefix + "Tail")
  replace(2, 3, "broken", 0)
  precondition(area.editSource == prefix + "Tail")
  replace(index + 4, index + 4, image, 3)
  precondition(area.string == rendered + "Tail\u{fffc}")
  precondition(area.editSource == prefix + "Tail" + image)
  precondition(area.selectedRange() == NSRange(location: 9, length: 0))
  area.setSelectedRange(NSRange(location: 4, length: 4))
  var pending: TextReplacement?
  let words: [(UInt32, UInt32)] = [(61, 1), (64, 0x1F30A), (65, 0)]
  for (kind, arg) in words {
    TextReplacement.consume(&pending, kind, arg) { $0.apply(to: area) }
  }
  precondition(area.editSource == prefix + "🌊" + image)
  precondition(area.selectedRange() == NSRange(location: 4, length: 2))
  replace(index, index + 2, "C", 2)
  precondition(area.editSource == prefix + "C" + image)
  precondition(area.selectedRange() == NSRange(location: 4, length: 0))
  print("Image mapping passed")
}
