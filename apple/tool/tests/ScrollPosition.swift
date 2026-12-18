struct ExactSceneScrollPosition {
  var node, axes: UInt32
  var left, top: Float
}

@main
struct ScrollPositionProbe {
  @MainActor static func main() {
    let scroll = UIScrollView(frame: CGRect(x: 0, y: 0, width: 100, height: 100))
    scroll.contentSize = CGSize(width: 500, height: 500)
    scroll.contentInset = UIEdgeInsets(top: 10, left: 5, bottom: 20, right: 15)
    var previous: ExactSceneScrollPosition?
    func publish(_ left: Float, _ top: Float, replacing: Bool = false) {
      let row = ExactSceneScrollPosition(node: 1, axes: 3, left: left, top: top)
      let writes = ScrollPositionWrites([row], replacing: replacing ? [1] : []) { _ in previous }
      previous = row
      writes.apply(to: [1: scroll])
    }

    publish(30, 50)
    precondition(scroll.contentOffset == CGPoint(x: 25, y: 40))

    // A swipe moves UIKit without changing the authored offsets. Count republishes those offsets.
    let swiped = CGPoint(x: 120, y: 160)
    scroll.setContentOffset(swiped, animated: false)
    publish(30, 50)
    precondition(scroll.contentOffset == swiped)
    publish(0, 50)
    precondition(scroll.contentOffset == CGPoint(x: -5, y: 160))
    scroll.setContentOffset(swiped, animated: false)
    publish(0, 600)
    precondition(scroll.contentOffset == CGPoint(x: 120, y: 420))
    publish(0, 600, replacing: true)
    precondition(scroll.contentOffset == CGPoint(x: -5, y: 420))
    print("scroll positions passed")
  }
}
