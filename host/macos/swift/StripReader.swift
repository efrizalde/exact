// A strip can fit while the window is wide. Keep only the part of a
// resting scroll that AppKit has to clamp during a resize.
struct MacStripReader {
  private enum Position {
    case end
    case distance(CGFloat)
  }

  private var held: Position?
  private var count = 0

  mutating func cancel() { held = nil }

  @MainActor mutating func prepare(
    _ scroll: SceneScrollView, pane: CGSize?, document: CGSize, previous: CGSize, eligible: Bool
  ) {
    let saved = held
    held = nil
    let size = pane ?? scroll.bounds.size
    guard eligible, scroll.reportAxis != 2, document.height <= size.height + 0.5 else { return }
    let children = scroll.host?.snapshot?.childCount(scroll.nodeId) ?? 0
    defer { count = children }
    guard size != scroll.bounds.size, !scroll.isLiveScrolling, count == children,
      previous.height <= scroll.bounds.height + 0.5
    else { return }
    let clip = scroll.contentView
    let x = clip.scrollPosition.x
    let limit = clip.scrollRange.width
    guard x >= -0.5, x <= limit + 0.5 else { return }
    let atEnd = x >= limit - 0.5
    if let saved, atEnd {
      held = saved
    } else if x > 0.5 {
      held = atEnd ? .end : .distance(x)
    }
  }

  @MainActor mutating func destination(_ clip: NSClipView) -> CGPoint? {
    guard let held else { return nil }
    let range = clip.scrollRange
    let x: CGFloat
    switch held {
    case .end:
      x = range.maxX
      if range.width > 0.5 { self.held = nil }
    case .distance(let offset):
      x = range.minX + min(offset, range.width)
      if range.width > offset + 0.5 { self.held = nil }
    }
    return CGPoint(x: x, y: clip.bounds.minY)
  }
}
