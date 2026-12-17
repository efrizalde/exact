import ObjectiveC
import UIKit

// Linked for a keyboard-controlled separator. Refresh the input target when
// VoiceOver acts, but never transfer a delayed adjustment to a recycled view.
@MainActor
private final class SeparatorAdjustment {
  static let token = NSObject()
  static func key() -> UnsafeRawPointer {
    UnsafeRawPointer(Unmanaged.passUnretained(token).toOpaque())
  }

  weak var session: SessionView?
  weak var view: UIView?
  let id: UInt32
  let generation: UInt32

  init(_ session: SessionView, _ view: UIView, _ id: UInt32, _ generation: UInt32) {
    self.session = session
    self.view = view
    self.id = id
    self.generation = generation
  }

  func step(_ increment: Bool) {
    guard let session, let view, session.views[id] === view,
      let snap = session.snapshot, let node = snap.node(id), node.generation == generation,
      snap.role(id) == .separator, !snap.inert(id), !view.accessibilityElementsHidden,
      !view.isHidden, view.isAccessibilityElement,
      node.flags & (SceneFlag.fieldKey | SceneFlag.focusable | SceneFlag.disabled)
        == (SceneFlag.fieldKey | SceneFlag.focusable),
      session.accessState(id) & SceneState.valued != 0,
      !session.accessPathHidden(id, in: snap, covered: coveredControllerRoots(session)),
      let target = snap.nativeTarget(id)
    else { return }
    let vertical = session.accessState(id) & SceneState.vertical != 0
    let key =
      vertical ? (increment ? "ArrowRight" : "ArrowLeft") : (increment ? "ArrowDown" : "ArrowUp")
    session.nativeInput(target, .key, value: "\(key)\n\(key)\nfalse\nfalse")
  }
}

// UIKit does not always forward accessibilityIncrement and accessibilityDecrement
// to the block properties. Own those methods on the splitter itself. Look up the
// binding at dispatch so reuse and reset cannot leave a captured target behind.
private final class SeparatorBox: PlatformBox {
  private var binding: SeparatorAdjustment? {
    objc_getAssociatedObject(self, SeparatorAdjustment.key()) as? SeparatorAdjustment
  }
  override func accessibilityIncrement() { binding?.step(true) }
  override func accessibilityDecrement() { binding?.step(false) }
}

@MainActor
func separatorViewType(_ session: SessionView, _ id: UInt32, _ type: UIView.Type) -> UIView.Type {
  if #available(iOS 17.0, *), type == PlatformBox.self, session.snapshot?.role(id) == .separator {
    return SeparatorBox.self
  }
  return type
}

@MainActor
func syncSeparatorHook(_ session: SessionView, _ view: UIView, _ id: UInt32, _ reset: Bool) {
  let key = SeparatorAdjustment.key()
  let previous = objc_getAssociatedObject(view, key) as? SeparatorAdjustment
  guard !reset, let scene = session.snapshot, scene.role(id) == .separator,
    let node = scene.node(id),
    node.flags & (SceneFlag.fieldKey | SceneFlag.focusable | SceneFlag.disabled)
      == (SceneFlag.fieldKey | SceneFlag.focusable),
    session.accessState(id) & SceneState.valued != 0
  else {
    if previous != nil {
      view.accessibilityTraits.remove(.adjustable)
      if #available(iOS 17.0, *), !(view is SeparatorBox) {
        view.accessibilityIncrementBlock = nil
        view.accessibilityDecrementBlock = nil
      }
      objc_setAssociatedObject(view, key, nil, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
    }
    return
  }
  if #available(iOS 17.0, *) {
    view.accessibilityTraits.insert(.adjustable)
    if previous?.id == id && previous?.generation == node.generation
      && previous?.session === session
    {
      return
    }
    let action = SeparatorAdjustment(session, view, id, node.generation)
    objc_setAssociatedObject(view, key, action, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
    if view is SeparatorBox { return }
    view.accessibilityIncrementBlock = { [weak action] in action?.step(true) }
    view.accessibilityDecrementBlock = { [weak action] in action?.step(false) }
  }
}
