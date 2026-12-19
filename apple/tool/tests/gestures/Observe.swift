import XCTest

final class Observe: XCTestCase {
  private func driveGestures(_ flavor: String) {
    let app = XCUIApplication(bundleIdentifier: "org.exact.skeleton.apple-gestures.\(flavor)")
    app.launch()
    defer { app.terminate() }

    XCTAssertTrue(
      app.staticTexts["Swipes: 0 (none)"].waitForExistence(timeout: 8),
      "Initial swipe subtitle did not render (\(flavor))"
    )

    // 1. Swipe card right past 64pt knee -> commits swiperight action!
    let swipeCard = app.descendants(matching: .any).matching(identifier: "swipe-card").firstMatch
    XCTAssertTrue(swipeCard.waitForExistence(timeout: 5), "swipe-card missing (\(flavor))")
    let swipeStart = swipeCard.coordinate(withNormalizedOffset: CGVector(dx: 0.2, dy: 0.5))
    let swipeRightEnd = swipeCard.coordinate(withNormalizedOffset: CGVector(dx: 0.85, dy: 0.5))
    swipeStart.press(forDuration: 0.05, thenDragTo: swipeRightEnd)
    XCTAssertTrue(
      app.staticTexts["Swipes: 1 (right)"].waitForExistence(timeout: 5),
      "swiperight commit action did not update state (\(flavor))"
    )

    // 2. Swipe-to-delete list row -> commits swipeleft(item) and unmounts row mid-spring!
    let row1 = app.descendants(matching: .any).matching(identifier: "swipe-row-Row A").firstMatch
    XCTAssertTrue(row1.waitForExistence(timeout: 5), "swipe-row-Row A missing (\(flavor))")
    let rowStart = row1.coordinate(withNormalizedOffset: CGVector(dx: 0.85, dy: 0.5))
    let rowEnd = row1.coordinate(withNormalizedOffset: CGVector(dx: 0.15, dy: 0.5))
    rowStart.press(forDuration: 0.05, thenDragTo: rowEnd)
    let gone = expectation(for: NSPredicate(format: "exists == false"), evaluatedWith: row1)
    wait(for: [gone], timeout: 5)
    XCTAssertTrue(
      app.staticTexts["Row B — swipe left to delete"].exists,
      "Sibling row should remain mounted after deleting Row A (\(flavor))"
    )

    // 3. Photo transform -> pan commits transformrelease, then double-tap (tap(taps=2)) resets to origin!
    let photo = app.descendants(matching: .any).matching(identifier: "photo-card").firstMatch
    XCTAssertTrue(photo.waitForExistence(timeout: 5), "photo-card missing (\(flavor))")
    let initialPhotoMinX = photo.frame.minX
    let photoStart = photo.coordinate(withNormalizedOffset: CGVector(dx: 0.3, dy: 0.5))
    // The action counts the release but leaves both authored transforms unchanged.
    photoStart.press(forDuration: 0.05, thenDragTo: photoStart.withOffset(CGVector(dx: 46, dy: 0)))
    XCTAssertTrue(app.staticTexts["Photo commits: 1"].waitForExistence(timeout: 5))
    let centered = NSPredicate { element, _ in
      guard let card = element as? XCUIElement else { return false }
      return abs(card.frame.minX - initialPhotoMinX) < 1
    }
    expectation(for: centered, evaluatedWith: photo)
    waitForExpectations(timeout: 3)
    let photoEnd = photo.coordinate(withNormalizedOffset: CGVector(dx: 0.75, dy: 0.5))
    photoStart.press(forDuration: 0.05, thenDragTo: photoEnd)
    XCTAssertTrue(
      app.staticTexts["Photo commits: 2"].waitForExistence(timeout: 5),
      "transformrelease commit action did not fire (\(flavor))"
    )
    XCTAssertGreaterThan(photo.frame.minX - initialPhotoMinX, 60)
    photo.doubleTap()
    expectation(for: centered, evaluatedWith: photo)
    waitForExpectations(timeout: 3)

    // 4. Hold + Drag (sequence(long-press, pan)) -> 0.55s hold commits longpress, drag commits panrelease!
    let holdCard = app.descendants(matching: .any).matching(identifier: "hold-drag-card").firstMatch
    XCTAssertTrue(holdCard.waitForExistence(timeout: 5), "hold-drag-card missing (\(flavor))")
    let holdStart = holdCard.coordinate(withNormalizedOffset: CGVector(dx: 0.3, dy: 0.5))
    let holdEnd = holdCard.coordinate(withNormalizedOffset: CGVector(dx: 0.75, dy: 0.5))
    holdStart.press(forDuration: 0.55, thenDragTo: holdEnd)
    XCTAssertTrue(
      app.staticTexts["Holds: 1 · Drops: 1"].waitForExistence(timeout: 5),
      "sequence(long-press, pan) did not commit longpress + panrelease (\(flavor))"
    )

    // 5. Height drawer -> drag up commits heightrelease(124), Toggle Drawer springs back to 64!
    let drawer = app.descendants(matching: .any).matching(identifier: "height-drawer").firstMatch
    XCTAssertTrue(drawer.waitForExistence(timeout: 5), "height-drawer missing (\(flavor))")
    let drawerGrab = drawer.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5))
    let drawerUp = drawerGrab.withOffset(CGVector(dx: 0, dy: -90))
    drawerGrab.press(forDuration: 0.05, thenDragTo: drawerUp)
    XCTAssertTrue(
      app.staticTexts["Drawer: 124px"].waitForExistence(timeout: 5),
      "heightrelease commit action did not expand drawer to 124px (\(flavor))"
    )
    Thread.sleep(forTimeInterval: 0.6)
    XCTAssertGreaterThan(
      drawer.frame.height,
      108,
      "height-drawer did not animate to expanded height (got \(drawer.frame.height), \(flavor))"
    )
    let toggleDrawerBtn = app.buttons["Toggle Drawer"]
    XCTAssertTrue(toggleDrawerBtn.waitForExistence(timeout: 5), "Toggle Drawer missing (\(flavor))")
    toggleDrawerBtn.tap()
    XCTAssertTrue(
      app.staticTexts["Drawer: 64px"].waitForExistence(timeout: 5),
      "Toggle Drawer press did not update drawer state to 64px (\(flavor))"
    )
    Thread.sleep(forTimeInterval: 0.7)
    XCTAssertLessThan(
      abs(drawer.frame.height - 64),
      12,
      "Toggle Drawer did not spring height-drawer back to 64px (got \(drawer.frame.height), \(flavor))"
    )

    // 6. Drag detent sheet upward -> commits detentrelease(-220), Close Sheet springs back!
    let sheet = app.descendants(matching: .any).matching(identifier: "detent-sheet").firstMatch
    XCTAssertTrue(sheet.waitForExistence(timeout: 5), "detent-sheet missing (\(flavor))")
    let initialSheetMinY = sheet.frame.minY
    let sheetGrab = sheet.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.15))
    let sheetUpEnd = sheetGrab.withOffset(CGVector(dx: 0, dy: -260))
    sheetGrab.press(forDuration: 0.05, thenDragTo: sheetUpEnd)
    XCTAssertTrue(
      app.staticTexts["Detent: -220px"].waitForExistence(timeout: 5),
      "detentrelease commit action did not update detent to -220px (\(flavor))"
    )
    Thread.sleep(forTimeInterval: 0.6)
    let expandedMinY = sheet.frame.minY
    XCTAssertLessThan(
      expandedMinY,
      initialSheetMinY - 140,
      "Detent sheet did not stay translated upward (initial=\(initialSheetMinY), expanded=\(expandedMinY), \(flavor))"
    )
    let closeBtn = app.buttons["Close Sheet"]
    XCTAssertTrue(closeBtn.waitForExistence(timeout: 5), "Close Sheet button missing (\(flavor))")
    closeBtn.tap()
    XCTAssertTrue(
      app.staticTexts["Detent: 0px"].waitForExistence(timeout: 5),
      "Close Sheet press did not reset detent state to 0px (\(flavor))"
    )
    Thread.sleep(forTimeInterval: 0.9)
    let closedMinY = sheet.frame.minY
    XCTAssertLessThan(
      abs(closedMinY - initialSheetMinY),
      16,
      "Two-way state sync did not spring sheet back to Peek (initial=\(initialSheetMinY), closed=\(closedMinY), \(flavor))"
    )

    // 7. Switch to Reorder tab and verify single-list + cross-list reorderGroup board (LLP 1215.004).
    let reorderTab = app.buttons["Reorder"]
    XCTAssertTrue(reorderTab.waitForExistence(timeout: 5), "Reorder tab missing (\(flavor))")
    reorderTab.tap()
    XCTAssertTrue(
      app.staticTexts["Drops: 0 · none"].waitForExistence(timeout: 5),
      "Reorder status did not render (\(flavor))"
    )

    // 8. Negative check: horizontal drag on single-list grip must NOT reorder!
    let grip1 = app.descendants(matching: .any).matching(identifier: "single-grip-t1").firstMatch
    XCTAssertTrue(grip1.waitForExistence(timeout: 5), "single-grip-t1 missing (\(flavor))")
    let g1Center = grip1.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5))
    g1Center.press(forDuration: 0.05, thenDragTo: g1Center.withOffset(CGVector(dx: 120, dy: 0)))
    Thread.sleep(forTimeInterval: 0.25)
    XCTAssertTrue(
      app.staticTexts["Drops: 0 · none"].exists,
      "Horizontal drag on single-list grip unexpectedly triggered reorder (\(flavor))"
    )

    // 9. Single-list vertical reorder: drag t1 down past t2 & t3.
    let sRow1 = app.descendants(matching: .any).matching(identifier: "single-row-t1").firstMatch
    let sRow2 = app.descendants(matching: .any).matching(identifier: "single-row-t2").firstMatch
    XCTAssertTrue(sRow1.waitForExistence(timeout: 5) && sRow2.waitForExistence(timeout: 5))
    XCTAssertLessThan(sRow1.frame.minY, sRow2.frame.minY, "t1 should start above t2 (\(flavor))")
    g1Center.press(forDuration: 0.05, thenDragTo: g1Center.withOffset(CGVector(dx: 0, dy: 110)))
    let drop1 = app.descendants(matching: .any).matching(identifier: "reorder-status").firstMatch
    XCTAssertTrue(
      NSPredicate(format: "label BEGINSWITH 'Drops: 1'").evaluate(with: drop1)
        || app.staticTexts.matching(NSPredicate(format: "label BEGINSWITH 'Drops: 1'")).firstMatch
          .waitForExistence(timeout: 5),
      "Single-list reorder drop did not commit (\(flavor))"
    )
    Thread.sleep(forTimeInterval: 0.45)
    XCTAssertGreaterThan(
      sRow1.frame.minY,
      sRow2.frame.minY,
      "t1 did not visually land below t2 after reorder (\(flavor))"
    )
    XCTAssertTrue(sRow1.isHittable, "t1 should be hittable after settle (\(flavor))")

    // 10. Cross-list reorderGroup drop into EMPTY col-done column.
    let cardGrip1 = app.descendants(matching: .any).matching(identifier: "board-grip-c1").firstMatch
    let doneCol = app.descendants(matching: .any).matching(identifier: "col-done").firstMatch
    XCTAssertTrue(cardGrip1.waitForExistence(timeout: 5), "board-grip-c1 missing (\(flavor))")
    XCTAssertTrue(doneCol.waitForExistence(timeout: 5), "col-done missing (\(flavor))")
    let c1Grab = cardGrip1.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5))
    let doneCenter = doneCol.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.3))
    c1Grab.press(forDuration: 0.05, thenDragTo: doneCenter)
    XCTAssertTrue(
      app.staticTexts["Drops: 2 · c1:col-todo->col-done@end"].waitForExistence(timeout: 5),
      "Cross-list drop into empty col-done did not commit (\(flavor))"
    )
    XCTAssertTrue(
      app.staticTexts["Done (1)"].waitForExistence(timeout: 5),
      "Done column header did not update to 1 (\(flavor))"
    )
    Thread.sleep(forTimeInterval: 0.45)
    let card1Row = app.descendants(matching: .any).matching(identifier: "board-row-c1").firstMatch
    XCTAssertGreaterThan(
      card1Row.frame.minX,
      doneCol.frame.minX - 8,
      "c1 did not visually move into col-done (\(flavor))"
    )
  }

  @MainActor
  func testPanUnderBadgeOverlay() throws {
    continueAfterFailure = false
    let app = XCUIApplication(bundleIdentifier: "org.exact.skeleton.map-overlay-core.release")
    app.launch()
    defer { app.terminate() }
    let reading = app.staticTexts["reading"]
    XCTAssertTrue(reading.waitForExistence(timeout: 8))
    typealias Sample = (latitude: Double, longitude: Double, right: CGFloat, bottom: CGFloat)
    func sample(_ state: String, when ready: (Sample) -> Bool = { _ in true }) throws -> Sample {
      let deadline = Date().addingTimeInterval(5)
      var label = ""
      repeat {
        label = reading.label
        let parts = label.split(separator: " ")
        if parts.count == 5, parts[0] == state,
          let lat = Double(parts[1]), let lon = Double(parts[2]),
          let x = Double(parts[3]), let y = Double(parts[4])
        {
          let result: Sample = (lat, lon, x, y)
          if ready(result) { return result }
        }
        Thread.sleep(forTimeInterval: 0.05)
      } while Date() < deadline
      return try XCTUnwrap(nil, "No \(state) map reading matching the gesture. Last was \(label)")
    }
    func badge(_ name: String, at safe: Sample) -> XCUIElement {
      let button = app.buttons["toggle-badges"]
      XCTAssertTrue(button.waitForExistence(timeout: 5))
      XCTAssertEqual(button.label, name)
      XCTAssertTrue(button.isHittable)
      XCTAssertEqual(button.frame.midX, safe.right - 53, accuracy: 0.5)
      XCTAssertEqual(button.frame.width, 48, accuracy: 0.5)
      XCTAssertEqual(button.frame.height, 46, accuracy: 0.5)
      XCTAssertEqual(button.frame.maxY, safe.bottom - 16, accuracy: 0.5)
      return button
    }
    func checkCenter(_ a: Sample, _ b: Sample) {
      XCTAssertEqual(a.latitude, b.latitude, accuracy: 0.0001)
      XCTAssertEqual(a.longitude, b.longitude, accuracy: 0.0001)
    }
    // After a fold the application's axes can differ from the displayed window's.
    let window = app.windows.firstMatch
    let left = window.coordinate(withNormalizedOffset: CGVector(dx: 0.25, dy: 0.5))
    let mid = window.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5))
    let right = window.coordinate(withNormalizedOffset: CGVector(dx: 0.75, dy: 0.5))
    // Use MapKit’s fitted latitude within the requested span as the baseline.
    let start = try sample("closed") {
      abs($0.longitude + 122.4) < 0.001 && abs($0.latitude - 37.79) < 0.1
    }
    _ = badge("Show badges", at: start)
    right.press(forDuration: 0.15, thenDragTo: left, withVelocity: 260, thenHoldForDuration: 0.3)
    let east = try sample("closed") { $0.longitude > start.longitude + 0.005 }
    badge("Show badges", at: east).tap()
    let opened = try sample("open")
    checkCenter(east, opened)
    _ = badge("Hide badges", at: opened)
    // A shorter return pan must leave the center east of its original location.
    left.press(forDuration: 0.15, thenDragTo: mid, withVelocity: 260, thenHoldForDuration: 0.3)
    let middle = try sample("open") { $0.longitude < east.longitude - 0.005 }
    XCTAssertGreaterThan(middle.longitude, start.longitude + 0.005)
    badge("Hide badges", at: middle).tap()
    let closed = try sample("closed")
    checkCenter(middle, closed)
    _ = badge("Show badges", at: closed)

    let change = app.buttons["Change insets"]
    change.tap()
    let covered = try sample("covered")
    XCTAssertEqual(covered.right, closed.right - 23, accuracy: 0.5)
    XCTAssertEqual(covered.bottom, closed.bottom - 31, accuracy: 0.5)
    _ = badge("Show badges", at: covered)
    change.tap()
    let restored = try sample("closed")
    XCTAssertEqual(restored.right, closed.right, accuracy: 0.5)
    XCTAssertEqual(restored.bottom, closed.bottom, accuracy: 0.5)
    _ = badge("Show badges", at: restored)
  }

  @MainActor
  func testSheetDrop() {
    continueAfterFailure = false
    let app = XCUIApplication(bundleIdentifier: "org.exact.skeleton.spring-links-core.release")
    app.launch()
    defer { app.terminate() }
    let choose = app.links["Choose"]
    XCTAssertTrue(choose.waitForExistence(timeout: 8))
    choose.tap()
    let offer = app.links["Offer"]
    XCTAssertTrue(offer.waitForExistence(timeout: 5))
    let landing = app.staticTexts["Landing"]
    let start = offer.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5))
    let point = CGVector(dx: 0.35, dy: 0.5)
    let end = landing.coordinate(withNormalizedOffset: point)
    let frame = landing.frame
    let bar = app.navigationBars["Picker"].frame
    print("Landing frame \(frame) bar \(bar)")
    XCTAssertEqual(frame.minY, bar.maxY, accuracy: 0.5)
    start.press(forDuration: 0.8, thenDragTo: end, withVelocity: 280, thenHoldForDuration: 1)
    XCTAssertTrue(app.staticTexts["Picked 42 SE"].waitForExistence(timeout: 5))
    continueAfterFailure = true
    for phase in ["Hover", "Release"] {
      let label = app.staticTexts.matching(NSPredicate(format: "label BEGINSWITH %@", phase))
        .firstMatch.label
      print("Sheet point \(label)")
      let values = label.split(separator: " ").compactMap { Double($0) }
      guard values.count == 4 else { return XCTFail("Missing \(phase) coordinates") }
      XCTAssertEqual(values[0], values[2], accuracy: 1)
      XCTAssertEqual(values[1], values[3], accuracy: 1)
      XCTAssertEqual(values[2], frame.width * point.dx, accuracy: 1)
      XCTAssertEqual(values[3], frame.height * point.dy, accuracy: 1)
    }
  }

  @MainActor
  func testSpringLoadedDrop() {
    continueAfterFailure = false
    let app = XCUIApplication(bundleIdentifier: "org.exact.skeleton.spring-links-core.release")
    for (name, card) in [
      ("Plain", false), ("Plain", true), ("Collections", false), ("Collections", true),
      ("Tiles", true), ("Tiles corner", true), ("Tiles rejected", true),
    ] {
      app.launch()
      defer { app.terminate() }
      let field = app.textFields["Source"]
      XCTAssertTrue(field.waitForExistence(timeout: 8))
      let sourceEdge = app.navigationBars["Places"].frame.maxY
      XCTAssertEqual(field.frame.minY, sourceEdge + 16, accuracy: 0.5)
      XCTAssertEqual(field.value as? String, "Landmark")

      let rejected = name == "Tiles rejected"
      let start: XCUICoordinate
      if card {
        start = app.links[rejected ? "Existing" : "Card"].coordinate(
          withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5))
      } else {
        start = field.coordinate(withNormalizedOffset: .zero)
          .withOffset(CGVector(dx: 34, dy: field.frame.height / 2))
        start.doubleTap()
      }
      let corner = name == "Tiles corner" || rejected
      let tiles = name.hasPrefix("Tiles")
      let link = app.links[tiles ? "Tiles" : name]
      XCTAssertTrue(link.isHittable)
      // Aim through the lower corner while staying clear of the system edge gesture.
      let frame = link.frame
      let point =
        corner
        ? CGVector(dx: 1 - 54 / frame.width, dy: 1 - 7 / frame.height)
        : CGVector(dx: 0.5, dy: tiles ? 0.35 : 0.5)
      let center = link.coordinate(withNormalizedOffset: point)
      let held = CGPoint(
        x: frame.minX + point.dx * frame.width, y: frame.minY + point.dy * frame.height)
      start.press(forDuration: 0.8, thenDragTo: center, withVelocity: 280, thenHoldForDuration: 2.5)

      let destination = app.textFields["Destination"]
      if name == "Plain" {
        XCTAssertTrue(link.isHittable)
        XCTAssertFalse(destination.exists)
        if card {
          XCTAssertTrue(app.staticTexts["Card phases SE"].waitForExistence(timeout: 5))
        }
      } else if tiles {
        let label = app.staticTexts["Round tile"].frame
        let tile = CGRect(
          origin: label.origin, size: CGSize(width: label.width, height: label.width))
        XCTAssertTrue(tile.contains(held))
        XCTAssertEqual(CGPath(ellipseIn: tile, transform: nil).contains(held), !corner)
        XCTAssertTrue(app.staticTexts["Tile phases SE"].waitForExistence(timeout: 5))
        if rejected {
          XCTAssertTrue(app.staticTexts["Receiver None"].exists)
          XCTAssertTrue(app.staticTexts["Preview None"].exists)
          XCTAssertTrue(app.staticTexts["Location 0 0"].exists)
          continue
        }
        let receiver = corner ? "Receiver Rear" : "Receiver Front"
        XCTAssertTrue(app.staticTexts[receiver].waitForExistence(timeout: 5))
        let preview = corner ? "Preview Rear 0 0" : "Preview Front 0 0"
        XCTAssertTrue(app.staticTexts[preview].exists)
        XCTAssertTrue(app.staticTexts["Members 42"].waitForExistence(timeout: 5))
        let location = app.staticTexts.matching(NSPredicate(format: "label BEGINSWITH 'Location '"))
          .firstMatch
        let values = location.label.split(separator: " ").compactMap { Double($0) }
        guard values.count == 2 else { return XCTFail("Missing drop coordinates") }
        XCTAssertEqual(values[0], held.x, accuracy: 1)
        XCTAssertEqual(values[1], app.navigationBars["My tiles"].frame.maxY, accuracy: 0.5)
      } else {
        XCTAssertTrue(app.staticTexts["Opened 1"].waitForExistence(timeout: 5))
        let detailEdge = app.navigationBars["Detail"].frame.maxY
        print(
          "Spring-loaded drop, source bar ends at \(sourceEdge), detail bar ends at \(detailEdge), field begins at \(destination.frame.minY)"
        )
        XCTAssertEqual(destination.frame.minY, detailEdge, accuracy: 0.5)
        let expected = card ? "Sierra" : "Landmark"
        XCTAssertTrue(app.staticTexts["Received \(expected)"].waitForExistence(timeout: 5))
        XCTAssertEqual(destination.value as? String, expected)
        XCTAssertTrue(destination.frame.contains(held))
        if card {
          XCTAssertTrue(app.staticTexts["Detail phases SE"].waitForExistence(timeout: 5))
        }
      }
    }
  }

  @MainActor
  func testHoldConsumesButtonPress() {
    let app = XCUIApplication(bundleIdentifier: "org.exact.skeleton.hold-press-core.release")
    app.launch()
    defer { app.terminate() }

    for (count, label) in ["Direct", "Nested"].enumerated() {
      let button = app.buttons[label]
      XCTAssertTrue(button.waitForExistence(timeout: 5))
      button.press(forDuration: 0.8)
      button.tap()
      app.buttons["Read totals"].tap()
      let expected = count + 1
      XCTAssertTrue(
        app.staticTexts["Taps \(expected), holds \(expected)"].waitForExistence(timeout: 5))
    }
  }

  @MainActor
  private func settle(_ description: String, _ ready: @escaping () -> Bool) {
    let condition = NSPredicate { _, _ in ready() }
    expectation(for: condition, evaluatedWith: self)
    waitForExpectations(timeout: 5) { error in
      if error != nil { XCTFail(description) }
    }
  }

  @MainActor
  func testGroupedDeleteConsumesOneSidewaysDrag() {
    continueAfterFailure = false
    let app = XCUIApplication(bundleIdentifier: "org.exact.skeleton.delete-rows-core.release")
    app.launch()
    defer { app.terminate() }

    let first = app.staticTexts["Oat bowl 0"]
    let second = app.staticTexts["Eggs 0"]
    let day = app.staticTexts["Day 0"]
    settle("The first day should show both rows") { first.exists && second.exists && day.exists }
    let start = day.frame.minX
    let a = first.frame.minX
    let b = second.frame.minX
    func swipe(_ row: XCUIElement, by distance: CGFloat) {
      let from = app.coordinate(withNormalizedOffset: .zero).withOffset(
        CGVector(dx: start + 300, dy: row.frame.midY))
      from.press(
        forDuration: 0, thenDragTo: from.withOffset(CGVector(dx: -distance, dy: 0)),
        withVelocity: 340, thenHoldForDuration: 0)
    }
    for (target, distance) in [(second, CGFloat(110)), (day, CGFloat(285))] {
      swipe(first, by: 110)
      settle("Only the first row should reveal Delete") {
        first.frame.minX < a - 30 && abs(second.frame.minX - b) < 1
          && app.buttons["Oat bowl 0-delete"].isHittable
      }
      swipe(target, by: distance)
      settle("Dismissal should restore both rows on the same page") {
        abs(first.frame.minX - a) < 1 && abs(second.frame.minX - b) < 1
          && abs(day.frame.minX - start) < 1
      }
      XCTAssertTrue(app.staticTexts["Idle 0 on page 0"].exists)
    }
    swipe(day, by: 285)
    settle("The next drag should page") { app.staticTexts["Idle 0 on page 1"].exists }
  }

  @MainActor
  func testDeleteRowInPager() {
    continueAfterFailure = false
    let app = XCUIApplication(bundleIdentifier: "org.exact.skeleton.delete-rows-core.release")
    app.launch()
    defer { app.terminate() }
    let idle = app.staticTexts["Idle 0 on page 0"]
    settle("The counter should start at zero") { idle.exists }
    let x = app.staticTexts["Oat bowl 0"].frame.minX
    let origin = app.coordinate(withNormalizedOffset: .zero)
    func swipe(_ item: String, by distance: CGFloat) {
      let label = app.staticTexts[item]
      XCTAssertTrue(label.isHittable)
      let start = origin.withOffset(CGVector(dx: 319, dy: label.frame.midY))
      start.press(
        forDuration: 0, thenDragTo: start.withOffset(CGVector(dx: -distance, dy: 0)),
        withVelocity: 900, thenHoldForDuration: 0)
    }
    swipe("Disabled 0", by: 280)
    settle("A disabled swipe should leave the action closed") {
      idle.exists && abs(app.staticTexts["Disabled 0"].frame.minX - x) < 1
    }
    swipe("Eggs 0", by: 280)
    let once = app.staticTexts["Eggs 1 on page 0"]
    settle("A full swipe should press once and close the row") {
      once.exists && abs(app.staticTexts["Eggs 0"].frame.minX - x) < 1
    }
    swipe("Oat bowl 0", by: 90)
    let delete = app.buttons["Oat bowl 0-delete"]
    settle("A short swipe should only reveal Delete") { delete.isHittable && once.exists }
    delete.tap()
    settle("Tapping Delete should press once") { app.staticTexts["Oat bowl 2 on page 0"].exists }
  }

  func testDevelopment() { driveGestures("development") }
  func testRelease() { driveGestures("release") }
}
