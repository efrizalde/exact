// Insets precede one aligned reveal in the same command batch. The target supplies
// its margin and each enclosing scroll view supplies its own padding.
struct MacReveal {
  private var relative: (id: UInt32, x: Float?)?
  private var owner: UInt32 = 0
  private var edges: [UInt32: NSEdgeInsets] = [:]

  @MainActor mutating func apply(_ host: SessionView, _ arg: UInt32, _ kind: UInt32) {
    let previous = relative
    relative = nil
    let length = CGFloat(Int32(bitPattern: arg)) / 64
    switch kind {
    case 54: relative = (arg, nil)
    case 55:
      guard let previous, previous.x == nil else { return }
      relative = (previous.id, Float(bitPattern: arg))
    case 56:
      guard let previous, let x = previous.x else { return }
      scrollMacTarget(host, previous.id, x, Float(bitPattern: arg))
    case 48: owner = arg
    case 49: edges[owner, default: NSEdgeInsets()].top = length
    case 50: edges[owner, default: NSEdgeInsets()].right = length
    case 51: edges[owner, default: NSEdgeInsets()].bottom = length
    case 52: edges[owner, default: NSEdgeInsets()].left = length
    default:
      revealMacTarget(host, arg, kind, edges)
      edges.removeAll(keepingCapacity: true)
    }
  }
}

// Resolve each delta after the previous command has moved the native clip.
// Its range already includes the safe edges left to AppKit.
@MainActor private func scrollMacTarget(_ host: SessionView, _ id: UInt32, _ x: Float, _ y: Float) {
  guard x.isFinite, y.isFinite, let snapshot = host.snapshot, snapshot.node(id) != nil,
    !snapshot.inert(id), let scroll = host.views[id] as? SceneScrollView,
    !scroll.isHiddenOrHasHiddenAncestor, let window = scroll.window, window === macInputWindow(host)
  else { return }
  let clip = scroll.contentView
  let range = clip.scrollRange
  let current = clip.scrollPosition
  let next = CGPoint(
    x: min(range.width, max(0, current.x + CGFloat(x))),
    y: min(range.height, max(0, current.y + CGFloat(y))))
  if next != current { scroll.revealPosition(next) }
}

// Walk scene parents so a layout-only row can be revealed without giving it a view.
@MainActor private func revealMacTarget(
  _ host: SessionView, _ id: UInt32, _ kind: UInt32, _ edges: [UInt32: NSEdgeInsets]
) {
  guard let snapshot = host.snapshot, let node = snapshot.node(id), !snapshot.inert(id) else {
    return
  }
  let intraRow = kind >= Float.leastNormalMagnitude.bitPattern
  let smooth = !intraRow && kind >= 32 && !NSWorkspace.shared.accessibilityDisplayShouldReduceMotion
  var rect = node.frame
  if let margin = edges[id] {
    rect.origin.x -= margin.left
    rect.origin.y -= margin.top
    rect.size.width = max(0, rect.width + margin.left + margin.right)
    rect.size.height = max(0, rect.height + margin.top + margin.bottom)
  }
  var parent = snapshot.parent(id)
  while parent >= 0 {
    let key = UInt32(parent)
    guard let ancestor = snapshot.node(key) else { return }
    if let scroll = host.views[key] as? SceneScrollView {
      guard !scroll.isHiddenOrHasHiddenAncestor, scroll.window === macInputWindow(host) else {
        return
      }
      let clip = scroll.contentView
      let range = clip.scrollRange
      let current = clip.scrollPosition
      // Logical zero includes the clip's leading inset. A negative margin
      // can remove part of that clearance even without document padding.
      let inset = clip.contentInsets
      let credit = scroll.documentCredit
      let port = CGSize(
        width: max(0, clip.bounds.width - inset.left - inset.right - credit.left - credit.right),
        height: max(0, clip.bounds.height - inset.top - inset.bottom - credit.top - credit.bottom))
      var next = current
      if intraRow {
        let offset = CGFloat(Float(bitPattern: kind ^ Float.infinity.bitPattern))
        guard offset.isFinite else { return }
        if scroll.mainAxis().across {
          next.x = rect.minX + offset
        } else {
          next.y = rect.minY + offset
        }
      } else {
        let padding = edges[key] ?? NSEdgeInsets()
        let target = rect.offsetBy(dx: -credit.left, dy: -credit.top)
        next.x = macRevealOrigin(
          current.x, port.width, padding.left, padding.right, target.minX, target.maxX,
          (kind >> 2) & 3)
        next.y = macRevealOrigin(
          current.y, port.height, padding.top, padding.bottom, target.minY, target.maxY, kind & 3)
      }
      next.x = min(range.width, max(0, next.x))
      next.y = min(range.height, max(0, next.y))
      scroll.discardDeferredPlacement(leavingEnd: scroll.leavesMeasuredEnd(at: next.y))
      if next != current {
        // A distant virtual window has no intermediate rows to animate through.
        if smooth && abs(current.y - next.y) < port.height && abs(current.x - next.x) < port.width {
          let origin = CGPoint(x: range.minX + next.x, y: range.minY + next.y)
          clip.animator().setBoundsOrigin(origin)
        } else {
          scroll.revealPosition(next)
        }
      }
      if intraRow { return }
      // The outer view sees the row at its physical position in this clip.
      rect = rect.offsetBy(dx: inset.left - next.x, dy: inset.top - next.y)
    }
    rect = rect.offsetBy(dx: CGFloat(ancestor.x), dy: CGFloat(ancestor.y))
    parent = snapshot.parent(key)
  }
}

private func macRevealOrigin(
  _ current: CGFloat, _ size: CGFloat, _ start: CGFloat, _ end: CGFloat,
  _ minEdge: CGFloat, _ maxEdge: CGFloat, _ alignment: UInt32
) -> CGFloat {
  // Give the target as much clearance as fits while keeping it fully visible.
  let available = max(0, size - (maxEdge - minEdge))
  let scale = start + end > available ? available / (start + end) : 1
  let lo = minEdge - start * scale
  let hi = maxEdge + end * scale
  switch alignment {
  case 0: return lo
  case 1: return (lo + hi - size) / 2
  case 2: return hi - size
  default:
    // Nearest preserves both a fully visible target and one spanning the viewport.
    let leading = lo < current
    let trailing = hi > current + size
    if leading == trailing { return current }
    return leading == (hi - lo <= size) ? lo : hi - size
  }
}
