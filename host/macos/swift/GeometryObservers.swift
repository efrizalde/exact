import AppKit

class SessionViewBase: NSView {
  let geometryObservers = MacGeometryObservers()

  override func setFrameSize(_ newSize: NSSize) {
    let previous = bounds.size
    super.setFrameSize(newSize)
    viewportChanged(from: previous)
  }

  override func setBoundsSize(_ newSize: NSSize) {
    let previous = bounds.size
    super.setBoundsSize(newSize)
    viewportChanged(from: previous)
  }

  private func viewportChanged(from previous: NSSize) {
    if previous != bounds.size, let host = self as? SessionView {
      geometryObservers.moved(host, nil)
    }
  }
}

@MainActor final class MacGeometryObservers {
  static let batchLimit = 16
  static let backpressureDelay = 0.008
  private struct Root: Equatable { let node, generation: UInt32 }

  private struct Reading {
    let generation: UInt32
    var size: CGSize?
    var root: Root?
    var inside: Bool?
  }

  private var session: UInt64 = 0, revision: UInt64 = 0, scheduleToken: UInt64 = 0
  private var generation: UInt32 = 0
  private var readings = [UInt32: Reading]()
  private var order = [UInt32]()
  private var byRoot = [Int64: [UInt32]]()
  private var dirty = Set<Int64>()
  private var pending: ArraySlice<UInt32> = []
  private var layout = false
  private var scheduledDelay: Double?
  var hasListeners: Bool { !order.isEmpty }
  var scheduled: Bool { scheduledDelay != nil }

  func applied(_ host: SessionView, _ change: Revision, _ accepted: Bool) {
    guard accepted, let scene = host.snapshot else {
      revision = 0
      cancelSchedule()
      return
    }
    let header = change.header
    guard header.revision == scene.header.revision else { return }
    if session != header.session || generation != header.generation {
      readings.removeAll()
      order.removeAll()
      session = header.session
      generation = header.generation
    }
    revision = header.revision
    pending = []
    for row in change.removals
    where row.table == SceneTable.node.rawValue || row.table == SceneTable.site.rawValue {
      readings[UInt32(truncatingIfNeeded: row.key)] = nil
    }
    order.removeAll { id in
      guard let node = scene.node(id), let site: ExactSceneSite = scene.row(id, .site),
        site.resize | site.intersect != 0
      else {
        readings[id] = nil
        return true
      }
      // A recycled row can keep identical side records across a generation change.
      if readings[id]?.generation != node.generation {
        readings[id] = Reading(generation: node.generation)
      }
      return false
    }
    for site in change.sites where site.resize | site.intersect != 0 {
      let id = site.node
      guard readings[id] == nil, let node = scene.node(id) else { continue }
      readings[id] = Reading(generation: node.generation)
      order.append(id)
    }
    dirty.removeAll(keepingCapacity: true)
    byRoot.removeAll(keepingCapacity: true)
    pending = order[...]
    layout = !pending.isEmpty
    if layout { schedule(host, preempt: true) } else { cancelSchedule() }
  }

  private func rootKey(_ node: UInt32?) -> Int64 { node.map(Int64.init) ?? -1 }

  private func cancelSchedule() {
    scheduledDelay = nil
    scheduleToken &+= 1
  }

  func moved(_ host: SessionView, _ root: UInt32?) {
    let key = rootKey(root)
    guard byRoot[key] != nil else { return }
    dirty.insert(key)
    schedule(host)
  }

  private func schedule(_ host: SessionView, after delay: Double = 0, preempt: Bool = false) {
    if let pending = scheduledDelay, !(preempt && pending > 0 && delay == 0) { return }
    scheduledDelay = delay
    scheduleToken &+= 1
    let token = scheduleToken
    let fire: @MainActor @Sendable () -> Void = { [weak host] in
      guard let host, self.scheduledDelay != nil, self.scheduleToken == token else { return }
      self.drain(host)
    }
    if delay > 0 {
      DispatchQueue.main.asyncAfter(deadline: .now() + delay, execute: fire)
    } else {
      DispatchQueue.main.async(execute: fire)
    }
  }

