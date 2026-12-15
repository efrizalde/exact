import AppKit

func macViewIsDark(_ view: NSView) -> Bool { false }

extension SessionView {
  var isDarkAppearance: Bool { false }
  func deliverFieldText(nodeId: UInt32, value: String) { fatalError("unexpected edit") }
  func flushPendingFocusOut() {}
  func deliverFieldFocus(nodeId: UInt32, focused: Bool) {}
  func noteFieldBlur(_ node: UInt32) {}
}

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

@MainActor func checkInlineSelection(_ host: SessionView) {
  let bitmap = NSBitmapImageRep(
    bitmapDataPlanes: nil, pixelsWide: 1, pixelsHigh: 1, bitsPerSample: 8,
    samplesPerPixel: 4, hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB,
    bytesPerRow: 0, bitsPerPixel: 0)!
  bitmap.setColor(NSColor(deviceRed: 0, green: 0, blue: 1, alpha: 1), atX: 0, y: 0)
  let bytes = bitmap.representation(using: .png, properties: [:])!
  let image = "![Sea](data:image/png;base64," + bytes.base64EncodedString() + ")"
  let area = MacMarkdownArea(nodeId: 1, frame: NSMakeRect(0, 0, 400, 200))
  area.host = host
  host.views[1] = area
  host.addSubview(area)
  area.formatting = MacMarkdownEditor()
  let prefix = image + "🪶" + image
  area.applyControlledValue(prefix + "Tail")
  precondition(host.window!.makeFirstResponder(area))
  let rendered = "\u{fffc}🪶\u{fffc}"
  precondition(area.string == rendered + "Tail", "fixture must compact images")
  let index = UInt32(prefix.utf16.count)
  host.send([(66, 1), (67, index), (68, index + 3)])
  let selected = NSRange(location: 4, length: 3)
  precondition(area.selectedRange() == selected, "source selection after two images")
  host.send([(66, 1), (67, 1), (68, 2)])
  precondition(area.selectedRange() == selected, "partial image")
  host.send([(66, 1), (67, index + 1), (68, index + 1)])
  precondition(area.selectedRange() == NSRange(location: 5, length: 0))
  precondition(area.editSource == prefix + "Tail" && !area.editorUndo.canUndo)
  print("INLINE_RANGE_PASSED")
}
