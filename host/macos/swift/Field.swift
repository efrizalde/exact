import AppKit

@MainActor func addMacPlainPaste(to menu: NSMenu) {
  let paste = menu.addItem(
    withTitle: "Paste and Match Style", action: #selector(NSTextView.pasteAsPlainText(_:)),
    keyEquivalent: "V")
  paste.keyEquivalentModifierMask = [.command, .option]
}

// A refresh owns only the settings the app changed. A newly attached shared
// editor takes all five from its field, independent of its previous owner.
struct MacWritingSettings: Equatable {
  let quotes: Bool
  let dashes: Bool
  let replacements: Bool
  let correction: Bool
  let spelling: Bool

  init(_ hints: MacFieldHints?) {
    let enabled = (hints?.correctionOff ?? 0) == 0
    let disabled = hints?.substitutionsOff ?? 0
    quotes = enabled && disabled & 1 == 0
    dashes = enabled && disabled & 2 == 0
    replacements = enabled && disabled & 4 == 0
    spelling = (hints?.spellingOff ?? 0) == 0
    correction = enabled && spelling
  }

  @MainActor func apply(to editor: @autoclosure () -> NSTextView?, replacing old: Self? = nil) {
    guard self != old, let view = editor() else { return }
    if old?.quotes != quotes && view.isAutomaticQuoteSubstitutionEnabled != quotes {
      view.isAutomaticQuoteSubstitutionEnabled = quotes
    }
    if old?.dashes != dashes && view.isAutomaticDashSubstitutionEnabled != dashes {
      view.isAutomaticDashSubstitutionEnabled = dashes
    }
    if old?.replacements != replacements && view.isAutomaticTextReplacementEnabled != replacements {
      view.isAutomaticTextReplacementEnabled = replacements
    }
    if old?.correction != correction && view.isAutomaticSpellingCorrectionEnabled != correction {
      view.isAutomaticSpellingCorrectionEnabled = correction
    }
    if old?.spelling != spelling && view.isContinuousSpellCheckingEnabled != spelling {
      view.isContinuousSpellCheckingEnabled = spelling
    }
  }
}

@MainActor func applyMacFieldBox(
  _ view: MacBorderSurface, _ node: ExactSceneNode, _ snapshot: Snapshot, _ dark: Bool,
  growing: Bool = false
) {
  let bare = growing || node.flags & SceneFlag.fieldBare != 0
  let edges = macFieldInsets(snapshot, node.node)
  let restoreNative: Bool
  if let field = view as? NSTextField {
    restoreNative = !bare && !field.isBezeled
    if field.isBezeled == bare {
      field.isBezeled = !bare
      if bare { field.isBordered = false }
      field.drawsBackground = !bare
    }
    if let cell = field.cell as? MacInsetCell, !NSEdgeInsetsEqual(cell.edges, edges) {
      cell.edges = edges
      field.needsDisplay = true
      field.needsLayout = true
    }
  } else if let scroll = view as? SceneTextAreaScroll {
    restoreNative = !bare && scroll.borderType == .noBorder
    let border: NSBorderType = bare ? .noBorder : .bezelBorder
    if scroll.borderType != border {
      scroll.borderType = border
      scroll.drawsBackground = !bare
    }
    scroll.textArea.applyContentBox(edges, bare: bare)
  } else {
    return
  }
  guard bare || restoreNative else { return }
  if bare { view.wantsLayer = true }
  let paint: ExactScenePaint? = bare ? snapshot.row(node.node, .paint) : nil
  view.applySurfacePaint(paint, dark: dark)
}

extension NSTextField {
  func installLineCell(_ cell: NSTextFieldCell) {
    self.cell = cell
    isEditable = true
    isSelectable = true
    isBezeled = true
    bezelStyle = .roundedBezel
    drawsBackground = true
    usesSingleLineMode = true
  }

  func applyPlaceholder(_ text: String, colour: NSColor?, dark: Bool = false) {
    if !text.isEmpty {
      let resolved: NSColor
      if let colour {
        resolved = colour
      } else if !isBezeled && !isBordered {
        // AppKit draws plain placeholders at nearly full contrast in a bare field.
        resolved =
          dark
          ? NSColor(srgbRed: 0.62, green: 0.65, blue: 0.71, alpha: 0.78)
          : NSColor(srgbRed: 0.45, green: 0.47, blue: 0.52, alpha: 0.78)
      } else {
        if placeholderAttributedString != nil { placeholderAttributedString = nil }
        if placeholderString != text { placeholderString = text }
        return
      }
      var attrs: [NSAttributedString.Key: Any] = [
        .foregroundColor: resolved,
        .font: font ?? NSFont.systemFont(ofSize: NSFont.systemFontSize),
      ]
      let align = currentEditor()?.alignment ?? alignment
      if align != .natural {
        let paragraph = NSMutableParagraphStyle()
        paragraph.alignment = align
        paragraph.lineBreakMode = lineBreakMode
        attrs[.paragraphStyle] = paragraph
      }
      let next = NSAttributedString(string: text, attributes: attrs)
      if placeholderAttributedString != next { placeholderAttributedString = next }
    } else {
      if placeholderAttributedString != nil { placeholderAttributedString = nil }
      if placeholderString != "" { placeholderString = "" }
    }
  }

