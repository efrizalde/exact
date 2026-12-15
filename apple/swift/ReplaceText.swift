import UIKit

extension SessionView {
  func replaceTextCommand(_ words: ArraySlice<(UInt32, UInt32)>) -> Bool {
    var pending: TextReplacement?
    var focused = false
    for (kind, argument) in words {
      TextReplacement.consume(&pending, kind, argument) { edit in
        guard let field = views[edit.node] as? any TextInputView,
          field.markedTextRange == nil, textInputPermitsEdit(field),
          let window,
          (KeyboardHost.firstResponder(in: window) as? UITextInput)?.markedTextRange == nil,
          focusEditor(edit.node), field.isFirstResponder, views[edit.node] === field,
          field.markedTextRange == nil, textInputPermitsEdit(field)
        else { return }
        focused = true
        edit.apply(to: field)
      }
    }
    return focused
  }
}

extension TextReplacement {
  @MainActor func apply(to field: any TextInputView) {
    let origin = field.beginningOfDocument
    guard let selected = field.selectedTextRange else { return }
    let selection = NSRange(
      location: field.offset(from: origin, to: selected.start),
      length: field.offset(from: selected.start, to: selected.end))
    func position(_ range: NSRange) -> UITextRange? {
      guard let start = field.position(from: field.beginningOfDocument, offset: range.location),
        let end = field.position(from: start, offset: range.length)
      else { return nil }
      return field.textRange(from: start, to: end)
    }
    guard let edit = ranges(in: field.textInputText, selected: selection),
      let target = position(edit.target)
    else { return }
    if let single = field as? UITextField {
      let source = field.textInputText as NSString
      single.text = source.replacingCharacters(in: edit.target, with: text)
      single.textInputHost?.edit(single)
    } else {
      field.replace(target, withText: text)
    }
    if let next = position(edit.selection) { field.selectedTextRange = next }
  }
}
