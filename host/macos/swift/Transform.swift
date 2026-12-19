extension Revision {
  var macTransformNodes: some Sequence<UInt32> { transforms.lazy.map { $0.node } }
}

extension ExactSceneTransform {
  var planarAngle: CGFloat {
    CGFloat(axis_z < 0 ? -angle : angle).remainder(dividingBy: 360)
  }

  func rotatedHalf(_ size: CGSize) -> CGPoint {
    let half = CGPoint(x: size.width / 2, y: size.height / 2)
    guard angle != 0 else { return half }
    return half.applying(CGAffineTransform(rotationAngle: planarAngle * .pi / 180))
  }

  // AppKit rotates about the frame origin. Keep the transformed centre on
  // the translated layout centre for placement, split columns and animation.
  func offset(_ size: CGSize) -> CGPoint {
    let half = rotatedHalf(size)
    return CGPoint(
      x: CGFloat(tx) + size.width * (CGFloat(tx_pct) * 0.01 + 0.5) - CGFloat(scale) * half.x,
      y: CGFloat(ty) + size.height * (CGFloat(ty_pct) * 0.01 + 0.5) - CGFloat(scale) * half.y)
  }
}

func macRouteCollapsed(_ snapshot: Snapshot, _ id: UInt32) -> Bool {
  let row: ExactSceneTransform? = snapshot.row(id, .transform)
  return row?.scale == 0
}

// Consult the old snapshot before replacing it. Only a collapsed subtree
// needs to regain visibility when a transform disappears.
@MainActor func restoreMacScaleVisibility(
  _ host: SessionView, _ snapshot: Snapshot, _ revision: Revision
) {
  func restore(_ id: UInt32) {
    if let view = host.views[id], view.isHidden,
      let row: ExactSceneTransform = snapshot.row(id, .transform), row.scale == 0
    {
      view.isHidden = false
    }
  }
  if revision.header.whole != 0 {
    for id in host.views.keys { restore(id) }
  } else {
    for row in revision.transforms where row.scale != 0 { restore(row.node) }
    for removal in revision.removals where removal.table == SceneTable.transform.rawValue {
      restore(UInt32(truncatingIfNeeded: removal.key))
    }
  }
}

@MainActor func placeMacView(
  _ view: NSView, _ layout: CGRect, _ id: UInt32, _ snapshot: Snapshot
) -> Bool {
  var frame = layout
  var angle: CGFloat = 0
  if let row: ExactSceneTransform = snapshot.row(id, .transform) {
    let scale = CGFloat(row.scale)
    // Core folds the authored pivot into the centre-relative translation.
    if scale == 0 {
      // A singular bounds transform would leave stale input coordinates.
      guard !view.isHidden else { return false }
      view.isHidden = true
      return true
    }
    angle = row.planarAngle + (scale < 0 ? 180 : 0)
    let offset = row.offset(layout.size)
    frame.origin.x += offset.x
    frame.origin.y += offset.y
    frame.size.width *= abs(scale)
    frame.size.height *= abs(scale)
  }
  // AppKit converts drawing, input and accessibility through the same bounds.
  // Restore the logical size when a transform disappears or a row is recycled.
  // AppKit reads the angle back from its affine matrix.
  let difference = (view.frameRotation - angle).remainder(dividingBy: 360)
  let rotated = abs(difference) > 16 * max(abs(angle), 1).ulp
  guard rotated || view.frame != frame || view.bounds.size != layout.size else {
    return false
  }
  if view.bounds.size != layout.size && !view.bounds.isEmpty {
    MacTransitions.settleScale(view)
  }
  if rotated { view.frameRotation = angle }
  if view.frame != frame { view.frame = frame }
  if view.bounds.size != layout.size { view.setBoundsSize(layout.size) }
  return true
}