  func applyMacAlignment(_ align: NSTextAlignment) {
    // Setting alignment on a field or its cell ends the edit and can drop a draft.
    if let editor = currentEditor() {
      if editor.alignment != align { editor.alignment = align }
      (cell as? MacInsetCell)?.pendingAlignment = align
    } else if alignment != align {
      alignment = align
    }
  }

  func alignMacEditor() {
    // AppKit retains the clip installed at selection time across padding
    // changes. Resize it in place so marked text and selection stay intact.
    guard !isBezeled, let cell = cell as? MacInsetCell,
      let clip = currentEditor()?.superview as? NSClipView, clip.superview === self
    else { return }
    let rect = cell.contentRect(bounds)
    if clip.frame != rect { clip.frame = rect }
  }
}

@MainActor protocol MacInsetCell: NSTextFieldCell {
  var edges: NSEdgeInsets { get set }
  var pendingAlignment: NSTextAlignment? { get set }
}

extension MacInsetCell {
  func setAccessibleText(_ value: Any?, using write: (Any?) -> Void) {
    guard isEnabled, isEditable, let text = value as? String,
      let field = controlView as? NSTextField & MacTextDraft,
      !sameMacFieldValue(text, field.draftText)
    else { return }
    // AppKit notifies the delegate only when the shared field editor owns the edit.
    let editing = field.currentEditor() != nil
    write(text)
    if !editing, let host = field.host {
      _ = field.commitDraft(to: host, id: field.nodeId)
    }
  }

  // The next edit can start in the same turn. Apply the last request as soon
  // as AppKit detaches the editor, before another field can reuse it.
  func finishAlignment() {
    guard let pendingAlignment else { return }
    self.pendingAlignment = nil
    if alignment != pendingAlignment { alignment = pendingAlignment }
  }

  func contentRect(_ rect: NSRect) -> NSRect {
    let box = NSRect(
      x: rect.minX + edges.left, y: rect.minY + edges.top,
      width: max(0, rect.width - edges.left - edges.right),
      height: max(0, rect.height - edges.top - edges.bottom))
    if isBezeled || isBordered { return box }
    let scale = controlView.map { macRasterScale($0, $0.window?.backingScaleFactor ?? 2.0) } ?? 2.0
    let height = cellSize(forBounds: NSRect(x: 0, y: 0, width: max(1, box.width), height: 1000))
      .height
    let y = ((box.midY - height / 2) * scale).rounded() / scale
    return NSRect(
      x: box.minX, y: max(box.minY, y), width: box.width, height: min(height, box.height))
  }
}

/// Snap the baseline to backing pixels to keep the text in place on focus.
final class SceneTextFieldCell: NSTextFieldCell, MacInsetCell {
  var edges = NSEdgeInsets()
  var pendingAlignment: NSTextAlignment?

  override func isAccessibilitySelectorAllowed(_ selector: Selector) -> Bool {
    if selector == #selector(setAccessibilityValue(_:)) { return isEnabled && isEditable }
    return super.isAccessibilitySelectorAllowed(selector)
  }

  override func setAccessibilityValue(_ value: Any?) {
    setAccessibleText(value, using: super.setAccessibilityValue)
  }

  override func endEditing(_ textObj: NSText) {
    super.endEditing(textObj)
    finishAlignment()
  }

  // The first keystroke can precede controlTextDidBeginEditing.
  override func setUpFieldEditorAttributes(_ textObj: NSText) -> NSText {
    let editor = super.setUpFieldEditorAttributes(textObj)
    if let field = controlView as? SceneTextField, let view = editor as? NSTextView {
      MacWritingSettings(field.fieldHints).apply(to: view)
    }
    return editor
  }

  override func drawingRect(forBounds rect: NSRect) -> NSRect {
    let box = contentRect(rect)
    return isBezeled || isBordered ? super.drawingRect(forBounds: box) : box
  }

  override func edit(
    withFrame rect: NSRect, in controlView: NSView, editor textObj: NSText, delegate: Any?,
    event: NSEvent?
  ) {
    let target = contentRect(rect)
    super.edit(
      withFrame: target, in: controlView, editor: textObj, delegate: delegate, event: event)
  }

  override func select(
    withFrame rect: NSRect, in controlView: NSView, editor textObj: NSText, delegate: Any?,
    start selStart: Int, length selLength: Int
  ) {
    let target = contentRect(rect)
    super.select(
      withFrame: target, in: controlView, editor: textObj, delegate: delegate,
      start: selStart, length: selLength)
  }
}

final class SceneTextField: NSTextField, NSTextFieldDelegate, MacBorderSurface, MacSingleLine {
  var edgeLayers: MacBorderLayers?

