import AppKit

@MainActor
func isLocalDropHit(_ box: SceneBoxView) -> Bool {
  guard LocalLinkTransfer.hitOwner.get() != nil, let host = box.enclosingSessionView() else {
    return false
  }
  return LocalLinkTransfer.takesHit(host, box.nodeId)
}

extension SessionView {
  // AppKit supplies window coordinates. Conversion through the actual views
  // accounts for flipped coordinates, enclosing scroll views and the toolbar.
  func localLinkDrop(_ sender: NSDraggingInfo, commit: Bool) -> Bool? {
    guard let source = sender.draggingSource as? LinkSource, let item = source.localTransfer
    else { return nil }
    guard !item.ended, let root = activePointerRoot(in: sender.draggingDestinationWindow)
    else { return false }
    func leave() {
      if commit {
        item.end()?.finish()
      } else {
        item.preview?.finish()
      }
    }
    // The last clip movement can still be waiting for the run loop. Its action
    // chooses the insertion slot and can replace the scene under the pointer.
    guard session != nil, sender.draggingSourceOperationMask.contains(.copy),
      !commit || flushAppScrollReports(self, beforeDrop: true),
      !item.ended, activePointerRoot(in: sender.draggingDestinationWindow) === root,
      session != nil, let scene = snapshot
    else {
      leave()
      return false
    }
    let point = sender.draggingLocation
    let client = root.convert(point, from: nil)
    var hit = LocalLinkTransfer.hitOwner.withValue(ObjectIdentifier(self)) {
      contentHit(at: point)
    }
    var path = DropPath(hitRoot: hit != nil)
    while let current = hit, current !== root {
      if macFieldNodeId(current) != nil {
        leave()
        return nil
      }
      let owner =
        (current as? SceneBoxView)?.nodeId
        ?? macScrollDocumentContainer(current).flatMap(macScrollDocumentNode)
      if let id = owner, views[id] === current,
        scene.row(id, .droptarget) as ExactSceneDropTarget? != nil
      {
        let local = current.convert(point, from: nil)
        let bounds = current.bounds
        let offset = NSPoint(
          x: local.x - bounds.minX,
          y: current.isFlipped ? local.y - bounds.minY : bounds.maxY - local.y)
        path.include(
          id, scene, item, client: client, offset: offset, inside: bounds.contains(local))
      }
      hit = current.superview
    }
    if commit {
      let taken = item.commit(path, on: self, scene: scene)
      return path.hasReceiver ? taken : nil
    }
    item.propose(path, on: self, root: root, scene: scene)
    return path.hasReceiver ? path.receiver != nil : nil
  }

  func exitLocalDrag(_ sender: NSDraggingInfo?) {
    // Entering a registered spring link also exits the window destination.
    // Let that handoff update the existing path before treating it as an exit.
    guard let root = sender?.draggingDestinationWindow?.contentView,
      let item = (sender?.draggingSource as? LinkSource)?.localTransfer
    else { return }
    (item.preview as? LinkPreview)?.exitAfterHandoff(from: root)
  }

  func postLocalDrag(_ id: UInt32, _ kind: SceneNativeEvent, _ wire: String, _ scene: Snapshot)
    -> Bool
  {
    guard let session, !retired, let node = scene.node(id) else { return false }
    let target = ExactSceneTarget(
      revision: scene.header.revision, node: id, generation: node.generation)
    guard postAppNativeEvent(session, target, kind.rawValue, wire, scene) else { return false }
    take()
    return true
  }
}
