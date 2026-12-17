import AppKit

func macViewIsDark(_ view: NSView) -> Bool { false }
final class SessionView {
  var changes: [String] = []
  let isDarkAppearance = false
  func deliverFieldText(nodeId: UInt32, value: String) { changes.append(value) }
  func flushPendingFocusOut() {}
  func deliverFieldFocus(nodeId: UInt32, focused: Bool) {}
  func noteFieldBlur(_ node: UInt32) {}
}
_ = NSApplication.shared
let host = SessionView()
var selections: [NSRange] = []
@MainActor func publishTextAreaSelection(_ editor: SceneTextAreaView) {
  precondition(!editor.writingValue && host.changes.last == editor.editSource)
  selections.append(editor.selectedRange())
}
let view = SceneTextAreaView(nodeId: 1, frame: .zero)
view.host = host
view.applyControlledValue("one")
view.insertText("!", replacementRange: NSRange(location: 3, length: 0))
view.applyControlledValue("one!")
precondition(view.editorUndo.canUndo)
view.isEditable = false
view.undo(nil)
precondition(view.string == "one!", "read-only undo")
view.isEditable = true
view.undo(nil)
precondition(view.string == "one" && host.changes == ["one!", "one"], "undo once")
precondition(selections == [view.selectedRange()], "undo selection")
view.isEditable = false
view.redo(nil)
precondition(view.string == "one", "read-only redo")
view.isEditable = true
view.redo(nil)
precondition(host.changes == ["one!", "one", "one!"], "redo once")
precondition(selections.count == 2 && selections.last == view.selectedRange(), "redo selection")
view.applyControlledValue("second")
precondition(!view.editorUndo.canUndo && !view.editorUndo.canRedo, "stale history")
