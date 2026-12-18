struct ExactSceneScrollPosition {
  var node, axes: UInt32
  var left, top: Float
}

enum SceneTable { case scrollposition }
enum SceneKind: UInt32 { case scroll }
struct Node { let node, kind, generation: UInt32 }
struct Revision {
  let scroll_positions: [ExactSceneScrollPosition]
  var nodes = [Node]()
}
final class Snapshot {
  var position: ExactSceneScrollPosition?
  func row(_ id: UInt32, _ table: SceneTable) -> ExactSceneScrollPosition? { position }
  func node(_ id: UInt32) -> Node? {
    Node(node: id, kind: SceneKind.scroll.rawValue, generation: 1)
  }
}

func checkPositionChanges() {
  let snapshot = Snapshot()
  let both = ExactSceneScrollPosition(node: 1, axes: 3, left: 0, top: 90)
  func change(_ next: ExactSceneScrollPosition?) -> [UInt32] {
    let revision = Revision(scroll_positions: next.map { [$0] } ?? [])
    let pending = ScrollPositionWrites(revision, snapshot)
    snapshot.position = next
    return pending.writes.map(\.axes)
  }
  precondition(change(both) == [3])
  precondition(change(both).isEmpty)
  var top = both
  top.axes = 2
  precondition(change(top).isEmpty)
  precondition(change(both) == [1])
  precondition(change(nil).isEmpty)
  precondition(change(both) == [3])
  let replacement = Node(node: 1, kind: SceneKind.scroll.rawValue, generation: 2)
  let pending = ScrollPositionWrites(Revision(scroll_positions: [], nodes: [replacement]), snapshot)
  precondition(pending.writes.map(\.axes) == [3])
}

@main
struct ScrollPositionProbe {
  @MainActor static func main() {
    checkPositionChanges()
    let scroll = UIScrollView(frame: CGRect(x: 0, y: 0, width: 100, height: 100))
    scroll.contentSize = CGSize(width: 500, height: 500)
    scroll.contentInset = UIEdgeInsets(top: 10, left: 5, bottom: 20, right: 15)
    let snapshot = Snapshot()
    func publish(_ left: Float, _ top: Float, replacing: Bool = false) {
      let row = ExactSceneScrollPosition(node: 1, axes: 3, left: left, top: top)
      let writes = ScrollPositionWrites(
        Revision(scroll_positions: [row]), snapshot, replacing: replacing ? [1] : [])
      snapshot.position = row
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
