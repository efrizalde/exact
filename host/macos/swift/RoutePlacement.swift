import AppKit

extension SessionView {
  func reportRoute(
    _ id: ExactContentOwnerId, content: AppRoutePane?
  ) {
    guard let status = routeOwners.update(self, id, content: content),
      !macCoreOffMain
    else { return }
    if status > 0 {
      take()
    } else if status == 0 {
      refreshNavigationInsets(self, route: id.node)
    }
  }

  func attachRoute(_ id: ExactContentOwnerId, to pane: AppRoutePane) -> Bool {
    guard !retired, let snapshot, let window, let page = views[id.node],
      snapshot.node(id.node)?.generation == id.generation,
      snapshot.entries.contains(where: {
        $0.node == id.node
          && (pane.splitOwner == nil ? $0.modal_group != 0 : $0.modal_group == 0 && $0.column > 0)
      })
    else { return false }
    if let current = routeOwners.pane(id.node, id.generation), current !== pane { return false }
    guard pane.belongs(to: window, owner: id) else { return false }
    let old = placement(id.node, in: snapshot)
    routeOwners.mounts[id.node] = .init(generation: id.generation, pane: pane)
    placeRoute(page, id.node, snapshot, from: old)
    return true
  }

  func detachRoute(_ id: ExactContentOwnerId, from pane: AppRoutePane) -> Bool {
    guard !retired, let snapshot, let page = views[id.node],
      snapshot.node(id.node)?.generation == id.generation,
      routeOwners.pane(id.node, id.generation) === pane
    else { return false }
    let old = placement(id.node, in: snapshot)
    routeOwners.mounts[id.node] = nil
    placeRoute(page, id.node, snapshot, from: old)
    return true
  }

  // A change of window can leave every measurement unchanged.
  private func placeRoute(
    _ page: NSView, _ id: UInt32, _ snapshot: Snapshot, from old: MacPlacement
  ) {
    let (parent, frame, origin, grid) = placement(id, in: snapshot)
    if page.superview !== parent {
      MacInspector.move(page, to: parent, id: id, in: snapshot)
      keyViewLoopDirty = true
    }
    _ = placeMacView(page, grid.snapRect(frame, origin: origin, in: parent), id, snapshot)
    let x = origin.x - old.origin.x
    let y = origin.y - old.origin.y
    if old.grid.scale != grid.scale || grid.snap(x) != x || grid.snap(y) != y {
      resnapDescendants(id, in: snapshot)
    }
  }
}
