import UIKit

func fieldRangeCommands(_ host: SessionView) -> FieldRangeCommands {
  FieldRangeCommands()
}

extension SessionView {
  func applyEditorRange(_ id: UInt32, _ range: Range<Int>) {
    guard let window, window.isKeyWindow, let snapshot, let node = snapshot.node(id),
      node.flags & SceneFlag.disabled == 0, !snapshot.fieldInert(id),
      let editor = views[id] as? any TextInputView, editor.textInputHost === self,
      editor.tag == Int(id), editor.textInputIsEnabled, editor.window === window,
      editor.isFirstResponder, editor.markedTextRange == nil
    else { return }
    var ancestor: UIView? = editor
    while let view = ancestor {
      guard !view.isHidden, view.isUserInteractionEnabled else { return }
      ancestor = view.superview
    }
    let origin = editor.beginningOfDocument
    let length = editor.offset(from: origin, to: editor.endOfDocument)
    guard let start = editor.position(from: origin, offset: min(length, range.lowerBound)),
      let end = editor.position(from: origin, offset: min(length, range.upperBound)),
      let selection = editor.textRange(from: start, to: end)
    else { return }
    editor.selectedTextRange = selection
  }
}
