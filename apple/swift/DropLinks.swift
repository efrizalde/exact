import UIKit

@MainActor
func bindLinkDestination(_ host: SessionView, _ view: UIView) {
  view.addInteraction(UIDropInteraction(delegate: host))
}

#if APPEARANCE
  // A drop uses the frontmost hit. Only a touch can give a control
  // behind a scroll surface first refusal over a pan.
  func resolvingLocalDrop(_ view: UIView) -> Bool {
    LocalLinkTransfer.hitOwner.get() != nil
  }

  // nil keeps ordinary hit testing. A clipped receiver must let the window
  // continue to the sibling visible through its mask.
  func localDropHit(_ view: UIView, clipped: Bool) -> Bool? {
    guard resolvingLocalDrop(view) else { return nil }
    if clipped { return false }
    guard let box = view as? SceneBox, let host = box.host,
      LocalLinkTransfer.takesHit(host, UInt32(clamping: box.tag))
    else { return nil }
    #if VISUAL_STYLE
      return cssCanReceive(box)
    #else
      return true
    #endif
  }
#endif

extension SessionView: UIDropInteractionDelegate {
  private func localItem(_ session: UIDropSession) -> LocalLinkTransfer? {
    guard session.localDragSession != nil, session.items.count == 1 else { return nil }
    guard let item = session.items.first?.localObject as? LocalLinkTransfer, !item.ended else {
      return nil
    }
    return item
  }

  func dropInteraction(_ interaction: UIDropInteraction, canHandle session: UIDropSession) -> Bool {
    localItem(session) != nil
  }

  private func localPath(
    _ interaction: UIDropInteraction, _ session: UIDropSession, _ item: LocalLinkTransfer,
    _ scene: Snapshot
  ) -> DropPath {
    var path = DropPath()
    guard let root = interaction.view, let window = root.window else { return path }
    let point = session.location(in: window)
    var hit = LocalLinkTransfer.hitOwner.withValue(ObjectIdentifier(self)) {
      window.hitTest(point, with: nil)
    }
    guard hit?.isDescendant(of: root) == true else { return path }
    path.hitRoot = true
    // Split columns share the session viewport. A presented sheet has its own.
    let viewport = root.isDescendant(of: self) ? self : root
    let client = viewport.convert(point, from: window)
    while let view = hit {
      if view is UITextField || view is UITextView { return DropPath(hitRoot: true) }
      let id = UInt32(clamping: view.tag)
      if views[id] === view, scene.row(id, .droptarget) as ExactSceneDropTarget? != nil {
        let local = view.convert(point, from: window)
        let offset = CGPoint(x: local.x - view.bounds.minX, y: local.y - view.bounds.minY)
        path.include(
          id, scene, item, client: client, offset: offset, inside: view.bounds.contains(local))
      }
      if view === root { break }
      hit = view.superview
    }
    return path
  }

  func dropInteraction(_ interaction: UIDropInteraction, sessionDidUpdate session: UIDropSession)
    -> UIDropProposal
  {
    guard let item = localItem(session), let scene = snapshot else {
      localItem(session)?.exit(interaction)
      return UIDropProposal(operation: .forbidden)
    }
    let path = localPath(interaction, session, item, scene)
    item.propose(path, on: self, root: interaction, scene: scene)
    return UIDropProposal(operation: path.receiver == nil ? .forbidden : .copy)
  }

  func dropInteraction(_ interaction: UIDropInteraction, sessionDidExit session: UIDropSession) {
    localItem(session)?.exit(interaction)
  }

  func dropInteraction(_ interaction: UIDropInteraction, sessionDidEnd session: UIDropSession) {
    localItem(session)?.exit(interaction)
  }

  func dropInteraction(_ interaction: UIDropInteraction, performDrop session: UIDropSession) {
    guard let item = localItem(session) else { return }
    #if REPORTS
      // A scroll action can move the receiver before the next run loop turn.
      flushReports()
    #endif
    guard localItem(session) === item, let scene = snapshot else {
      item.end()?.finish()
      return
    }
    _ = item.commit(localPath(interaction, session, item, scene), on: self, scene: scene)
  }

  func postLocalDrag(_ id: UInt32, _ kind: SceneNativeEvent, _ wire: String, _ scene: Snapshot)
    -> Bool
  {
    guard let target = scene.nativeTarget(id) else { return false }
    return nativeInput(target, kind, value: wire)
  }
}
