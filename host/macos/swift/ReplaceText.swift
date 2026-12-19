struct MacTextReplacement {
  let multiple: Bool
  private var pending: TextReplacement?
  private var owners = [UInt32: UInt32]()

  // Focus and input can publish another scene before the next command.
  @MainActor init(_ host: SessionView, _ ids: @autoclosure () -> [UInt32]) {
    let targets = ids()
    multiple = targets.count > 1
    for id in targets {
      if let node = host.snapshot?.node(id), macFieldSettled(host, node) {
        owners[id] = node.generation
      }
    }
  }

  func owns(_ id: UInt32, _ generation: UInt32) -> Bool { owners[id] == generation }

  @MainActor mutating func consume(_ host: SessionView, _ kind: UInt32, _ arg: UInt32) -> Bool {
    let generations = owners
    return TextReplacement.consume(&pending, kind, arg) { edit in
      let id = edit.node
      guard !host.retired, let field = appSearchField(host, id) ?? host.views[id],
        macFieldNodeId(field) == id, let owner = macInputWindow(host),
        let node = host.snapshot?.node(id), node.flags & SceneFlag.fieldReadonly == 0,
        (owner.firstResponder as? NSTextView)?.hasMarkedText() != true,
        generations[id] == node.generation
      else { return }
      let edit = edit.normalized(singleLine: field is NSTextField)
      guard !edit.replaceSaved(host, field),
        host.focusMacNodeById(id, notifyEngine: true), !host.retired,
        (appSearchField(host, id) ?? host.views[id]) === field,
        host.snapshot?.node(id)?.generation == node.generation,
        let editor = owner.firstResponder as? NSTextView, host.activeFocusedMacNodeId() == id,
        editor.isEditable, !editor.hasMarkedText()
      else { return }
      edit.replaceFocused(host, field, editor)
    }
  }
}

extension TextReplacement {
  @discardableResult @MainActor func apply(to editor: NSTextView) -> Bool {
    let area = editor as? SceneTextAreaView
    var selected = editor.selectedRange()
    let source = area?.sourceForSelection(&selected) ?? editor.string
    func project(_ range: NSRange) -> NSRange? {
      if let area { return area.editorRange(forSourceRange: range) }
      return range
    }
    guard let edit = ranges(in: source, selected: selected), let target = project(edit.target)
    else { return false }
    editor.breakUndoCoalescing()
    editor.insertText(text, replacementRange: target)
    editor.breakUndoCoalescing()
    if let next = project(edit.selection), NSMaxRange(next) <= editor.string.utf16.count {
      editor.setSelectedRange(next)
    }
    return true
  }
}
