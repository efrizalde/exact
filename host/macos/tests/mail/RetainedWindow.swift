extension ExactMacAppDelegate {
  @MainActor func exerciseWindow() {
    guard let window, let host = sessionView, macCoreOffMain else {
      fatalError("missing offscreen worker window")
    }
    func id(_ name: String) -> UInt32? { host.testIds.first { $0.value == name }?.key }
    func view(_ name: String) -> NSView? { id(name).flatMap { host.views[$0] } }
    func wait(_ label: String, _ ready: () -> Bool) {
      let deadline = Date().addingTimeInterval(10)
      while true {
        window.layoutIfNeeded()
        if ready() { return }
        if Date() >= deadline { fatalError(label) }
        _ = RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.05))
      }
    }
    window.setContentSize(NSSize(width: 640, height: 520))
    wait("home") { view("open")?.window === window && host.bounds.width == 640 }
    precondition(host.performAccessiblePress(id("open")!))
    wait("covered list") {
      host.snapshot?.entries.map(\.column) == [0, 0] && view("row-50") != nil
    }
    let list = view("rows") as! SceneScrollView
    let row = view("row-50")!
    let clip = list.contentView
    let frame = list.frame
    let range = clip.scrollRange
    host.flushMacScrollReports()
    precondition(
      host.snapshot?.inert(list.nodeId) == true
        && host.deferredWrites[list] != nil)
    precondition(clip.scrollPosition.y == 0 && range.height == 8640)
    let before = host.scrollReports.postedCount
    window.setContentSize(NSSize(width: 1000, height: 520))
    wait("split") {
      host.snapshot?.entries.map(\.column) == [0, 1] && host.snapshot?.inert(list.nodeId) == false
    }
    host.flushMacScrollReports()
    precondition(view("rows") === list && view("row-50") === row)
    precondition(list.frame == frame && clip.scrollRange == range)
    guard clip.scrollPosition.y == 4500, host.deferredWrites[list] == nil,
      host.scrollReports.postedCount == before + 1, host.scrollReports.pending[list.nodeId] == nil
    else {
      fatalError(
        "split at \(clip.scrollPosition.y), deferred \(host.deferredWrites[list] != nil), reports \(host.scrollReports.postedCount - before)"
      )
    }
    precondition(row.isDescendant(of: list.flippedDoc) && !row.isHiddenOrHasHiddenAncestor)
    precondition(row.convert(row.bounds, to: list.flippedDoc).intersects(clip.documentVisibleRect))
  }
}
