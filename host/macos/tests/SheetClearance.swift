import AppKit

// The engine can publish the new credit after AppKit has laid out the changed
// safe area. Check the row on both sides of that boundary, including a stale
// refresh of the previously published clearance.
MainActor.assumeIsolated {
  let rect = NSMakeRect(0, 0, 412, 301)
  let sheet = NSWindow(contentRect: rect, styleMask: [.titled], backing: .buffered, defer: false)
  let pane = NSView(frame: rect)
  sheet.contentView = pane
  let list = SceneScrollView(nodeId: 1, frame: pane.bounds)
  pane.addSubview(list)
  list.updateExtent(CGSize(width: 1200, height: 1200))
  let padding = NSEdgeInsets(top: 96, left: 60, bottom: 0, right: 0)
  func bind(_ inset: NSEdgeInsets, reads: Bool) {
    list.setNavigationInsets(
      primary: true, creditLimit: inset, padding: padding, readsInset: reads)
    pane.layoutSubtreeIfNeeded()
  }
  let zero = NSEdgeInsets()
  bind(zero, reads: false)
  precondition(list.automaticallyAdjustsContentInsets)
  bind(zero, reads: true)
  precondition(!list.automaticallyAdjustsContentInsets)
  let origin = NSPoint(x: 180, y: 160)
  list.contentView.scroll(to: origin)
  let point = NSPoint(x: 230, y: 220)
  let anchor = list.flippedDoc.convert(point, to: nil)
  var previous = zero
  for depth: CGFloat in [18, 46, 12, 0, 18, 0] {
    let next = NSEdgeInsets(top: depth, left: depth / 2, bottom: 0, right: 0)
    pane.additionalSafeAreaInsets = next
    pane.layoutSubtreeIfNeeded()
    precondition(NSEdgeInsetsEqual(list.safeAreaInsets, next))
    precondition(list.flippedDoc.convert(point, to: nil) == anchor)
    bind(previous, reads: true)
    precondition(list.contentView.bounds.origin == origin)
    bind(next, reads: true)
    precondition(list.flippedDoc.convert(point, to: nil) == anchor)
    precondition(NSEdgeInsetsEqual(list.contentInsets, zero))
    precondition(NSEdgeInsetsEqual(list.scrollerInsets, next))
    previous = next
  }
  bind(zero, reads: false)
  precondition(list.automaticallyAdjustsContentInsets)
}

