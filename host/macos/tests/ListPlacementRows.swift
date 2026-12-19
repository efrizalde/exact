import AppKit

// The session records each answer and gesture notice as the host sends it.
func appListPlaced(
  _ raw: UnsafeMutableRawPointer, _ identity: UInt64, _ generation: UInt32,
  _ target: UnsafePointer<ExactSceneTarget>, _ sequence: UInt32, _ epoch: UInt32, _ run: UInt32,
  _ applied: Double, _ offset: Double, _ cancelled: Bool
) -> Bool {
  let host = Unmanaged<SessionView>.fromOpaque(raw).takeUnretainedValue()
  if host.placedFull { return false }
  host.wire.append("placed \(sequence)")
  host.placed.append(
    MacPlaced(
      node: target.pointee.node, sequence: sequence, epoch: epoch, run: run, applied: applied,
      offset: offset, cancelled: cancelled))
  return true
}
struct MacPlaced: Equatable {
  let node, sequence, epoch, run: UInt32
  let applied, offset: Double
  let cancelled: Bool
}

// The scene's placement requests are the only writer of a list's keyed displacement
// and of the end a list opens at or follows (LLP 1172.002.001). Each request is
// applied at most once per sequence of a node generation and answered with the
// offset a report of that position carries.
MainActor.assumeIsolated {
  let host = SessionView()
  let list = SceneScrollView(nodeId: 8, frame: NSMakeRect(0, 0, 320, 200))
  list.host = host
  host.views[8] = list
  host.endSlack = 1
  let center = NotificationCenter.default
  var epoch: UInt32 = 0
  func update(_ rows: Int) {
    host.rowCount = rows
    list.updateExtent(CGSize(width: 320, height: CGFloat(rows * 20)))
  }
  func move(_ offset: CGFloat) { list.contentView.scrollToPosition(CGPoint(x: 0, y: offset)) }
  func offset() -> Double { list.mainAxis().offset }
  func answers() -> [MacPlaced] {
    host.flushMacScrollReports()
    defer { host.placed.removeAll() }
    return host.placed
  }
  func answer(_ sequence: UInt32, run: UInt32 = 0, applied: Double = 0, cancelled: Bool = false)
    -> MacPlaced
  {
    MacPlaced(
      node: 8, sequence: sequence, epoch: epoch, run: run, applied: applied, offset: offset(),
      cancelled: cancelled)
  }
  // A movement outside a gesture is the reader's: it begins an epoch before its report.
  func moveAway(_ to: CGFloat) {
    move(to)
    epoch += 1
    let sent = answers()
    precondition(sent == [answer(0)], "a movement sent \(sent)")
  }

  // A chat opens at its end once core has measured it, including its first fill.
  update(0)
  update(14)
  precondition(offset() == 0, "a following list moved to its end without a request")
  host.publish(8, kind: 0)
  update(14)
  precondition(offset() == 80, "the measured end was not applied")
  precondition(answers() == [answer(host.sequence)], "the end was not answered once")
  // An idle reveal that changes whether appends follow must reach Core
  // even when the destination is inside the quiet interval.
  for y: CGFloat in [40, 80] {
    list.revealPosition(CGPoint(x: 0, y: y))
    epoch += 1
    precondition(answers() == [answer(0)] && host.changes.last == y, "lost reveal at \(y)")
  }
  moveAway(40)
  update(14)
  precondition(offset() == 40, "an answered end was applied again")
  precondition(answers().isEmpty)
  // Several movements before their report send one notice.
  move(30)
  move(20)
  epoch += 1
  precondition(answers() == [answer(0)], "each movement sent its own notice")

  // An unrelated revision can land between a wheel step and its report.
  host.changes.removeAll()
  move(10)
  host.snapshot?.header.revision += 1
  epoch += 1
  precondition(answers() == [answer(0)])
  precondition(host.changes == [10], "a revision dropped the wheel report")
  moveAway(5)

  // At the end, a full worker can take the notice but refuse the report.
  host.full = true
  moveAway(80)
  host.full = false
  flushAppScrollReports(host)
  precondition(host.changes == [10, 5, 80], "the worker lost the wheel step at the end")
  moveAway(20)

  // Appends follow only on request: the host keeps no second end writer.
  moveAway(80)
  update(16)
  precondition(offset() == 80, "an append followed the end without a request")
  host.publish(8, kind: 0, epoch: epoch)
  update(16)
  precondition(offset() == 120, "an append lost the requested end")
  _ = answers()

  // AppKit can move the clip at mouse-up without a drag. Only movement
  // along a held scrollbar cancels the end requested during an append.
  let window = NSWindow(
    contentRect: list.frame, styleMask: [.titled], backing: .buffered, defer: false)
  for drag in [false, true] {
    let saved = list.verticalScroller
    if drag { list.verticalScroller = HeldScroller(frame: NSMakeRect(0, 0, 12, 200)) }
    knobEvent(.leftMouseDown, in: window)
    center.post(name: NSScrollView.willStartLiveScrollNotification, object: list)
    epoch += 1
    _ = answers()
    knobEvent(.leftMouseDragged, in: window)
    host.publish(8, kind: 0, epoch: epoch)
    update(drag ? 18 : 17)
    precondition(offset() == (drag ? 140 : 120))
    knobEvent(.leftMouseUp, in: window, at: CGPoint(x: 0, y: drag ? 10 : 0))
    move(80)
    center.post(name: NSScrollView.didEndLiveScrollNotification, object: list)
    precondition(offset() == (drag ? 80 : 140), "wrong appended end on release, drag=\(drag)")
    precondition(answers().contains(answer(host.sequence, cancelled: drag)))
    if drag { list.verticalScroller = saved }
  }

  // A run's totals of 20 then 35 move the reader 35 points, whichever snapshots arrive.
  update(20)
  moveAway(100)
  host.anchorShift = 20
  host.anchorShift = 35
  update(20)
  precondition(offset() == 135, "a skipped snapshot lost part of the run")
  precondition(answers() == [answer(host.sequence, run: 1, applied: 35)])
  host.anchorShift = 50
  update(20)
  precondition(offset() == 150, "the applied total was not subtracted")
  _ = answers()

  // A gesture begins an input epoch and defers a displacement to rest.
  center.post(name: NSScrollView.willStartLiveScrollNotification, object: list)
  epoch += 1
  precondition(answers() == [answer(0)], "the gesture did not report its epoch")
  host.anchorShift = 70
  update(20)
  precondition(offset() == 150, "a displacement moved a live clip")
  precondition(answers().isEmpty, "a deferred request was answered during the gesture")
  move(140)
  center.post(name: NSScrollView.didEndLiveScrollNotification, object: list)
  precondition(offset() == 160, "rest lost the deferred displacement")
  let rest = host.placed
  host.placed.removeAll()
  precondition(
    rest == [answer(0), answer(host.sequence, run: 1, applied: 70)],
    "rest must end the epoch before answering the deferred request")

  // An end published before the gesture began is cancelled, not deferred.
  center.post(name: NSScrollView.willStartLiveScrollNotification, object: list)
  _ = answers()
  host.publish(8, kind: 0, epoch: epoch)
  epoch += 1
  update(20)
  precondition(offset() == 160, "a stale end moved a live clip")
  precondition(answers() == [answer(host.sequence, run: 1, applied: 70, cancelled: true)])
  // One published during the gesture waits for rest.
  host.publish(8, kind: 0, epoch: epoch)
  update(20)
  precondition(offset() == 160, "an end moved a live clip")
  center.post(name: NSScrollView.didEndLiveScrollNotification, object: list)
  precondition(offset() == 200, "rest lost the requested end")
  _ = answers()

  // An aligned reveal supersedes a live end, including when its target is visible.
  var reveal = MacReveal()
  host.snapshot?.parents[11] = 8
  host.snapshot?.frames[11] = NSMakeRect(0, 220, 320, 40)
  for (align, expected) in [(UInt32(15), 160.0), (14, 60.0), (12, 200.0)] {
    moveAway(160)
    center.post(name: NSScrollView.willStartLiveScrollNotification, object: list)
    epoch += 1
    _ = answers()
    host.publish(8, kind: 0, epoch: epoch)
    update(20)
    reveal.apply(host, 11, align)
    precondition(offset() == expected)
    let reply = answer(host.sequence, run: 1, applied: 70, cancelled: expected != 200)
    precondition(answers() == [reply], "only a reveal away from the end cancels it")
    center.post(name: NSScrollView.didEndLiveScrollNotification, object: list)
    precondition(offset() == expected, "rest reclaimed a superseded end")
    _ = answers()
    if expected != 200 { moveAway(200) }
  }

  // A reader who leaves the anchor's window during a gesture cancels its displacement.
  update(40)
  moveAway(20)
  center.post(name: NSScrollView.willStartLiveScrollNotification, object: list)
  host.anchorShift = 90
  update(40)
  move(300)
  _ = answers()
  center.post(name: NSScrollView.didEndLiveScrollNotification, object: list)
  precondition(offset() == 300, "a departed reader received the displacement")
  precondition(host.placed.last?.cancelled == true, "the departure was not reported")
  host.placed.removeAll()

  // A full worker queue keeps a gesture's notices. The list's reports wait behind
  // them, so its rest report cannot reach core before the epoch it belongs to.
  host.placedFull = true
  host.changes.removeAll()
  center.post(name: NSScrollView.willStartLiveScrollNotification, object: list)
  move(200)
  move(300)
  center.post(name: NSScrollView.didEndLiveScrollNotification, object: list)
  precondition(
    host.placed.isEmpty && host.changes.isEmpty,
    "a report overtook its epoch notice: \(host.changes)")
  host.placedFull = false
  host.wire.removeAll()
  // The worker's wake after a drain sends both in the order they happened.
  flushAppScrollReports(host)
  precondition(
    host.wire == ["placed 0", "placed 0", "report 8"], "a drain sent \(host.wire)")
  precondition(host.changes == [300], "the deferred report carried \(host.changes)")
  host.placed.removeAll()

  // A replacement starts a new generation: an earlier run is not replayed.
  host.snapshot?.generation += 1
  update(40)
  precondition(offset() == 300, "a replacement inherited the old run")
  host.anchorShift = 110
  update(40)
  precondition(offset() == 320, "a new generation lost its first displacement")
  _ = answers()

  // Recycling the view retires answers it still owed.
  host.anchorShift = 120
  update(40)
  list.resetForRecycle(oldId: 8, newId: 9, host: host)
  host.views.removeValue(forKey: 8)
  host.views[9] = list
  precondition(answers().isEmpty, "a recycled view answered for its old node")
}

