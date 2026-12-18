import XCTest

final class Observe: XCTestCase {
  func testInlineTargets() {
    let app = XCUIApplication(bundleIdentifier: "BUNDLE_ID")
    app.launch()
    defer { app.terminate() }
    let elements = app.descendants(matching: .any)
    let line = elements["line"].firstMatch
    let link = elements["guide"].firstMatch
    let button = elements["inline"].firstMatch
    guard button.waitForExistence(timeout: 10) else { return XCTFail(app.debugDescription) }
    XCTAssertEqual(app.images.matching(NSPredicate(format: "label == 'Chart'")).count, 1)
    XCTAssertFalse(app.staticTexts["Example"].exists)
    func expectCount(_ count: Int) {
      let predicate = NSPredicate(format: "label == %@", "Count: \(count)")
      XCTAssertTrue(app.staticTexts.matching(predicate).firstMatch.waitForExistence(timeout: 5))
    }
    let hidden = elements.matching(NSPredicate(format: "identifier == %@", "hidden")).firstMatch
    XCTAssertFalse(hidden.exists)
    XCTAssertFalse(app.links["hidden"].exists, app.debugDescription)
    XCTAssertEqual(link.label, "guide")
    XCTAssertEqual(button.label, "add one")
    for item in [link, button] {
      XCTAssertGreaterThan(item.frame.width, 10)
      XCTAssertGreaterThan(item.frame.height, 10)
      XCTAssertTrue(line.frame.insetBy(dx: -1, dy: -1).contains(item.frame))
    }
    XCTAssertGreaterThan(link.frame.minX, line.frame.minX + 10)
    XCTAssertGreaterThan(button.frame.minX, link.frame.maxX)
    let before = link.frame.minX
    let map = elements["map"].firstMatch
    let more = elements["more"].firstMatch
    XCTAssertGreaterThan(map.frame.height, line.frame.height * 1.5)
    XCTAssertGreaterThan(more.frame.height, line.frame.height * 1.5)
    button.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).tap()
    expectCount(1)
    XCTAssertGreaterThan(hidden.frame.width, 10)
    XCTAssertLessThan(link.frame.minX, before - 10)
    XCTAssertLessThan(map.frame.height, line.frame.height * 1.5)
    more.coordinate(withNormalizedOffset: CGVector(dx: 0.15, dy: 0.75)).tap()
    expectCount(2)
  }
}
