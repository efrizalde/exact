import XCTest

final class Observe: XCTestCase {
  func testSelectRows() {
    let app = XCUIApplication(bundleIdentifier: "PRODUCT_IDENTIFIER")
    app.launch()
    let table = app.tables.firstMatch
    XCTAssertTrue(table.waitForExistence(timeout: 10))
    let scope = app.segmentedControls["Scope"]
    let all = scope.buttons["scope-all"]
    let local = scope.buttons["scope-local"]
    func assertScope(_ value: String, _ changes: Int) {
      XCTAssertTrue(
        app.staticTexts["Scope \(value) changes \(changes)"].waitForExistence(timeout: 5))
      XCTAssertEqual(all.isSelected, value == "all")
      XCTAssertEqual(local.isSelected, value == "local")
    }
    assertScope("all", 0)
    local.tap()
    assertScope("local", 1)
    local.tap()
    assertScope("local", 1)
    table.swipeDown()
    table.staticTexts["Unavailable"].tap()
    XCTAssertTrue(app.staticTexts["Settings visits 0"].exists)
    for (index, title) in ["Profile", "Profile", "Alerts"].enumerated() {
      table.staticTexts[title].tap()
      let destination = app.staticTexts["\(title.lowercased()) visit \(index + 1)"]
      XCTAssertTrue(destination.waitForExistence(timeout: 5))
      XCTAssertFalse(table.exists)
      XCTAssertFalse(scope.exists)
      app.buttons["Back to settings"].tap()
      XCTAssertTrue(table.waitForExistence(timeout: 5))
      XCTAssertTrue(app.staticTexts["Settings visits \(index + 1)"].exists)
      assertScope("local", 1)
    }
    app.buttons["Reset scope"].tap()
    assertScope("all", 1)
    local.tap()
    assertScope("local", 2)
    all.tap()
    assertScope("all", 3)
  }
}
