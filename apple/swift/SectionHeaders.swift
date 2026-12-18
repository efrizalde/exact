import UIKit

/// Only selected when a grouped section can pin. Its section stays in the native
/// hierarchy, so moving the header also moves its label and accessibility frame.
class SectionScroll: SectionScrollBase {
  private struct Header {
    weak var view: UIView?
    weak var paint: CALayer?
    let natural: CGFloat
    let limit: CGFloat
    let local: CGFloat

    func move(to edge: CGFloat) {
      guard let view else { return }
      let y = local + min(max(0, edge - natural), limit)
      if view.center.y != y { view.center.y = y }
      if let paint, paint.position.y != y { paint.position.y = y }
    }
  }

  private var headers: [Header] = []
  private var active: Int?
  private var topCredit: CGFloat = 0

  fileprivate func setTopCredit(_ amount: CGFloat) {
    guard amount != topCredit else { return }
    topCredit = amount
    positionHeaders()
  }

  fileprivate var hasHeaders: Bool { !headers.isEmpty }

  fileprivate func bindHeaders(_ host: SessionView, _ snapshot: Snapshot) {
    let owner = UInt32(tag)
    var next: [Header] = []
    for section in snapshot.children(owner) {
      guard let id = snapshot.firstChild(section),
        let header = snapshot.node(id), header.flags & SceneFlag.stickyTopHeader != 0,
        let container = snapshot.node(section), let view = host.views[id],
        let parent = host.views[section], parent.superview === self, view.superview === parent
      else { continue }
      let slot = header.frame
      let paint = host.layers[id]
      if snapshot.row(id, .paint) as ExactScenePaint? == nil {
        view.layer.backgroundColor = host.layers[owner]?.backgroundColor ?? layer.backgroundColor
      }
      let front = parent.subviews.lazy.filter { $0 !== view }.map { $0.layer.zPosition }.max() ?? 0
      view.layer.zPosition = front + 1
      paint?.zPosition = view.layer.zPosition
      next.append(
        Header(
          view: view, paint: paint, natural: container.frame.minY + slot.minY,
          limit: max(0, container.frame.height - slot.maxY), local: slot.midY))
    }
    headers = next.sorted { $0.natural < $1.natural }
    active = nil
    positionHeaders()
    // A jump can expose any intermediate section without making it active.
    for (index, header) in headers.enumerated() where index != active {
      header.move(to: header.natural)
    }
  }

  // A drag can change the content offset before the next layout pass.
  override var bounds: CGRect {
    didSet {
      if oldValue.minY != bounds.minY { positionHeaders() }
    }
  }

  override func adjustedContentInsetDidChange() {
    super.adjustedContentInsetDidChange()
    positionHeaders()
  }

  private func positionHeaders() {
    guard !headers.isEmpty else { return }
    let edge = bounds.minY + adjustedContentInset.top + topCredit
    var lo = 0
    var hi = headers.count
    while lo < hi {
      let mid = (lo + hi) / 2
      if headers[mid].natural <= edge { lo = mid + 1 } else { hi = mid }
    }
    let current = lo > 0 ? lo - 1 : nil
    if let active, active != current {
      let previous = headers[active]
      previous.move(to: previous.natural)
    }
    if let current { headers[current].move(to: edge) }
    active = current
  }
}

@MainActor func setHeaderCredit(_ scroll: UIScrollView, _ amount: CGFloat) {
  (scroll as? SectionScroll)?.setTopCredit(amount)
}

// A colour refresh repaints layers in arbitrary order. Read the owner’s ground
// after the last paint, when the header and the list agree on the appearance.
func refreshHeaderGrounds(_ host: SessionView) {
  guard let snapshot = host.snapshot else { return }
  for case let scroll as SectionScroll in host.views.values where scroll.hasHeaders {
    scroll.bindHeaders(host, snapshot)
  }
}

func applySectionHeaders(
  _ host: SessionView, _ snapshot: Snapshot, _ owners: Set<UInt32>, _ touched: Set<UInt32>
) {
  var changed = owners
  for id in touched {
    if let scroll = host.views[id] as? SectionScroll, scroll.hasHeaders {
      changed.insert(id)
    } else if snapshot.node(id).map({ $0.flags & SceneFlag.stickyTopHeader != 0 }) == true,
      let scroll = host.views[id]?.superview?.superview as? SectionScroll
    {
      changed.insert(UInt32(scroll.tag))
    }
  }
  for id in changed {
    (host.views[id] as? SectionScroll)?.bindHeaders(host, snapshot)
  }
}
