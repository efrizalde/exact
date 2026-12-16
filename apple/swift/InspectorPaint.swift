import UIKit

@MainActor func adjustInspectorPaint(
  _ host: SessionView, _ id: UInt32, _ paint: inout ExactScenePaint
) {
  let fills = host.modals.inspectorFills
  if id != 0 && (id == fills.route || id == fills.scroll) {
    paint.background_light = 0
    paint.background_dark = 0
  }
}

@MainActor func refreshInspectorPaint(
  _ host: SessionView, _ panel: UINavigationController, _ entry: ExactSceneEntry?
) {
  let old = host.modals.inspectorFills
  let owner = ObjectIdentifier(panel)
  // A new column can attach before the old one releases its visit.
  guard entry != nil || old.owner == owner else { return }
  let row = entry.flatMap { host.chrome($0.node) }
  let flags = row?.implicit_backgrounds ?? 0
  let route = flags & 1 != 0 ? entry?.node ?? 0 : 0
  let scroll = flags & 2 != 0 ? row?.scroll ?? 0 : 0
  // The controller can change without a paint delta. Reuse the current scene's
  // colors and paint only the surfaces whose ownership has changed.
  host.modals.inspectorFills = (entry == nil ? nil : owner, route, scroll)
  if old.route != route {
    if old.route != 0 { host.style(old.route) }
    if route != 0 { host.style(route) }
  }
  if old.scroll != scroll {
    if old.scroll != 0 { host.style(old.scroll) }
    if scroll != 0 { host.style(scroll) }
  }
}
