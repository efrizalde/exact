import UIKit

extension SessionView {
  func selectEditorText(_ id: UInt32) {
    // Changing responders would commit the input method's candidate.
    guard let window,
      (KeyboardHost.firstResponder(in: window) as? UITextInput)?.markedTextRange == nil,
      let editor = views[id] as? any TextInputView, editor.markedTextRange == nil,
      focusEditor(id), views[id] === editor, editor.isFirstResponder, editor.markedTextRange == nil
    else { return }
    editor.selectedTextRange = editor.textRange(
      from: editor.beginningOfDocument, to: editor.endOfDocument)
  }
}
