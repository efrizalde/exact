extension ExactMacAppDelegate {
  @MainActor func exerciseWindow() {
    startIfNeeded()
    guard let win = window, let host = sessionView else { fatalError("missing boot window") }
    func waitFor(_ ready: () -> Bool) {
      let deadline = Date().addingTimeInterval(10)
      while !ready() {
        precondition(Date() < deadline, "timed out waiting for the first frame")
        RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.01))
      }
    }
    waitFor { host.snapshot != nil }
    let first = host.snapshot!
    guard first.header.revision == 1 else {
      fatalError("opened at revision \(first.header.revision)")
    }
    let args = ProcessInfo.processInfo.arguments
    let systemDark = NSApp.effectiveAppearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
    let dark = args.contains("dark") || (!args.contains("light") && systemDark)
    let scheme = host.testIds.first { $0.value == "scheme" }!.key
    guard first.text(scheme) == (dark ? "dark" : "light"), host.isDarkAppearance == dark else {
      fatalError(
        "viewport \(first.text(scheme)), window dark=\(host.isDarkAppearance), args \(args)")
    }

    win.layoutIfNeeded()
    host.layoutSubtreeIfNeeded()
    host.displayIfNeeded()
    let root = host.testIds.first { $0.value == "root" }!.key
    let box = host.views[root] as! SceneBoxView
    func checkPaint(_ expectedDark: Bool) {
      box.updateLayer()
      let color = packedCGColor(expectedDark ? 0x0F17_2AFF : 0xF8FA_FCFF)
      guard box.layer?.backgroundColor == color else {
        fatalError(
          "expected dark=\(expectedDark), got \(String(describing: box.layer?.backgroundColor)), args \(args)"
        )
      }
    }
    checkPaint(dark)
    waitFor { macEditsSettled(host) }
    guard host.snapshot!.header.revision == 1 else {
      fatalError("redundant revision after opening")
    }

    // A window override changes paint. Resetting it restores the launch preference.
    var reveal = MacReveal()
    host.applyMacHostCommand(1, dark ? 1 : 2, &reveal)
    checkPaint(!dark)
    host.applyMacHostCommand(1, 0, &reveal)
    checkPaint(dark)
    NSApp.terminate(nil)
  }
}