// A sheet can cover the last row without moving the first or resizing the document.
MainActor.assumeIsolated {
  let frame = NSMakeRect(0, 0, 450, 320)
  let window = NSWindow(contentRect: frame, styleMask: [.titled], backing: .buffered, defer: false)
  let pane = NSView(frame: frame)
  window.contentView = pane
  enum Change: CaseIterable {
    case pinned, edited, restored, shrunk, swapped, mixed, nearEnd, roundTrip, outside
    case reading, readingEdit, readingAway
    case gap, enteredRows, reverse, append, replacement, automatic
    case knob, knobAway, knobUp
  }
  let bottom = NSEdgeInsets(top: 0, left: 0, bottom: 36, right: 0)
  let padding = NSEdgeInsets(top: 32, left: 0, bottom: 36, right: 0)
  for change in Change.allCases {
    let host = SessionView()
    let list = SceneScrollView(nodeId: 8, frame: pane.bounds)
    host.views[8] = list
    list.host = host
    host.rowCount = 60
    host.snapshot?.childIds[8] = [111]
    host.snapshot?.frames[111] = NSMakeRect(0, 32, 320, 40)
    let unpinned = change == .reading || change == .readingEdit || change == .readingAway
    let withinSlack = change == .nearEnd || change == .roundTrip
    let shrinking = change == .shrunk || withinSlack || unpinned
    let startsCovered = change == .swapped || shrinking
    if withinSlack || change == .outside { host.endSlack = 4 }
    let initial = change == .automatic || startsCovered ? bottom : NSEdgeInsets()
    pane.additionalSafeAreaInsets = initial
    pane.addSubview(list)
    defer { list.removeFromSuperview() }
    let size = CGSize(width: 450, height: 1200)
    list.updateExtent(size)
    list.setNavigationInsets(
      primary: true, creditLimit: change == .automatic ? bottom : NSEdgeInsets(), padding: padding,
      readsInset: true)
    pane.layoutSubtreeIfNeeded()
    let end = list.mainAxis().maximum
    let start: CGFloat
    switch change {
    case .gap, .enteredRows: start = 12
    case .reading, .readingEdit, .readingAway: start = end - 16
    case .nearEnd, .roundTrip: start = end - 2
    case .outside: start = end - 4
    default: start = end
    }
    list.contentView.scrollToPosition(CGPoint(x: 0, y: start))
    let center = NotificationCenter.default
    center.post(name: NSScrollView.willStartLiveScrollNotification, object: list)
    if change == .knob || change == .knobUp || change == .knobAway {
      list.isKnobDragging = true
      list.knobShownAtEnd = true
      list.knobShownOrigin = list.contentView.bounds.origin
    }
    if change == .swapped {
      // Redistribute the same clearance before extending the range.
      pane.additionalSafeAreaInsets = NSEdgeInsets(top: 18, left: 0, bottom: 18, right: 0)
      pane.layoutSubtreeIfNeeded()
      precondition(list.mainAxis().maximum == end)
      pane.additionalSafeAreaInsets = NSEdgeInsets(top: 18, left: 0, bottom: 36, right: 0)
      pane.layoutSubtreeIfNeeded()
      precondition(list.mainAxis().maximum == end + 18)
    }
    if shrinking {
      pane.additionalSafeAreaInsets = NSEdgeInsets()
      pane.layoutSubtreeIfNeeded()
      precondition(list.mainAxis().offset == end - 36)
    }
    if change == .automatic {
      list.setNavigationInsets(primary: true, creditLimit: NSEdgeInsets(), padding: padding)
      precondition(list.automaticallyAdjustsContentInsets)
    } else {
      pane.additionalSafeAreaInsets = bottom
    }
    pane.layoutSubtreeIfNeeded()
    let clamped = shrinking ? end - 36 : start
    precondition(list.mainAxis().maximum == (startsCovered ? end : end + 36))
    precondition(list.mainAxis().offset == clamped, "bottom inset interrupted live scrolling")
    let expected: CGFloat
    switch change {
    case .knob, .knobUp:
      host.anchorShift = -20
      expected = end + 36
    case .pinned, .automatic:
      expected = end + 36
    case .mixed:
      pane.additionalSafeAreaInsets = NSEdgeInsets(top: 12, left: 0, bottom: 18, right: 0)
      pane.layoutSubtreeIfNeeded()
      expected = end + 30
    case .outside, .reading, .roundTrip:
      expected = start
    case .edited, .restored, .shrunk, .nearEnd, .swapped, .gap, .readingEdit:
      host.anchorShift = change == .gap ? 8 : -20
      if change == .restored {
        pane.additionalSafeAreaInsets = NSEdgeInsets()
        pane.layoutSubtreeIfNeeded()
      }
      expected = change == .edited ? end + 36 : start + host.anchorShift
    case .enteredRows:
      // Bottom clearance must not choose the anchor for a later row change.
      list.contentView.scrollToPosition(CGPoint(x: 0, y: 160))
      host.snapshot?.frames[111] = NSMakeRect(0, 44, 320, 40)
      list.updateExtent(size)
      list.setNavigationInsets(
        primary: true, creditLimit: NSEdgeInsets(),
        padding: NSEdgeInsets(top: 44, left: 0, bottom: 36, right: 0), readsInset: true)
      expected = 172
    case .reverse, .knobAway, .readingAway:
      list.contentView.scrollToPosition(CGPoint(x: 0, y: end - 40))
      expected = end - 40
    case .append:
      host.rowCount += 1
      expected = end
    case .replacement:
      host.snapshot?.generation += 1
      expected = end
    }
    list.updateExtent(size)
    if change == .knobUp {
      // AppKit can jump the clip during mouse-up, before ending the gesture.
      let up = NSEvent.mouseEvent(
        with: .leftMouseUp, location: .zero, modifierFlags: [], timestamp: 0,
        windowNumber: window.windowNumber, context: nil, eventNumber: 1, clickCount: 1, pressure: 0)!
      NSApp.postEvent(up, atStart: true)
      _ = NSApp.nextEvent(
        matching: .leftMouseUp, until: .distantPast, inMode: .default, dequeue: true)
      precondition(NSApp.currentEvent?.type == .leftMouseUp)
      list.contentView.scrollToPosition(CGPoint(x: 0, y: end - 40))
    }
    center.post(name: NSScrollView.didEndLiveScrollNotification, object: list)
    precondition(
      list.mainAxis().offset == expected, "wrong position after bottom inset with \(change)")
  }
}

