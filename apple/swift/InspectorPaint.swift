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
  refreshInspectorCards(host, row?.scroll ?? 0, force: false)
  if old.route != route {
    if old.route != 0 { host.style(old.route) }
    if route != 0 { host.style(route) }
  }
  if old.scroll != scroll {
    if old.scroll != 0 { host.style(old.scroll) }
    if scroll != 0 { host.style(scroll) }
  }
}

// In a sheet the controller owns the bands outside the safe rectangle.
// Only the compiler's solid page background continues through them.
@MainActor func paintInspectorSheet(_ host: SessionView, _ id: UInt32) {
  guard let entry = host.entryByNode[id], entry.modal_group != 0,
    entry.presentation == ScenePresentation.sheet.rawValue
      || entry.presentation == ScenePresentation.inspector.rawValue,
    let row = host.chrome(id), row.implicit_backgrounds & 1 != 0,
    host.modals.inspectorFills.route != id,
    let content = host.controllers[entry.visit]?.viewIfLoaded
  else { return }
  var color: UIColor = .systemBackground
  if let layer = host.layers[id] ?? host.views[id]?.layer,
    !layer.isHidden, layer.opacity == 1, layer.cornerRadius == 0, layer.mask == nil,
    let fill = layer.backgroundColor, fill.alpha == 1
  {
    color = UIColor(cgColor: fill)
  }
  if content.backgroundColor != color { content.backgroundColor = color }
}

@inline(__always) private func refreshInspectorCards<T: UIView>(_: T, _: UInt32, force: Bool) {}
