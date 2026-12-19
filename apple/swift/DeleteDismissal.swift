import UIKit

class DeleteScroll: DeleteScrollBase {
  fileprivate typealias Action = (
    row: UInt32, rowGeneration: UInt32, button: UInt32?, buttonGeneration: UInt32
  )
  fileprivate var swipe: (action: Action, origin: CGFloat)?

  fileprivate func action(_ host: SessionView) -> Action? {
    guard let id = UInt32(exactly: tag), host.views[id] === self, let scene = host.snapshot,
      let site: ExactSceneSite = scene.row(id, .site), site.grouped_edges & 16 != 0,
      let row = scene.node(id), let last = scene.children(id).last, let button = scene.node(last)
    else { return nil }
    let enabled = scene.acceptsTarget(last, generation: button.generation)
    return (id, row.generation, enabled ? last : nil, button.generation)
  }

  override func gestureRecognizerShouldBegin(_ gesture: UIGestureRecognizer) -> Bool {
    guard super.gestureRecognizerShouldBegin(gesture) else { return false }
    if gesture === panGestureRecognizer, let host = delegate as? SessionView {
      // UIScrollView can reset the translation mid-drag. Keep the pan origin in the window.
      swipe = action(host).map {
        let pan = panGestureRecognizer
        return ($0, pan.location(in: nil).x - pan.translation(in: nil).x)
      }
    }
    return true
  }
}

@MainActor func finishDeleteSwipe(
  _ host: SessionView, _ view: UIScrollView, _ target: inout CGFloat
) {
  guard let scroll = view as? DeleteScroll, let (start, origin) = scroll.swipe else { return }
  scroll.swipe = nil
  let closed = -scroll.adjustedContentInset.left
  let drag = scroll.panGestureRecognizer
  guard drag.state == .ended, scroll.window != nil, let end = scroll.action(host), start == end,
    let id = start.button, let button = host.views[id] as? UIControl
  else {
    target = closed
    return
  }
  let width = scroll.bounds.width
  let distance = origin - drag.location(in: nil).x
  if width > 0, distance >= max(width * 0.75, scroll.contentSize.width - width) {
    target = closed
    host.press(button)
    return
  }
  guard target > closed,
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
  pan.targetRow = (start.row, start.rowGeneration)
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
