// A host's reading of a revision through the generated reader: the tree from its roots, then
// its removals. `swift_reader.rs` builds this as a library and hands it a live revision with
// the C functions that read it.
import Foundation

public typealias Header = @convention(c) (UnsafeRawPointer?) -> UnsafePointer<ExactSceneHeader>?
public typealias Rows =
  @convention(c) (UnsafeRawPointer?, UInt32, UnsafeMutablePointer<Int>?) -> UnsafeRawPointer?

struct Held: SceneRevision {
  let raw: UnsafeRawPointer
  let read: Rows
  func rows(_ array: SceneArray, _ count: inout Int) -> UnsafeRawPointer? {
    read(raw, array.rawValue, &count)
  }
}

@_cdecl("exact_read_revision")
public func readRevision(
  _ raw: UnsafeRawPointer, _ header: Header, _ read: Rows,
  _ out: UnsafeMutablePointer<UInt8>, _ capacity: Int
) -> Int {
  let r = Held(raw: raw, read: read)
  let nodes = Dictionary(uniqueKeysWithValues: r.nodes.map { ($0.node, $0) })
  let texts = Dictionary(
    uniqueKeysWithValues: r.texts.map {
      ($0.node, sceneString(r.utf8, $0.text_offset, $0.text_count))
    })
  var lines: [String] = []
  func checkTier(
    _ kind: SceneKind, _ flags: UInt32, _ row: SceneTable?, _ expected: SceneTier,
    _ probes: Int? = nil
  ) {
    var node = ExactSceneNode()
    node.kind = kind.rawValue
    node.flags = flags
    var reads = 0
    let tier = node.tier { table in
      reads += 1
      return row == table
    }
    if tier != expected || (probes != nil && probes != reads) {
      lines.append("\(kind) reached \(tier) after \(reads) table reads")
    }
  }
  checkTier(.text, 0, nil, .view, 0)
  checkTier(.box, SceneFlag.focusable, nil, .view, 0)
  checkTier(.box, 0, .paint, .view, 1)
  checkTier(.box, 0, .paintorder, .view, 2)
  checkTier(.box, 0, nil, .nothing)
  var text = ExactSceneText()
  var paint = ExactScenePaint()
  if withUnsafePointer(to: &text, { SceneTable.text.raisesTier($0) })
    || !withUnsafePointer(to: &paint, { SceneTable.paint.raisesTier($0) })
    || SceneTable.paintorder.raisesTier(nil)
  {
    lines.append("Only present rows from raising tables can raise a tier")
  }
  var order = ExactScenePaintOrder()
  for (rank, isolated, raises) in [(1, 0, false), (4, 0, true), (1, 1, true)] {
    order.rank = Int64(rank)
    order.isolated = UInt32(isolated)
    let active = withUnsafePointer(to: &order) { SceneTable.paintorder.raisesTier($0) }
    if active != raises { lines.append("Unexpected paint order tier for \(rank), \(isolated)") }
  }
  func visit(_ id: UInt32, _ depth: Int) {
    let pad = String(repeating: "  ", count: depth)
    guard let n = nodes[id] else { return lines.append(pad + "\(id) has no record") }
    lines.append(pad + "\(id) \(texts[id] ?? "")")
    r.children[Int(n.children_offset)..<Int(n.children_offset + n.children_count)].forEach {
      visit($0, depth + 1)
    }
  }
  r.children[0..<Int(header(raw)!.pointee.roots)].forEach { visit($0, 0) }
  r.removals.forEach { lines.append("removes \($0.key) from \(SceneTable(rawValue: $0.table)!)") }
  let bytes = Array(lines.joined(separator: "\n").utf8)
  out.update(from: bytes, count: min(bytes.count, capacity))
  return bytes.count
}
