import AppKit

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
