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
    let area = editor as? SceneTextAreaView
    var selected = editor.selectedRange()
    let source = area?.sourceForSelection(&selected) ?? editor.string
    func project(_ range: NSRange) -> NSRange? {
      if let area { return area.editorRange(forSourceRange: range) }
      return range
    }
    guard let edit = ranges(in: source, selected: selected), let target = project(edit.target)
    else { return }
    editor.breakUndoCoalescing()
    editor.insertText(text, replacementRange: target)
    editor.breakUndoCoalescing()
    if let next = project(edit.selection), NSMaxRange(next) <= editor.string.utf16.count {
      editor.setSelectedRange(next)
    }
  }
}