  private func drain(_ host: SessionView) {
    scheduledDelay = nil
    guard !host.retired, let handle = host.session, let scene = host.snapshot,
      revision != 0, scene.header.session == session, scene.header.generation == generation,
      scene.header.revision == revision
    else { return }
    if pending.isEmpty {
      pending = dirty.sorted().flatMap { byRoot[$0] ?? [] }[...]
      dirty.removeAll(keepingCapacity: true)
    }
    // Bound each pass, including callbacks that ran and refused their commit. Only worker
    // backpressure leaves a reading pending. Report a terminal error before the next callback.
    var finished = 0
    var retryDelay = 0.0
    func deliver(_ target: ExactSceneTarget, _ kind: UInt32, _ value: String) -> Bool {
      // Worker admission writes errors synchronously. Drain earlier input once
      // before this batch so only a failure of the current post can stop its retry.
      if finished == 0 && geometryCanDefer(scene) {
        let pending = host.sessionError()
        if !pending.isEmpty { host.presentRefusal(pending) }
      }
      if !postAppNativeEvent(handle, target, kind, value, scene) {
        let error = host.sessionError()
        if error.isEmpty && geometryCanDefer(scene) {
          retryDelay = Self.backpressureDelay
          return false
        }
        host.presentRefusal(error.isEmpty ? "Geometry input requires a displayed target" : error)
      }
      finished += 1
      return true
    }
    while finished < Self.batchLimit, let id = pending.first {
      guard var reading = readings[id], let node = scene.node(id),
        reading.generation == node.generation,
        let site: ExactSceneSite = scene.row(id, .site)
      else {
        pending.removeFirst()
        continue
      }
      let target = ExactSceneTarget(revision: revision, node: id, generation: node.generation)
      if layout && site.resize != 0 {
        let size = CGSize(width: Double(site.content_width), height: Double(site.content_height))
        if size != reading.size {
          guard deliver(target, EXACT_GEOMETRY_RESIZE, "") else { break }
          reading.size = size
          readings[id] = reading
        }
      }
      if site.intersect != 0 {
        guard finished < Self.batchLimit else { break }
        let (root, inside, ratio) = intersection(host, scene, id, site)
        if reading.root != root || reading.inside != inside {
          guard deliver(target, EXACT_GEOMETRY_INTERSECT, "\(inside ? 1 : 0),\(ratio)") else {
            break
          }
          reading.root = root
          reading.inside = inside
          readings[id] = reading
        }
        if layout { byRoot[rootKey(root?.node), default: []].append(id) }
      }
      pending.removeFirst()
    }
    if !pending.isEmpty {
      schedule(host, after: retryDelay)
    } else {
      layout = false
      if !dirty.isEmpty { schedule(host) }
    }
    if finished > 0 { host.take() }
  }

  private func intersection(
    _ host: SessionView, _ scene: Snapshot, _ id: UInt32, _ site: ExactSceneSite
  ) -> (Root?, Bool, CGFloat) {
    let placement = host.placement(id, in: scene)
    let view = host.views[id]
    let source = view ?? placement.parent
    let box = view?.bounds ?? placement.frame
    var visible = box
    var root: Root?
    var at = scene.parent(id)
    let viewport = source.window === host.window ? host : source.window?.contentView ?? host
    var port = source.convert(viewport.bounds, from: viewport)
    while let owner = UInt32(exactly: at), let ancestor = scene.node(owner) {
      defer { at = scene.parent(owner) }
      guard let container = host.views[owner] else { continue }
      let clip: ExactSceneClipRect? = scene.row(owner, .cliprect)
      let rect =
        clip.map {
          CGRect(
            x: Double($0.x), y: Double($0.y), width: Double($0.width), height: Double($0.height))
        } ?? container.bounds
      let info: ExactSceneSite? = scene.row(owner, .site)
      if let scroll = container as? NSScrollView {
        port = source.convert(scroll.contentView.bounds, from: scroll.contentView)
      } else if info?.observer_root == 1 {
        port = source.convert(rect, from: container)
      } else {
        if clip != nil { visible = visible.intersection(source.convert(rect, from: container)) }
        continue
      }
      root = Root(node: owner, generation: ancestor.generation)
      break
    }
    // A layout-only leaf borrows its parent's coordinates but has its own display state.
    if source.isHiddenOrHasHiddenAncestor || (view == nil && scene.displayNone(id)) {
      return (root, false, 0)
    }
    // IntersectionObserver resolves all four percentage margins against the root width.
    func margin(_ value: Float, _ bit: UInt32) -> CGFloat {
      CGFloat(value) * (site.margin_percent & bit == 0 ? 1 : port.width / 100)
    }
    let (top, right) = (margin(site.margin.0, 1), margin(site.margin.1, 2))
    let (bottom, left) = (margin(site.margin.2, 4), margin(site.margin.3, 8))
    let (width, height) = (port.width + left + right, port.height + top + bottom)
    guard width >= 0, height >= 0 else { return (root, false, 0) }
    port = CGRect(x: port.minX - left, y: port.minY - top, width: width, height: height)
    visible = visible.intersection(port)
    guard !visible.isNull else { return (root, false, 0) }
    let area = box.width * box.height
    return (root, true, area > 0 ? min(1, visible.width * visible.height / area) : 1)
  }
}
