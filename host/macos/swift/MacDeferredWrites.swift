// A gesture or an inert ancestor can outlive the view that requested a position.
struct MacDeferredWrites {
  final class Write {
    let generation, axes: UInt32

    init(_ generation: UInt32, _ axes: UInt32) {
      self.generation = generation
      self.axes = axes
    }
  }

  private(set) var views: NSMapTable<SceneScrollView, Write>?

  subscript(_ scroll: SceneScrollView) -> Write? { views?.object(forKey: scroll) }

  mutating func hold(_ scroll: SceneScrollView, generation: UInt32, axes: UInt32) {
    if views == nil { views = .weakToStrongObjects() }
    views?.setObject(Write(generation, axes), forKey: scroll)
  }

  func remove(_ scroll: SceneScrollView) { views?.removeObject(forKey: scroll) }

  @MainActor func resume(_ scroll: SceneScrollView) {
    guard let write = self[scroll], !scroll.isLiveScrolling,
      let host = scroll.host, let snapshot = host.snapshot, !snapshot.inert(scroll.nodeId)
    else { return }
    remove(scroll)
    guard host.views[scroll.nodeId] === scroll,
      snapshot.node(scroll.nodeId)?.generation == write.generation
    else { return }
    ScrollPositionWrites.move(scroll, write.axes)
    scroll.reportResumedClip()
  }
}
