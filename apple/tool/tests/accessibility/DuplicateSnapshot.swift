import XCTest

final class Observe: XCTestCase {
  private func collect(
    _ node: any XCUIElementSnapshot, _ scrolls: [String] = []
  ) -> [(node: any XCUIElementSnapshot, scrolls: [String])] {
    let descendants = node.elementType == .scrollView ? scrolls + [node.identifier] : scrolls
    return [(node, scrolls)] + node.children.flatMap { collect($0, descendants) }
  }

  private func check(_ kind: String, _ publication: String) throws {
    let app = XCUIApplication(
      bundleIdentifier: "org.exact.skeleton.accessibility-duplicate-\(kind).\(publication)")
    app.launch()
    defer { app.terminate() }

    let rows = collect(try app.snapshot())
    let page = rows.filter { $0.node.identifier == "catalogue-page" }
    XCTAssertEqual(page.count, 1)
    let title = rows.filter { $0.node.identifier == "catalogue-heading" }
    XCTAssertEqual(title.map { $0.node.elementType }, [.staticText])
    let inset = app.descendants(matching: .any)["catalogue-inset"].firstMatch
    XCTAssertTrue(inset.exists && inset.isHittable)
    let paths = Dictionary(
      uniqueKeysWithValues: (0..<6).map { ("filter-\($0)", "filter-scroll") }
        + (0..<3).flatMap { strip in (0..<4).map { ("card-\(strip)-\($0)", "strip-\(strip)") } })
    let nested = app.scrollViews["catalogue-scroll"].scrollViews["filter-scroll"].firstMatch
    let text = app.staticTexts["filter-heading"].firstMatch
    let button = nested.buttons["filter-0"].firstMatch
    let textHittable = text.exists && text.isHittable
    let buttonHittable = button.exists && button.isHittable
    if let frame = page.first?.node.frame, button.exists {
      XCTAssertTrue(frame.contains(CGPoint(x: button.frame.midX, y: button.frame.midY)))
    }
    let titleCount = rows.filter {
      $0.node.identifier == "filter-0" && $0.node.elementType == .button
    }.flatMap { $0.node.children }.filter {
      $0.elementType == .staticText && $0.label == "Filter 0"
    }.count
    print(
      "AX \(kind) \(publication) nodes=\(rows.count) text=\(textHittable) button=\(buttonHittable) titles=\(titleCount)"
    )
    XCTAssertTrue(textHittable, "The nested Filters text is visible")
    if text.exists && nested.exists {
      XCTAssertTrue(nested.frame.contains(CGPoint(x: text.frame.midX, y: text.frame.midY)))
    }
    XCTAssertTrue(buttonHittable, "The nested Filter 0 button is visible")
    XCTAssertGreaterThanOrEqual(titleCount, 1, "UIKit exposes the title beneath its control")
    for (id, scroll) in paths.sorted(by: { $0.key < $1.key }) {
      let copies = rows.filter { $0.node.elementType == .button && $0.node.identifier == id }
        .map(\.scrolls)
      let expected = [["catalogue-scroll", scroll]]
      XCTAssertEqual(copies, expected, "\(id) has one native scroll path")
    }
    // A card's texts sit beneath a control that lists its own elements; each is still published once.
    for label in ["Card 1-0", "Detail 1-0", "Price 1-0", "Detail 2-3"] {
      let copies = rows.filter { $0.node.elementType == .staticText && $0.node.label == label }
      XCTAssertEqual(copies.count, 1, "\(label) is published once")
    }
    for id in ["tab-shop", "tab-saved", "tab-account"] {
      let copies = rows.filter { $0.node.elementType == .button && $0.node.identifier == id }
        .map(\.scrolls)
      XCTAssertEqual(copies, [[]], "\(id) is published once, outside every scroll view")
    }
    button.tap()
    let all = app.descendants(matching: .any)
    XCTAssertTrue(all["updated-page"].firstMatch.waitForExistence(timeout: 3))
    XCTAssertFalse(all["catalogue-page"].firstMatch.exists)
    XCTAssertFalse(inset.exists)
    XCTAssertTrue(nested.buttons["filter-5"].firstMatch.isHittable)
  }

  private struct Entry: Hashable, CustomStringConvertible {
    let type: XCUIElement.ElementType
    let id: String
    let label: String

    var description: String { "\(type) [\(id)] \(label)" }

    init(_ type: XCUIElement.ElementType, _ id: String, _ label: String) {
      self.type = type
      self.id = id
      self.label = label
    }

    init(_ node: any XCUIElementSnapshot) {
      self.init(node.elementType, node.identifier, node.label)
    }
  }

