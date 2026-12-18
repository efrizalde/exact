import ObjectiveC
import UIKit

// Keep UIKit's read-only interaction on the selectable box. The original labels
// keep painting, measuring and speaking their own content.
@MainActor
func applyTextSelection(_ host: SessionView, _ id: UInt32, _ owner: UIView, _ enabled: Bool) {
  let row: ExactSceneTextSelection? = host.snapshot?.row(id, .textselection)
  guard row?.enabled == 1 && enabled else {
    retireTextSelection(host, owner)
    return
  }
  owner.isUserInteractionEnabled = true
  if let previous = SelectionInput.on(owner), previous.ownerID != id {
    retireTextSelection(host, owner)
  }
  let input = SelectionInput.on(owner) ?? SelectionInput(host, id, owner)
  input.frame = owner.bounds
}

@MainActor
func retireTextSelection(_ host: SessionView, _ owner: UIView) {
  guard let input = SelectionInput.on(owner) else { return }
  input.clear()
  input.removeFromSuperview()
  input.bind(nil, to: owner)
}

@MainActor
func refreshTextSelection(_ host: SessionView) {
  SelectionInput.active(host)?.reconcile()
}

private final class SelectionToken {
  static let owner = SelectionToken()
  static let current = SelectionToken()
}

private final class SelectionPosition: UITextPosition {
  let index: Int
  init(_ index: Int) { self.index = index }
}

private final class SelectionSpan: UITextRange {
  let range: NSRange
  init(_ range: NSRange) { self.range = range }
  override var start: UITextPosition { SelectionPosition(range.location) }
  override var end: UITextPosition { SelectionPosition(NSMaxRange(range)) }
  override var isEmpty: Bool { range.length == 0 }
}

private final class SelectionFragment: UITextSelectionRect {
  private let box: CGRect
  private let first, last: Bool
  private let direction: NSWritingDirection
  init(_ box: CGRect, start: Bool, end: Bool, direction: NSWritingDirection) {
    self.box = box
    (first, last, self.direction) = (start, end, direction)
  }
  override var rect: CGRect { box }
  override var containsStart: Bool { first }
  override var containsEnd: Bool { last }
  override var writingDirection: NSWritingDirection { direction }
  override var isVertical: Bool { false }
}

// The document is allocated at gesture start. Only paragraphs queried for
// hit testing or selection need a layout manager, even in a long document.
@MainActor
private final class SelectionPart {
  weak var label: UILabel?
  let start: Int
  let source: NSAttributedString
  let width: CGFloat
  var origin: CGPoint
  var length: Int { source.length }
  var end: Int { start + length }
  private var geometry: SelectionLayout?

  init(_ label: UILabel, _ text: NSAttributedString, _ start: Int, in input: UIView) {
    self.label = label
    self.start = start
    source = text
    width = label.bounds.width
    origin = label.convert(CGPoint.zero, to: input)
  }

  func intersection(_ span: NSRange) -> NSRange {
    let cut = NSIntersectionRange(span, NSRange(location: start, length: length))
    return NSRange(location: cut.location - start, length: cut.length)
  }

  func layout(_ label: UILabel) -> SelectionLayout {
    if let geometry { return geometry }
    let current = SelectionLayout(label, source)
    geometry = current
    return current
  }
}

