import UIKit

extension SessionView {
  @discardableResult
  func focusEditor(_ id: UInt32) -> Bool {
    guard let window, window.isKeyWindow, !window.isHidden, let snapshot,
      let node = snapshot.node(id),
      node.flags & SceneFlag.disabled == 0, !snapshot.fieldInert(id),
      let field = views[id] as? any TextInputView, field.textInputHost === self,
      field.tag == Int(id), field.textInputIsEnabled, field.window === window,
      field.canBecomeFirstResponder
    else { return false }
    var ancestor: UIView? = field
    while let view = ancestor, !view.isHidden, view.isUserInteractionEnabled {
      ancestor = view.superview
    }
    return ancestor == nil && (field.isFirstResponder || field.becomeFirstResponder())
  }
}

// A commands-only host omits the autofocus presenter.
@inline(__always) private func cancelPendingAutofocus<T>(_ host: T) {}

extension SessionView {
  @inline(__always) private func selectEditorText<T>(_ id: T) {}

  func applyEditorCommand(_ kind: UInt32, _ argument: UInt32) {
    cancelPendingAutofocus(self)
    switch kind {
    case 2:
      focusEditor(argument)
    case 3:
      if let window, window.isKeyWindow, !window.isHidden,
        let input = KeyboardHost.firstResponder(in: window),
        KeyboardHost.owns(input, in: self)
      {
        _ = input.endEditing(false)
      }
    case 60:
      selectEditorText(argument)
    default:
      break
    }
  }
}
