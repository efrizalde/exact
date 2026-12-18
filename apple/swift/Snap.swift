import UIKit

#if !REPORTS
  extension SessionView: UIScrollViewDelegate {
    func scrollViewWillBeginDragging(_ scroll: UIScrollView) {
      beginSnapDrag(scroll)
    }
  }
#endif
extension SessionView {
  func beginSnapDrag(_ scroll: UIScrollView) {
    guard let view = scroll as? SceneScroll else { return }
    view.snapDragOrigin = scroll.contentOffset
    #if !os(tvOS)
      let id = UInt32(clamping: scroll.tag)
      let inset = scroll.adjustedContentInset
      var pages = false
      if let snapshot, let port: ExactSceneSnapPort = snapshot.row(id, .snapport),
        inset.left == 0, inset.right == 0, scroll.contentSize.height <= scroll.bounds.height + 0.5,
        scroll.maximumZoomScale == 1
      {
        pages = snapshot.snapAreas.pagesByWidth(
          id, port, width: scroll.bounds.width,
          content: scroll.contentSize.width)
      }
      if pages != scroll.isPagingEnabled {
        scroll.isPagingEnabled = pages
      }
    #endif
  }

  func snapped(_ scroll: UIScrollView, _ proposed: CGPoint, dragOrigin: CGPoint? = nil) -> CGPoint {
    let id = UInt32(clamping: scroll.tag)
    guard let s = snapshot, let port: ExactSceneSnapPort = s.row(id, .snapport) else {
      return proposed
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
    return s.snapAreas.target(
      id, port, proposed, range: range, visible: visible, dragOrigin: dragOrigin)
  }
  @objc func scrollViewWillEndDragging(
    _ scrollView: UIScrollView, withVelocity velocity: CGPoint,
    targetContentOffset: UnsafeMutablePointer<CGPoint>
  ) {
    let view = scrollView as? SceneScroll
    // A second flick can start between pages. UIKit already projects from
    // the interrupted destination. A second clamp can consume the flick.
    defer { view?.snapDragOrigin = nil }
    #if !os(tvOS)
      guard !scrollView.isPagingEnabled else { return }
    #endif
    targetContentOffset.pointee = snapped(
      scrollView, targetContentOffset.pointee, dragOrigin: view?.snapDragOrigin)
  }
}
