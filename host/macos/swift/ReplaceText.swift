struct MacTextReplacement {
  private var pending: TextReplacement?

  @MainActor mutating func consume(_ host: SessionView, _ kind: UInt32, _ arg: UInt32) -> Bool {
    TextReplacement.consume(&pending, kind, arg) { edit in
      let id = edit.node
      guard !host.retired, let field = appSearchField(host, id) ?? host.views[id],
        macFieldNodeId(field) == id, let owner = macInputWindow(host),
        let node = host.snapshot?.node(id), node.flags & SceneFlag.fieldReadonly == 0,
        (owner.firstResponder as? NSTextView)?.hasMarkedText() != true,
        host.focusMacNodeById(id, notifyEngine: true), !host.retired,
        (appSearchField(host, id) ?? host.views[id]) === field,
        host.snapshot?.node(id)?.generation == node.generation,
        let editor = owner.firstResponder as? NSTextView, host.activeFocusedMacNodeId() == id,
        editor.isEditable, !editor.hasMarkedText()
      else { return }
      edit.apply(to: editor)
    }
  }
}

extension TextReplacement {
  @MainActor func apply(to editor: NSTextView) {
    guard let edit = ranges(in: editor.string, selected: editor.selectedRange()) else { return }
    editor.breakUndoCoalescing()
    editor.insertText(text, replacementRange: edit.target)
    editor.breakUndoCoalescing()
    if NSMaxRange(edit.selection) <= editor.string.utf16.count {
      editor.setSelectedRange(edit.selection)
    }
  }
}
