import AppKit

// Only the opted-in paragraph owns a field of selectable glyphs. AppKit
// tracks the range, services and edit menu in this window's responder chain.
@MainActor final class MacParagraph: NSTextView {
  private var acceptsPointer = true
  private var links: ParagraphLinks?

  override func hitTest(_ point: NSPoint) -> NSView? {
    acceptsPointer ? super.hitTest(point) : nil
  }

  static func display(_ reader: MacParagraph, _ source: NSAttributedString) {
    guard let storage = reader.textStorage else { return }
    let text = reader.links?.applying(.link, to: source) ?? source
    // Editing the empty buffer makes AppKit discover keyboard input sources.
    if storage.length == 0, text.length > 0, let content = reader.textContentStorage {
      content.textStorage = NSTextStorage(attributedString: text)
    } else if let range = replaceParagraph(text, in: storage, keeping: reader.selectedRange()) {
      reader.setSelectedRange(range)
    }
  }
  static func reader(_ view: SceneTextView) -> MacParagraph? {
    view.subviews.first as? MacParagraph
  }

  static func configure(
    _ view: SceneTextView, _ snapshot: Snapshot, _ id: UInt32, _ enabled: Bool, _ pointerNone: Bool
  ) {
    let old = reader(view)
    guard let row: ExactSceneText = snapshot.row(id, .text), row.selectable != 0 else {
      guard let old else { return }
      old.removeFromSuperview()
      view.needsDisplay = true
      return
    }
    let text = old ?? MacParagraph(frame: view.bounds)
    if old == nil {
      text.isEditable = false
      // AppKit can schedule spelling services even for read-only attributed text.
      text.enabledTextCheckingTypes = 0
      text.drawsBackground = false
      text.isHorizontallyResizable = false
      text.isVerticallyResizable = false
      text.autoresizingMask = [.width, .height]
      text.textContainerInset = .zero
      text.textContainer?.lineFragmentPadding = 0
      text.textContainer?.widthTracksTextView = true
      text.textContainer?.heightTracksTextView = true
      view.addSubview(text)
      view.needsDisplay = true
    }
    text.acceptsPointer = !pointerNone
    if let label = view.label, let container = text.textContainer {
      let links = ParagraphLinks(snapshot, id, matching: label.text)
      if links != text.links || !text.string.utf8.elementsEqual(label.text.utf8) {
        text.links = links
        display(text, view.readerText(label))
      }
      let clamp = label.clamp
      let mode: NSLineBreakMode =
        label.ellipsis && clamp > 0
        ? .byTruncatingTail : (label.clips ? .byClipping : .byWordWrapping)
      if container.maximumNumberOfLines != clamp { container.maximumNumberOfLines = clamp }
      if container.lineBreakMode != mode { container.lineBreakMode = mode }
    }
    if text.isSelectable != enabled { text.isSelectable = enabled }
    text.setAccessibilityHidden(view.axHidden)
    text.setAccessibilityIdentifier(view.axIdentifier)
  }
}
