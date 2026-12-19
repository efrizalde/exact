import Darwin
import XCTest

final class Observe: XCTestCase {
  private func openResident(_ path: String) throws {
    var address = sockaddr_un()
    address.sun_family = sa_family_t(AF_UNIX)
    withUnsafeMutableBytes(of: &address.sun_path) {
      $0.copyBytes(from: path.utf8CString.map(UInt8.init(bitPattern:)))
    }
    let descriptor = socket(AF_UNIX, SOCK_STREAM, 0)
    _ = try XCTUnwrap(descriptor >= 0 ? descriptor : nil)
    let handle = FileHandle(fileDescriptor: descriptor, closeOnDealloc: true)
    var timeout = timeval(tv_sec: 5, tv_usec: 0)
    let timed = setsockopt(
      descriptor, SOL_SOCKET, SO_RCVTIMEO, &timeout, socklen_t(MemoryLayout<timeval>.size))
    _ = try XCTUnwrap(timed == 0 ? true : nil, "could not bound the resident reply")
    let deadline = Date().addingTimeInterval(5)
    while withUnsafePointer(
      to: address,
      {
        $0.withMemoryRebound(to: sockaddr.self, capacity: 1) {
          connect(descriptor, $0, socklen_t(MemoryLayout<sockaddr_un>.size))
        }
      }) != 0
    {
      _ = try XCTUnwrap(Date() < deadline ? true : nil, "resident socket did not start")
      Thread.sleep(forTimeInterval: 0.02)
    }
    try handle.write(contentsOf: Data("{\"open\":\"/\"}\n".utf8))
    var bytes = Data()
    var buffer = [UInt8](repeating: 0, count: 4096)
    while !bytes.contains(10) {
      let count = buffer.withUnsafeMutableBytes { read(descriptor, $0.baseAddress, $0.count) }
      _ = try XCTUnwrap(count > 0 ? count : nil, "resident did not answer the open")
      bytes.append(contentsOf: buffer.prefix(count))
    }
    let reply = try XCTUnwrap(JSONSerialization.jsonObject(with: bytes) as? [String: Any])
    let result = reply["result"] as? [String: Any]
    let accepted = result?["Ok"] as? [String: Any]
    let opened = accepted?["opened"] as? [String: String]
    XCTAssertEqual(opened?["Ok"], "/", String(decoding: bytes, as: UTF8.self))
  }

  func testResidentKeyboardReturn() throws {
    for session in ["with-submit", "without-submit"] {
      let app = XCUIApplication(
        bundleIdentifier: "org.exact.skeleton.com.exact.hello.development.\(session)")
      let socket = "/tmp/ex3-return-\(UUID().uuidString)"
      let witness = socket + ".witness"
      defer {
        try? FileManager.default.removeItem(atPath: socket)
        try? FileManager.default.removeItem(atPath: witness)
      }
      app.launchArguments = ["--host-socket", socket, "--host-witness", witness]
      app.launch()
      try openResident(socket)
      let field = app.textFields["editor"]
      guard field.waitForExistence(timeout: 5) else {
        XCTFail("The stamped \(session) editor must be visible")
        app.terminate()
        continue
      }
      field.tap()
      field.typeText("resident\n")
      let receipt = app.staticTexts["submitted"]
      if session == "with-submit" {
        XCTAssertTrue(
          receipt.wait(for: \.label, toEqual: "Submitted: [resident]", timeout: 2), receipt.label)
        XCTAssertEqual(field.value as? String, "")
      } else {
        XCTAssertEqual(field.value as? String, "resident")
        XCTAssertEqual(receipt.label.trimmingCharacters(in: .whitespaces), "Submitted:")
      }
      print("UIKIT FIELD RESIDENT \(session)")
      app.terminate()
    }
  }

  func testTypingBurst() {
    var findings = [String]()
    for flavor in ["development", "release"] {
      let app = XCUIApplication(bundleIdentifier: "org.exact.skeleton.phase-field-echo.\(flavor)")
      app.launch()
      let field = app.textFields["editor"]
      let clear = app.buttons["Clear"]
      guard field.waitForExistence(timeout: 5), clear.exists else {
        XCTFail("The \(flavor) editor and clear action must be visible")
        app.terminate()
        continue
      }
      let model = app.staticTexts["model"]
      var exact = 0
      for trial in 1...50 {
        if trial > 1 { clear.tap() }
        field.tap()
        field.typeText("jacket")
        let settled = model.wait(for: \.label, toEqual: "Model: jacket", timeout: 1)
        if settled && field.value as? String == "jacket" {
          exact += 1
        } else {
          findings.append(
            "\(flavor) trial \(trial): editor \(String(describing: field.value)), \(model.label)")
        }
      }
      print("UIKIT FIELD BURST \(flavor) \(exact)/50")
      app.buttons["uppercase"].tap()
      for trial in 1...5 {
        if trial > 1 { clear.tap() }
        field.tap()
        for (keys, expected) in [
          ("abcdefghijklmnopq", "ABCDEFGHIJKLMNOPQ"), ("7", "ABCDEFGHIJKLMNOPQ7"),
        ] {
          field.typeText(keys)
          if !model.wait(for: \.label, toEqual: "Model: \(expected)", timeout: 1)
            || field.value as? String != expected
          {
            findings.append(
              "\(flavor) uppercase \(trial): expected \(expected), got \(String(describing: field.value)), \(model.label)"
            )
          }
        }
      }
      app.terminate()
    }
    XCTAssertEqual(findings, [])
  }

  func testKeyboardReturn() {
    var findings = [String]()
    for flavor in ["development", "release"] {
      let app = XCUIApplication(
        bundleIdentifier: "org.exact.skeleton.phase-field-lifetime.\(flavor)")
      app.launch()
      let field = app.textFields["editor"]
      let model = app.staticTexts["model"]
      let submitted = app.staticTexts["submitted"]
      guard field.waitForExistence(timeout: 5), model.exists, submitted.exists else {
        XCTFail("The \(flavor) editor and receipts must be visible")
        app.terminate()
        continue
      }
      var exact = 0
      for trial in 1...20 {
        let value = "value\(trial)"
        field.tap()
        field.typeText(value)
        let typed = model.wait(for: \.label, toEqual: "Model: \(value)", timeout: 1)
        field.typeText("\n")
        let delivered = submitted.wait(for: \.label, toEqual: "Submitted: \(value)", timeout: 1)
        if typed && delivered && model.label.trimmingCharacters(in: .whitespaces) == "Model:"
          && (field.value as? String ?? "").isEmpty
        {
          exact += 1
        } else {
          findings.append(
            "\(flavor) trial \(trial): editor \(String(describing: field.value)), \(model.label), \(submitted.label)"
          )
          app.buttons["Submit"].tap()
        }
      }
      print("UIKIT FIELD RETURN \(flavor) \(exact)/20")
      app.terminate()
    }
    XCTAssertEqual(findings, [])
  }
}
