import AppKit
import QuartzCore

/// Virtualized list row subtree view recycling driven by `revision.replaces` (`LLP 1251.000`,
/// `LLP 1252` Slice 1b). Disabled automatically while VoiceOver or Switch Control is active
/// (`Exact2 Trap 9`), and bumps a monotonic `incarnation` on every adopted view so stale async
/// callbacks never act on the entering row.
typealias MacRowRecyclePlan = [(old: UInt32, new: UInt32)]
typealias MacRecycledViews = [(new: UInt32, view: NSView)]

private struct MacRowShape: Hashable {
  let kind: UInt32
  let tier: SceneTier
  let flags: UInt32

  init?(_ row: ExactSceneNode) {
    guard let type = SceneKind(rawValue: row.kind), type != .field else { return nil }
    (kind, tier) = (row.kind, type.tier(row.flags))
    flags =
      row.flags
      & (SceneFlag.pressable | SceneFlag.scrolls | SceneFlag.nativeHover | SceneFlag.fieldMultiline)
  }
}

extension SessionView {
  func prepareMacRowRecycle(_ snapshot: Snapshot, _ revision: Revision, _ removed: [UInt32])
    -> MacRowRecyclePlan
  {
    let pairs = revision.replaces
    guard !pairs.isEmpty, !removed.isEmpty, revision.header.whole == 0, rowRecycleAllowed
    else { return [] }
    return macRowRecyclePlan(
      revision.nodes, revision.children, pairs, removed,
      node: snapshot.node, oldChildren: snapshot.children)
  }

  func macRowRecyclePlan(
    _ nodes: UnsafeBufferPointer<ExactSceneNode>, _ children: UnsafeBufferPointer<UInt32>,
    _ pairs: UnsafeBufferPointer<ExactSceneReplace>, _ removed: [UInt32],
    node: (UInt32) -> ExactSceneNode?, oldChildren: (UInt32) -> [UInt32]
  ) -> MacRowRecyclePlan {
    let gone = Set(removed)
    var rows: [UInt32: ExactSceneNode] = [:]
    rows.reserveCapacity(nodes.count)
    for n in nodes where rows.updateValue(n, forKey: n.node) != nil { return [] }
    var seenOld = Set<UInt32>()
    var seenNew = Set<UInt32>()
    var result: MacRowRecyclePlan = []
    result.reserveCapacity(min(gone.count, rows.count))

    func departing(_ id: UInt32) -> MacRowShape? {
      guard gone.contains(id), !seenOld.contains(id), let n = node(id) else { return nil }
      return MacRowShape(n)
    }

    func entering(_ id: UInt32) -> (ExactSceneNode, MacRowShape)? {
      guard !seenNew.contains(id), let n = rows[id], let shape = MacRowShape(n) else { return nil }
      if let held = node(id), !(gone.contains(id) && held.generation != n.generation) {
        return nil
      }
      return (n, shape)
    }

    func adopt(_ old: UInt32, _ new: ExactSceneNode) {
      let start = Int(new.children_offset)
      let end = start + Int(new.children_count)
      guard end <= children.count else { return }
      seenOld.insert(old)
      seenNew.insert(new.node)
      result.append((old, new.node))
      guard start < end else { return }
      let prior = oldChildren(old)
      var cursor = 0
      var indexed = false
      var positions: [MacRowShape: [Int]] = [:]
      for id in children[start..<end] {
        guard cursor < prior.count else { break }
        guard let (child, shape) = entering(id) else { continue }
        if !indexed {
          if departing(prior[cursor]) == shape {
            adopt(prior[cursor], child)
            cursor += 1
            continue
          }
          // Only a mismatch needs an index. Pop in sibling order, skipping positions
          // passed by a match of another shape.
          for i in (cursor..<prior.count).reversed() {
            if let key = departing(prior[i]) { positions[key, default: []].append(i) }
          }
          indexed = true
        }
        while let i = positions[shape]?.popLast() {
          if i >= cursor && !seenOld.contains(prior[i]) {
            adopt(prior[i], child)
            cursor = i + 1
            break
          }
        }
      }
    }

    for pair in pairs {
      if let (row, shape) = entering(pair.node), departing(pair.from) == shape {
        adopt(pair.from, row)
      }
    }
    return result
  }

  func detachMacRecycledViews(_ plan: MacRowRecyclePlan) -> MacRecycledViews {
    guard !plan.isEmpty else { return [] }
    var detached: MacRecycledViews = []
    detached.reserveCapacity(plan.count)
    for (old, new) in plan {
      if hoveredNode == old { hoveredNode = nil }
      if fieldFocus?.node == old { fieldFocus = nil }
      guard let view = views.removeValue(forKey: old) else { continue }
      resetRecycledMacView(view, oldId: old, newId: new)
      detached.append((new, view))
    }
    return detached
  }

  func adoptMacRecycledViews(_ detached: MacRecycledViews) {
    for (new, view) in detached { views[new] = view }
    recycledViewCount += detached.count
  }