  override func layout() {
    super.layout()
    edgeLayers?.layout(self)
    alignMacEditor()
  }

  let nodeId: UInt32
  let selectionWatch = MacFieldSelection()
  weak var host: SessionView?
  var writingValue = false
  var leavingFocus = false
  var pendingValue: String?
  var lastAuthoredValue: String = "" {
    didSet {
      interruptedSelection = nil
      selectionWatch.reset()
    }
  }
  private var interruptedSelection: NSRange?

  // Disabling a field can detach AppKit's shared editor without writing
  // its text back to the cell. A panel can do this between two keystrokes.
  override var isEnabled: Bool {
    willSet {
      guard !newValue, isEnabled, let editor = activeEditor, !editor.hasMarkedText() else { return }
      let range = editor.selectedRange()
      validateEditing()
      interruptedSelection = range
    }
  }

  var changeOnly = false
  var fieldHints: MacFieldHints? {
    didSet {
      MacWritingSettings(fieldHints).apply(
        to: activeEditor, replacing: MacWritingSettings(oldValue))
    }
  }

  init(nodeId: UInt32, frame: NSRect = .zero) {
    self.nodeId = nodeId
    super.init(frame: frame)
    installLineCell(SceneTextFieldCell(textCell: ""))
    lineBreakMode = .byTruncatingTail
    focusRingType = .default
    delegate = self
  }

  required init?(coder: NSCoder) {
    preconditionFailure("create SceneTextField programmatically")
  }

  override func becomeFirstResponder() -> Bool {
    let accepted = super.becomeFirstResponder()
    if accepted {
      if let range = interruptedSelection, let editor = activeEditor,
        window?.keyViewSelectionDirection == .directSelection,
        NSMaxRange(range) <= editor.string.utf16.count
      {
        editor.setSelectedRange(range)
      }
      interruptedSelection = nil
      selectionWatch.focus(host, nodeId, self, activeEditor)
      host?.deliverFieldFocus(nodeId: nodeId, focused: true)
    }
    return accepted
  }

  func controlTextDidBeginEditing(_ obj: Notification) {
    host?.deliverFieldFocus(nodeId: nodeId, focused: true)
  }

  func controlTextDidChange(_ obj: Notification) { lineChanged() }
  func controlTextDidEndEditing(_ obj: Notification) { lineEnded() }

  func control(_ control: NSControl, textView: NSTextView, doCommandBy sel: Selector) -> Bool {
    handleLineCommand(sel, in: textView)
  }
}

@MainActor protocol MacSingleLine: MacTextDraft where Self: NSTextField {
  var leavingFocus: Bool { get set }
  var pendingValue: String? { get set }
}

extension MacSingleLine {
  var draftText: String { activeEditor?.string ?? stringValue }

  var activeEditor: NSTextView? {
    leavingFocus ? nil : (currentEditor() as? NSTextView)
  }

  var isComposing: Bool {
    activeEditor?.hasMarkedText() == true
  }

  func applyControlledValue(_ value: String) {
    if isComposing {
      pendingValue = sameMacFieldValue(value, lastAuthoredValue) ? nil : value
      return
    }
    pendingValue = nil
    guard !sameMacFieldValue(value, lastAuthoredValue) else { return }
    lastAuthoredValue = value
    if let editor = activeEditor {
      if sameMacFieldValue(editor.string, value) { return }
      let prevSel = editor.selectedRange()
      writingValue = true
      editor.string = value
      let clampedLoc = min(prevSel.location, (value as NSString).length)
      let clampedLen = min(prevSel.length, (value as NSString).length - clampedLoc)
      editor.setSelectedRange(NSRange(location: clampedLoc, length: max(0, clampedLen)))
      writingValue = false
    } else if !sameMacFieldValue(stringValue, value) {
      writingValue = true
      stringValue = value
      writingValue = false
    }
  }

  func lineChanged() {
    guard !writingValue, !isComposing else { return }
    // A committed edit supersedes any app value deferred during composition.
    pendingValue = nil
    publishLineChange()
  }

  func lineEnded() {
    if let editor = currentEditor() as? NSTextView, editor.hasMarkedText() {
      writingValue = true
      editor.finishMacComposition()
      writingValue = false
    }
    leavingFocus = true
    let finalText = stringValue
    leavingFocus = false
    if let pending = pendingValue {
      pendingValue = nil
      applyControlledValue(pending)
    } else if !sameMacFieldValue(finalText, lastAuthoredValue) {
      lastAuthoredValue = finalText
      host?.deliverFieldText(nodeId: nodeId, value: finalText)
    }
    host?.noteFieldBlur(nodeId)
  }
}

@MainActor final class MacFieldViews {
  var scroll: SceneTextAreaScroll?
  var recipients: AnyObject?
}

extension SessionView {
  var fieldViews: MacFieldViews {
    if let views = fieldStorage as? MacFieldViews { return views }
    let views = MacFieldViews()
    fieldStorage = views
    return views
  }
}

