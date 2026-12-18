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
#if CAPTURED_SHOWN || CANVAS_FIELD_EVENTS
  struct ShownTarget {
    var target: ExactSceneTarget
    let authority: ShownAuthority
  }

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
#endif

// Borrow the C slice only until the next snapshot mutation. Callers return owned values.
@inline(__always)
private func slice<T>(_ get: (UnsafeMutablePointer<Int>) -> UnsafePointer<T>?)
  -> UnsafeBufferPointer<T>
{
  var count = 0
  let bytes = get(&count)
  return UnsafeBufferPointer(start: bytes, count: bytes == nil ? 0 : count)
}

func stringBytes(_ read: (UnsafeMutablePointer<Int>) -> UnsafePointer<UInt8>?) -> String {
  String(decoding: slice(read), as: UTF8.self)
}

final class Snapshot {
  #if CAPTURED_SHOWN || CANVAS_FIELD_EVENTS
    var authority: ShownAuthority?
    func shown(_ target: ExactSceneTarget) -> ShownTarget? {
      authority.map { ShownTarget(target: target, authority: $0) }
    }
  #endif
  let raw = exact_snapshot_create()!
  deinit { exact_snapshot_free(raw) }

  #if os(macOS)
    var hiddenRoots = Set<UInt32>()
  #endif
  #if SNAP || os(macOS)
    private(set) var snapAreas = SnapAreas()
  #endif

  private func finishApplying(_ revision: Revision, accepted: Bool) throws {
    guard accepted else {
      throw NSError(domain: stringBytes { exact_snapshot_error(raw, $0) }, code: 1)
    }
    #if SNAP || os(macOS)
      snapAreas.apply(revision)
    #endif
  }

  func applyRows(_ revision: Revision) throws {
    try finishApplying(revision, accepted: exact_snapshot_apply(raw, revision.raw))
  }

  #if DEVELOPMENT && COLOUR_SCOPES
    func applyMeasuring(_ revision: Revision, _ work: inout [Int]) throws {
      try finishApplying(
        revision, accepted: exact_snapshot_apply_measured(raw, revision.raw, &work))
    }
  #endif
  var header: ExactSceneHeader { exact_snapshot_header(raw).pointee }
  var order: [UInt32] {
    Array(slice { exact_snapshot_order(raw, $0) })
  }
  var hasModal: Bool { exact_snapshot_has_modal(raw) }
  func scrollExtent(_ id: UInt32) -> CGSize {
    var (w, h): (Float, Float) = (0, 0)
    exact_snapshot_scroll_extent(raw, id, &w, &h)
    return CGSize(width: CGFloat(w), height: CGFloat(h))
  }
  var all: [UInt32] {
    Array(slice { exact_snapshot_all(raw, $0) })
  }
  /// A node's place in the scene's order; nil for a node the scene does not show.
  func place(_ id: UInt32) -> Int? {
    let place = exact_snapshot_place(raw, id)
    return place < 0 ? nil : Int(place)
  }
  var entries: [ExactSceneEntry] {
    Array(slice { exact_snapshot_entries(raw, $0) })
  }
  func node<T: BinaryInteger>(_ id: T) -> ExactSceneNode? {
    guard let id = UInt32(exactly: id) else { return nil }
    return exact_snapshot_node(raw, id)?.pointee
  }
  func parent<T: BinaryInteger>(_ id: T) -> Int64 {
    guard let id = UInt32(exactly: id) else { return -1 }
    return exact_snapshot_parent(raw, id)
  }
  func firstChild(_ id: UInt32, only: Bool = false) -> UInt32? {
    let children = slice { exact_snapshot_children(raw, id, $0) }
    return only && children.count != 1 ? nil : children.first
  }
  func childCount(_ id: UInt32) -> Int {
    slice { exact_snapshot_children(raw, id, $0) }.count
  }
  func children(_ id: UInt32) -> [UInt32] {
    Array(slice { exact_snapshot_children(raw, id, $0) })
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
  func role(_ id: UInt32) -> SceneRole {
    SceneRole(rawValue: exact_snapshot_role(raw, id)) ?? .none
  }
  func inert(_ id: UInt32) -> Bool { exact_snapshot_inert(raw, id) }
  func acceptsTarget(_ id: UInt32, generation: UInt32) -> Bool {
    exact_snapshot_accepts_target(raw, id, generation)
  }
  func font(_ id: UInt32) -> Float? { exact_snapshot_font(raw, id)?.pointee.size }
  func row<T>(_ id: UInt32, _ table: SceneTable) -> T? {
    exact_snapshot_row(raw, table.rawValue, UInt64(id))?.assumingMemoryBound(to: T.self).pointee
  }

  #if APPEARANCE || os(macOS)
    func baseTier(_ n: ExactSceneNode) -> SceneTier {
      n.tier { table in
        guard let ptr = exact_snapshot_row(raw, table.rawValue, UInt64(n.node)) else {
          return false
        }
        guard table == .paintorder else { return true }
        let order = ptr.assumingMemoryBound(to: ExactScenePaintOrder.self).pointee
        return order.rank != 1 || order.isolated != 0
      }
    }
  #endif
}
