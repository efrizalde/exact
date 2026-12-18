extension ExactMacAppDelegate {
  @MainActor func exerciseWindow() {
    guard let window, let host = sessionView, macCoreOffMain == expectsWorker else {
      fatalError("missing offscreen window or wrong engine owner")
    }
    func id(_ name: String) -> UInt32? { host.testIds.first { $0.value == name }?.key }
    func text(_ name: String) -> String? { id(name).flatMap { host.snapshot?.text($0) } }
    func view(_ name: String) -> NSView? { id(name).flatMap { host.views[$0] } }
    func wait(_ message: @autoclosure () -> String, _ ready: () -> Bool) {
      let deadline = Date().addingTimeInterval(10)
      while true {
        window.layoutIfNeeded()
        if ready() { return }
        if Date() >= deadline { fatalError(message()) }
        _ = RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.05))
      }
    }
    func require(_ ok: Bool, _ message: String = "position", line: Int = #line) {
      if !ok { fatalError("\(message) failed on line \(line)") }
    }
    func press(_ name: String) {
      guard let node = id(name), host.performAccessiblePress(node) else { fatalError(name) }
    }
    wait("missing scrollers") { view("rows") != nil && view("pane") != nil }
    let list = view("rows") as! SceneScrollView
    let clip = list.contentView
    let pane = (view("pane") as! SceneScrollView).contentView
    func band(_ first: Int, in list: SceneScrollView, title: String, tolerance: CGFloat = 0) {
      let clip = list.contentView
      let prefix = title.lowercased()
      let offset = CGFloat(first * 90)
      wait(
        "\(prefix) \(first), got \(clip.scrollPosition) of \(clip.scrollRange), events \(text("events") ?? "-")"
      ) {
        abs(clip.scrollPosition.y - offset) <= tolerance
          && (first..<(first + 4)).allSatisfy { index in
            let name = "\(prefix)-\(index)"
            guard let label = view(name), label.isDescendant(of: list.flippedDoc),
              text(name) == "\(title) \(index)"
            else { return false }
            let rect = label.convert(label.bounds, to: list.flippedDoc)
            return rect.intersects(clip.documentVisibleRect)
              && rect.minY >= CGFloat(index * 90) && rect.maxY <= CGFloat((index + 1) * 90)
          }
      }
    }
    func band(_ first: Int) { band(first, in: list, title: "Row") }
    let fractional = view("fractional") as! SceneScrollView
    let tall = view("tall") as! SceneScrollView
    let tallClip = tall.contentView
    func coversTallClip() -> Bool {
      let visible = tallClip.documentVisibleRect
      let rows = (0..<100).compactMap { index -> CGRect? in
        guard let row = view("tall-\(index)"), row.isDescendant(of: tall.flippedDoc),
          let title = view("title-\(index)"), title.isDescendant(of: row),
          text("title-\(index)") == "Tall \(index)"
        else { return nil }
        return row.convert(row.bounds, to: tall.flippedDoc)
      }
      var edge = visible.minY
      for rect in rows where rect.minY <= edge { edge = max(edge, rect.maxY) }
      return visible.height == 360 && edge >= visible.maxY
    }
    if expectsWorker {
      require(
        tallClip.scrollPosition.y == 9500 && coversTallClip(),
        "first tall band at \(tallClip.scrollPosition) of \(tallClip.scrollRange)")
      require(text("row-96") == "Row 96", "first worker window missed the requested band")
      require(text("tail-95") == "Tail 95" && text("tail-99") == "Tail 99", "fractional opening")
    }
    require(fractional.contentView.scrollRange.height == 8640)
    band(96, in: fractional, title: "Tail", tolerance: 0.5)
    band(96)
    require(clip.bounds.height == 360 && clip.scrollRange.height == 8640)
    wait("missing end report \(text("events") ?? "-")") { text("events") == "1:1:8640" }
    wait("tall band at \(tallClip.scrollPosition) of \(tallClip.scrollRange)") {
      tallClip.scrollPosition.y == 9500 && coversTallClip()
    }
    require(scriptAppScroll(host, tall.nodeId, 0) && scriptAppScrollSettle(host, tall.nodeId))
    wait("scroll away from authored top") { tallClip.scrollPosition.y == 0 && coversTallClip() }
    require(pane.bounds.origin == CGPoint(x: 25, y: 40))
    pane.scrollToPosition(CGPoint(x: 120, y: 160))
    press("across")
    wait("left zero, got \(pane.scrollPosition)") { pane.scrollPosition == CGPoint(x: 0, y: 160) }
    pane.scrollToPosition(CGPoint(x: 120, y: 160))
    press("down")
    wait("clamped top, got \(pane.scrollPosition)") {
      pane.scrollPosition == CGPoint(x: 120, y: 430)
    }
    require(text("events") == "1:1:8640")
    let late = view("late") as! SceneScrollView
    require(late.contentView.scrollRange.height == 0)
    let sleeping = view("sleeping") as! SceneScrollView
    host.flushMacScrollReports()
    require(host.snapshot?.inert(sleeping.nodeId) == true)
    require(
      sleeping.contentView.scrollPosition.y == 0 && sleeping.contentView.scrollRange.height == 8640)
    if expectsWorker { require(text("item-50") == "Item 50" && view("item-0") == nil) }
    let beforeActivation = host.scrollReports.postedCount
    press("activate")
    wait("activation") { host.snapshot?.inert(sleeping.nodeId) == false }
    require(view("sleeping") === sleeping)
    band(0, in: sleeping, title: "Item")
    host.flushMacScrollReports()
    require(host.scrollReports.postedCount == beforeActivation + 1, "activation feedback count")
    require(
      host.deferredWrites[sleeping] == nil
        && host.scrollReports.pending[sleeping.nodeId] == nil)
    press("populate")
    wait("late mount at \(late.contentView.scrollPosition)") {
      late.contentView.scrollPosition.y == 4500 && text("late-50") == "Late 50"
    }
    press("start")
    band(0)
    press("pause")
    wait("ancestor inert") { host.snapshot?.inert(list.nodeId) == true }
    let events = text("events")
    press("seek")
    wait("external request") { text("request") == "4500" }
    host.flushMacScrollReports()
    require(text("events") == events)
    press("resume")
    wait("ancestor active") { host.snapshot?.inert(list.nodeId) == false }
    require(view("rows") === list)
    band(50)
    press("start")
    band(0)
    press("seek")
    band(50)
    press("reveal")
    band(75)
    press("empty")
    wait("empty") { text("count") == "0" && clip.scrollRange.height == 0 }
    press("short")
    wait("fitting rows") { text("row-2") == "Row 2" && clip.scrollPosition.y == 0 }
    press("long")
    band(96)
    require(
      scriptAppScroll(host, list.nodeId, 900) && scriptAppScrollSettle(host, list.nodeId))
    band(10)
    press("append")
    wait("append") { text("count") == "110" && clip.scrollRange.height == 9540 }
    require(clip.scrollPosition.y == 900)
    require(scriptAppScroll(host, list.nodeId, 990))
    press("start")
    wait("request during drag") { text("request") == "0" }
    require(clip.scrollPosition.y == 990)
    require(scriptAppScrollSettle(host, list.nodeId))
    band(0)
    require(scriptAppScroll(host, list.nodeId, 900))
    press("seek")
    wait("pending seek") { text("request") == "4500" }
    require(clip.scrollPosition.y == 900)
    list.resetForRecycle(oldId: list.nodeId, newId: 0, host: host)
    list.finishScrollSettle()
    require(clip.scrollPosition == .zero && host.deferredWrites[list] == nil)
  }
}