/// Multiline `textarea` backed by `NSScrollView` + `NSTextView` on TextKit 2 (never overrides
/// `draw(_:)`) with its own per-editor `UndoManager` and explicit `undo:`/`redo:` (`Exact2 Trap 14`).
class SceneTextAreaView: NSTextView {
  func sourceForSelection(_ selection: inout NSRange) -> String { string }
  func editorRange(forSourceRange range: NSRange) -> NSRange? { range }

  func sourceForInsertion(at index: Int) -> (String, Int) {
    var caret = NSRange(location: index, length: 0)
    let source = sourceForSelection(&caret)
    return (source, caret.location)
  }

  var editSource: String {
    get { string }
    set { string = newValue }
  }

  let nodeId: UInt32
  let selectionWatch = MacFieldSelection()
  weak var host: SessionView?
  let editorUndo = UndoManager()
  var formatting: (any SceneAreaFormatting)?
  var writingValue = false
  var pendingValue: String?
  var lastAuthoredValue: String = ""
  var changeOnly = false
  var placeholderField: NSTextField?
  private var contentEdges: NSEdgeInsets?

  override var textContainerOrigin: NSPoint {
    guard let edges = contentEdges else { return super.textContainerOrigin }
    return NSPoint(x: edges.left, y: edges.top)
  }

  func applyContentBox(_ edges: NSEdgeInsets, bare: Bool) {
    let custom = bare || !NSEdgeInsetsEqual(edges, NSEdgeInsets())
    if let previous = contentEdges {
      if custom && NSEdgeInsetsEqual(previous, edges) { return }
    } else if !custom {
      return
    }
    contentEdges = custom ? edges : nil
    // TextKit tracks the available size with two equal insets. Use the
    // real left and top in textContainerOrigin for asymmetric padding.
    textContainer?.lineFragmentPadding = custom ? 0 : 5
    textContainerInset =
      custom
      ? NSSize(width: (edges.left + edges.right) / 2, height: (edges.top + edges.bottom) / 2)
      : NSSize(width: 6, height: 6)
    invalidateTextContainerOrigin()
    needsDisplay = true
    syncPlaceholderVisibility()
  }

  /// Construct on macOS 14+ TextKit 2 (`NSTextLayoutManager` + `NSTextContentStorage`, NEVER
  /// touching `.layoutManager` or overriding `draw(_:)`; `Exact2 Trap 12`).
  init(nodeId: UInt32, frame: NSRect) {
    self.nodeId = nodeId
    let textLayoutManager = NSTextLayoutManager()
    let textContentStorage = NSTextContentStorage()
    textContentStorage.addTextLayoutManager(textLayoutManager)
    let container = NSTextContainer(size: NSSize(width: max(1, frame.width), height: 10_000_000))
    container.widthTracksTextView = true
    textLayoutManager.textContainer = container
    super.init(frame: frame, textContainer: container)
    isRichText = false
    allowsUndo = true
    isEditable = true
    isSelectable = true
    drawsBackground = false
    textContainerInset = NSSize(width: 6, height: 6)
    isVerticallyResizable = true
    isHorizontallyResizable = false
    autoresizingMask = [.width]
  }

  private func makePlaceholder() -> NSTextField {
    let placeholderField = NSTextField(labelWithString: "")
    placeholderField.setAccessibilityElement(false)
    placeholderField.isEditable = false
    placeholderField.isSelectable = false
    placeholderField.isBordered = false
    placeholderField.drawsBackground = false
    placeholderField.textColor = .placeholderTextColor
    placeholderField.lineBreakMode = .byWordWrapping
    placeholderField.maximumNumberOfLines = 0
    placeholderField.isHidden = true
    return placeholderField
  }

  func applyPlaceholder(_ text: String, colour: NSColor?) {
    guard !text.isEmpty else {
      if let placeholderField, placeholderField.superview != nil {
        placeholderField.removeFromSuperview()
        placeholderField.stringValue = ""
      }
      return
    }
    let placeholderField = self.placeholderField ?? makePlaceholder()
    self.placeholderField = placeholderField
    if placeholderField.superview == nil { addSubview(placeholderField) }
    if placeholderField.stringValue != text { placeholderField.stringValue = text }
    let dark =
      superview != nil ? macViewIsDark(self) : (host?.isDarkAppearance ?? macViewIsDark(self))
    let resolved =
      colour
      ?? (dark
        ? NSColor(srgbRed: 0.62, green: 0.65, blue: 0.71, alpha: 0.85)
        : NSColor(srgbRed: 0.45, green: 0.47, blue: 0.52, alpha: 0.85))
    placeholderField.textColor = resolved
    if placeholderField.alignment != alignment { placeholderField.alignment = alignment }
    placeholderField.font = font ?? NSFont.systemFont(ofSize: NSFont.systemFontSize)
    syncPlaceholderVisibility()
  }

