import UIKit
import XCTest

private enum KeyboardLayout: String, Decodable {
    case english, kana, romaji, azerty
}

private enum KeyboardSearch: Equatable {
    case selected
    case unavailable(Set<KeyboardLayout>)
    case unobserved
}

private struct KeyboardRefusal: LocalizedError, Equatable {
    let layout: KeyboardLayout
    let result: KeyboardSearch

    var errorDescription: String? {
        "UIKit did not offer the \(layout.rawValue) keyboard on iOS \(UIDevice.current.systemVersion): \(result)."
    }
}

private struct ControlCase: Decodable {
    struct Step: Decodable {
        let kind: String
        let target: String?
        let value: String?
        let host: [String: String]
        let read: String
    }
    let id: String
    let controls: [String]
    let keyboard: KeyboardLayout?
    let steps: [Step]
}

final class ControlSession: XCTestCase {
    func testInstalledKeyboards() {
        continueAfterFailure = false
        let app = XCUIApplication(bundleIdentifier: "org.exact.skeleton.native-controls.release")
        app.launch()
        defer { app.terminate() }
        let field = app.textFields["Blur field"]
        XCTAssertTrue(field.waitForExistence(timeout: 10), app.debugDescription)
        field.tap()
        let required = KeyboardSearch.unavailable([.english, .kana, .romaji])
        let deadline = ProcessInfo.processInfo.systemUptime + 30
        var observed: KeyboardSearch
        repeat {
            observed = findKeyboard(.azerty, in: app, field: field)
            if observed == required {
                print("CONTROL-KEYBOARDS english kana romaji")
                return
            }
        } while ProcessInfo.processInfo.systemUptime < deadline
        let layouts: String
        switch observed {
        case .unavailable(let modes): layouts = modes.map(\.rawValue).sorted().joined(separator: " ")
        case .selected: layouts = "azerty"
        case .unobserved: layouts = "no software keyboard"
        }
        XCTFail("native-controls keyboard precondition: expected english kana romaji; observed \(layouts)")
    }

    func testControlSession() throws {
        let cases = try JSONDecoder().decode([ControlCase].self, from: XCTUnwrap(Data(base64Encoded: controlCases)))
        continueAfterFailure = false
        let layouts = Set(cases.compactMap(\.keyboard)).sorted { $0.rawValue < $1.rawValue }
        for flavor in ["release", "development"] {
            let app = XCUIApplication(bundleIdentifier: "org.exact.skeleton.native-controls.\(flavor)")
            app.launch()
            let next = app.buttons["Next case"]
            XCTAssertTrue(next.waitForExistence(timeout: 10), app.debugDescription)
            let setup = app.textFields["Blur field"]
            setup.tap()
            for layout in layouts + [.english] {
                try selectKeyboard(layout, in: app, field: setup)
            }
            for (number, sequence) in cases.enumerated() {
                if number > 0 { next.tap() }
                try observe(sequence, in: app, flavor: flavor)
            }
            app.terminate()
        }
        for (id, seed) in [
            ("own-refused", "field-keeps-rejected"),
            ("ime-cancel-heard", "field-repeats-composition-end"),
            ("end-unread-text", "field-ignores-policy"),
        ] {
            let index = try XCTUnwrap(cases.firstIndex { $0.id == id })
            let seeded = XCUIApplication(bundleIdentifier: "org.exact.skeleton.native-controls.development")
            seeded.launchArguments = ["--applier-seed", seed]
            seeded.launch()
            let next = seeded.buttons["Next case"]
            XCTAssertTrue(next.waitForExistence(timeout: 10), seeded.debugDescription)
            for _ in 0..<index { next.tap() }
            if let keyboard = cases[index].keyboard {
                let setup = seeded.textFields["Blur field"]
                setup.tap()
                try selectKeyboard(keyboard, in: seeded, field: setup)
            }
            try observe(cases[index], in: seeded, flavor: seed)
            seeded.terminate()
        }
    }

