extension ExactMacAppDelegate {
  @MainActor func exerciseWindow() {
    guard let window, let host = sessionView, macCoreOffMain else { fatalError("missing worker") }
    func text(_ name: String) -> String {
      guard let id = host.testIds.first(where: { $0.value == name })?.key else { return "" }
      return host.snapshot?.text(id) ?? ""
    }
    func type(_ key: String, _ code: UInt16) {
      window.sendEvent(
        NSEvent.keyEvent(
          with: .keyDown, location: .zero, modifierFlags: [],
          timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
          context: nil, characters: key, charactersIgnoringModifiers: key, isARepeat: false,
          keyCode: code)!)
    }
    func until(_ ready: () -> Bool) {
      let deadline = Date().addingTimeInterval(20)
      while !ready() {
        precondition(Date() < deadline, "opening input stalled at \(text("log"))")
        _ = RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.01))
      }
    }
    window.becomeKey()
    until { host.firstFrameTime != nil }
    precondition(text("row").isEmpty && window.makeFirstResponder(host))
    type("p", 35)
    window.resignKey()
    window.becomeKey()
    type("j", 38)
    type("k", 40)
    precondition(FileManager.default.createFile(atPath: "release-row", contents: nil))
    until { text("row") == "row" && text("log").hasSuffix("k") }
    precondition(text("log") == "rowjrowk", "opening input used the placeholder: \(text("log"))")
    type("j", 38)
    until { text("log") == "rowjrowkrowj" }
    NSApp.terminate(nil)
  }
}
