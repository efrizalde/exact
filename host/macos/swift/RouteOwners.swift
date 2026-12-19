import AppKit

/// Reports belong to a mounted route, even when the content view is reused.
@MainActor
struct AppRouteOwners {
  private struct Allocation: Equatable {
    let size: CGSize
    let safe: NSEdgeInsets
    let cover: Bool
    let hierarchy: SheetSource.Sample

    static func == (lhs: Self, rhs: Self) -> Bool {
      lhs.size == rhs.size && NSEdgeInsetsEqual(lhs.safe, rhs.safe) && lhs.cover == rhs.cover
        && lhs.hierarchy == rhs.hierarchy
    }

    var sample: ExactOwnerSample {
      ExactOwnerSample(
        width: Float(size.width), height: Float(size.height),
        safe_area: ExactSafeAreaInsets(
          top: Float(safe.top), right: Float(safe.right),
          bottom: Float(safe.bottom), left: Float(safe.left)), cover: cover ? 1 : 0)
    }
  }

  private struct Report {
    let id: ExactContentOwnerId
    let allocation: Allocation
  }

  struct Mount {
    let generation: UInt32
    weak var pane: AppRoutePane?
  }

  var mounts: [UInt32: Mount] = [:]
  var hasMounts: Bool { !mounts.isEmpty }

  func pane(_ id: UInt32, _ generation: UInt32) -> NSView? {
    guard let mount = mounts[id], mount.generation == generation else { return nil }
    return mount.pane
  }

  func topInsetChanged(_ id: UInt32) -> Bool {
    guard let report = admitted[id], let pane = pane(id, report.id.generation) else { return false }
    return pane.safeAreaInsets.top != report.allocation.safe.top
  }

  // Before the first sheet sample the scene still carries document coordinates.
  func localOrigin(_ id: UInt32, _ generation: UInt32, _ origin: CGPoint) -> CGPoint {
    admitted[id]?.id.generation == generation ? origin : .zero
  }

  private struct Retry {
    let id: ExactContentOwnerId
    let source: Mount?
  }

  private var admitted: [UInt32: Report] = [:]
  private var pending: [UInt32: Retry] = [:]
  var clearing: Bool { pending.values.contains { $0.source == nil } }

  mutating func retainMounted(_ snapshot: Snapshot) {
    func mounted(_ id: ExactContentOwnerId) -> Bool {
      snapshot.node(id.node)?.generation == id.generation
    }
    mounts = mounts.filter { id, mount in
      mount.pane != nil && snapshot.node(id)?.generation == mount.generation
    }
    admitted = admitted.filter { mounted($0.value.id) }
    pending = pending.filter { mounted($0.value.id) }
  }

  // A skipped sample has no result. A submitted sample can return zero
  // and still change how much scroll clearance the document supplies.
  @discardableResult
  mutating func update(
    _ host: SessionView, _ id: ExactContentOwnerId, content: AppRoutePane?
  ) -> Int32? {
    guard let session = host.session, !host.retired,
      host.snapshot?.node(id.node)?.generation == id.generation
    else { return nil }
    var allocation: Allocation?
    if let content {
      guard let window = host.window, content.belongs(to: window, owner: id) else { return nil }
      let size = content.bounds.size
      let safe = content.safeAreaInsets
      guard size.width > safe.left + safe.right, size.height > safe.top + safe.bottom else {
        return nil
      }
      let cover = window.styleMask.contains(.fullSizeContentView)
      guard let hierarchy = content.source.sample(content, host, safe: safe) else { return nil }
      allocation = Allocation(size: size, safe: safe, cover: cover, hierarchy: hierarchy)
    }
    let previous = admitted[id.node]
    let last = previous?.id.generation == id.generation ? previous?.allocation : nil
    pending[id.node] = nil
    guard allocation != last else { return nil }
    let result: Int32
    if let allocation {
      var sample = allocation.sample
      result = allocation.hierarchy.submit(session, id, &sample)
    } else {
      result = exact_session_update_owner(session, id, nil)
    }
    if result == -2 {
      let source = content.map { Mount(generation: id.generation, pane: $0) }
      pending[id.node] = Retry(id: id, source: source)
    } else if result >= 0 {
      admitted[id.node] = allocation.map { Report(id: id, allocation: $0) }
      if let content { content.source.changed(content, host) }
    }
    return result
  }

  // A push can keep the old page mounted in the same pane.
  mutating func stopMeasuring(_ id: ExactContentOwnerId) {
    if pending[id.node]?.source?.generation == id.generation {
      pending[id.node] = nil
    }
  }

  // The worker can drain before AppKit delivers the next layout callback.
  // Only an explicit clear can be retried without its original pane.
  mutating func retry(_ host: SessionView) {
    for (node, request) in pending {
      pending[node] = nil
      let content: AppRoutePane?
      if let source = request.source {
        guard let current = source.pane, pane(node, source.generation) === current
        else { continue }
        content = current
      } else {
        content = nil
      }
      if update(host, request.id, content: content) == -2 { break }
    }
  }
}

final class AppRoutePane: NSView {
  override var isFlipped: Bool { true }
  fileprivate let source = SheetSource()
  var onLayout: (() -> Void)?

  var splitOwner: ExactContentOwnerId?
  weak var split: NSSplitView?

  func belongs(to document: NSWindow, owner: ExactContentOwnerId) -> Bool {
    if let splitOwner {
      return window === document && splitOwner.node == owner.node
        && splitOwner.generation == owner.generation
    }
    var parent = window?.sheetParent
    while let current = parent, current !== document { parent = current.sheetParent }
    return parent === document
  }

  override func layout() {
    super.layout()
    onLayout?()
  }
}
