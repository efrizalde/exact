import AppKit

extension PixelGrid {
  // Snap in scene coordinates before converting to the document's local space.
  @MainActor func snapRect(_ frame: CGRect, origin: CGPoint, in parent: NSView) -> CGRect {
    let rect = snapRect(frame, origin: origin)
    guard macScrollDocumentNode(parent) != nil else { return rect }
    return rect.offsetBy(dx: parent.bounds.minX, dy: parent.bounds.minY)
  }
}

@MainActor struct MacDocumentMotion {
  private var shifts: [UInt32: (delta: CGPoint, rows: [UInt32])] = [:]

  mutating func collect(
    _ host: SessionView, _ snapshot: Snapshot, _ before: ExactSceneNode,
    _ row: ExactSceneNode
  ) {
    guard
      row.kind == SceneKind.box.rawValue || row.kind == SceneKind.button.rawValue
        || row.kind == SceneKind.pressable.rawValue || row.kind == SceneKind.text.rawValue,
      let doc = host.views[row.node]?.superview, let port = macScrollDocumentNode(doc),
      snapshot.parent(row.node) == Int64(port)
    else { return }
    let delta = CGPoint(
      x: CGFloat(row.x) - CGFloat(before.x), y: CGFloat(row.y) - CGFloat(before.y))
    if (shifts[port]?.delta ?? delta) == delta {
      shifts[port, default: (delta, [])].rows.append(row.node)
    }
  }

  // Only a complete set of direct rows can move the document coordinate system.
  // Merge side-table updates afterwards so controls still receive content changes.
  func apply(
    _ host: SessionView, _ snapshot: Snapshot, _ updates: inout Set<UInt32>,
    _ sharedGrid: PixelGrid?
  ) {
    for (port, shift) in shifts {
      guard shift.rows.count > 1, snapshot.childCount(port) == shift.rows.count,
        let scroll = host.views[port], let doc = macScrollDocumentContainer(scroll),
        snapshot.node(port)?.kind == SceneKind.scroll.rawValue,
        doc.subviews.count == shift.rows.count,
        shift.rows.allSatisfy({ snapshot.parent($0) == Int64(port) })
      else { continue }
      let surface = sharedGrid ?? host.placement(port, in: snapshot).grid
      guard surface.snap(shift.delta.x) == shift.delta.x,
        surface.snap(shift.delta.y) == shift.delta.y
      else { continue }
      doc.setBoundsOrigin(
        CGPoint(x: doc.bounds.minX - shift.delta.x, y: doc.bounds.minY - shift.delta.y))
      updates.subtract(shift.rows)
      updates.insert(port)
    }
  }
}