  func testNativeReaders() throws {
    continueAfterFailure = false
    for flavor in ["release", "development"] {
      let app = XCUIApplication(bundleIdentifier: "org.exact.skeleton.native-controls.\(flavor)")
      app.launch()
      defer { app.terminate() }
      let page = app.buttons["Native readers"]
      XCTAssertTrue(page.waitForExistence(timeout: 10), app.debugDescription)
      app.typeKey("j", modifierFlags: [])
      let field = app.textFields["Keyboard field"]
      XCTAssertTrue(field.waitForExistence(timeout: 5))
      field.tap()
      field.typeKey(XCUIKeyboardKey.downArrow, modifierFlags: [])
      XCTAssertTrue(app.staticTexts["Key 1 ArrowDown|ArrowDown|false"].waitForExistence(timeout: 5))
      XCTAssertTrue(app.staticTexts["Route capture field bubble"].waitForExistence(timeout: 5))
      field.typeKey(XCUIKeyboardKey.upArrow, modifierFlags: [])
      XCTAssertTrue(app.staticTexts["Key 2 ArrowUp|ArrowUp|false"].waitForExistence(timeout: 5))
      field.typeKey(XCUIKeyboardKey.upArrow, modifierFlags: .shift)
      XCTAssertTrue(app.staticTexts["Route stop"].waitForExistence(timeout: 5))
      XCTAssertTrue(app.staticTexts["Key 2 ArrowUp|ArrowUp|false"].exists)
      let editor = app.textFields["Authored editable"]
      editor.tap()
      editor.typeKey(XCUIKeyboardKey.downArrow, modifierFlags: [])
      XCTAssertTrue(app.staticTexts["Route capture bubble"].waitForExistence(timeout: 5))
      app.buttons["Open prompt"].tap()
      let alert = app.alerts["Prompt"]
      let prompt = alert.textFields["Prompt field"]
      XCTAssertTrue(prompt.waitForExistence(timeout: 5))
      prompt.tap()
      prompt.typeKey(XCUIKeyboardKey.leftArrow, modifierFlags: [])
      prompt.typeKey(XCUIKeyboardKey.rightArrow, modifierFlags: [])
      alert.buttons["Done"].tap()
      XCTAssertTrue(
        app.staticTexts["Key 4 ArrowRight|ArrowRight|false"].waitForExistence(timeout: 5))
      field.tap()
      field.typeKey(XCUIKeyboardKey.rightArrow, modifierFlags: [])
      XCTAssertTrue(
        app.staticTexts["Key 5 ArrowRight|ArrowRight|false"].waitForExistence(timeout: 5))
      if XCUIDevice.shared.supportsPointerInteraction {
        let anchor = app.staticTexts["Pointer anchor"]
        anchor.coordinate(withNormalizedOffset: CGVector(dx: 1, dy: 0.5))
          .withOffset(CGVector(dx: 60, dy: 0)).hover()
        XCTAssertTrue(app.staticTexts["Hover 1 true"].waitForExistence(timeout: 5))
        app.buttons["Below hover"].hover()
        XCTAssertTrue(app.staticTexts["Hover 2 false"].waitForExistence(timeout: 5))
        print("CONTROL-READERS \(flavor) keyboard prompt hover")
      } else {
        print("CONTROL-READERS \(flavor) keyboard prompt; platform pointer awaited")
      }
    }
  }

    func testUnreadEditorPolicy() {
        continueAfterFailure = false
        for flavor in ["release", "development", "field-ignores-policy"] {
            let seeded = flavor == "field-ignores-policy"
            let publication = seeded ? "development" : flavor
            let app = XCUIApplication(bundleIdentifier: "org.exact.skeleton.native-controls.\(publication)")
            if seeded { app.launchArguments = ["--applier-seed", flavor] }
            app.launch()
            defer { app.terminate() }
            let page = app.buttons["Native readers"]
            XCTAssertTrue(page.waitForExistence(timeout: 10), app.debugDescription)
            page.tap()
            for (label, expected, seedValue) in [
                ("Unread literal", "Initial", "InitialX"),
                ("Unread unbound", "", "X"),
                ("Authored editable", "InitialX", "InitialX"),
            ] {
                let field = app.textFields[label]
                XCTAssertTrue(field.waitForExistence(timeout: 5))
                field.tap()
                field.typeText("X")
                XCTAssertEqual(field.value as? String ?? "", seeded ? seedValue : expected, "\(flavor) \(label)")
            }
        }
    }