  func syncPlaceholderVisibility() {
    guard let placeholderField, placeholderField.superview != nil else { return }
    let show = string.isEmpty
    if placeholderField.isHidden != !show { placeholderField.isHidden = !show }
    if show {
      let padX = textContainerOrigin.x + (textContainer?.lineFragmentPadding ?? 5)
      let padY = textContainerOrigin.y
      // Use enclosing clip view width when `NSTextView` itself hasn't grown yet so placeholder
      // text never collapses to 20pt wide during first-frame or empty-state transitions (`Wave 2 B4`).
      let hostW = enclosingScrollView?.contentView.bounds.width ?? bounds.width
      let hostH = enclosingScrollView?.contentView.bounds.height ?? bounds.height
      let availW = max(0, max(bounds.width, hostW) - padX - (contentEdges?.right ?? padX))
      let availH = max(0, max(bounds.height, hostH) - padY - (contentEdges?.bottom ?? padY))
      placeholderField.frame = NSRect(x: padX, y: padY, width: availW, height: availH)
    }
  }

  override func layout() {
    super.layout()
    syncPlaceholderVisibility()
  }

  required init?(coder: NSCoder) {
    preconditionFailure("create SceneTextAreaView programmatically")
  }

  override var undoManager: UndoManager? { editorUndo }

  private var acceptsHistory: Bool { isEditable && !hasMarkedText() && !writingValue }

  // Use the same responder action as Paste and Match Style. A window can
  // ask every child about an equivalent, including editors in other panes.
  private func ownsShortcut(_ event: NSEvent) -> Bool {
    guard let window, window.firstResponder === self,
      NSApp.keyWindow == nil || NSApp.keyWindow === window,
      event.window == nil || event.window === window
    else { return false }
    return acceptsHistory
  }

  private func plainPaste(_ event: NSEvent, _ modifiers: NSEvent.ModifierFlags) -> Bool {
    guard modifiers == [.command, .shift],
      event.charactersIgnoringModifiers?.lowercased() == "v", ownsShortcut(event)
    else { return false }
    pasteAsPlainText(nil)
    return true
  }

  override func performKeyEquivalent(with event: NSEvent) -> Bool {
    let modifiers = event.modifierFlags.intersection([.command, .shift, .option, .control])
    guard modifiers == .command || modifiers == [.command, .shift] else {
      return super.performKeyEquivalent(with: event)
    }
    if plainPaste(event, modifiers) { return true }
    let history = event.charactersIgnoringModifiers?.lowercased() == "z"
    if !history && formatting == nil { return super.performKeyEquivalent(with: event) }
    guard ownsShortcut(event) else { return false }
    if !history {
      if formatting?.handle(event) == true { return true }
      return super.performKeyEquivalent(with: event)
    }
    if modifiers.contains(.shift) {
      guard editorUndo.canRedo else { return false }
      redo(nil)
    } else {
      guard editorUndo.canUndo else { return false }
      undo(nil)
    }
    return true
  }

  override func keyDown(with event: NSEvent) {
    let modifiers = event.modifierFlags.intersection([.command, .shift, .option, .control])
    if plainPaste(event, modifiers) { return }
    if event.keyCode == 48 && (modifiers == .control || modifiers == [.control, .shift]) {
      if modifiers.contains(.shift) {
        window?.selectKeyView(preceding: self)
      } else {
        window?.selectKeyView(following: self)
      }
      return
    }
    super.keyDown(with: event)
  }

  private func applyHistory(_ apply: () -> Void) {
    // TextKit can mutate the storage without calling didChangeText. Publish once either way.
    writingValue = true
    apply()
    writingValue = false
    syncPlaceholderVisibility()
    publishEdit()
  }

  @objc func undo(_ sender: Any?) {
    if acceptsHistory && editorUndo.canUndo { applyHistory(editorUndo.undo) }
  }

  @objc func redo(_ sender: Any?) {
    if acceptsHistory && editorUndo.canRedo { applyHistory(editorUndo.redo) }
  }

  override func validateUserInterfaceItem(_ item: any NSValidatedUserInterfaceItem) -> Bool {
    if item.action == #selector(undo(_:)) { return acceptsHistory && editorUndo.canUndo }
    if item.action == #selector(redo(_:)) { return acceptsHistory && editorUndo.canRedo }
    return super.validateUserInterfaceItem(item)
  }

  func applyControlledValue(_ value: String) {
    if hasMarkedText() {
      pendingValue = sameMacFieldValue(value, lastAuthoredValue) ? nil : value
      return
    }
    pendingValue = nil
    guard !sameMacFieldValue(value, lastAuthoredValue) else { return }
    lastAuthoredValue = value
    if sameMacFieldValue(editSource, value) {
      syncPlaceholderVisibility()
      return
    }
    let prev = selectedRange()
    // A reused editor can now represent a different note. A normal edit echo returned above.
    breakUndoCoalescing()
    editorUndo.removeAllActions()
    writingValue = true
    editSource = value
    let len = string.utf16.count
    let loc = min(prev.location, len)
    setSelectedRange(NSRange(location: loc, length: min(prev.length, len - loc)))
    writingValue = false
    syncPlaceholderVisibility()
    formatting?.refresh()
  }

