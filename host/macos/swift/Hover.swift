extension SessionView {
  func updateHover(_ hit: NSView?) {
    // A nested action can own the click while its row owns hover.
    var candidate = hit
    var nextId: UInt32?
    while let view = candidate, view !== self {
      if macScrollIsLive(view) {
        nextId = nil
        break
      }
      if nextId == nil, let box = view as? SceneBoxView, box.listensHover,
        !box.isDisabled, !box.pointerEventsNone
      {
        nextId = box.nodeId
      }
      candidate = view.superview
    }
    let previous = hoveredNode
    hoveredNode = nextId
    guard previous != nextId, let session, let snapshot else { return }

    func post(_ id: UInt32?, _ event: SceneNativeEvent) -> Bool {
      guard let id, let node = snapshot.node(id), !snapshot.inert(id),
        node.flags & (SceneFlag.nativeHover | SceneFlag.disabled) == SceneFlag.nativeHover
      else { return false }
      let target = ExactSceneTarget(
        revision: snapshot.header.revision, node: id, generation: node.generation)
      return postAppNativeEvent(session, target, event.rawValue, "", snapshot)
    }
    // Deliver both edges on the same displayed revision.
    let left = post(previous, .hoverleave)
    let entered = post(nextId, .hoverenter)
    if left || entered { take() }
  }
}
