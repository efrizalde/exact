import AppKit

@MainActor
func observeTextAreaSelection(_ editor: SceneTextAreaView) {
  NotificationCenter.default.addObserver(
    editor, selector: #selector(SceneTextAreaView.reportSelection(_:)),
    name: NSTextView.didChangeSelectionNotification, object: editor)
}

extension SceneTextAreaView {
  @objc fileprivate func reportSelection(_: Notification) { publishTextAreaSelection(self) }
}

@MainActor
func publishTextAreaSelection(_ editor: SceneTextAreaView) {
  guard let host = editor.host, !editor.writingValue, !editor.hasMarkedText(),
    editor.window?.firstResponder === editor
  else { return }
  let range = editor.selectedRange()
  let id = editor.nodeId
  reportFieldSelection(editor, host, id) { editor, host, scene, node in
    guard let session = host.session, host.acceptsMacEditor(node, scene),
      (host.views[id] as? SceneTextAreaScroll)?.documentView === editor,
      editor.window?.firstResponder === editor, !editor.writingValue, !editor.hasMarkedText(),
      editor.selectedRange() == range, range.location != NSNotFound
    else { return }
    // Inline attachments can occupy one displayed unit and many source units.
    let (source, start) = editor.sourceForInsertion(at: range.location)
    let end = range.length == 0 ? start : editor.sourceForInsertion(at: NSMaxRange(range)).1
    guard let request = fieldSelectionRequest(start, end) else { return }
    let target = ExactSceneTarget(
      revision: scene.header.revision, node: id, generation: node.generation)
    if postAppNativeEventWithRequest(
      session, target, SceneNativeEvent.fieldselection.rawValue, request, source, scene)
    {
      host.take()
    }
  }
}