  private func resetRecycledMacView(_ view: NSView, oldId: UInt32, newId: UInt32) {
    MacTransitions.reset(view)
    if view.alphaValue != 1 { view.alphaValue = 1 }
    if view.isHidden { view.isHidden = false }
    switch view {
    case let box as SceneBoxView: box.resetForRecycle(newId: newId)
    case let text as SceneTextView: text.resetForRecycle()
    case _ where isMacGlyphTextView(view): resetRecycledMacGlyphText(view, snapshot, newId)
    case _ where isMacImageView(view): resetRecycledMacImage(view, newId: newId, in: snapshot)
    case _ where isMacVectorView(view): resetRecycledMacVector(view, newId: newId)
    case _ where isMacVideoView(view): resetRecycledMacVideo(view, newId: newId)
    case let scroll as SceneScrollView:
      scroll.resetForRecycle(oldId: oldId, newId: newId, host: self)
    default:
      // Only the container changes identity. Drop the child and invalidate its callbacks.
      retireMacNativeView(view)
      // The typed resets above clear appearance and accessibility on direct reuse too.
      view.appearance = nil
      view.setAccessibilityIdentifier("")
      resetRecycledMacFormControl(view, newId: newId)
    }
  }
}

// Only immutable glyph pixels are shared. Each row still owns its layer,
// accessibility label, hit testing and selection state.
@MainActor final class MacRowImages {
  private struct Key: Hashable {
    let label: MacLabel
    let inlineDark: Bool
    let ink: CGColor
    let size: CGSize
    let scale: CGFloat
    let space: CGColorSpace
  }

  private struct Slot {
    let key: Key
    let image: CGImage
    var reused = false
  }

  private var indices: [Key: Int] = [:]
  private var slots: [Slot?] = []
  private var vacant: [Int] = []
  private static let entryLimit = 128, smallCapacity = 2 * 1024 * 1024, smallLimit = 64 * 1024
  private(set) var bytes = 0
  private var smallBytes = 0, next = 0, oldest = 0
  private var recent: [Int] = []
  private var trim: Timer?
  var active: Bool {
    didSet {
      if !active { return scheduleTrim() }
      trim?.invalidate()
      trim = nil
    }
  }

  init(active: Bool = false) { self.active = active }
  deinit { trim?.invalidate() }

  private func scheduleTrim() {
    guard !active, bytes > 0 else { return }
    let delay = 2.5
    if let trim {
      trim.fireDate = Date(timeIntervalSinceNow: delay)
      return
    }
    trim = Timer.scheduledTimer(withTimeInterval: delay, repeats: false) { [weak self] _ in
      MainActor.assumeIsolated {
        guard let self else { return }
        self.trim = nil
        (self.indices, self.slots, self.vacant, self.recent) = ([:], [], [], [])
        (self.bytes, self.smallBytes, self.next, self.oldest) = (0, 0, 0, 0)
      }
    }
  }

  // Remember one-off previews without retaining their text or pixels.
  // A collision can admit a preview early. Only a full key can return pixels.
  private func seenRecently(_ key: Key) -> Bool {
    let fingerprint = key.hashValue
    if recent.contains(fingerprint) { return true }
    if recent.count < 64 {
      recent.append(fingerprint)
    } else {
      recent[oldest] = fingerprint
      oldest = (oldest + 1) % recent.count
    }
    return false
  }

  func image(
    _ label: MacLabel, _ ink: CGColor, _ size: CGSize, _ scale: CGFloat, _ space: CGColorSpace,
    inlineDark: Bool = false, admitLarge: @autoclosure () -> Bool = true, _ draw: () -> CGImage?
  ) -> CGImage? {
    let key = Key(
      label: label, inlineDark: inlineDark, ink: ink, size: size, scale: scale, space: space)
    if let index = indices[key] {
      slots[index]!.reused = true
      scheduleTrim()
      return slots[index]!.image
    }
    guard let image = draw() else { return nil }
    let cost = image.bytesPerRow * image.height
    // Keep prefetched labels that fit an average slot. Reserve larger
    // entries for the clip unless a live scroll can reveal them at once.
    if cost > Self.smallCapacity / Self.entryLimit && !admitLarge() { return image }
    let small = cost <= Self.smallLimit
    if !small {
      guard scale >= 2, cost <= 128 * 1024, seenRecently(key) else { return image }
    }
    let smallCost = small ? cost : 0

    // A larger image may need several smaller slots to leave. Keep the
    // clock moving across vacant slots and give repeated labels one pass.
    let smallBudget = Self.smallCapacity - smallCost
    while smallBytes > smallBudget || bytes + cost > 5 * 1024 * 1024
      || indices.count >= Self.entryLimit
    {
      let index = next
      next = (next + 1) % slots.count
      guard let old = slots[index] else { continue }
      let oldCost = old.image.bytesPerRow * old.image.height
      if smallBytes > smallBudget && oldCost > Self.smallLimit { continue }
      if old.reused {
        slots[index]!.reused = false
        continue
      }
      bytes -= oldCost
      if oldCost <= Self.smallLimit { smallBytes -= oldCost }
      indices.removeValue(forKey: old.key)
      slots[index] = nil
      vacant.append(index)
    }
    let index = vacant.popLast() ?? slots.count
    if index == slots.count { slots.append(nil) }
    slots[index] = Slot(key: key, image: image)
    indices[key] = index
    bytes += cost
    smallBytes += smallCost
    scheduleTrim()
    return image
  }
}
