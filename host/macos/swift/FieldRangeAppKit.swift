import AppKit

extension SessionView {
  // All three words must be adjacent in this acknowledged batch.
  func applyEditorRange(_ words: [(UInt32, UInt32)], at i: Int) {
    guard i >= 2, words[i - 2].0 == 66, words[i - 1].0 == 67, words[i].0 == 68 else { return }
    let id = words[i - 2].1
    guard !retired, let scene = snapshot, let node = scene.node(id),
      acceptsMacEditor(node, scene),
      let field = appSearchField(self, id) ?? views[id], macFieldNodeId(field) == id,
      !field.isHiddenOrHasHiddenAncestor, let window = macInputWindow(self),
      field.window === window, let editor = window.firstResponder as? NSTextView,
      editor === field || editor.isDescendant(of: field)
        || (field as? NSTextField)?.currentEditor() === editor,
      !editor.hasMarkedText()
    else { return }
    let end = Int(words[i].1)
    var selection = NSRange(min(Int(words[i - 1].1), end)..<end)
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
