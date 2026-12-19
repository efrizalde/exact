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

struct MaskedHeld: SceneRevision {
  let held: Held
  let tableMask: UInt64
  let probe: () -> Void

  func rows(_ array: SceneArray, _ count: inout Int) -> UnsafeRawPointer? {
    probe()
    return held.rows(array, &count)
  }
}

@_cdecl("exact_check_revision_parity")
public func checkRevisionParity(
  _ raw: UnsafeRawPointer, _ header: Header, _ read: Rows,
  _ out: UnsafeMutablePointer<UInt8>, _ capacity: Int
) -> Int {
  let unmasked = Held(raw: raw, read: read)
  let hdr = header(raw)!
  let mask = sceneTableMask(hdr.pointee.tables)
  var reads = 0
  let masked = MaskedHeld(held: unmasked, tableMask: mask) { reads += 1 }
  var failures: [String] = []
  let presented = masked.presented
  let presentedReads = reads
  reads = 0
  let raising = masked.raising
  let raisingReads = reads
  if presented != unmasked.presented || raising != unmasked.raising {
    failures.append("Masked and full scans produced different node IDs")
  }
  if sceneLiveTables(hdr) != (hdr.pointee.whole != 0 ? mask : ~0) || sceneTableMask(0) != ~0 {
    failures.append("A delta or unknown mask cannot exclude retained rows")
  }
  let sample = Array("hi 🚀 한글".utf8)
  sample.withUnsafeBufferPointer { buf in
    if !sceneString(buf, 0, 0).isEmpty || !sceneString(buf, 3, 0).isEmpty {
      failures.append("sceneString non-empty on zero count")
    }
    if sceneString(buf, 0, UInt32(buf.count)) != "hi 🚀 한글" {
      failures.append("sceneString UTF-8 mismatch")
    }
  }
  var paint = ExactScenePaint()
  var order = ExactScenePaintOrder()
  var box = ExactSceneNode()
  box.kind = SceneKind.box.rawValue
  let paintBit: UInt64 = 1 << SceneTable.paint.rawValue
  let orderBit: UInt64 = 1 << SceneTable.paintorder.rawValue
  var probes = 0
  let plainWhole = box.tier(activeTables: paintBit) { _ in
    probes += 1
    return nil
  }
  if plainWhole != .nothing || probes != 1 {
    failures.append("activeTables probed \(probes) times instead of 1")
  }
  let paintedWhole = withUnsafePointer(to: &paint) { ptr in
    box.tier(activeTables: paintBit) { $0 == .paint ? UnsafeRawPointer(ptr) : nil }
  }
  let paintedFallback = withUnsafePointer(to: &paint) { ptr in
    box.tier(activeTables: ~0) { $0 == .paint ? UnsafeRawPointer(ptr) : nil }
  }
  if paintedWhole != .view || paintedFallback != .view {
    failures.append("painted box tier mismatch")
  }
  for (rank, isolated, expected) in [(1, 0, SceneTier.nothing), (4, 0, .view), (1, 1, .view)] {
    order.rank = Int64(rank)
    order.isolated = UInt32(isolated)
    let gotWhole = withUnsafePointer(to: &order) { ptr in
      box.tier(activeTables: orderBit) { $0 == .paintorder ? UnsafeRawPointer(ptr) : nil }
    }
    let gotFallback = withUnsafePointer(to: &order) { ptr in
      box.tier(activeTables: ~0) { $0 == .paintorder ? UnsafeRawPointer(ptr) : nil }
    }
    if gotWhole != expected || gotFallback != expected {
      failures.append("paintorder tier mismatch for (\(rank), \(isolated))")
    }
  }
  if hdr.pointee.whole != 0 {
    let nodes = unmasked.nodes
    let ids: [UInt32] = [4, 99, 2]
    let found = ids.withUnsafeBufferPointer { buffer in
      sceneNodes({
        $0.pointee = buffer.count
        return buffer.baseAddress
      }) { id in
        nodes.firstIndex { $0.node == id }.map { nodes.baseAddress!.advanced(by: $0) }
      }
    }
    if found.map(\.node) != [4, 2] { failures.append("Snapshot node order or missing ID") }
    var hidden = Set<UInt32>(1...80)
    let before = hidden.capacity
    let changes = sceneApplyHiddenRoots(masked, hdr, into: &hidden)
    if !hidden.isEmpty || !changes.isEmpty || hidden.capacity >= before {
      failures.append("Whole reset retained hidden roots or their storage")
    }
  } else if unmasked.removals.first?.table == SceneTable.node.rawValue {
    var hidden = Set<UInt32>(minimumCapacity: 80)
    hidden.formUnion([3, 4])
    let before = hidden.capacity
    let changes = sceneApplyHiddenRoots(masked, hdr, into: &hidden)
    if hidden != [4] || changes != [3] || hidden.capacity >= before {
      failures.append(
        "Partial drain left \(hidden) in \(hidden.capacity) of \(before) slots, changed \(changes)")
    }
  } else if mask & SceneTable.authoredBit != 0 {
    var hidden = Set<UInt32>()
    let changes = sceneApplyHiddenRoots(masked, hdr, into: &hidden)
    if hidden != [2] || changes != [2] { failures.append("Authored hidden state was lost") }
  }
  let summary =
    failures.isEmpty
    ? "presented=\(presented)/\(presentedReads) raising=\(raising)/\(raisingReads)"
    : failures.joined(separator: "; ")
  let bytes = Array(summary.utf8)
  out.update(from: bytes, count: min(bytes.count, capacity))
  return bytes.count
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