@MainActor
private final class SelectionInput: UIView, UITextInput, UITextInteractionDelegate {
  private weak var host: SessionView?
  let ownerID: UInt32
  private var parts: [SelectionPart] = []
  private var document: NSString = ""
  private var selection: NSRange?
  private lazy var touch = UITextInteraction(for: .nonEditable)
  private lazy var outside = UITapGestureRecognizer(target: self, action: #selector(tap(_:)))

  private static func key(_ token: SelectionToken) -> UnsafeRawPointer {
    UnsafeRawPointer(Unmanaged.passUnretained(token).toOpaque())
  }
  static func on(_ view: UIView) -> SelectionInput? {
    objc_getAssociatedObject(view, key(.owner)) as? SelectionInput
  }
  static func active(_ host: SessionView) -> SelectionInput? {
    objc_getAssociatedObject(host, key(.current)) as? SelectionInput
  }
  func bind(_ surface: SelectionInput?, to view: UIView) {
    objc_setAssociatedObject(view, Self.key(.owner), surface, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
  }
  private func activate(_ host: SessionView) {
    if let previous = Self.active(host), previous !== self { previous.clear() }
    objc_setAssociatedObject(host, Self.key(.current), self, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
    if outside.view == nil {
      outside.cancelsTouchesInView = false
      host.addGestureRecognizer(outside)
    }
  }

  init(_ host: SessionView, _ id: UInt32, _ owner: UIView) {
    self.host = host
    ownerID = id
    super.init(frame: owner.bounds)
    isOpaque = false
    isAccessibilityElement = false
    autoresizingMask = [.flexibleWidth, .flexibleHeight]
    touch.delegate = self
    touch.textInput = self
    addInteraction(touch)
    // Keep the highlight above the painted paragraphs without changing their
    // order in the host's scene or creating another accessibility element.
    layer.zPosition = 1
    owner.addSubview(self)
    bind(self, to: owner)
  }
  required init?(coder: NSCoder) { fatalError("use init(_:_:_:)") }

  // The scene, unlike the view hierarchy, includes flattened containers.
  // A nested owner, control or independent scroller has its own gestures.
  private func visit(_ body: (UILabel) -> Bool) -> Bool {
    guard let host, let scene = host.snapshot, window != nil else { return false }
    var pending = [ownerID]
    while let id = pending.popLast() {
      guard let node = scene.node(id), !scene.inert(id),
        node.flags & (SceneFlag.disabled | SceneFlag.pressable | SceneFlag.editable) == 0
      else { continue }
      if id != ownerID {
        let boundary: ExactSceneTextSelection? = scene.row(id, .textselection)
        if boundary != nil || node.flags & SceneFlag.scrolls != 0 { continue }
      }
      if node.kind == SceneKind.text.rawValue {
        if let label = host.views[id] as? UILabel, label.window === window, !label.isHidden,
          label.alpha > 0.01, !label.bounds.isEmpty, body(label)
        {
          return true
        }
      } else if node.kind == SceneKind.box.rawValue {
        pending.append(contentsOf: scene.children(id).reversed())
      }
    }
    return false
  }

  override func point(inside point: CGPoint, with event: UIEvent?) -> Bool {
    guard super.point(inside: point, with: event) else { return false }
    return visit { label in
      let local = label.convert(point, from: self)
      return label.bounds.contains(local) && !(label.hitTest(local, with: event) is UIControl)
    }
  }

  private func collect() -> ([SelectionPart], NSString) {
    var paragraphs = [SelectionPart]()
    let result = NSMutableString(capacity: 0)
    _ = visit { label in
      let text: NSAttributedString
      if let rich = label.attributedText, rich.length > 0 {
        text = rich
      } else if let plain = label.text, !plain.isEmpty {
        let style = NSMutableParagraphStyle()
        style.alignment = label.textAlignment
        style.lineBreakMode = label.lineBreakMode
        text = NSAttributedString(
          string: plain, attributes: [.font: label.font as Any, .paragraphStyle: style])
      } else {
        return false
      }
      if !paragraphs.isEmpty { result.append("\n\n") }
      paragraphs.append(SelectionPart(label, text, result.length, in: self))
      result.append(text.string)
      return false
    }
    return (paragraphs, result)
  }

  func interactionShouldBegin(_ interaction: UITextInteraction, at point: CGPoint) -> Bool {
    guard let host, self.point(inside: point, with: nil) else { return false }
    if parts.isEmpty { (parts, document) = collect() }
    guard document.length > 0 else { return false }
    activate(host)
    return true
  }

  func reconcile() {
    guard !parts.isEmpty else { return }
    var index = 0
    var moved = false
    let changed = visit { label in
      guard index < parts.count else { return true }
      let old = parts[index]
      index += 1
      // A later drag can extend the selection into a paragraph that moved.
      let origin = label.convert(CGPoint.zero, to: self)
      if old.origin != origin {
        old.origin = origin
        if let selection, old.intersection(selection).length > 0 {
          moved = true
        }
      }
      return old.label !== label || old.width != label.bounds.width
        || old.source.string != label.text
        || (label.attributedText.map { !$0.isEqual(to: old.source) } ?? false)
    }
    if changed || parts.count != index {
      clear()
    } else if moved {
      setSelection(selection, geometryChanged: true)
    }
  }

  @objc private func tap(_ recognizer: UITapGestureRecognizer) {
    if selection != nil { clear() }
  }

  func clear() {
    if let host, Self.active(host) === self {
      objc_setAssociatedObject(host, Self.key(.current), nil, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
    }
    outside.view?.removeGestureRecognizer(outside)
    if selection != nil { setSelection(nil) }
    interactions.compactMap { $0 as? UIEditMenuInteraction }.forEach { $0.dismissMenu() }
    if isFirstResponder { _ = super.resignFirstResponder() }
    parts = []
    document = ""
  }

  override var canBecomeFirstResponder: Bool { window != nil && document.length > 0 }
  override var inputView: UIView? { UIView(frame: .zero) }
  override func resignFirstResponder() -> Bool {
    let result = super.resignFirstResponder()
    if result { clear() }
    return result
  }
  override func canPerformAction(_ action: Selector, withSender sender: Any?) -> Bool {
    if action == #selector(copy(_:)) { return (selection?.length ?? 0) > 0 }
    if action == #selector(selectAll(_:)) {
      guard let selection else { return false }
      return selection.length > 0 && selection.length < document.length
    }
    return super.canPerformAction(action, withSender: sender)
  }

  override func copy(_ sender: Any?) {
    guard let selection, selection.length > 0 else { return }
    UIPasteboard.general.string = document.substring(with: selection)
    clear()
  }

  override func selectAll(_ sender: Any?) {
    guard document.length > 0 else { return }
    if !isFirstResponder { _ = becomeFirstResponder() }
    setSelection(NSRange(location: 0, length: document.length))
    if #available(iOS 17.0, *) {
      let display = interactions.lazy.compactMap { $0 as? UITextSelectionDisplayInteraction }.first
      display?.isActivated = true
      display?.setNeedsSelectionUpdate()
    }
  }

  private func setSelection(_ value: NSRange?, geometryChanged: Bool = false) {
    guard selection != value || geometryChanged else { return }
    inputDelegate?.selectionWillChange(self)
    selection = value
    inputDelegate?.selectionDidChange(self)
  }

  // UITextInput offsets are UTF-16. Snap touch and character movements to
  // extended grapheme boundaries, including emoji joined with ZWJ.
  private func index(_ position: UITextPosition) -> Int {
    min(document.length, max(0, (position as? SelectionPosition)?.index ?? 0))
  }
  private func range(_ value: UITextRange) -> NSRange {
    let a = index(value.start)
    let b = index(value.end)
    return NSRange(location: min(a, b), length: abs(a - b))
  }

  var hasText: Bool { document.length > 0 }
  func insertText(_ text: String) {}
  func deleteBackward() {}
  func text(in range: UITextRange) -> String? { document.substring(with: self.range(range)) }
  func replace(_ range: UITextRange, withText text: String) {}
  var selectedTextRange: UITextRange? {
    get { selection.map(SelectionSpan.init) }
    set { selection = newValue.map(range) }
  }
  var markedTextRange: UITextRange? { nil }
  var markedTextStyle: [NSAttributedString.Key: Any]?
  func setMarkedText(_ markedText: String?, selectedRange: NSRange) {}
  func unmarkText() {}
  var beginningOfDocument: UITextPosition { SelectionPosition(0) }
  var endOfDocument: UITextPosition { SelectionPosition(document.length) }
  weak var inputDelegate: UITextInputDelegate?
  lazy var tokenizer: UITextInputTokenizer = UITextInputStringTokenizer(textInput: self)

  func textRange(from a: UITextPosition, to b: UITextPosition) -> UITextRange? {
    let start = index(a)
    let end = index(b)
    return SelectionSpan(NSRange(location: min(start, end), length: abs(end - start)))
  }
  func position(from value: UITextPosition, offset: Int) -> UITextPosition? {
    let (next, overflow) = index(value).addingReportingOverflow(offset)
    guard !overflow, (0...document.length).contains(next) else { return nil }
    return SelectionPosition(next)
  }
  func position(from value: UITextPosition, in direction: UITextLayoutDirection, offset: Int)
    -> UITextPosition?
  {
    if offset == Int.min { return nil }
    if direction == .up || direction == .down {
      let rect = caretRect(for: value)
      let dy = CGFloat(direction == .up ? -offset : offset) * rect.height
      return closestPosition(to: CGPoint(x: rect.minX, y: rect.midY + dy))
    }
    let rtl = baseWritingDirection(for: value, in: .forward) == .rightToLeft
    return position(from: value, offset: (direction == .left) != rtl ? -offset : offset)
  }
  func compare(_ a: UITextPosition, to b: UITextPosition) -> ComparisonResult {
    let delta = index(a) - index(b)
    return delta == 0 ? .orderedSame : (delta < 0 ? .orderedAscending : .orderedDescending)
  }
  func offset(from a: UITextPosition, to b: UITextPosition) -> Int { index(b) - index(a) }
  func position(within range: UITextRange, farthestIn direction: UITextLayoutDirection)
    -> UITextPosition?
  {
    direction == .left || direction == .up ? range.start : range.end
  }
  func characterRange(byExtending value: UITextPosition, in direction: UITextLayoutDirection)
    -> UITextRange?
  {
    let i = index(value) - (direction == .left || direction == .up ? 1 : 0)
    guard i >= 0 && i < document.length else { return nil }
    return SelectionSpan(document.rangeOfComposedCharacterSequence(at: i))
  }
  private func paragraph(_ position: UITextPosition) -> (SelectionPart, UILabel, Int)? {
    let i = index(position)
    guard let part = parts.last(where: { $0.start <= i }), let label = part.label else {
      return nil
    }
    return (part, label, min(i - part.start, part.length))
  }
  func baseWritingDirection(for position: UITextPosition, in direction: UITextStorageDirection)
    -> NSWritingDirection
  {
    guard let (part, label, index) = paragraph(position) else { return .natural }
    return part.layout(label).direction(index)
  }
  func setBaseWritingDirection(_ writingDirection: NSWritingDirection, for range: UITextRange) {}
  private func firstFragment(_ range: UITextRange, in clip: CGRect) -> CGRect? {
    let span = self.range(range)
    for part in parts where part.start < NSMaxRange(span) && span.location < part.end {
      guard let label = part.label else { continue }
      let visible = label.convert(clip, from: self).intersection(label.bounds)
      if visible.isEmpty { continue }
      let local = part.intersection(span)
      if local.length > 0, let first = part.layout(label).rectangles(local, firstIn: visible).first
      {
        return label.convert(first, to: self)
      }
    }
    return nil
  }
  func firstRect(for range: UITextRange) -> CGRect {
    firstFragment(range, in: bounds) ?? caretRect(for: range.start)
  }
  func caretRect(for position: UITextPosition) -> CGRect {
    guard let (part, label, index) = paragraph(position) else { return .zero }
    return label.convert(part.layout(label).caret(index), to: self)
  }
  func selectionRects(for range: UITextRange) -> [UITextSelectionRect] {
    let span = self.range(range)
    var fragments: [UITextSelectionRect] = []
    for part in parts where part.start < NSMaxRange(span) && span.location < part.end {
      guard let label = part.label else { continue }
      let local = part.intersection(span)
      guard local.length > 0 else { continue }
      let text = part.layout(label)
      let rects = text.rectangles(local)
      for (i, box) in rects.enumerated() {
        let begin = part.start + local.location == span.location && i == 0
        let end = part.start + NSMaxRange(local) == NSMaxRange(span) && i + 1 == rects.count
        fragments.append(
          SelectionFragment(
            label.convert(box, to: self), start: begin, end: end,
            direction: text.direction(local.location)))
      }
    }
    return fragments
  }
  func closestPosition(to point: CGPoint) -> UITextPosition? {
    var nearest: (SelectionPart, UILabel, CGPoint)?
    var best = CGFloat.greatestFiniteMagnitude
    for part in parts {
      guard let label = part.label else { continue }
      let p = label.convert(point, from: self)
      let b = label.bounds
      let distance = hypot(max(0, b.minX - p.x, p.x - b.maxX), max(0, b.minY - p.y, p.y - b.maxY))
      if distance < best {
        best = distance
        nearest = (part, label, p)
      }
      if distance == 0 { break }
    }
    guard let (part, label, p) = nearest else { return nil }
    return SelectionPosition(part.start + part.layout(label).index(p))
  }
  func closestPosition(to point: CGPoint, within range: UITextRange) -> UITextPosition? {
    guard let pos = closestPosition(to: point) else { return nil }
    return SelectionPosition(min(index(range.end), max(index(range.start), index(pos))))
  }
  func characterRange(at point: CGPoint) -> UITextRange? {
    guard let pos = closestPosition(to: point) else { return nil }
    return characterRange(byExtending: pos, in: index(pos) == document.length ? .left : .right)
  }
}
