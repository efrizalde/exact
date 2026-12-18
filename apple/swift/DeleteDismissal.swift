import UIKit

// UIKit owns the reveal and its snap. Only an open row needs priority over the next pan.
@MainActor func armDeleteDismissal(_ host: SessionView, _ scroll: UIScrollView, _ target: CGFloat) {
  guard target > -scroll.adjustedContentInset.left, let id = UInt32(exactly: scroll.tag),
    let scene = host.snapshot, let site: ExactSceneSite = scene.row(id, .site),
    site.grouped_edges & 16 != 0, let node = scene.node(id),
    let root = sequence(first: scroll as UIView, next: \.superview).first(where: {
      $0 === host || $0.next is UIViewController
    })
  else { return }
  let pan =
    root.gestureRecognizers?.first { $0 is DeleteDismissal } as? DeleteDismissal
    ?? DeleteDismissal(target: nil, action: nil)
  if pan.view == nil {
    pan.maximumNumberOfTouches = 1
    pan.delegate = pan
    pan.addTarget(pan, action: #selector(pan.dismiss))
    root.addGestureRecognizer(pan)
  }
  pan.opened = scroll
  pan.targetRow = (id, node.generation)
}

private final class DeleteDismissal: UIPanGestureRecognizer, UIGestureRecognizerDelegate {
  weak var opened: UIScrollView?
  var targetRow: (id: UInt32, generation: UInt32) = (0, 0)

  func gestureRecognizer(_ recognizer: UIGestureRecognizer, shouldReceive touch: UITouch) -> Bool {
    opened != nil
  }

  func gestureRecognizer(
    _ recognizer: UIGestureRecognizer, shouldBeRequiredToFailBy other: UIGestureRecognizer
  ) -> Bool { (other.view as? UIScrollView)?.panGestureRecognizer === other }

  func gestureRecognizerShouldBegin(_ recognizer: UIGestureRecognizer) -> Bool {
    guard let view, let row = opened, row.isDescendant(of: view),
      let host = row.delegate as? SessionView, host.views[targetRow.id] === row,
      let scene = host.snapshot, scene.node(targetRow.id)?.generation == targetRow.generation,
      !scene.inert(targetRow.id), row.contentOffset.x > -row.adjustedContentInset.left
    else { return false }
    let v = velocity(in: view)
    let direction = v == .zero ? translation(in: view) : v
    return abs(direction.x) > abs(direction.y)
  }

  @objc func dismiss() {
    guard state == .began, let row = opened else { return }
    opened = nil
    let start = CGPoint(x: -row.adjustedContentInset.left, y: row.contentOffset.y)
    row.setContentOffset(start, animated: true)
  }
}
