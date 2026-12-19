import UIKit

#if !REPORTS
  extension SessionView: UIScrollViewDelegate {}
#endif
extension SessionView {
  @objc func scrollViewWillEndDragging(
    _ scroll: UIScrollView, withVelocity velocity: CGPoint,
    targetContentOffset target: UnsafeMutablePointer<CGPoint>
  ) {
    let id = UInt32(clamping: scroll.tag)
    guard let s = snapshot, let port: ExactSceneSnapPort = s.row(id, .snapport) else {
      return
    }
    let size = scroll.bounds.size
    let inset = scroll.adjustedContentInset
    let credit = reorderCredit(self, id)
    let range = CGRect(
      x: -inset.left, y: -inset.top,
      width: max(0, scroll.contentSize.width - size.width + inset.left + inset.right),
      height: max(0, scroll.contentSize.height - size.height + inset.top + inset.bottom))
    let visible = CGRect(
      x: inset.left + credit.left, y: inset.top + credit.top,
      width: max(0, size.width - inset.left - inset.right - credit.left - credit.right),
      height: max(0, size.height - inset.top - inset.bottom - credit.top - credit.bottom))
    target.pointee = s.snapAreas.target(id, port, target.pointee, range: range, visible: visible)
    finishDeleteSwipe(self, scroll, &target.pointee.x)
  }
}

@inline(__always)
private func finishDeleteSwipe<T: UIView>(_: T, _: UIScrollView, _: inout CGFloat) {}
