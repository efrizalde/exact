import Foundation

// Selection notifications can precede the edit delegate's value change. Finish that turn
// first. A recycled editor or a newer selection cannot speak for the captured generation.
@MainActor
func reportFieldSelection<Editor: AnyObject>(
  _ editor: Editor, _ host: SessionView, _ id: UInt32,
  send: @escaping @MainActor (Editor, SessionView, Snapshot, ExactSceneNode) -> Void
) {
  guard let scene = host.snapshot, let node = scene.node(id),
    let hints: ExactSceneFieldHints = scene.row(id, .fieldhints), hints.selection_change != 0
  else { return }
  let generation = node.generation
  DispatchQueue.main.async { [weak host, weak editor] in
    guard let host, let editor, let scene = host.snapshot, let current = scene.node(id),
      current.generation == generation, current.flags & SceneFlag.disabled == 0,
      let hints: ExactSceneFieldHints = scene.row(id, .fieldhints), hints.selection_change != 0
    else { return }
    send(editor, host, scene, current)
  }
}

// The native event's two words address UTF-16 boundaries in the accompanying source.
func fieldSelectionRequest(_ start: Int, _ end: Int) -> UInt64? {
  guard start <= end, let first = UInt32(exactly: start), let last = UInt32(exactly: end)
  else { return nil }
  return UInt64(first) << 32 | UInt64(last)
}
