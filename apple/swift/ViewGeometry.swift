import UIKit

// The readable guide and the readable layout region can differ on the same
// view. Keep empty guide frames and subtract the moving bounds of a scroll view.
@MainActor func readableGuideInsets(_ view: UIView) -> ExactSafeAreaInsets {
  let frame = view.readableContentGuide.layoutFrame
  let bounds = view.bounds
  return ExactSafeAreaInsets(
    top: Float(max(0, frame.minY - bounds.minY)),
    right: Float(max(0, bounds.maxX - frame.maxX)),
    bottom: Float(max(0, bounds.maxY - frame.maxY)),
    left: Float(max(0, frame.minX - bounds.minX)))
}

// Use the same settled revision as scroll geometry. Reading a view never
// writes a margin, changes its constraints or requests a layout pass.
@MainActor func sampleViewGeometry(_ host: SessionView) -> Bool {
  guard let session = host.session, host.acknowledgement == nil,
    let revision = host.snapshot?.header.revision
  else { return false }
  var changed = false
  var cursor = 0
  var id = ExactContentOwnerId()
  while true {
    let fields = exact_session_next_view_geometry(session, &cursor, &id)
    guard fields != 0 else { break }
    guard host.snapshot?.node(id.node)?.generation == id.generation else { continue }
    guard let view = host.views[id.node], view.window != nil else {
      if exact_session_update_view_geometry(session, revision, id, nil, nil) > 0 {
        changed = true
      }
      continue
    }
    var regions = fields & 1 == 0 ? ExactLayoutRegions() : FoldHost.sampleRegions(of: view)
    let result: Int32
    if fields & 2 != 0 {
      var guide = readableGuideInsets(view)
      result = exact_session_update_view_geometry(session, revision, id, &regions, &guide)
    } else {
      result = exact_session_update_view_geometry(session, revision, id, &regions, nil)
    }
    if result > 0 { changed = true }
  }
  return changed
}
