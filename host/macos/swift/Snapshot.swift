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
    guard let port = UInt32(exactly: exact_snapshot_parent(raw, id)),
      exact_snapshot_node(raw, port)?.pointee.kind == SceneKind.scroll.rawValue,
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
      at = exact_snapshot_parent(raw, cur)
    }
    return false
  }

  func tier(_ n: ExactSceneNode) -> SceneTier {
    // A native caption has a single accessible face. Child views would expose
    // its title twice or report a competing size for its image.
    if n.width == 0, n.height == 0, n.kind == SceneKind.text.rawValue || isImageSceneKind(n.kind) {
      var at = exact_snapshot_parent(raw, n.node)
      while let owner = UInt32(exactly: at), let ancestor = exact_snapshot_node(raw, owner)?.pointee
      {
        if ancestor.kind == SceneKind.button.rawValue { return .nothing }
        if ancestor.width > 0 || ancestor.height > 0 { break }
        at = exact_snapshot_parent(raw, owner)
      }
    }
    let isBox = n.kind == SceneKind.box.rawValue
    if n.tier == .view || (isBox && MacHeaderFace.pins(n)) { return .view }
    let live = liveTables
    let base = baseTier(n, live)
    if base != .view && isBox {
      if live & SceneTable.authoredBit != 0 {
        let role = role(n.node)
        if role == .listbox || macTabContainer(role) { return .view }
      }
      if macosHasScroll && base == .nothing && scrollColumn(n.node) { return .view }
      if (live & SceneTable.advisoryTitleBit != 0 && macHasTitle(self, n.node))
        || ((n.flags & SceneFlag.nativeContextMenu != 0 || live & SceneTable.contextMenuBit != 0)
          && appContextTarget(self, n))
        || (live & SceneTable.pointerTargetBit != 0 && macHasPointerTarget(self, n.node))
      {
        return .view
      }
    }
    return base
  }

  // Return the subtrees whose surviving views may inherit different accessibility.
  func apply(_ revision: Revision) throws -> [UInt32] {
    try applyRows(revision)
    return sceneApplyHiddenRoots(
      revision, exact_revision_header(revision.raw)!, into: &hiddenRoots)
  }
}
