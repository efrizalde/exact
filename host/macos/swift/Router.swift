import AppKit
import Foundation

/// Entries are keyed by visit. A route needs a view even when its root has no
/// paint, so AppKit can hide every descendant while retaining local state.
final class AppRouteRoots {
  private var nodes = Set<UInt32>()
  private struct ReturnFocus {
    let page: UInt32
    let generation: UInt32
    let target: UInt32
    let targetGeneration: UInt32
  }
  private var coveredFocus: [UInt32: ReturnFocus] = [:]
  private var returning: ReturnFocus?

  @MainActor func restoreFocus(_ host: SessionView) {
    guard let focus = returning, !host.retired, !host.routeSheets.transitioning,
      !waitingForDialog(host)
    else {
      return
    }
    returning = nil
    guard let snapshot = host.snapshot, visible.contains(focus.page),
      snapshot.node(focus.page)?.generation == focus.generation,
      snapshot.node(focus.target)?.generation == focus.targetGeneration,
      let root = host.views[focus.page], let view = host.views[focus.target],
      view.isDescendant(of: root), let owner = root.window,
      owner === macInputWindow(host),
      owner.firstResponder === owner || owner.firstResponder === host
    else { return }
    host.focusMacNodeById(focus.target, notifyEngine: false)
  }

  private(set) var visible = Set<UInt32>()
  private(set) var toolbarRoutes = Set<UInt32>()
  private(set) var showBack = false
  private(set) var backRoute: UInt32?

  func contains(_ node: UInt32) -> Bool { nodes.contains(node) }

  @MainActor func update(
    _ host: SessionView, _ snapshot: Snapshot, _ revision: Revision
  ) -> Set<UInt32> {
    update(
      host, snapshot, entriesChanged: revision.header.whole != 0 || !revision.entries.isEmpty,
      removals: revision.removals)
  }

  @MainActor func update(
    _ host: SessionView, _ snapshot: Snapshot, entriesChanged: Bool,
    removals: UnsafeBufferPointer<ExactSceneRemoval>
  ) -> Set<UInt32> {
    // A delta replacing a generation must remove the old node, even if its entry is unchanged.
    guard
      entriesChanged
        || removals.contains(where: { row in
          row.table == SceneTable.entry.rawValue
            || (row.table == SceneTable.node.rawValue
              && nodes.contains(UInt32(truncatingIfNeeded: row.key)))
        })
    else { return [] }
    let entries = snapshot.entries
    let before = visible
    select(entries, sheets: host.routeSheets) { page in
      guard before.contains(page), let root = host.views[page],
        let target = host.activeFocusedMacNodeId(), let view = host.views[target],
        view.isDescendant(of: root), let node = snapshot.node(target),
        let parent = snapshot.node(page)
      else { return }
      coveredFocus[page] = ReturnFocus(
        page: page, generation: parent.generation, target: target, targetGeneration: node.generation
      )
    }
    for page in visible where !before.contains(page) {
      if let focus = coveredFocus.removeValue(forKey: page) { returning = focus }
    }
    host.routeOwners.retainMounted(snapshot)
    let next = Set(entries.map(\.node).filter { $0 != 0 })
    let changed = nodes.symmetricDifference(next)
    nodes = next
    for id in changed where !next.contains(id) {
      coveredFocus[id] = nil
      host.views[id]?.isHidden = false
    }
    return changed
  }

  // A split shows one page per column,
  // but the window has a single toolbar for its foreground stack.
  private func select(
    _ entries: [ExactSceneEntry], sheets: AppRouteSheets, covering: (UInt32) -> Void
  ) {
    struct SlotKey: Hashable {
      let outlet: UInt32
      let column: UInt32
    }
    struct Stack {
      let top: UInt32
      let pushed: Bool
    }
    let tabbed = entries.contains { entryPresentedStack($0) != 0 }
    var columns: [SlotKey: UInt32] = [:]
    var stacks: [UInt32: Stack] = [:]
    var modals: [UInt32: [ExactSceneEntry]] = [:]
    for e in entries where !tabbed || entryPresentedStack(e) != 0 {
      if e.modal_group == 0 {
        columns[SlotKey(outlet: e.outlet, column: e.column)] = e.node
        if e.column != 3 {
          stacks[e.outlet] = Stack(top: e.node, pushed: stacks[e.outlet] != nil)
        }
      } else {
        modals[e.modal_group, default: []].append(e)
      }
    }
    let groups = modals.keys.sorted().compactMap { modals[$0] }
    let firstSheet = sheets.prepare(groups)
    visible = Set(columns.values)
    var previous: UInt32?
    for pages in groups {
      guard let root = pages.first, let top = pages.last else { continue }
      let inDocument = firstSheet.map { root.modal_group < $0 } ?? true
      if root.presentation == ScenePresentation.fullscreen.rawValue {
        // Hide the previous content even when the new page is transparent.
        if inDocument {
          for page in visible { covering(page) }
          visible.removeAll()
        } else if let previous {
          covering(previous)
          visible.remove(previous)
        }
      }
      if inDocument {
        stacks = [root.modal_group: Stack(top: top.node, pushed: pages.count > 1)]
      }
      visible.insert(top.node)
      previous = top.node
    }
    visible.remove(0)
    toolbarRoutes = Set(stacks.values.map(\.top))
    let pushed = stacks.values.filter(\.pushed)
    showBack = !pushed.isEmpty
    backRoute = pushed.count == 1 ? pushed.first?.top : nil
  }
}

extension SessionView {
  /// Sync hidden state of non-top entry subtrees so route pushes/tabs mount only the active screen
  /// while preserving offscreen tab state cleanly without detaching views (`Exact2 Trap 23`).
  func syncEntryVisibility(in snapshot: Snapshot) {
    let entries = snapshot.entries
    guard !entries.isEmpty else { return }
    let active = routeRoots.visible
    for e in entries where e.node != 0 {
      guard let view = views[e.node] else { continue }
      let hide = !active.contains(e.node) || macRouteCollapsed(snapshot, e.node)
      if view.isHidden != hide { view.isHidden = hide }
    }
  }

  func performNavigationBack() -> Bool {
    guard let session, !routeSheets.transitioning else { return false }
    let button = appToolbarBack(self)
    let generation = button.flatMap { snapshot?.node($0.id)?.generation }
    flushPendingFocusOut()
    guard self.session == session else { return false }
    if let button {
      guard let generation, let current = appToolbarBack(self), current.id == button.id,
        current.enabled, snapshot?.node(button.id)?.generation == generation
      else { return false }
      // Confirming marked text can disable or remove Back. A worker may
      // publish that change later, so this invocation only confirms the edit.
      guard prepareAppBackEdit(self) else { return false }
      if finishAppFieldComposition(self) { return true }
    }
    guard postAppBack(session) else { return false }
    take()
    return true
  }
}
