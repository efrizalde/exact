import UIKit

struct ScrollPositionWrites {
  private let writes: [ExactSceneScrollPosition]

  init(
    _ rows: some Sequence<ExactSceneScrollPosition>, replacing replaced: [UInt32],
    previous: (UInt32) -> ExactSceneScrollPosition?
  ) {
    let replacements = Set(replaced)
    writes = rows.compactMap { row -> ExactSceneScrollPosition? in
      var next = row
      if !replacements.contains(row.node), let old = previous(row.node) {
        if old.axes & 1 != 0 && old.left == row.left { next.axes &= ~1 }
        if old.axes & 2 != 0 && old.top == row.top { next.axes &= ~2 }
      }
      return next.axes == 0 ? nil : next
    }
  }

  @MainActor func apply(to views: [UInt32: UIView]) {
    for row in writes {
      guard let scroll = views[row.node] as? UIScrollView else { continue }
      let inset = scroll.adjustedContentInset
      var target = scroll.contentOffset
      if row.axes & 1 != 0 {
        let end = scroll.contentSize.width - scroll.bounds.width + inset.right
        target.x = max(-inset.left, min(end, CGFloat(row.left) - inset.left))
      }
      if row.axes & 2 != 0 {
        let end = scroll.contentSize.height - scroll.bounds.height + inset.bottom
        target.y = max(-inset.top, min(end, CGFloat(row.top) - inset.top))
      }
      if target != scroll.contentOffset { scroll.setContentOffset(target, animated: false) }
    }
  }
}
