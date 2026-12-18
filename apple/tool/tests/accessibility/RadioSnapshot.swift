import XCTest

final class Observe: XCTestCase {
  func testRadioChoices() {
    let app = XCUIApplication(bundleIdentifier: "BUNDLE_ID")
    let device = XCUIDevice.shared
    let original = device.orientation
    defer {
      device.orientation = original
      app.terminate()
    }
    device.orientation = .portrait
    app.launch()
    func center(_ button: XCUIElement) -> XCUICoordinate {
      button.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5))
    }
    func expect(_ title: String) {
      XCTAssertTrue(
        app.staticTexts["Mode \(title)"].waitForExistence(timeout: 5), app.debugDescription)
      XCTAssertTrue(app.buttons[title].isSelected)
      XCTAssertTrue(app.buttons["Reverse \(title)"].isSelected)
    }
    let a = app.buttons["A"]
    let b = app.buttons["B"]
    let reverse = app.buttons["Reverse B"]
    expect("A")
    XCTAssertEqual(app.buttons.matching(identifier: "A").count, 1)
    XCTAssertFalse(reverse.isEnabled)
    XCTAssertLessThan(reverse.frame.minX, app.buttons["Reverse A"].frame.minX)
    center(a).press(forDuration: 0.1, thenDragTo: center(b))
    expect("B")
    XCTAssertTrue(reverse.isEnabled)
    let portrait = b.frame.maxX
    device.orientation = .landscapeLeft
    let wider = NSPredicate { _, _ in b.exists && b.frame.maxX > portrait }
    let expanded = XCTNSPredicateExpectation(predicate: wider, object: b)
    XCTAssertEqual(XCTWaiter.wait(for: [expanded], timeout: 5), .completed)
    center(app.buttons["Reverse A"]).tap()
    expect("A")
    let toggle = app.buttons["Toggle choices"]
    toggle.tap()
    XCTAssertTrue(b.waitForNonExistence(timeout: 5))
    center(app.buttons["Custom B"]).tap()
    toggle.tap()
    XCTAssertTrue(b.waitForExistence(timeout: 5))
    expect("B")
    center(a).tap()
    expect("A")
  }
}
