struct ExactSceneScrollPosition {
  var node, axes: UInt32
  var left, top: Float
}

enum SceneKind: UInt32 { case scroll }
struct Node { let node, kind, generation: UInt32 }
final class Snapshot {
  var position: ExactSceneScrollPosition?
  func row(_ id: UInt32, _ table: SceneTable) -> ExactSceneScrollPosition? { position }
  func node(_ id: UInt32) -> Node? {
    Node(node: id, kind: SceneKind.scroll.rawValue, generation: 1)
  }
}