  override func didChangeText() {
    super.didChangeText()
    syncPlaceholderVisibility()
    guard !writingValue, !hasMarkedText() else { return }
    publishEdit()
  }

  private func publishEdit() {
    formatting?.refresh()
    pendingValue = nil
    if !changeOnly {
      lastAuthoredValue = editSource
      host?.deliverFieldText(nodeId: nodeId, value: lastAuthoredValue)
    }
  }

  override func becomeFirstResponder() -> Bool {
    let ok = super.becomeFirstResponder()
    if ok {
      formatting?.refresh()
      selectionWatch.focus(host, nodeId, enclosingScrollView ?? self, self)
      host?.deliverFieldFocus(nodeId: nodeId, focused: true)
    }
    return ok
  }

  override func resignFirstResponder() -> Bool {
    // Unmarking can call didChangeText inside the responder transition. Deliver
    // the final value once, after AppKit accepts the blur.
    let composing = hasMarkedText()
    if composing {
      writingValue = true
      finishMacComposition()
      writingValue = false
    }
    let ok = super.resignFirstResponder()
    if ok {
      formatting?.refresh()
      if let pending = pendingValue {
        pendingValue = nil
        applyControlledValue(pending)
      } else if (changeOnly || composing) && !sameMacFieldValue(editSource, lastAuthoredValue) {
        lastAuthoredValue = editSource
        host?.deliverFieldText(nodeId: nodeId, value: lastAuthoredValue)
      }
      host?.noteFieldBlur(nodeId)
    }
    return ok
  }
}

@MainActor protocol SceneAreaFormatting: NSTextViewDelegate {
  func refresh()
  func handle(_ event: NSEvent) -> Bool
}

extension NSTextView {
  func finishMacComposition() {
    // Release the input method's candidate before confirming the editor's
    // marked range. The input context can finish the edit itself.
    inputContext?.discardMarkedText()
    if hasMarkedText() { unmarkText() }
  }
}

// The engine stores the exact UTF-8 spelling. Swift String equality also
// accepts canonically equivalent text with different bytes and edit offsets.
func sameMacFieldValue(_ lhs: String, _ rhs: String) -> Bool {
  lhs.utf8.elementsEqual(rhs.utf8)
}

final class SceneTextAreaScroll: NSScrollView, MacBorderSurface {
  var edgeLayers: MacBorderLayers?
  // Mounted scroll views always have a document. AppKit can still ask
  // about layout and accessibility while the empty shell is parked.
  var textArea: SceneTextAreaView { documentView as! SceneTextAreaView }
  private var sparePlaceholder: NSTextField?

  override func isAccessibilityElement() -> Bool {
    documentView?.isAccessibilityElement() == true && super.isAccessibilityElement()
  }

  override func accessibilityChildren() -> [Any]? {
    documentView?.isAccessibilityElement() == true ? super.accessibilityChildren() : []
  }

  var writingSettings: MacWritingSettings? {
    didSet { writingSettings?.apply(to: textArea, replacing: oldValue) }
  }

  static func mount(_ id: UInt32, in host: SessionView) -> (NSView, Bool) {
    let views = host.fieldViews
    let parked = views.scroll
    views.scroll = nil
    parked?.prepareForReuse()
    let scroll = parked ?? SceneTextAreaScroll(frame: .zero)
    let editor = MacAreaView(nodeId: id, frame: .zero)
    editor.host = host
    editor.placeholderField = scroll.sparePlaceholder
    scroll.sparePlaceholder = nil
    scroll.documentView = editor
    scroll.contentView.scroll(to: .zero)
    scroll.needsLayout = true
    return (scroll, parked != nil)
  }

  override init(frame: NSRect) {
    super.init(frame: frame)
    wantsLayer = true
    drawsBackground = true
    backgroundColor = .textBackgroundColor
    borderType = .bezelBorder
    hasVerticalScroller = true
    autohidesScrollers = true
  }

  required init?(coder: NSCoder) {
    preconditionFailure("create SceneTextAreaScroll programmatically")
  }

  // A pending spelling check can outlive the editor. A temporary
  // detachment during reparenting keeps the same mounted field.
  override func viewDidMoveToSuperview() {
    super.viewDidMoveToSuperview()
    guard superview == nil, let editor = documentView as? SceneTextAreaView,
      let host = editor.host, host.views[editor.nodeId] !== self
    else { return }
    if editor.isContinuousSpellCheckingEnabled { editor.isContinuousSpellCheckingEnabled = false }
    editor.host = nil
    sparePlaceholder = editor.placeholderField
    editor.placeholderField = nil
    sparePlaceholder?.removeFromSuperview()
    sparePlaceholder?.stringValue = ""
    documentView = nil
    writingSettings = nil
    nextKeyView = nil
    appearance = nil
    setAccessibilityIdentifier("")
    if host.session != nil { host.fieldViews.scroll = self }
  }

