import Foundation

final class Revision: SceneRevision {
  let raw: UnsafeMutableRawPointer
  var header: ExactSceneHeader { exact_revision_header(raw).pointee }
  init(_ raw: UnsafeMutableRawPointer) { self.raw = raw }
  #if CANVAS
    private var combined: CanvasFrame?
    convenience init(_ frame: CanvasFrame) {
      self.init(frame.scene)
      combined = frame
    }
    deinit { if combined == nil { exact_revision_release(raw) } }
  #else
    deinit { exact_revision_release(raw) }
  #endif
  func rows(_ array: SceneArray, _ count: inout Int) -> UnsafeRawPointer? {
    exact_revision_rows(raw, array.rawValue, &count)
  }
}
func stringBytes(_ read: (UnsafeMutablePointer<Int>) -> UnsafePointer<UInt8>?) -> String {
  var count = 0
  return String(decoding: UnsafeBufferPointer(start: read(&count), count: count), as: UTF8.self)
}
#if CAPTURED_SHOWN || CANVAS_FIELD_EVENTS
  final class ShownAuthority {
    let raw: OpaquePointer
    init(_ raw: OpaquePointer) { self.raw = raw }
    deinit { exact_shown_identity_release(raw) }
    #if HREFS || ALERTS || CANVAS_FIELD_EVENTS
      func same(as other: ShownAuthority) -> Bool {
        exact_shown_identity_same(raw, other.raw)
      }
    #endif
  }
  struct ShownTarget {
    var target: ExactSceneTarget
    let authority: ShownAuthority
  }
#endif
final class Snapshot {
  #if CAPTURED_SHOWN || CANVAS_FIELD_EVENTS
    var authority: ShownAuthority?
    func shown(_ target: ExactSceneTarget) -> ShownTarget? {
      authority.map { ShownTarget(target: target, authority: $0) }
    }
  #endif
  let raw = exact_snapshot_create()!
  var header: ExactSceneHeader { exact_snapshot_header(raw).pointee }
  var order: [UInt32] {
    var n = 0
    return Array(UnsafeBufferPointer(start: exact_snapshot_order(raw, &n), count: n))
  }
  var hasModal: Bool { exact_snapshot_has_modal(raw) }
  func scrollExtent(_ id: UInt32) -> CGSize {
    var (w, h): (Float, Float) = (0, 0)
    exact_snapshot_scroll_extent(raw, id, &w, &h)
    return CGSize(width: CGFloat(w), height: CGFloat(h))
  }
  var all: [UInt32] {
    var n = 0
    return Array(UnsafeBufferPointer(start: exact_snapshot_all(raw, &n), count: n))
  }
  /// A node's place in the scene's order; nil for a node the scene does not show.
  func place(_ id: UInt32) -> Int? {
    let place = exact_snapshot_place(raw, id)
    return place < 0 ? nil : Int(place)
  }
  var nodes: [ExactSceneNode] { all.compactMap { node($0) } }
  var entries: [ExactSceneEntry] {
    var n = 0
    return Array(UnsafeBufferPointer(start: exact_snapshot_entries(raw, &n), count: n))
  }
  func node<T: BinaryInteger>(_ id: T) -> ExactSceneNode? {
    guard let id = UInt32(exactly: id) else { return nil }
    return exact_snapshot_node(raw, id)?.pointee
  }
  func parent<T: BinaryInteger>(_ id: T) -> Int64 { exact_snapshot_parent(raw, UInt32(id)) }
  func children(_ id: UInt32) -> [UInt32] {
    var n = 0
    return Array(UnsafeBufferPointer(start: exact_snapshot_children(raw, id, &n), count: n))
  }
  func subtree(_ roots: [UInt32]) -> [UInt32] {
    var (stack, seen, result) = (Array(roots.reversed()), Set<UInt32>(), [UInt32]())
    while let id = stack.popLast() {
      if node(id) != nil && seen.insert(id).inserted {
        result.append(id)
        stack.append(contentsOf: children(id).reversed())
      }
    }
    return result
  }
  func text(_ id: UInt32) -> String { stringBytes { exact_snapshot_text(raw, id, $0) } }
  func name(_ id: UInt32) -> String { stringBytes { exact_snapshot_name(raw, id, $0) } }
  func role(_ id: UInt32) -> SceneRole { SceneRole(rawValue: exact_snapshot_role(raw, id))! }
  func inert(_ id: UInt32) -> Bool { exact_snapshot_inert(raw, id) }
  func acceptsTarget(_ id: UInt32, generation: UInt32) -> Bool {
    exact_snapshot_accepts_target(raw, id, generation)
  }
  func font(_ id: UInt32) -> Float? { exact_snapshot_font(raw, id)?.pointee.size }
  #if APPEARANCE
    func tier(_ n: ExactSceneNode) -> SceneTier {
      if n.flags & SceneFlag.stickyTopHeader != 0 { return .view }
      let base = n.tier { table in
        guard let ptr = exact_snapshot_row(raw, table.rawValue, UInt64(n.node)) else {
          return false
        }
        if table == .paintorder {
          let row = ptr.assumingMemoryBound(to: ExactScenePaintOrder.self).pointee
          return row.rank != 1 || row.isolated != 0
        }
        return true
      }
      if base != .view && n.kind == SceneKind.box.rawValue {
        let p = parent(n.node)
        if p >= 0, let pn = node(p), pn.flags & SceneFlag.scrolls != 0 {
          return .view
        }
      }
      return base
    }
  #endif
  func row<T>(_ id: UInt32, _ table: SceneTable) -> T? {
    exact_snapshot_row(raw, table.rawValue, UInt64(id))?.assumingMemoryBound(to: T.self).pointee
  }
  #if SNAP
    private(set) var snapAreas = SnapAreas()
    private func updateSnapAreas(_ revision: Revision) { snapAreas.apply(revision) }
  #else
    @inline(__always) private func updateSnapAreas(_ revision: Revision) {}
  #endif
  func updateGrid(_ revision: Revision, _ scale: CGFloat, _ geometry: inout [UInt32]) {
    var count = 0
    let changed = geometry.withUnsafeBufferPointer {
      exact_snapshot_grid_update(raw, revision.raw, scale, $0.baseAddress, $0.count, &count)
    }
    if count > 0 { geometry.append(contentsOf: UnsafeBufferPointer(start: changed, count: count)) }
  }
  func pixelRect(_ box: CGRect, in parent: Int64) -> CGRect {
    let r = exact_snapshot_pixel_rect(
      raw, parent,
      ExactPixelRect(x: box.origin.x, y: box.origin.y, width: box.width, height: box.height))
    return CGRect(x: r.x, y: r.y, width: r.width, height: r.height)
  }
  func apply(_ revision: Revision) throws {
    guard exact_snapshot_apply(raw, revision.raw) else {
      throw NSError(domain: stringBytes { exact_snapshot_error(raw, $0) }, code: 1)
    }
    updateSnapAreas(revision)
  }
  #if DEVELOPMENT && COLOUR_SCOPES
    func applyMeasuring(_ revision: Revision, _ work: inout [Int]) throws {
      guard exact_snapshot_apply_measured(raw, revision.raw, &work) else {
        throw NSError(domain: stringBytes { exact_snapshot_error(raw, $0) }, code: 1)
      }
      updateSnapAreas(revision)
    }
  #endif
  deinit { exact_snapshot_free(raw) }
}
