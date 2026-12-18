import XCTest

final class Flick: XCTestCase {
  private struct Frame {
    var offset: CGFloat?
    var carouselX: CGFloat?
    var detail = false
    var hasTileAtStart = false
  }

  private let development = "org.exact.skeleton.scroll-press.development"
  private let release = "org.exact.skeleton.scroll-press.release"
  private let reference = "org.exact.reference.collection"

  func testHeldRelease() throws { try vertical(release, count: 30, held: true) }
  func testHeldDevelopment() throws { try vertical(development, count: 10, held: true) }
  func testHeldReference() throws { try vertical(reference, count: 10, held: true) }
  func testFlicksRelease() throws { try vertical(release, count: 10, held: false) }
  func testCarouselDevelopment() throws { try carousel(development) }
  func testCarouselRelease() throws { try carousel(release) }
  func testTapDevelopment() { tap(development) }
  func testTapRelease() { tap(release) }
  func testTapReference() { tap(reference) }

  private func vertical(_ bundle: String, count: Int, held: Bool) throws {
    let app = XCUIApplication(bundleIdentifier: bundle)
    app.launch()
    defer { app.terminate() }
    let from = startPoint(app)
    let to = from.withOffset(CGVector(dx: 0, dy: -297))
    var previous = try settled(app)
    var lastCall: TimeInterval?
    var moved = 0
    var opened = 0
    var least = CGFloat.infinity
    for run in 1...count {
      XCTAssertTrue(previous.hasTileAtStart, "drag \(run) did not start on a tile")
      if !held, let lastCall {
        // Leave room for XCTest to resolve coordinates before it dispatches the touch.
        let delay = lastCall + 4.25 - ProcessInfo.processInfo.systemUptime
        if delay > 0 { Thread.sleep(forTimeInterval: delay) }
      }
      lastCall = ProcessInfo.processInfo.systemUptime
      from.press(
        forDuration: held ? 0.25 : 0, thenDragTo: to,
        withVelocity: held ? 400 : 3000, thenHoldForDuration: 0)
      let current = try settled(app)
      if current.detail { opened += 1 }
      XCTAssertFalse(current.detail, "drag \(run) opened a detail")
      if let before = previous.offset, let after = current.offset {
        let distance = after - before
        least = min(least, distance)
        if distance >= 150 { moved += 1 }
        XCTAssertGreaterThanOrEqual(distance, 150, "drag \(run) did not move the grid")
      }
      previous = current
    }
    print(
      "Flick \(bundle) \(held ? "held" : "flick"): \(count) runs, \(moved) moved, \(opened) details, minimum \(least) pt"
    )
    XCTAssertEqual(moved, count, "a drag did not move the grid")
  }

  private func carousel(_ bundle: String) throws {
    let app = XCUIApplication(bundleIdentifier: bundle)
    app.launch()
    defer { app.terminate() }
    let tile = app.buttons["carousel-2"]
    XCTAssertTrue(tile.waitForExistence(timeout: 10))
    let before = try settled(app)
    let start = tile.coordinate(withNormalizedOffset: CGVector(dx: 0.32, dy: 0.73))
    start.press(
      forDuration: 0, thenDragTo: start.withOffset(CGVector(dx: -225, dy: 0)),
      withVelocity: 400, thenHoldForDuration: 0)
    let after = try settled(app)
    XCTAssertFalse(after.detail)
    let oldY = try XCTUnwrap(before.offset)
    let newY = try XCTUnwrap(after.offset)
    XCTAssertEqual(newY, oldY, accuracy: 0.5)
    let distance = try XCTUnwrap(before.carouselX) - XCTUnwrap(after.carouselX)
    XCTAssertGreaterThanOrEqual(distance, 150)
    print("Flick \(bundle) carousel: 1 run, \(distance) pt sideways, 0 details")
  }

  private func tap(_ bundle: String) {
    let app = XCUIApplication(bundleIdentifier: bundle)
    app.launch()
    defer { app.terminate() }
    let tile = app.descendants(matching: .any).matching(identifier: "tile-1-0").firstMatch
    XCTAssertTrue(tile.waitForExistence(timeout: 10))
    startPoint(app).tap()
    let detail = app.staticTexts["detail"]
    XCTAssertTrue(detail.waitForExistence(timeout: 3))
    XCTAssertEqual(detail.label, "Tile 1-0")
    print("Flick \(bundle) tap: 1 run, 1 detail")
    if bundle == release { dragInsideRows(app) }
  }

  private func dragInsideRows(_ app: XCUIApplication) {
    let picks = app.staticTexts["picks"]
    XCTAssertEqual(picks.label, "Picks 0")
    for (count, id) in ["simple", "row"].enumerated() {
      let target = app.buttons[id]
      XCTAssertTrue(target.isHittable)
      let start = target.coordinate(withNormalizedOffset: CGVector(dx: 0.75, dy: 0.85))
      for delta in [CGVector(dx: -140, dy: 0), CGVector(dx: -67, dy: -106)] {
        let end = start.withOffset(delta)
        XCTAssertTrue(target.frame.contains(end.screenPoint))
        start.press(forDuration: 0.2, thenDragTo: end, withVelocity: 400, thenHoldForDuration: 0)
        XCTAssertEqual(picks.label, "Picks \(count)", "\(id) activated on drag \(delta)")
      }
      start.tap()
      XCTAssertTrue(
        picks.wait(for: \.label, toEqual: "Picks \(count + 1)", timeout: 3), picks.label)
    }
  }

  private func startPoint(_ app: XCUIApplication) -> XCUICoordinate {
    let height = app.frame.height
    // The SE starts at (187.5, 505). Use the same centre-relative point on taller simulators.
    return app.coordinate(
      withNormalizedOffset: CGVector(dx: 0.5, dy: (height / 2 + 171.5) / height))
  }

  private func settled(_ app: XCUIApplication) throws -> Frame {
    var before = try observed(app)
    for _ in 0..<10 {
      if before.detail { return before }
      Thread.sleep(forTimeInterval: 0.1)
      let after = try observed(app)
      if after.detail { return after }
      if let a = before.offset, let b = after.offset, abs(b - a) <= 0.5,
        before.carouselX == after.carouselX
      {
        return after
      }
      before = after
    }
    XCTFail("the grid did not publish settled tile frames")
    return before
  }

  private func observed(_ app: XCUIApplication) throws -> Frame {
    // Read frames and route together from the same accessibility snapshot.
    let root = try app.snapshot()
    let start = CGPoint(x: root.frame.midX, y: root.frame.midY + 171.5)
    var result = Frame()
    var pending = [root]
    var offsets: [CGFloat] = []
    while let node = pending.popLast() {
      if node.identifier == "detail" { return Frame(detail: true) }
      if node.identifier == "carousel-2" { result.carouselX = node.frame.minX }
      if node.identifier.hasPrefix("tile-"),
        let row = node.identifier.split(separator: "-").dropFirst().first.flatMap({ Int($0) }),
        root.frame.intersects(node.frame)
      {
        result.hasTileAtStart = result.hasTileAtStart || node.frame.contains(start)
        if abs(node.frame.height - 320) <= 0.5 {
          offsets.append(CGFloat(80 + row * 320) - node.frame.minY)
        }
      }
      pending.append(contentsOf: node.children)
    }
    result.offset = offsets.sorted().dropFirst(offsets.count / 2).first
    return result
  }
}