enum ScenePresentation: UInt32 { case inspector = 1 }
struct ExactSceneChrome { let scroll: UInt32 }
struct ExactContentOwnerId { let node, generation: UInt32 }
struct InspectorEntry {
  var node: UInt32 = 1, presentation = ScenePresentation.inspector.rawValue, modal_group: UInt32 = 0
  var visit: UInt64 = 1
}

// A taller pane temporarily takes 220 points of the inspector's travel.
// An end replaces the held position. A prepend shifts it by the same amount as the rows.
MainActor.assumeIsolated {
  enum Change: CaseIterable { case prepend, end, endOnResize, wheel, pending, key, prependOnResize }
  for width: CGFloat in [240, 320] {
    var offsets: [Double] = []
    for change in Change.allCases {
      let host = SessionView()
      host.snapshot?.entries = [InspectorEntry()]
      let list = SceneScrollView(nodeId: 8, frame: NSMakeRect(0, 0, width, 200))
      list.host = host
      host.views[8] = list
      host.rowCount = 30
      func resize(_ width: CGFloat, _ height: CGFloat) {
        let pane = CGSize(width: width, height: height)
        let bottom: CGFloat = change == .prependOnResize && height == 500 ? 10 : 0
        let document = CGSize(width: width, height: CGFloat(host.rowCount * 20) + bottom)
        list.updateExtent(document, paneSize: pane) { list.setFrameSize(pane) }
        // A named inspector list gets its final range with the navigation insets.
        list.setNavigationInsets(
          primary: true, creditLimit: NSEdgeInsets(),
          padding: NSEdgeInsets(top: 0, left: 0, bottom: bottom, right: 0),
          readsInset: change == .prependOnResize)
      }
      resize(width, 200)
      list.contentView.scrollToPosition(CGPoint(x: 0, y: 320))
      if change != .pending { host.flushMacScrollReports() }
      if change == .prependOnResize {
        host.rowCount += 1
        host.anchorShift = 20
      }
      resize(240, 500)
      let limit: Double = change == .prependOnResize ? 130 : 100
      precondition(list.mainAxis().offset == limit, "inspector did not clamp \(list.mainAxis())")
      switch change {
      case .end, .endOnResize:
        host.publish(8, kind: 0)
        resize(240, change == .end ? 500 : 420)
        if change == .endOnResize {
          precondition(list.mainAxis().offset == 180, "the end did not follow the new range")
        }
      case .prependOnResize: break
      case .prepend:
        host.rowCount += 1
        host.anchorShift = 20
      case .wheel, .pending, .key:
        // Leave the clamp and return without live-scroll notifications.
        for y: CGFloat in [60, 100] {
          let point = CGPoint(x: 0, y: y)
          if change == .key {
            list.revealPosition(point)
          } else {
            list.contentView.scrollToPosition(point)
          }
          if change != .pending { host.flushMacScrollReports() }
          precondition(list.mainAxis().offset == y)
        }
      }
      resize(width, 200)
      host.flushMacScrollReports()
      offsets.append(list.mainAxis().offset)
      if [.prepend, .prependOnResize, .end, .endOnResize].contains(change) {
        precondition(host.placed.last?.sequence == host.sequence)
      }
    }
    precondition(
      offsets == [340, 100, 180, 100, 100, 100, 340],
      "inspector offsets from width \(width): \(offsets)"
    )
  }
}
