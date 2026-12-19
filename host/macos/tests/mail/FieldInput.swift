struct MacFieldHints {
  let correctionOff, substitutionsOff, spellingOff: UInt32
}

protocol MacBorderSurface {}
struct MacBorderLayers {
  func layout(_ view: NSView) {}
}

final class SessionView {
  var changes: [String] = []
  var submissions: [UInt32] = []
  @discardableResult
  func deliverFieldText(nodeId: UInt32, value: String) -> Bool {
    precondition(nodeId == 7)
    changes.append(value)
    return true
  }
  func deliverFieldFocus(nodeId: UInt32, focused: Bool) {}
  func noteFieldBlur(_ node: UInt32) {}
  func prepareFieldTraversal(_ command: Selector, editor: NSTextView) {}
  func deliverFieldSubmit(nodeId: UInt32) { submissions.append(nodeId) }
}

NSApplication.shared.setActivationPolicy(.prohibited)
let frame = NSRect(x: 0, y: 0, width: 240, height: 28)
let window = NSWindow(contentRect: frame, styleMask: .borderless, backing: .buffered, defer: true)
let other = NSTextField(frame: frame)
window.contentView!.addSubview(other)
let host = SessionView()
let plain = SceneTextField(nodeId: 7, frame: frame)
let secure = SceneSecureTextField(nodeId: 7, frame: frame)
plain.host = host
secure.host = host

for field in [plain, secure] as [NSTextField] {
  window.contentView!.addSubview(field)
  precondition(window.makeFirstResponder(other))
  let originalEditor = other.currentEditor()!
  let cell = field.cell!
  let setter = #selector(NSAccessibilityProtocol.setAccessibilityValue(_:))
  precondition(cell.isAccessibilitySelectorAllowed(setter))
  cell.setAccessibilityValue("contrast")
  precondition(field.currentEditor() == nil && field.stringValue == "contrast")
  precondition(window.firstResponder === originalEditor && other.currentEditor() === originalEditor)
  precondition((cell.accessibilityValue() as? String == "contrast") == (field === plain))
  precondition(host.changes == ["contrast"], "unfocused accessibility edit")
  cell.setAccessibilityValue("contrast")
  field.isEditable = false
  precondition(!cell.isAccessibilitySelectorAllowed(setter))
  cell.setAccessibilityValue("read-only")
  field.isEditable = true
  field.isEnabled = false
  precondition(!cell.isAccessibilitySelectorAllowed(setter))
  cell.setAccessibilityValue("disabled")
  field.isEnabled = true
  precondition(field.stringValue == "contrast" && host.changes == ["contrast"])

  precondition(window.makeFirstResponder(field))
  let editor = field.currentEditor() as! NSTextView
  cell.setAccessibilityValue("updated")
  cell.setAccessibilityValue("updated")
  precondition(editor.string == "updated" && host.changes == ["contrast", "updated"])
  editor.insertText("!", replacementRange: NSRange(location: 7, length: 0))
  editor.doCommand(by: #selector(NSResponder.insertNewline(_:)))
  precondition(host.submissions == [7])
  precondition(window.makeFirstResponder(nil))
  precondition(host.changes == ["contrast", "updated", "updated!"])
  host.submissions.removeAll()
  field.removeFromSuperview()
  host.changes.removeAll()
}

plain.changeOnly = true
secure.changeOnly = true
plain.applyControlledValue("start")
secure.applyControlledValue("start")
for field in [plain, secure] as [NSTextField & MacTextDraft] {
  window.contentView!.addSubview(field)
  let cell = field.cell!
  cell.setAccessibilityValue("é")
  cell.setAccessibilityValue("e\u{301}")
  precondition(host.changes.map { Array($0.utf8) } == [[195, 169], [101, 204, 129]])
  precondition(window.makeFirstResponder(field))
  cell.setAccessibilityValue("")
  precondition(field.draftText.isEmpty && host.changes.count == 2)
  precondition(window.makeFirstResponder(nil))
  precondition(host.changes.count == 3 && host.changes.last == "")
  field.removeFromSuperview()
  host.changes.removeAll()
}