// Only a position inside the old range identifies the row that was being read.
MainActor.assumeIsolated {
  final class ElasticClip: NSClipView {
    override func constrainBoundsRect(_ proposedBounds: NSRect) -> NSRect { proposedBounds }
  }
  for position: CGFloat in [878, 925] {
    let host = SessionView()
    let list = SceneScrollView(nodeId: 8, frame: NSMakeRect(0, 0, 450, 320))
    list.contentView = ElasticClip(frame: list.bounds)
    list.documentView = list.flippedDoc
    host.views[8] = list
    list.host = host
    host.rowCount = 60
    host.endSlack = 4
    list.updateExtent(CGSize(width: 450, height: 1200))
    let end = list.mainAxis().maximum
    precondition(end == 880)
    list.isLiveScrolling = true
    list.contentView.scrollToPosition(CGPoint(x: 0, y: position))
    precondition(list.contentView.scrollPosition.y == position)
    host.anchorShift = -20
    list.updateExtent(CGSize(width: 450, height: 1210))
    list.finishScrollSettle()
    precondition(
      list.mainAxis().offset == min(end, position) - 20, "elastic offset moved the keyed row")
  }
}

// A mounted page can move between the window and a sheet without a new plan.
MainActor.assumeIsolated {
  let rect = NSMakeRect(0, 0, 412, 301)
  let document = NSWindow(
    contentRect: rect, styleMask: [.titled, .fullSizeContentView], backing: .buffered, defer: false)
  let sheet = NSWindow(contentRect: rect, styleMask: [.titled], backing: .buffered, defer: false)
  let root = NSView(frame: rect)
  let pane = NSView(frame: rect)
  document.contentView = root
  sheet.contentView = pane
  root.additionalSafeAreaInsets = NSEdgeInsets(top: 30, left: 43, bottom: 32, right: 17)
  pane.additionalSafeAreaInsets = NSEdgeInsets(top: 20, left: 15, bottom: 49, right: 22)
  let page = NSView(frame: root.bounds)
  let list = SceneScrollView(nodeId: 21, frame: page.bounds)
  page.addSubview(list)
  root.addSubview(page)
  list.updateExtent(CGSize(width: 1200, height: 1200))
  let clip = list.contentView
  enum Position: CaseIterable { case start, middle, nearEnd, end }
  func expected(_ position: Position) -> CGPoint {
    let range = clip.scrollRange
    switch position {
    case .start: return range.origin
    case .middle: return CGPoint(x: 176, y: 320)
    case .nearEnd: return CGPoint(x: 790, y: 910)
    case .end: return CGPoint(x: range.maxX, y: range.maxY)
    }
  }
  let padding = NSEdgeInsets(top: 12, left: 8, bottom: 14, right: 8)
  for credit in [padding, NSEdgeInsets()] {
    list.setNavigationInsets(primary: true, creditLimit: credit, padding: padding, readsInset: true)
    root.layoutSubtreeIfNeeded()
    for position in Position.allCases {
      clip.scroll(to: expected(position))
      precondition(clip.bounds.origin == expected(position))
      for target in [pane, root] {
        target.addSubview(page)
        target.layoutSubtreeIfNeeded()
        let safe = target.safeAreaInsets
        let remaining = NSEdgeInsets(
          top: safe.top - credit.top, left: safe.left - credit.left,
          bottom: safe.bottom - credit.bottom, right: safe.right - credit.right)
        precondition(!list.automaticallyAdjustsContentInsets)
        precondition(NSEdgeInsetsEqual(clip.contentInsets, remaining))
        precondition(NSEdgeInsetsEqual(list.scrollerInsets, credit))
        precondition(
          clip.bounds.origin == expected(position),
          "Moving the page changed \(position) to \(clip.bounds.origin), expected \(expected(position))"
        )
      }
    }
  }

  // With no edge reads, AppKit owns the entire adjustment.
  list.setNavigationInsets(primary: true, creditLimit: NSEdgeInsets())
  root.layoutSubtreeIfNeeded()
  clip.scroll(to: expected(.middle))
  let distance = clip.scrollPosition
  for target in [pane, root] {
    target.addSubview(page)
    target.layoutSubtreeIfNeeded()
    precondition(list.automaticallyAdjustsContentInsets)
    precondition(NSEdgeInsetsEqual(clip.contentInsets, target.safeAreaInsets))
    precondition(NSEdgeInsetsEqual(list.scrollerInsets, NSEdgeInsets()))
    precondition(clip.scrollPosition == distance)
  }
}