    private func observe(_ sequence: ControlCase, in app: XCUIApplication, flavor: String) throws {
        var steps: [[String: Any]] = []
        var mark: String?
        for (index, step) in sequence.steps.enumerated() {
            let field = app.textFields["Field " + (step.target ?? "")]
            switch step.kind {
            case "activate": break
            case "focus": if field.isEnabled { field.tap() }
            case "blur": app.textFields["Blur field"].tap()
            case "type":
                if field.exists && field.isEnabled {
                    let value = try XCTUnwrap(step.value)
                    try selectKeyboard(.english, in: app, field: field)
                    field.typeKey("a", modifierFlags: .command)
                    if value.isEmpty {
                        field.typeKey(XCUIKeyboardKey.delete, modifierFlags: [])
                    } else if value.utf8.count == 1 {
                        field.typeKey(value, modifierFlags: [])
                    } else {
                        UIPasteboard.general.string = value
                        field.typeKey("v", modifierFlags: .command)
                    }
                }
            case "compose":
                let value = try XCTUnwrap(step.value)
                let mode = try XCTUnwrap(sequence.keyboard)
                if mark == nil { try selectKeyboard(mode, in: app, field: field) }
                if mode == .romaji {
                    field.typeKey(value == "k" ? "k" : "a", modifierFlags: [])
                } else {
                    app.keyboards.firstMatch.keys[value].tap()
                }
                XCTAssertTrue(app.staticTexts[value].exists, "the input method did not offer \(value)")
                mark = value
            case "commit":
                let candidate = app.staticTexts[try XCTUnwrap(mark)]
                candidate.tap()
                XCTAssertFalse(candidate.exists, "the input method still holds its marked text")
                mark = nil
            case "abandon":
                let candidate = app.staticTexts[try XCTUnwrap(mark)]
                app.keyboards.firstMatch.keys["delete"].tap()
                XCTAssertFalse(candidate.exists, "the input method still holds its marked text")
                mark = nil
            case "turn", "mount", "remove", "disable", "enable":
                app.buttons["Step \(index)"].tap()
            default:
                XCTFail("No UIKit driver for \(step.kind)")
            }
            let read = app.staticTexts.matching(NSPredicate(format: "label BEGINSWITH %@", "Read")).firstMatch
            let actualRead = read.label
            var host: [String: String] = [:]
            for name in sequence.controls {
                let editor = app.textFields["Field " + name]
                if editor.exists { host[name] = editor.value as? String ?? "" }
            }
            steps.append([
                "kind": step.kind, "host": host, "app": actualRead,
                "expectedHost": step.host, "expectedApp": step.read,
                "agrees": actualRead == step.read && host == step.host,
            ])
        }
        let row: [String: Any] = ["flavor": flavor, "id": sequence.id, "steps": steps]
        let data = try JSONSerialization.data(withJSONObject: row, options: [.sortedKeys])
        print("CONTROL-CENSUS " + String(decoding: data, as: UTF8.self))
    }

    func testUnavailableKeyboardIsRefused() {
        continueAfterFailure = false
        let unavailable = KeyboardSearch.unavailable([.english, .kana, .romaji])
        for flavor in ["release", "development"] {
            let app = XCUIApplication(bundleIdentifier: "org.exact.skeleton.native-controls.\(flavor)")
            app.launch()
            defer { app.terminate() }
            let field = app.textFields["Blur field"]
            XCTAssertTrue(field.waitForExistence(timeout: 10), app.debugDescription)
            XCTAssertEqual(findKeyboard(.azerty, in: app, field: field), .unobserved)
            field.tap()
            XCTAssertEqual(
                findKeyboard(.azerty, in: app, field: field),
                unavailable,
                "A refusal requires observing the installed keyboard cycle."
            )
            XCTAssertEqual(findKeyboard(.english, in: app, field: field), .selected)
            XCTAssertThrowsError(try selectKeyboard(.azerty, in: app, field: field)) { error in
                XCTAssertEqual(
                    error as? KeyboardRefusal,
                    KeyboardRefusal(layout: .azerty, result: unavailable)
                )
            }
        }
    }

    private func selectKeyboard(_ mode: KeyboardLayout, in app: XCUIApplication, field: XCUIElement) throws {
        let result = findKeyboard(mode, in: app, field: field)
        guard result == .selected else { throw KeyboardRefusal(layout: mode, result: result) }
    }

    private func findKeyboard(_ mode: KeyboardLayout, in app: XCUIApplication, field: XCUIElement) -> KeyboardSearch {
        let board = app.keyboards.firstMatch
        guard board.exists else { return .unobserved }
        var visited: Set<KeyboardLayout> = []
        for attempt in 0...5 {
            if attempt > 0 { field.typeKey(XCUIKeyboardKey.space, modifierFlags: .control) }
            if let current = layout(on: board) {
                if current == mode { return .selected }
                visited.insert(current)
            }
        }
        return visited.isEmpty ? .unobserved : .unavailable(visited)
    }

    private func layout(on board: XCUIElement) -> KeyboardLayout? {
        if board.keys["か"].exists { return .kana }
        if board.keys["ー"].exists || board.buttons["改行"].exists
            || board.keys["あいう"].exists || board.buttons["あいう"].exists { return .romaji }
        let lower = board.keys["q"].exists
        let q = board.keys[lower ? "q" : "Q"], a = board.keys[lower ? "a" : "A"]
        guard q.exists, a.exists else { return nil }
        let z = board.keys[lower ? "z" : "Z"]
        let azerty = z.exists && abs(z.frame.midY - a.frame.midY) < 5 && a.frame.midY < q.frame.midY
        return azerty ? .azerty : .english
    }

}