  private func checkPainted(_ publication: String, seed: Bool = false) throws {
    let kind = seed ? "painted-seed" : "painted"
    let app = XCUIApplication(
      bundleIdentifier: "org.exact.skeleton.accessibility-duplicate-\(kind).\(publication)")
    app.launch()
    defer { app.terminate() }

    let snapshot = try app.snapshot()
    var titles: [Entry: Int] = [:]
    var actual: [Entry: Int] = [:]
    func count(_ node: any XCUIElementSnapshot, controlLabel: String? = nil) {
      let entry = Entry(node)
      let control = entry.type == .button || entry.type == .radioButton
      if control || entry.type == .staticText || entry.label == "Choices" {
        // A title is the control's own text or the untagged inset button UIKit reports beneath a tab.
        if entry.label == controlLabel && (entry.type == .staticText || entry.id.isEmpty) {
          titles[entry, default: 0] += 1
        } else {
          actual[entry, default: 0] += 1
        }
      }
      for child in node.children {
        count(child, controlLabel: control ? entry.label : nil)
      }
    }
    count(snapshot)

    var entries = [
      Entry(.staticText, "catalogue-heading", "Catalogue"),
      Entry(.staticText, "filter-heading", "Filters"),
      Entry(.staticText, "", "Limited quantity"),
      Entry(.staticText, "", "Five dollars"),
      Entry(.other, "fixture-choices", "Choices"),
    ]
    entries += (1...4).map { Entry(.button, "radio-\($0)", "Item \($0)") }
    entries += (0..<6).map { Entry(.button, "filter-\($0)", "Filter \($0)") }
    for strip in 0..<3 {
      for slot in 0..<4 {
        let suffix = "\(strip)-\(slot)"
        var labels = ["Card \(suffix)", "Detail \(suffix)"]
        if slot.isMultiple(of: 2) { labels.append("Price \(suffix)") }
        entries.append(Entry(.button, "card-\(suffix)", labels.joined(separator: " ")))
        entries += labels.map { Entry(.staticText, "", $0) }
      }
    }
    for (id, title) in [("shop", "A"), ("saved", "B"), ("account", "C")] {
      entries.append(Entry(.button, "tab-\(id)", "Tab \(title)"))
    }
    let text = app.staticTexts["filter-heading"].firstMatch
    let button = app.buttons["filter-0"].firstMatch
    let radio = app.descendants(matching: .any)["radio-1"].firstMatch
    let hittable = [text, button, radio].map { $0.exists && $0.isHittable }
    print(
      "AX \(kind) \(publication) nodes=\(collect(snapshot).count) hittable=\(hittable) titles=\(titles)"
    )
    XCTAssertEqual(hittable, [true, true, true])
    let expected = Dictionary(uniqueKeysWithValues: entries.map { ($0, 1) })
    let differences = Set(actual.keys).union(expected.keys).sorted {
      $0.description < $1.description
    }.compactMap { key -> String? in
      let copies = actual[key, default: 0]
      let wanted = expected[key, default: 0]
      return copies == wanted ? nil : "\(key) has \(copies) copies, expected \(wanted)"
    }
    if seed {
      XCTAssertEqual(actual, expected.mapValues { _ in 2 })
      XCTExpectFailure("The scroll-only filter publishes both paths") {
        XCTAssertTrue(differences.isEmpty, differences.joined(separator: "\n"))
      }
    } else {
      XCTAssertTrue(differences.isEmpty, differences.joined(separator: "\n"))
    }
    XCTAssertEqual(
      collect(snapshot).filter { $0.node.identifier == "fixture-tabs" }.count, seed ? 2 : 1)

    app.terminate()
    app.launchArguments = ["--url", "exact3:///saved"]
    app.launch()
    XCTAssertTrue(app.staticTexts["Empty section"].firstMatch.waitForExistence(timeout: 5))
    let tab = app.buttons["tab-shop"].firstMatch
    XCTAssertTrue(tab.exists && tab.isHittable)
  }

  func testBarredRelease() throws {
    let app = XCUIApplication(
      bundleIdentifier: "org.exact.skeleton.accessibility-duplicate-barred.release")
    app.launch()
    defer { app.terminate() }
    let rows = collect(try app.snapshot())
    let bars = rows.filter { $0.node.elementType == .navigationBar }.count
    let buttons = rows.filter { $0.node.identifier == "filter-0" }.count
    print("AX barred release nodes=\(rows.count) bars=\(bars) filter-0=\(buttons)")
    XCTAssertEqual(bars, 1, "A visible navigation bar has one path")
    XCTAssertEqual(buttons, 1)
  }
  func testPaintedDevelopment() throws { try checkPainted("development") }
  func testPaintedRelease() throws { try checkPainted("release") }
  func testScrollOnlySeed() throws { try checkPainted("release", seed: true) }
  func testPlainDevelopment() throws { try check("plain", "development") }
  func testPlainRelease() throws { try check("plain", "release") }
  func testRoutedDevelopment() throws { try check("routed", "development") }
  func testRoutedRelease() throws { try check("routed", "release") }
}
