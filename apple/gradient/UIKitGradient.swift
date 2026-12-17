import UIKit

@MainActor func syncGradient(_ host: SessionView, _ id: UInt32, _ snapshot: Snapshot) {
  guard let view = host.views[id] else { return }
  NativeGradient.configure(view, snapshot, id)
  guard let gradient = NativeGradient.current(view) else { return }
  if #available(iOS 17, *) { view.updateTraitsIfNeeded() }
  let owner = host.layers[id] ?? view.layer
  gradient.paint(
    owner, dark: view.traitCollection.userInterfaceStyle == .dark,
    bounds: owner === view.layer ? host.paintBounds(id, view) : owner.bounds)
}

@MainActor func resetGradient(_ view: UIView) {
  NativeGradient.clear(view)
}

// A controller can update its descendants after the session has refreshed.
@MainActor func refreshGradient(_ view: UIView) {
  NativeGradient.current(view)?.refresh(dark: view.traitCollection.userInterfaceStyle == .dark)
}
