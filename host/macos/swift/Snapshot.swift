import AppKit
import Foundation

extension Snapshot {
  func sideText(_ id: UInt32, _ table: SceneTable) -> String {
    stringBytes { exact_snapshot_side_text(raw, table.rawValue, UInt64(id), $0) }
  }

  var hasHiddenRoots: Bool { !hiddenRoots.isEmpty }

  // The document can carry all its rows through a change of top clearance.
  // Keep a single native anchor without giving each direct row a view.
  private func scrollColumn(_ id: UInt32) -> Bool {
    guard let port = UInt32(exactly: parent(id)), node(port)?.kind == SceneKind.scroll.rawValue,
      firstChild(port, only: true) == id
    else { return false }
    return childCount(id) > 1
  }

  func isAccessibilityHidden(_ id: UInt32) -> Bool {
    inert(id) || hiddenByAuthor(id)
  }

  func hiddenByAuthor(_ id: UInt32) -> Bool {
    guard hasHiddenRoots else { return false }
    var at = Int64(id)
    while at >= 0 {
      let cur = UInt32(at)
      if hiddenRoots.contains(cur) { return true }
      at = parent(cur)
    }
    return false
  }

  func tier(_ n: ExactSceneNode) -> SceneTier {
    // A native caption has a single accessible face. Child views would expose
    // its title twice or report a competing size for its image.
    if n.width == 0, n.height == 0, n.kind == SceneKind.text.rawValue || isImageSceneKind(n.kind) {
      var at = parent(n.node)
      while let owner = UInt32(exactly: at), let ancestor = node(owner) {
        if ancestor.kind == SceneKind.button.rawValue { return .nothing }
        if ancestor.width > 0 || ancestor.height > 0 { break }
        at = parent(owner)
      }
    }
    let base = baseTier(n)
    if base != .view && n.kind == SceneKind.box.rawValue {
      if MacHeaderFace.pins(n) || role(n.node) == .listbox { return .view }
      if macosHasScroll && base == .nothing && scrollColumn(n.node) { return .view }
      if macTabContainer(self, n.node) || macHasTitle(self, n.node) || appContextTarget(self, n)
        || macHasPointerTarget(self, n.node)
      {
        return .view
      }
    }
    return base
  }

  // Return the subtrees whose surviving views may inherit different accessibility.
  func apply(_ revision: Revision) throws -> [UInt32] {
    try applyRows(revision)
    let whole = revision.header.whole != 0
    var changed: [UInt32] = []
    if whole {
      hiddenRoots.removeAll()
    } else if hasHiddenRoots {
      for removal in revision.removals
      where removal.table == SceneTable.authored.rawValue
        || removal.table == SceneTable.node.rawValue
      {
        let id = UInt32(truncatingIfNeeded: removal.key)
        if hiddenRoots.remove(id) != nil { changed.append(id) }
      }
    }
    for role in revision.roles {
      if role.state & (1 << 4) != 0 {
        if hiddenRoots.insert(role.node).inserted && !whole { changed.append(role.node) }
      } else if hiddenRoots.remove(role.node) != nil {
        changed.append(role.node)
      }
    }
    return changed
  }
}
