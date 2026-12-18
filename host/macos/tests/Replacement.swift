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

struct SceneFlag { static let fieldReadonly: UInt32 = 2 }
struct Node {
  var generation: UInt32 = 1
  var flags: UInt32 = 0
}
struct Snapshot { func node(_ id: UInt32) -> Node? { Node() } }
extension SessionView {
  var retired: Bool { false }
  var snapshot: Snapshot? { Snapshot() }
  var views: [UInt32: NSView] { [1: view] }
  func activeFocusedMacNodeId() -> UInt32? { 1 }
  func focusMacNodeById(_ id: UInt32, notifyEngine: Bool) -> Bool {
    window.makeFirstResponder(view)
  }
}
func macInputWindow(_ host: SessionView) -> NSWindow? { window }
func appSearchField(_ host: SessionView, _ id: UInt32) -> NSView? { nil }
func macFieldNodeId(_ field: NSView) -> UInt32? { 1 }
let window = NSWindow(
  contentRect: NSMakeRect(0, 0, 400, 200), styleMask: .titled, backing: .buffered, defer: false)
window.contentView = view
view.applyControlledValue("a🌊z")
let count = host.changes.count
MainActor.assumeIsolated {
  @MainActor func send(_ words: [(UInt32, UInt32)]) {
    var batch = MacTextReplacement()
    for (kind, arg) in words {
      precondition(batch.consume(host, kind, arg))
    }
  }
  let words: [(UInt32, UInt32)] = [(61, 1), (62, 1), (63, 3), (64, 120), (65, 3)]
  send(Array(words.dropLast()))
  send([(65, 3)])
  send([(61, 1), (62, 1), (63, 2), (65, 1)])
  view.isEditable = false
  send(words)
  view.isEditable = true
  precondition(view.string == "a🌊z" && count == host.changes.count)
  send(words)
  precondition(view.string == "axz" && view.selectedRange() == NSRange(location: 2, length: 0))
  view.undo(nil)
  view.redo(nil)
  precondition(Array(host.changes.dropFirst(count)) == ["axz", "a🌊z", "axz"])
  view.setSelectedRange(NSRange(location: 1, length: 1))
  send([(61, 1), (64, 0x1F334), (65, 0)])
  precondition(view.string == "a🌴z" && view.selectedRange() == NSRange(location: 1, length: 2))
  print("AppKit replacement passed")
}
