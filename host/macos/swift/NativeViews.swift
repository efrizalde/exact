import AppKit

@MainActor func macNativeView(_ kind: UInt32, _ old: NSView?) -> NSView? {
  guard kind == SceneKind.nativeview.rawValue else { return nil }
  return old as? SceneNativeViewContainer ?? SceneNativeViewContainer(frame: .zero)
}

// A native child can choose its initial viewport when it enters a window.
// Give it the logical bounds even if the container's frame is scaled.
@MainActor func placeNewMacNativeView(
  _ view: NSView, _ frame: CGRect, _ id: UInt32, _ snapshot: Snapshot
) -> Bool {
  guard let container = view as? SceneNativeViewContainer, container.superview == nil else {
    return false
  }
  _ = placeMacView(container, frame, id, snapshot)
  container.fitChild()
  return true
}

@MainActor func configureMacNativeView(
  _ view: NSView, _ host: SessionView, _ node: ExactSceneNode, _ blocked: Bool
) throws -> Bool {
  guard let container = view as? SceneNativeViewContainer else { return false }
  container.blocked = blocked
  container.setAccessibilityIdentifier(host.testIds[node.node] ?? "")
  if let snapshot = host.snapshot {
    container.applyNativeClip(snapshot.row(node.node, .cliprect), snapshot.row(node.node, .paint))
  }
  try host.syncNativeViewFace(node.node)
  return true
}

extension SceneNativeViewContainer {
  func applyNativeClip(_ clip: ExactSceneClipRect?, _ paint: ExactScenePaint?) {
    if clipsToBounds != (clip != nil) { clipsToBounds = clip != nil }
    guard let clip else {
      if layer?.mask != nil { layer?.mask = nil }
      return
    }
    let mask = layer?.mask as? CAShapeLayer ?? CAShapeLayer()
    mask.frame = bounds
    mask.path = SceneBoxView.clipPath(clip, paint: paint)
    if let window { mask.contentsScale = macRasterScale(self, window.backingScaleFactor) }
    if layer?.mask !== mask { layer?.mask = mask }
  }
}

@MainActor func retireMacNativeView(_ view: NSView) {
  (view as? SceneNativeViewContainer)?.teardown()
}

extension SessionView {
  // A newer revision can replace the node before the first apply unwinds.
  func deferNativeView(_ container: SceneNativeViewContainer, _ id: UInt32) {
    let nonce = container.nonce
    queueNativeViewTurn(AppModuleHost.attached(to: self)) { [weak self, weak container] in
      guard let self, !retired, firstFrameTime != nil, let container,
        container.nonce == nonce, views[id] === container
      else { return }
      do {
        try syncNativeViewFace(id, accepted: true)
      } catch {
        presentRefusal(String(describing: error))
      }
    }
  }

  // A factory or setProps can emit before the current revision is acknowledged.
  // Recheck the mount when the main queue delivers it, including on row reuse.
  func deliverNativeViewEvent(nodeId: UInt32, kind: SceneNativeEvent, value: String) {
    guard let container = views[nodeId] as? SceneNativeViewContainer,
      let generation = snapshot?.node(nodeId)?.generation
    else { return }
    let nonce = container.nonce
    queueNativeViewTurn(AppModuleHost.attached(to: self)) { [weak self, weak container] in
      guard let self, !retired, let container, container.nonce == nonce else { return }
      flushPendingFocusOut()
      guard container.nonce == nonce, views[nodeId] === container else { return }
      _ = postNativeViewInput(nodeId, generation, kind, value)
    }
  }

  func postNativeViewInput(
    _ id: UInt32, _ generation: UInt32, _ kind: SceneNativeEvent, _ value: String
  ) -> Bool {
    guard !retired, let session, let snapshot, snapshot.node(id)?.generation == generation else {
      return false
    }
    let target = ExactSceneTarget(
      revision: snapshot.header.revision, node: id, generation: generation)
    guard postAppNativeEvent(session, target, kind.rawValue, value, snapshot) else { return false }
    take()
    return true
  }
}
