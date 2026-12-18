private struct MacInspector {
  var measuring: Bool { false }
  func measure() {}
  func resized(_ host: SessionView) -> Bool { false }
  func reconcile(_ host: SessionView, _ snapshot: Snapshot, changed: Bool) -> Bool { false }
  func retire() {}
}