  override func layout() {
    super.layout()
    edgeLayers?.layout(self)
    guard let textArea = documentView as? SceneTextAreaView else { return }
    let clipSize = contentView.bounds.size
    if clipSize.width > 0 && clipSize.height > 0 {
      textArea.minSize = NSSize(width: 0, height: clipSize.height)
    }
    if clipSize.width > 0
      && (textArea.frame.width != clipSize.width || textArea.frame.height < clipSize.height)
    {
      textArea.setFrameSize(
        NSSize(width: clipSize.width, height: max(clipSize.height, textArea.frame.height)))
    }
    textArea.syncPlaceholderVisibility()
  }
}

// Keep AppKit's secure editor and its masking when a password field owns its box.
private final class SceneSecureTextFieldCell: NSSecureTextFieldCell, MacInsetCell {
  var edges = NSEdgeInsets()
  var pendingAlignment: NSTextAlignment?

  override func isAccessibilitySelectorAllowed(_ selector: Selector) -> Bool {
    if selector == #selector(setAccessibilityValue(_:)) { return isEnabled && isEditable }
    return super.isAccessibilitySelectorAllowed(selector)
  }

  override func setAccessibilityValue(_ value: Any?) {
    setAccessibleText(value, using: super.setAccessibilityValue)
  }

  override func endEditing(_ textObj: NSText) {
    super.endEditing(textObj)
    finishAlignment()
  }

  override func drawingRect(forBounds rect: NSRect) -> NSRect {
    let box = contentRect(rect)
    return isBezeled || isBordered ? super.drawingRect(forBounds: box) : box
  }

  override func edit(
    withFrame rect: NSRect, in controlView: NSView, editor textObj: NSText, delegate: Any?,
    event: NSEvent?
  ) {
    let target = contentRect(rect)
    super.edit(
      withFrame: target, in: controlView, editor: textObj, delegate: delegate, event: event)
  }

  override func select(
    withFrame rect: NSRect, in controlView: NSView, editor textObj: NSText, delegate: Any?,
    start selStart: Int, length selLength: Int
  ) {
    let target = contentRect(rect)
    super.select(
      withFrame: target, in: controlView, editor: textObj, delegate: delegate,
      start: selStart, length: selLength)
  }
}

final class SceneSecureTextField: NSSecureTextField, NSTextFieldDelegate, MacBorderSurface {
  var edgeLayers: MacBorderLayers?

  override func layout() {
    super.layout()
    edgeLayers?.layout(self)
    alignMacEditor()
  }

  let nodeId: UInt32
  let selectionWatch = MacFieldSelection()
  weak var host: SessionView?
  var writingValue = false
  var lastAuthoredValue: String = ""
  var changeOnly = false

  init(nodeId: UInt32, frame: NSRect = .zero) {
    self.nodeId = nodeId
    super.init(frame: frame)
    installLineCell(SceneSecureTextFieldCell(textCell: ""))
    delegate = self
  }

  required init?(coder: NSCoder) {
    preconditionFailure("create SceneSecureTextField programmatically")
  }

  func applyControlledValue(_ value: String) {
    guard !sameMacFieldValue(value, lastAuthoredValue) else { return }
    lastAuthoredValue = value
    if !sameMacFieldValue(stringValue, value) {
      selectionWatch.reset()
      writingValue = true
      stringValue = value
      writingValue = false
    }
  }

  override func becomeFirstResponder() -> Bool {
    let accepted = super.becomeFirstResponder()
    if accepted {
      selectionWatch.focus(host, nodeId, self, currentEditor() as? NSTextView)
      host?.deliverFieldFocus(nodeId: nodeId, focused: true)
    }
    return accepted
  }

  func controlTextDidBeginEditing(_ obj: Notification) {
    host?.deliverFieldFocus(nodeId: nodeId, focused: true)
  }

  func controlTextDidChange(_ obj: Notification) {
    if !writingValue { publishLineChange() }
  }

  func controlTextDidEndEditing(_ obj: Notification) {
    let finalText = stringValue
    if changeOnly && !sameMacFieldValue(finalText, lastAuthoredValue) {
      lastAuthoredValue = finalText
      host?.deliverFieldText(nodeId: nodeId, value: finalText)
    }
    host?.noteFieldBlur(nodeId)
  }

  func control(_ control: NSControl, textView: NSTextView, doCommandBy sel: Selector) -> Bool {
    handleLineCommand(sel, in: textView)
  }
}

@MainActor protocol MacDraftEditor: AnyObject {
  var changeOnly: Bool { get }
  func commitDraft(to host: SessionView, id: UInt32) -> Bool
}

@MainActor protocol MacTextDraft: MacDraftEditor {
  var writingValue: Bool { get set }
  var selectionWatch: MacFieldSelection { get }
  var lastAuthoredValue: String { get set }
  var draftText: String { get }
  var nodeId: UInt32 { get }
  var host: SessionView? { get }
}

