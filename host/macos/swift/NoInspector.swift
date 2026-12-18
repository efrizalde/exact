private struct MacInspector {
  var measuring: Bool { false }
  @MainActor static func move(_ page: NSView, to parent: NSView, id: UInt32, in scene: Snapshot) {
    parent.addSubview(page)
  }
  func measure() {}
  func resized(_ host: SessionView) -> Bool { false }
  func reconcile(_ host: SessionView, _ snapshot: Snapshot, changed: Bool) -> Bool { false }
  func retire() {}
}
