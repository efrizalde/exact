extension TextReplacement {
  // An explicit selection can belong to an unfocused field with no shared editor.
  @MainActor func replaceSaved(_ host: SessionView, _ field: NSView) -> Bool {
    guard let line = field as? NSTextField, line.currentEditor() == nil,
      let draft = line as? MacTextDraft, let saved = draft.selectionWatch.saved
    else { return false }
    guard let scene = host.snapshot, let row = scene.node(node), host.acceptsMacEditor(row, scene),
      line.isEditable, !line.isHiddenOrHasHiddenAncestor, line.window === macInputWindow(host),
      let edit = ranges(in: line.stringValue, selected: saved)
    else { return true }
    line.stringValue = (line.stringValue as NSString).replacingCharacters(
      in: edit.target, with: text)
    publish(host, draft, edit.selection)
    return true
  }

  @MainActor func replaceFocused(_ host: SessionView, _ field: NSView, _ editor: NSTextView) {
    let area = editor as? SceneTextAreaView
    guard let draft = (area ?? field) as? MacTextDraft else { return }
    draft.writingValue = true
    defer { draft.writingValue = false }
    guard apply(to: editor) else { return }
    area?.formatting?.refresh()
    publish(host, draft, editor.selectedRange())
  }

  @MainActor private func publish(_ host: SessionView, _ draft: MacTextDraft, _ result: NSRange) {
    if !draft.changeOnly { draft.lastAuthoredValue = draft.draftText }
    draft.selectionWatch.selected(result, direction: "none")
    guard !draft.changeOnly, let scene = host.snapshot, let row = scene.node(node) else { return }
    let offsets = (draft as? SceneTextAreaView)?.sourceSelection(result).1 ?? result
    let record =
      "\(text.utf8.count)\n\(text)\(offsets.location) \(NSMaxRange(offsets)) none measure\n\(draft.lastAuthoredValue)"
    host.editorData.selections.post(host, scene, row, .rangereplacement, record)
  }
}