extension MacTextDraft {
  func commitDraft(to host: SessionView, id: UInt32) -> Bool {
    let value = draftText
    let previous = lastAuthoredValue
    guard !sameMacFieldValue(value, previous) else { return true }
    lastAuthoredValue = value
    if host.deliverFieldText(nodeId: id, value: value) { return true }
    lastAuthoredValue = previous
    return false
  }

  func handleLineCommand(_ sel: Selector, in editor: NSTextView) -> Bool {
    host?.prepareFieldTraversal(sel, editor: editor)
    if sel != #selector(NSResponder.insertNewline(_:)) || editor.hasMarkedText() { return false }
    host?.deliverFieldSubmit(nodeId: nodeId)
    return true
  }

  func publishLineChange() {
    // A style refresh needs the last committed value to recognize an unchanged binding.
    guard !changeOnly else { return }
    let value = draftText
    lastAuthoredValue = value
    host?.deliverFieldText(nodeId: nodeId, value: value)
  }
}

extension SceneSecureTextField: MacTextDraft {
  var draftText: String { currentEditor()?.string ?? stringValue }
}

extension SceneTextAreaView: MacTextDraft {
  var draftText: String { editSource }
}

extension SessionView {
  // AppKit tests nextValidKeyView before it asks the window to move focus.
  func prepareFieldTraversal(_ command: Selector, editor: NSTextView) {
    guard
      command == #selector(NSResponder.insertTab(_:))
        || command == #selector(NSResponder.insertBacktab(_:)), !editor.hasMarkedText()
    else { return }
    rebuildKeyViewLoopIfNeeded()
  }

  func deliverFieldFocus(nodeId: UInt32, focused: Bool) {
    if focused {
      syncAppCaret(self, field: nodeId)
      flushPendingFocusOut()
    }
    deliverMacNodeFocus(nodeId, focused: focused)
  }

  @discardableResult
  func deliverFieldText(nodeId: UInt32, value: String) -> Bool {
    flushPendingFocusOut()
    guard let session, let snapshot, let node = snapshot.node(nodeId),
      acceptsMacEditor(node, snapshot)
    else { return false }
    let target = ExactSceneTarget(
      revision: snapshot.header.revision, node: nodeId, generation: node.generation)
    guard postAppText(session, target, value, snapshot) else { return false }
    take()
    return true
  }

  // AppKit can still own a draft when a command, submit or workspace close arrives.
  func commitActiveFieldDraft(for target: UInt32? = nil) -> Bool {
    guard !macWorkspaceComposing(self) else { return false }
    guard let id = activeFocusedMacNodeId(), target == nil || target == id,
      let view = appSearchField(self, id) ?? views[id],
      let editor = ((view as? SceneTextAreaScroll)?.textArea ?? view) as? MacDraftEditor,
      editor.changeOnly
    else { return true }
    return editor.commitDraft(to: self, id: id)
  }

  func deliverFieldSubmit(nodeId: UInt32) {
    flushPendingFocusOut()
    // Committing can replace the field. Only submit to the original generation.
    guard let generation = snapshot?.node(nodeId)?.generation,
      commitActiveFieldDraft(for: nodeId),
      let session, let snapshot, let node = snapshot.node(nodeId), node.generation == generation,
      acceptsMacEditor(node, snapshot)
    else { return }
    let target = ExactSceneTarget(
      revision: snapshot.header.revision, node: nodeId, generation: node.generation)
    if postAppFieldSubmit(session, target, snapshot) {
      activateNativeModules(self)
      take()
    }
  }

  func noteFieldBlur(_ nodeId: UInt32) {
    guard fieldFocus?.node == nodeId, fieldFocus?.ending == false else { return }
    fieldFocus?.ending = true
    // AppKit can end editing inside a responder change. A subsequent input
    // flushes this first. Without another input, blur still needs a turn.
    DispatchQueue.main.async { [weak self] in self?.flushPendingFocusOut() }
  }
}

@MainActor func prepareAppFieldPress(_ host: SessionView, _ valid: () -> Bool) -> Bool {
  guard macInputWindow(host)?.firstResponder is NSTextView else { return true }
  if finishAppFieldComposition(host), !valid() { return false }
  return host.commitActiveFieldDraft() && valid()
}

@MainActor func finishAppFieldComposition(_ host: SessionView) -> Bool {
  guard let editor = macInputWindow(host)?.firstResponder as? NSTextView,
    editor.hasMarkedText(), let id = host.activeFocusedMacNodeId(),
    let view = appSearchField(host, id) ?? host.views[id], macFieldNodeId(view) == id
  else { return false }
  editor.finishMacComposition()
  return true
}

/// AppKit installs one shared NSTextView while editing single-line fields. The first
/// responder covers both that editor and a multiline field without scanning any views.
func macWorkspaceComposing(_ host: SessionView) -> Bool {
  (macInputWindow(host)?.firstResponder as? NSTextView)?.hasMarkedText() == true
}