// The cards and the pane grow together. Compare the mounted clip with
// the same AppKit document at its new size before the pane widens.
MainActor.assumeIsolated {
  let frame = NSRect(x: 0, y: 0, width: 580, height: 140)
  let original = CGSize(width: 868, height: 140)
  for width: CGFloat in [830, 930] {
    for extent: CGFloat in [868, 986, 1159] {
      let owner = SessionView()
      let strip = SceneScrollView(nodeId: 33, frame: frame)
      owner.views[33] = strip
      strip.host = owner
      strip.updateExtent(original)
      let native = NSScrollView(frame: frame)
      native.documentView = NSView(frame: NSRect(origin: .zero, size: original))
      for view in [native, strip] {
        view.contentView.scroll(to: CGPoint(x: 91, y: 0))
        view.reflectScrolledClipView(view.contentView)
      }
      owner.flushMacScrollReports()
      owner.ends.removeAll()
      let count = owner.scrollReports.postedCount
      let pane = CGSize(width: width, height: 192)
      let document = CGSize(width: extent, height: 192)
      native.documentView?.frame.size = document
      native.frame.size = pane
      updateAppScrollExtent(strip, document, width: width) { strip.frame.size = pane }
      let expected = native.contentView.bounds.minX
      precondition(expected == min(91, max(0, extent - width)))
      precondition(
        strip.contentView.bounds.minX == expected,
        "strip moved to \(strip.contentView.bounds.minX) instead of \(expected)")
      strip.layoutSubtreeIfNeeded()
      owner.flushMacScrollReports()
      precondition(owner.scrollReports.postedCount == count + 1 && owner.ends.isEmpty)
      precondition(owner.lastStrip?.0 == expected && owner.lastStrip?.1 == max(0, extent - width))
      updateAppScrollExtent(strip, original, width: frame.width) { strip.frame = frame }
      precondition(strip.contentView.bounds.minX == expected, "restored a discarded offset")
    }
  }
}

// A sheet can gain a bottom inset in the same turn that adds rows.
MainActor.assumeIsolated {
  let frame = NSMakeRect(0, 0, 320, 200)
  let sheet = NSWindow(contentRect: frame, styleMask: [.titled], backing: .buffered, defer: false)
  let pane = NSView(frame: frame)
  sheet.contentView = pane
  let bottom = NSEdgeInsets(top: 0, left: 0, bottom: 32, right: 0)
  for layOutFirst in [false, true] {
    for slack in [0.0, 4] {
      for rows in [0, 6, 18] {
        for distance in (rows > 10 ? [0.0, 2, 4, 20] : [0]) {
          let host = SessionView()
          let list = SceneScrollView(nodeId: 8, frame: frame)
          host.views[8] = list
          list.host = host
          host.endSlack = slack
          host.rowCount = rows
          pane.additionalSafeAreaInsets = NSEdgeInsets()
          pane.addSubview(list)
          defer { list.removeFromSuperview() }
          list.updateExtent(CGSize(width: 320, height: rows * 20))
          list.setNavigationInsets(primary: true, creditLimit: NSEdgeInsets(), readsInset: true)
          pane.layoutSubtreeIfNeeded()
          let offset = list.mainAxis().maximum - distance
          list.contentView.scrollToPosition(CGPoint(x: 0, y: offset))
          pane.additionalSafeAreaInsets = bottom
          // A separate layout keeps the old last row above the inset.
          let pinned = rows > 10 && (distance == 0 || distance < slack)
          let beforeAppend = layOutFirst && pinned ? 192.0 : offset
          if layOutFirst { pane.layoutSubtreeIfNeeded() }
          precondition(list.mainAxis().offset == beforeAppend)
          host.rowCount = rows + 16
          list.updateExtent(CGSize(width: 320, height: host.rowCount * 20 + 32))
          list.setNavigationInsets(
            primary: true, creditLimit: bottom, padding: bottom, readsInset: true)
          pane.layoutSubtreeIfNeeded()
          let end = Double(host.rowCount * 20 + 32 - 200)
          precondition(list.mainAxis().maximum == end)
          let expected = distance < slack ? end : beforeAppend
          precondition(
            list.mainAxis().offset == expected,
            "After appending at \(beforeAppend) with tolerance \(slack), expected \(expected), got \(list.mainAxis().offset)"
          )
        }
      }
    }
  }
}
