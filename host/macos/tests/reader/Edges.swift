import WebKit

extension ExactMacAppDelegate {
  @MainActor func exerciseWindow() {
    guard #available(macOS 26.0, *) else { return }
    applicationDidFinishLaunching(Notification(name: NSApplication.didFinishLaunchingNotification))
    guard let window, let host = sessionView else { fatalError("no window") }
    window.layoutIfNeeded()
    func waitFor(_ label: String, _ ready: () -> Bool) {
      let deadline = Date().addingTimeInterval(6)
      while !ready() {
        if Date() > deadline { fatalError(label) }
        RunLoop.main.run(until: Date().addingTimeInterval(0.02))
      }
    }
    var view: ExactWebViewReader? {
      host.testIds.first { $0.value == "message" }.flatMap {
        host.views[$0.key] as? ExactWebViewReader
      }
    }
    waitFor("no reader") { view?.subviews.first is WKWebView }
    let reader = view!
    let web = reader.subviews[0] as! WKWebView
    func check(_ bottom: CGFloat, spread: CGFloat) {
      // The frame already clears ten points by placement.
      host.additionalSafeAreaInsets = NSEdgeInsets(top: 0, left: 0, bottom: bottom + 10, right: 0)
      window.layoutIfNeeded()
      precondition(reader.safeAreaInsets.bottom == bottom && web.bounds.height == 130)
      var last: [CGFloat] = []
      var busy = false
      let deadline = Date().addingTimeInterval(4)
      waitFor("guest never settled") {
        if last == [130 - bottom, spread] { return true }
        if Date() > deadline {
          fatalError(
            "safe \(reader.safeAreaInsets) obscured \(web.obscuredContentInsets) guest \(last)")
        }
        if !busy {
          busy = true
          web.evaluateJavaScript(
            """
            [document.querySelector('footer').getBoundingClientRect().bottom,
             document.querySelector('div').offsetHeight - document.querySelector('div + div').offsetHeight]
            """, in: nil, in: .defaultClient
          ) { result in
            last = (try? result.get() as? [CGFloat]) ?? []
            busy = false
          }
        }
        return false
      }
      precondition(web.obscuredContentInsets.bottom == bottom)
      precondition(reader.subviews.first === web)
    }
    check(0, spread: 0)
    check(40, spread: 40)
    let size = host.bounds.size
    window.setContentSize(NSSize(width: size.width + 33, height: size.height))
    window.layoutIfNeeded()
    waitFor("new frame width") { web.bounds.width == size.width + 33 }
    check(40, spread: 0)
    check(20, spread: 20)
    precondition(web.minimumViewportInset.bottom == 20 && web.maximumViewportInset.bottom == 40)
    check(0, spread: 40)

    // A side inset can invalidate a queued height with no change to the outer frame.
    let probe = ExactWebViewReader(frame: NSRect(x: 0, y: 0, width: 400, height: 100))
    host.addSubview(probe)
    let page = """
      <style>body{margin:0;height:75px}@media(max-width:380px){body{height:40px}}</style>Message
      """
    var refusals = 0
    var delivered: [Float] = []
    var ready = false
    probe.present(
      session: 1, node: 1, generation: 1, document: UInt32.max,
      source: "data:text/html;base64," + Data(page.utf8).base64EncodedString(),
      width: 400, policy: { true },
      resized: { width, height in
        precondition(width == 400)
        if !ready {
          if height != 75 { fatalError("wrong initial height \(height)") }
          refusals += 1
          return false
        }
        delivered.append(height)
        return true
      }, csp: "", rules: #"[{"trigger":{"url-filter":".*"},"action":{"type":"block"}}]"#)
    waitFor("refused height") { refusals > 1 }
    probe.additionalSafeAreaInsets.left = 40
    window.layoutIfNeeded()
    ready = true
    waitFor("new measurement") { delivered.contains(40) }
    if delivered != [40] { fatalError("published a stale measurement \(delivered)") }
    probe.detach()
    probe.removeFromSuperview()
  }
}
