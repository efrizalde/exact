import AppKit

struct MacHeaderFace: Equatable {
  var pinned = false
  var light: UInt32 = 0
  var dark: UInt32 = 0

  static func pins(_ node: ExactSceneNode) -> Bool {
    node.flags & SceneFlag.stickyTopHeader != 0
  }

  func ground(_ isDark: Bool) -> CGColor? {
    guard pinned else { return nil }
    let rgba = isDark ? dark : light
    return rgba & 255 == 0 ? NSColor.windowBackgroundColor.cgColor : packedNSColor(rgba).cgColor
  }
}

@MainActor final class MacSectionHeaders {
  private struct Header {
    weak var view: SceneBoxView?
    let shadows: [NSView]
    let natural: CGFloat
    let local: CGFloat
    let travel: CGFloat

    @MainActor func move(_ edge: CGFloat) {
      guard let view else { return }
      let y = local + min(travel, max(0, edge - natural))
      let dy = y - view.frame.minY
      guard dy != 0 else { return }
      view.setFrameOrigin(CGPoint(x: view.frame.minX, y: y))
      for shadow in shadows {
        shadow.setFrameOrigin(CGPoint(x: shadow.frame.minX, y: shadow.frame.minY + dy))
      }
    }
  }

  private var headers: [Header] = []
  private var active: Int?
  fileprivate private(set) var mounted = Set<UInt32>()

  fileprivate func bind(
    _ list: SceneScrollView, _ host: SessionView, _ snapshot: Snapshot
  ) {
    let (_, _, point, grid) = host.placement(list.nodeId, in: snapshot)
    let origin = point.y
    func edge(_ y: CGFloat) -> CGFloat { grid.snap(origin + y) - grid.snap(origin) }
    mounted.removeAll(keepingCapacity: true)
    let paint: ExactScenePaint? = snapshot.row(list.nodeId, .paint)
    let face = MacHeaderFace(
      pinned: true, light: paint?.background_light ?? 0, dark: paint?.background_dark ?? 0)
    var next: [Header] = []
    for section in snapshot.children(list.nodeId) {
      guard let id = snapshot.firstChild(section), let node = snapshot.node(id),
        MacHeaderFace.pins(node), let box = host.views[id] as? SceneBoxView,
        let parent = box.superview, let group = snapshot.node(section)?.frame
      else { continue }
      if box.headerFace != face {
        box.headerFace = face
        box.needsDisplay = true
      }
      // A section without paint may be flattened into the document.
      mounted.insert(id)
      let natural = edge(group.minY + node.frame.minY)
      let local = parent === list.flippedDoc ? natural : natural - parent.frame.minY
      next.append(
        Header(
          view: box, shadows: appOuterShadowCarriers(host, id), natural: natural,
          local: local, travel: max(0, edge(group.maxY) - natural - box.frame.height)))
    }
    headers = next.sorted { $0.natural < $1.natural }
    active = nil
    position(list)
    for (index, header) in headers.enumerated() where index != active {
      header.move(header.natural)
    }
  }

  func position(_ list: SceneScrollView) {
    guard !headers.isEmpty else { return }
    let edge = list.visibleDocumentTop
    var lo = 0
    var hi = headers.count
    while lo < hi {
      let mid = (lo + hi) / 2
      if headers[mid].natural <= edge { lo = mid + 1 } else { hi = mid }
    }
    let current = lo > 0 ? lo - 1 : nil
    if let active, current != active { headers[active].move(headers[active].natural) }
    if let current { headers[current].move(edge) }
    active = current
  }
}

// A row repaint also places its scroll ancestor for extent accounting. Only a
// change to the list, a section or a current or former header changes the pins.
@MainActor func applyMacSectionHeaders(
  _ host: SessionView, _ snapshot: Snapshot, _ placements: [UInt32],
  changed: Set<UInt32>?
) {
  var owners = Set<UInt32>()
  for id in placements {
    if let list = host.views[id] as? SceneScrollView {
      if changed?.contains(id) != false && !list.sectionHeaders.mounted.isEmpty {
        owners.insert(id)
      }
      continue
    }
    guard let parent = UInt32(exactly: snapshot.parent(id)) else { continue }
    if let list = host.views[parent] as? SceneScrollView {
      // When a section changes lists only the parents may be in the revision.
      // Its new owner can be receiving its first pinned heading.
      if !list.sectionHeaders.mounted.isEmpty
        || snapshot.firstChild(id).flatMap({ snapshot.node($0) }).map(MacHeaderFace.pins) == true
      {
        owners.insert(parent)
      }
    } else if let owner = UInt32(exactly: snapshot.parent(parent)),
      let list = host.views[owner] as? SceneScrollView,
      list.sectionHeaders.mounted.contains(id) || snapshot.node(id).map(MacHeaderFace.pins) == true
    {
      owners.insert(owner)
    }
  }
  for owner in owners {
    guard let list = host.views[owner] as? SceneScrollView else { continue }
    list.sectionHeaders.bind(list, host, snapshot)
  }
}
