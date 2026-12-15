import UIKit

extension SessionView {
  func selectRange(_ id: UInt32, _ start: UInt32, _ end: UInt32) {
    guard let field = views[id] as? any TextInputView, field.isFirstResponder,
      field.markedTextRange == nil, focusEditor(id)
    else { return }
    func point(_ index: UInt32) -> UITextPosition {
      field.position(from: field.beginningOfDocument, offset: Int(index)) ?? field.endOfDocument
    }
    field.selectedTextRange = field.textRange(from: point(min(start, end)), to: point(end))
  }
}
