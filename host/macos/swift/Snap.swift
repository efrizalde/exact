func snapshotSnapPortRow(_ snapshot: Snapshot, _ id: UInt32) -> ExactSceneSnapPort? {
  snapshot.row(id, .snapport)
}

@MainActor func snapMacScrollTarget(
  _ host: SessionView, _ id: UInt32, _ scrollView: NSView, _ proposed: CGPoint
) -> CGPoint {
  guard let scroll = scrollView as? SceneScrollView, let snapshot = host.snapshot,
    let port = snapshotSnapPortRow(snapshot, id)
  else { return proposed }
  let clip = scroll.contentView
  let inset = clip.contentInsets
  let credit = scroll.documentCredit
  // AppKit reports positions relative to the resting clip origin. Only the
  // part paid by document padding is still missing from the leading edge.
  let visible = CGRect(
    x: credit.left, y: credit.top,
    width: max(0, clip.bounds.width - inset.left - inset.right - credit.left - credit.right),
    height: max(0, clip.bounds.height - inset.top - inset.bottom - credit.top - credit.bottom))
  return snapshot.snapAreas.target(
    id, port, proposed, range: CGRect(origin: .zero, size: clip.scrollRange.size), visible: visible)
}
