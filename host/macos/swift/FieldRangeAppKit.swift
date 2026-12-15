import AppKit

// One decoder per acknowledged batch. Never join a partial range to a later turn.
struct FieldRangeCommands {
  private var target: UInt32?
  private var start: Int?

  @MainActor mutating func consume(_ host: SessionView, _ kind: UInt32, _ word: UInt32) -> Bool {
    if kind == 66 {
      target = word
      start = nil
      return true
    }
    if kind == 67, target != nil, start == nil {
      start = Int(word)
      return true
    }
    defer {
      target = nil
      start = nil
    }
    if kind == 68, let target, let start {
      let end = Int(word)
      host.applyEditorRange(target, min(start, end)..<end)
    }
    return kind == 67 || kind == 68
  }
}

extension SessionView {
  func applyEditorRange(_ id: UInt32, _ range: Range<Int>) {
    guard !retired, let scene = snapshot, let node = scene.node(id),
      acceptsMacEditor(node, scene),
      let field = appSearchField(self, id) ?? views[id], macFieldNodeId(field) == id,
      !field.isHiddenOrHasHiddenAncestor, let window = macInputWindow(self),
      field.window === window, let editor = window.firstResponder as? NSTextView,
      editor === field || editor.isDescendant(of: field)
        || (field as? NSTextField)?.currentEditor() === editor,
      !editor.hasMarkedText()
    else { return }
    var selection = NSRange(location: range.lowerBound, length: range.count)
    if let area = editor as? SceneTextAreaView {
      guard let visible = area.editorRange(forSourceRange: selection) else { return }
      selection = visible
    }
    let length = editor.string.utf16.count
    let start = min(length, selection.location)
    editor.setSelectedRange(
      NSRange(location: start, length: min(length, NSMaxRange(selection)) - start))
  }
}
