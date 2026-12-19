import AppKit

@MainActor final class MacParagraph: NSTextView {
  // Switching off editing after creation can start text input services on the main thread.
  override var isEditable: Bool {
    get { false }
    set {}
  }
  override var inputContext: NSTextInputContext? { nil }

  private var acceptsPointer = true
  let selectionWatch = MacDocumentSelection()

  override func hitTest(_ point: NSPoint) -> NSView? {
    acceptsPointer ? super.hitTest(point) : nil
  }

  static func display(_ reader: NSTextView, _ text: NSAttributedString) {
    guard let storage = reader.textStorage else { return }
    let sameText = reader.string.utf8.elementsEqual(text.string.utf8)
    if sameText && storage.isEqual(to: text) { return }
    // Editing the empty buffer makes AppKit discover keyboard input sources.
    if storage.length == 0, let content = reader.textContentStorage {
      content.textStorage = NSTextStorage(attributedString: text)
      return
    }
    let range = sameText ? reader.selectedRange() : NSRange(location: 0, length: 0)
    storage.setAttributedString(text)
    reader.setSelectedRange(range)
  }
  static func reader(_ view: SceneTextView) -> MacParagraph? {
    view.subviews.first as? MacParagraph
  }

  static func configure(
    _ host: SessionView, _ view: SceneTextView, _ snapshot: Snapshot, _ id: UInt32, _ enabled: Bool,
    _ pointerNone: Bool
  ) {
    let old = reader(view)
    guard let row: ExactSceneText = snapshot.row(id, .text), row.selectable != 0 else {
      if let old {
        old.removeFromSuperview()
        view.needsDisplay = true
      }
      return
    }
    let text = old ?? MacParagraph(frame: view.bounds)
    if old == nil {
      text.enabledTextCheckingTypes = 0
      text.drawsBackground = false
      text.isVerticallyResizable = false
      text.autoresizingMask = [.width, .height]
      text.textContainer?.lineFragmentPadding = 0
      text.textContainer?.heightTracksTextView = true
      view.addSubview(text)
      view.needsDisplay = true
    }
    // Copy and accessibility can read the new model before the next draw.
    if let label = view.label, !text.string.utf8.elementsEqual(label.text.utf8) {
      display(text, view.readerText(label))
    }
    text.acceptsPointer = !pointerNone
    if let label = view.label, let container = text.textContainer {
      let mode: NSLineBreakMode =
        label.ellipsis && label.clamp > 0
        ? .byTruncatingTail : (label.clips ? .byClipping : .byWordWrapping)
      if container.maximumNumberOfLines != label.clamp {
        container.maximumNumberOfLines = label.clamp
      }
      if container.lineBreakMode != mode { container.lineBreakMode = mode }
    }
    if text.isSelectable != enabled { text.isSelectable = enabled }
    text.setAccessibilityHidden(view.axHidden)
    text.setAccessibilityIdentifier(view.axIdentifier)
    text.selectionWatch.bind(host, id, view, text)
  }
}
