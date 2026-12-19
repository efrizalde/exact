import AppKit

typealias MacFieldSelection = MacSelectionWatch

extension SceneTextAreaView: MacSelectionSource {}

extension MacSelectionWatch {
  func focus(_ host: SessionView?, _ id: UInt32, _ field: NSView, _ editor: NSTextView?) {
    guard let host, let editor else { return }
    bind(host, id, field, editor)
    editor.restoreSavedRange(saved)
    selectionChanged()
  }
}

// The acknowledged revision owns the batch, even if an earlier edit publishes a new scene.
struct MacFieldCommand {
  private var batch: UInt64?
  private var words = [UInt32]()

  @MainActor mutating func consume(
    _ host: SessionView, _ kind: UInt32, _ arg: UInt32, _ edits: MacTextReplacement
  ) -> Bool {
    if batch == nil { batch = host.snapshot?.header.revision }
    if Int(kind) != 67 + words.count {
      words.removeAll(keepingCapacity: true)
      guard kind == 67 else { return false }
    }
    if kind < 73 {
      words.append(arg)
      return true
    }
    defer { words.removeAll(keepingCapacity: true) }
    let id = words[0]
    let revision = UInt64(words[2]) | UInt64(words[3]) << 32
    guard !host.retired, arg <= 2, revision == batch,
      let scene = host.snapshot, let row = scene.node(id), row.generation == words[1],
      edits.owns(id, row.generation) || macFieldSettled(host, row),
      host.acceptsMacEditor(row, scene), let owner = macInputWindow(host),
      let view = appSearchField(host, id) ?? host.views[id], !view.isHiddenOrHasHiddenAncestor,
      view.window === owner
    else { return true }
    let area = (view as? SceneTextAreaScroll)?.documentView as? SceneTextAreaView
    let editor = area ?? ((view as? NSTextField)?.currentEditor() as? NSTextView)
    guard let draft = (area ?? view) as? MacTextDraft, editor?.hasMarkedText() != true
    else { return true }
    let value = draft.draftText as NSString
    func boundary(_ offset: UInt32) -> Int {
      let n = min(Int(offset), value.length)
      return n > 0 && n < value.length && UTF16.isTrailSurrogate(value.character(at: n))
        ? n - 1 : n
    }
    let end = boundary(words[5])
    var range = NSRange(min(end, boundary(words[4]))..<end)
    if let area {
      guard let mapped = area.editorRange(forSourceRange: range) else { return true }
      range = mapped
    }
    draft.selectionWatch.bind(host, id, view, editor)
    editor?.setSelectedRange(range)
    draft.selectionWatch.selected(
      range, direction: arg == 2 ? "backward" : arg == 1 ? "forward" : "none")
    return true
  }
}
