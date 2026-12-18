// Capture only the affected owners before the snapshot advances. A generation
// change can reuse a position row without sending it again.
struct ScrollPositionWrites {
  private let snapshot: Snapshot
  private var before: [UInt32: ExactSceneScrollPosition?] = [:]

  init(_ revision: Revision, _ snapshot: Snapshot, replacing ids: [UInt32]? = nil) {
    self.snapshot = snapshot
    for row in revision.scroll_positions {
      before.updateValue(snapshot.row(row.node, .scrollposition), forKey: row.node)
    }
    if let ids {
      for id in ids where before.keys.contains(id) { before.updateValue(nil, forKey: id) }
    } else {
      for node in revision.nodes
      where node.kind == SceneKind.scroll.rawValue
        && snapshot.node(node.node)?.generation != node.generation
      {
        before.updateValue(nil, forKey: node.node)
      }
    }
  }

  var writes: [ExactSceneScrollPosition] {
    before.compactMap { id, old in
      guard var row: ExactSceneScrollPosition = snapshot.row(id, .scrollposition) else {
        return nil
      }
      if let old, old.axes & 1 != 0 && old.left == row.left { row.axes &= ~1 }
      if let old, old.axes & 2 != 0 && old.top == row.top { row.axes &= ~2 }
      return row.axes == 0 ? nil : row
    }
  }
}

extension ExactSceneScrollPosition {
  func target(from current: CGPoint, in range: CGRect) -> CGPoint {
    var point = current
    if axes & 1 != 0 { point.x = range.minX + min(range.width, max(0, CGFloat(left))) }
    if axes & 2 != 0 { point.y = range.minY + min(range.height, max(0, CGFloat(top))) }
    return point
  }
}
