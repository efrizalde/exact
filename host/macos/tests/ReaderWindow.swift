import WebKit

@MainActor private final class HeldReaderNavigation: NSObject, WKNavigationDelegate {
  var decision: CheckedContinuation<WKNavigationActionPolicy, Never>?

  func webView(
    _ webView: WKWebView, decidePolicyFor navigationAction: WKNavigationAction
  ) async -> WKNavigationActionPolicy {
    await withCheckedContinuation { decision = $0 }
  }
}

extension ExactMacAppDelegate {
  @MainActor func exerciseWindow() {
    applicationDidFinishLaunching(Notification(name: NSApplication.didFinishLaunchingNotification))
    guard let window, let host = sessionView else { preconditionFailure("no window") }
    window.layoutIfNeeded()
    func waitFor(_ label: String, _ done: () -> Bool) {
      let until = Date().addingTimeInterval(12)
      while !done() && Date() < until {
        RunLoop.main.run(until: Date().addingTimeInterval(0.025))
      }
      if !done() {
        FileHandle.standardError.write(Data(("Timeout waiting for " + label + "\n").utf8))
        preconditionFailure(label + " " + host.sessionError())
      }
    }
    precondition(macCoreOffMain == expectWorker)
    waitFor("mounted message") { host.testIds.values.contains("message") }
    if macCoreOffMain {
      waitFor("mounted list") { host.testIds.values.contains("row-0") }
      precondition(!host.testIds.values.contains("row-199"))
    }
    guard let id = host.testIds.first(where: { $0.value == "message" })?.key,
      let reader = host.views[id] as? ExactWebViewReader
    else { preconditionFailure("no reader " + host.sessionError()) }
    waitFor("no WKWebView") { reader.subviews.first is WKWebView }
    let web = reader.subviews[0] as! WKWebView
    precondition(!web.configuration.defaultWebpagePreferences.allowsContentJavaScript)
    precondition(!web.configuration.websiteDataStore.isPersistent)
    waitFor("initial measurement") { host.snapshot?.node(id)?.height == 312 }
    var text: String?
    web.evaluateJavaScript("document.body.innerText", in: nil, in: .defaultClient) { reply in
      text = try? reply.get() as? String
    }
    waitFor("unexpected guest content") { text == "Local message" }
    var clicked = false
    web.evaluateJavaScript(
      "document.querySelector('a').click(); true", in: nil, in: .defaultClient
    ) { reply in clicked = (try? reply.get() as? Bool) == true }
    waitFor("link activation") { clicked }
    RunLoop.main.run(until: Date().addingTimeInterval(0.1))
    precondition(web.url?.fragment == nil, "guest was allowed to navigate")
    // Each size changes the layout of the same guest without replacing its document.
    for (width, height): (CGFloat, Float) in [
      (470, 486), (750, 312), (600, 150), (650, 160), (700, 145), (525, 190),
      (410, 106), (800, 312),
    ] {
      window.setContentSize(NSSize(width: width, height: 640))
      window.layoutIfNeeded()
      waitFor("height \(height) after resizing to \(width)") {
        host.snapshot?.node(id)?.height == height
      }
      precondition(host.views[id] === reader && reader.subviews.first === web)
      window.layoutIfNeeded()
      precondition(web.frame == reader.bounds, "guest width differs from frame")
    }
    if #available(macOS 26.0, *) {
      // Change the page's available width while its outer frame stays fixed.
      host.additionalSafeAreaInsets = NSEdgeInsets(top: 0, left: 40, bottom: 0, right: 60)
      window.layoutIfNeeded()
      waitFor("side insets reflow the same message") {
        host.snapshot?.node(id)?.height == 145
      }
      precondition(
        web.bounds.width == 800 && web.obscuredContentInsets.left == 40
          && web.obscuredContentInsets.right == 60)
      host.additionalSafeAreaInsets = NSEdgeInsets()
      window.layoutIfNeeded()
      waitFor("restored page width") { host.snapshot?.node(id)?.height == 312 }
      precondition(reader.subviews.first === web)
    }
    func press(_ name: String) {
      let button = host.testIds.first(where: { $0.value == name })!.key
      precondition(host.performAccessiblePress(button))
    }
    let inlineID = host.testIds.first(where: { $0.value == "inline" })!.key
    let inline = host.views[inlineID] as! ExactWebViewReader
    waitFor("first inline body") { host.snapshot?.node(inlineID)?.height == 90 }
    let loads = host.testIds.first(where: { $0.value == "loads" })!.key
    waitFor("first document delivered one load") { host.snapshot?.text(loads) == "1" }
    let first = inline.subviews.first as! WKWebView
    let before = host.snapshot!.header
    var oldBody = ExactSceneTarget(
      revision: before.revision, node: inlineID,
      generation: host.snapshot!.node(inlineID)!.generation)
    precondition(macReaderPolicy(host.session!, before.session, &oldBody) != 0)
    func scrollInbox(_ offset: Double, to row: String) {
      guard macCoreOffMain else { return }
      let list = host.testIds.first { $0.value == "rows" }!.key
      precondition(scriptAppScroll(host, list, offset) && scriptAppScrollSettle(host, list))
      waitFor("inbox " + row) { host.testIds.values.contains(row) }
      precondition(host.views[id] === reader && reader.subviews.first === web)
      precondition(host.snapshot?.node(id)?.height == 312)
    }
    scrollInbox(6_400, to: "row-199")
    precondition(inline.subviews.first === first)
    precondition(macReaderPolicy(host.session!, before.session, &oldBody) != 0)
    press("next")
    waitFor("new body at the same node") {
      host.snapshot?.node(inlineID)?.height == 218 && inline.subviews.first !== first
    }
    waitFor("replacement delivered one load") { host.snapshot?.text(loads) == "2" }
    precondition(host.views[inlineID] === inline && first.superview == nil)
    if macCoreOffMain {
      precondition(
        macReaderPolicy(host.session!, before.session, &oldBody) == 0,
        "previous message is still current at the same node")
    }
    let next = inline.subviews.first as! WKWebView
    scrollInbox(0, to: "row-0")
    precondition(inline.subviews.first === next)
    next.evaluateJavaScript("document.body.innerText", in: nil, in: .defaultClient) { reply in
      text = try? reply.get() as? String
    }
    waitFor("inline page script or bad UTF-8") { text == "Reply ✓" }
    press("invalid")
    waitFor("remote source refused") { inline.subviews.first is NSTextField }
    precondition(next.superview == nil)
    waitFor("refusal inherited the previous body height") {
      guard let height = host.snapshot?.node(inlineID)?.height else { return false }
      return height > 0 && height < 60
    }
    let wide = host.snapshot!.node(inlineID)!.height
    window.setContentSize(NSSize(width: 300, height: 640))
    window.layoutIfNeeded()
    waitFor("refusal did not wrap") { (host.snapshot?.node(inlineID)?.height ?? 0) > wide }
    window.setContentSize(NSSize(width: 800, height: 640))
    window.layoutIfNeeded()
    waitFor("refusal did not shrink") { host.snapshot?.node(inlineID)?.height == wide }
    precondition(host.snapshot?.text(loads) == "2", "a resize or refusal emitted load")
    press("reset")
    press("next")
    press("reset")
    waitFor("a late measurement replaced the current document") {
      host.snapshot?.node(inlineID)?.height == 62 && inline.subviews.first is WKWebView
    }
    press("toggle")
    waitFor("removal") { host.views[id] == nil }
    waitFor("detached reader kept the guest") { reader.subviews.isEmpty }
    press("toggle")
    waitFor("replacement") {
      host.views.values.contains {
        $0 is ExactWebViewReader && $0 !== inline && !$0.subviews.isEmpty
      }
    }
    let replacement = host.views.values.first { $0 is ExactWebViewReader && $0 !== inline }!
    precondition(replacement !== reader)
    // Simulate a full queue. A newer body must cancel retries for the first one.
    waitFor("only the final document finished") { host.snapshot?.text(loads) == "3" }
    let probe = ExactWebViewReader(frame: NSRect(x: 0, y: 0, width: 200, height: 40))
    func busy(_ body: String, _ receive: @escaping @MainActor (Float, Float) -> Bool) {
      probe.present(
        session: 1, node: 1, generation: 1, document: UInt32.max, source: body,
        width: 200, policy: { true }, resized: receive, csp: "", rules: "")
    }
    var attempts = 0
    busy("invalid-a") { _, _ in
      attempts += 1
      return false
    }
    waitFor("retry a refused height") { attempts >= 2 }
    let stopped = attempts
    var accepted = 0
    busy("invalid-b") { _, _ in
      accepted += 1
      return true
    }
    waitFor("replace a refused height") { accepted == 1 }
    precondition(attempts == stopped)
    probe.detach()
    let rules = #"[{"trigger":{"url-filter":".*"},"action":{"type":"block"}}]"#
    // A viewport unit exposes a measurement from even one resize behind.
    let responsive = "<style>body{margin:0;height:50vw}</style>Resize"
    let source = "data:text/html;base64," + Data(responsive.utf8).base64EncodedString()
    window.contentView!.addSubview(probe)
    var sizes: [(Float, Float)] = []
    var reports = 0
    let widths: [CGFloat] = [480, 760, 600, 650, 700, 526, 410, 800]
    for width in widths + widths {
      probe.frame.size.width = width
      probe.present(
        session: 1, node: 1, generation: 1, document: UInt32.max, source: source,
        width: Float(width), policy: { true },
        resized: { w, h in
          sizes.append((w, h))
          return true
        },
        loaded: {
          reports += 1
          return true
        }, csp: "", rules: rules)
      probe.layoutSubtreeIfNeeded()
      let until = Date().addingTimeInterval(12)
      while sizes.isEmpty && Date() < until {
        RunLoop.main.run(until: Date().addingTimeInterval(0.002))
      }
      guard sizes.count == 1, sizes[0] == (Float(width), Float(width / 2)) else {
        fatalError("stale reader measurement for \(width): \(sizes)")
      }
      probe.frame.size.height = width / 2
      probe.layoutSubtreeIfNeeded()
      sizes.removeAll()
    }
    precondition(reports == 1)
    probe.detach()
    probe.removeFromSuperview()
    let preparation = host.readerPreparation.next
    waitFor("prepare a clean scripted view beside passive readers") { preparation.ready != nil }
    precondition(preparation.take(scripts: false, rules: rules) == nil)
    precondition(preparation.take(scripts: true, rules: rules + " ") == nil)
    let firstBlank = preparation.ready!
    precondition(firstBlank.url?.absoluteString == "about:blank")
    var isBlank: Bool?
    firstBlank.evaluateJavaScript(
      "document.doctype === null && document.body.childNodes.length === 0",
      in: nil, in: .defaultClient
    ) { result in isBlank = (try? result.get() as? Bool) == true }
    waitFor("inspect the prepared page") { isBlank != nil }
    precondition(isBlank == true, "expected the built-in blank page")
    precondition(preparation.take(scripts: true, rules: rules) === firstBlank)
    guard let burst = preparation.take(scripts: true, rules: rules) else {
      fatalError("a second request before refill needs a fresh reader")
    }
    precondition(burst !== firstBlank && burst.superview == nil && burst.url == nil)
    let initial = firstBlank.configuration
    let fresh = burst.configuration
    precondition(initial.websiteDataStore !== fresh.websiteDataStore)
    precondition(initial.userContentController !== fresh.userContentController)
    precondition(initial.preferences !== fresh.preferences)
    precondition(
      !fresh.websiteDataStore.isPersistent
        && !fresh.preferences.javaScriptCanOpenWindowsAutomatically)
    precondition(fresh.userContentController.userScripts.isEmpty)
    precondition(fresh.defaultWebpagePreferences.allowsContentJavaScript)
    // A second request can still be loading when the first one's refill comes due.
    let held = HeldReaderNavigation()
    burst.navigationDelegate = held
    burst.loadHTMLString("<p>Reading</p>", baseURL: nil)
    waitFor("hold the second navigation") { held.decision != nil }
    RunLoop.main.run(until: Date().addingTimeInterval(1))
    precondition(burst.isLoading)
    precondition(preparation.ready == nil, "prepared a spare during the active navigation")
    held.decision?.resume(returning: .allow)
    waitFor("finish the held navigation") { !burst.isLoading }
    waitFor("replenish after consecutive requests") { preparation.ready != nil }
    let blank = preparation.ready!
    precondition(blank !== firstBlank && blank !== burst)
    precondition(blank.configuration.websiteDataStore !== fresh.websiteDataStore)
    precondition(blank.configuration.userContentController !== fresh.userContentController)
    precondition(blank.superview == nil && !blank.isLoading && blank.uiDelegate == nil)
    precondition(blank.configuration.userContentController.userScripts.isEmpty)
    precondition(!blank.configuration.websiteDataStore.isPersistent)
    precondition(!blank.canGoBack)
    press("start")
    func read(_ name: String) -> String? {
      host.testIds.first { $0.value == name }.flatMap { host.snapshot?.text($0.key) }
    }
    waitFor("receive a string from the active document") {
      read("answer") == "first ✓" && read("finished") == "1"
    }
    let guest = host.testIds.first { $0.value == "guest" }!.key
    let box = host.views[guest] as! ExactWebViewReader
    let oldGuest = box.subviews.first as! WKWebView
    precondition(oldGuest === blank)
    precondition(oldGuest.configuration.defaultWebpagePreferences.allowsContentJavaScript)
    precondition(!oldGuest.configuration.websiteDataStore.isPersistent)
    precondition(!oldGuest.configuration.preferences.javaScriptCanOpenWindowsAutomatically)
    precondition(!oldGuest.allowsLinkPreview)
    precondition(!web.configuration.defaultWebpagePreferences.allowsContentJavaScript)
    waitFor("prepare the next document independently") { preparation.ready != nil }
    let spare = preparation.ready!
    precondition(spare !== blank && spare.superview == nil && spare.uiDelegate == nil)
    press("reply")
    waitFor("receive the replacement document") {
      read("answer") == "first ✓second" && read("finished") == "2"
    }
    let newGuest = box.subviews.first as! WKWebView
    precondition(newGuest === spare)
    precondition(oldGuest !== newGuest && oldGuest.superview == nil)
    oldGuest.evaluateJavaScript("parent.postMessage('stale','*')")
    newGuest.evaluateJavaScript(
      """
      parent.postMessage({note:'object'}, '*');
      parent.postMessage('x'.repeat(4097), '*');
      parent.postMessage('end', '*');
      """)
    waitFor("only bounded strings reach the current frame") {
      read("answer") == "first ✓secondend"
    }
    newGuest.uiDelegate?.webViewDidClose?(newGuest)
    waitFor("guest close reached its handler") { host.views[guest] == nil }
    precondition(read("answer") == "first ✓secondend" && read("finished") == "2")
    print(
      "Checked document sources, reader sizing, replacement, remount and height retries. Worker \(macCoreOffMain)"
    )
    waitFor("one reserve at teardown") { preparation.ready != nil }
    if macCoreOffMain {
      let closing = preparation.take(scripts: true, rules: rules)!
      let last = HeldReaderNavigation()
      closing.navigationDelegate = last
      closing.loadHTMLString("<p>Closing</p>", baseURL: nil)
      waitFor("hold the last navigation") { last.decision != nil }
      RunLoop.main.run(until: Date().addingTimeInterval(0.2))
      host.teardownForTermination()
      last.decision?.resume(returning: .allow)
      waitFor("release navigation after teardown") { !closing.isLoading }
    } else {
      host.teardownForTermination()
    }
    precondition(preparation.ready == nil)
    precondition(preparation.take(scripts: true, rules: rules) == nil)
    precondition(reader.subviews.isEmpty && replacement.subviews.isEmpty && inline.subviews.isEmpty)
  }
}
