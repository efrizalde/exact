import UIKit

@MainActor
func inlineTextType(_ host: SessionView, _ node: ExactSceneNode, _ type: UIView.Type) -> UIView.Type
{
  guard node.kind == SceneKind.text.rawValue, let scene = host.snapshot else { return type }
  if node.flags & SceneFlag.pressable != 0,
    scene.node(scene.parent(node.node))?.kind == SceneKind.text.rawValue
  {
    return InlineControl.self
  }
  return type is UILabel.Type && !scene.children(node.node).isEmpty ? InlineLabel.self : type
}

// A control named by styled descendants speaks the same collapsed runs as its paragraph.
@MainActor func nameInlineControl(_ host: SessionView, _ id: UInt32) {
  _ = inlineParagraph(host, id, nil, nil, .natural, false, host.textStyle(id)?.whitespace ?? 0)
}

func isInlineLabel(_ view: UIView) -> Bool { view is InlineLabel }
@MainActor func truncatedControl(_ view: UIView?) -> Bool {
  (view as? InlineControl)?.fragments.isEmpty == true
}

// The paragraph paints the glyphs. Its controls own only input and accessibility.
final class InlineControl: SceneControlBase {
  weak var paragraph: InlineLabel?
  override var frame: CGRect {
    didSet {
      // A retained revision may restore the empty scene box below an intermediate span.
      if frame.isEmpty && !fragments.isEmpty { paragraph?.setNeedsLayout() }
    }
  }

  override var isAccessibilityElement: Bool {
    get { !fragments.isEmpty && super.isAccessibilityElement }
    set { super.isAccessibilityElement = newValue }
  }

  // Automation can also descend the label's subviews by identifier.
  override var accessibilityIdentifier: String? {
    get { fragments.isEmpty ? nil : super.accessibilityIdentifier }
    set { super.accessibilityIdentifier = newValue }
  }

  var fragments: [CGRect] = []

  override func point(inside point: CGPoint, with event: UIEvent?) -> Bool {
    fragments.contains { $0.contains(point) }
  }

  override var accessibilityActivationPoint: CGPoint {
    get {
      guard let first = fragments.first else { return super.accessibilityActivationPoint }
      let rect = UIAccessibility.convertToScreenCoordinates(first, in: self)
      return CGPoint(x: rect.midX, y: rect.midY)
    }
    set { super.accessibilityActivationPoint = newValue }
  }

  override func accessibilityActivate() -> Bool {
    guard isEnabled, !fragments.isEmpty, window != nil else { return false }
    sendActions(for: .touchUpInside)
    return true
  }
}

final class InlineLabel: TypographyLabel {
  override var attributedText: NSAttributedString? {
    didSet { setNeedsLayout() }
  }

  // UIKit probes the whole paragraph for accessibility. Only control glyphs take touches.
  override func hitTest(_ point: CGPoint, with event: UIEvent?) -> UIView? {
    guard isUserInteractionEnabled, !isHidden, alpha > 0.01 else { return nil }
    for child in subviews.reversed() where child is InlineControl || child is InlineLabel {
      if let hit = child.hitTest(child.convert(point, from: self), with: event) { return hit }
    }
    return nil
  }

  // UIKit checks the paragraph first in reading order. Leave each control's
  // visible fragments to the control, including on separate lines.
  private var exclusions = [CGRect]()
  override var accessibilityPath: UIBezierPath? {
    get {
      guard !exclusions.isEmpty else { return super.accessibilityPath }
      let path = UIBezierPath(rect: accessibilityFrame)
      for rect in exclusions {
        path.append(
          UIBezierPath(rect: UIAccessibility.convertToScreenCoordinates(rect, in: self)).reversing()
        )
      }
      return path
    }
    set { super.accessibilityPath = newValue }
  }

  override func layoutSubviews() {
    super.layoutSubviews()
    // Only the outer label has a layout. Intermediate spans can have zero bounds.
    guard !(superview is InlineLabel), let text = attributedText else { return }
    var controls: [Int: InlineControl] = [:]
    var pending = subviews
    while let child = pending.popLast() {
      if let control = child as? InlineControl {
        controls[control.tag] = control
      } else if child is InlineLabel {
        pending.append(contentsOf: child.subviews)
      }
    }
    exclusions.removeAll(keepingCapacity: true)
    guard !controls.isEmpty else { return }
    let layout = SelectionLayout(self, text)
    var pieces: [Int: [CGRect]] = [:]
    text.enumerateAttribute(inlineTarget, in: NSRange(location: 0, length: text.length)) {
      value, range, _ in
      guard let id = (value as? NSNumber)?.intValue, controls[id] != nil else { return }
      for rect in layout.rectangles(range) {
        let visible = rect.intersection(self.bounds)
        if !visible.isEmpty { pieces[id, default: []].append(visible) }
      }
    }
    for (id, control) in controls {
      let rects = pieces[id] ?? []
      let box = rects.reduce(CGRect.null) { $0.union($1) }
      let frame = box.isNull ? .zero : convert(box, to: control.superview)
      control.paragraph = self
      if control.frame != frame { control.frame = frame }
      control.fragments = rects.map { convert($0, to: control) }
      exclusions.append(contentsOf: rects)
    }
  }
}
