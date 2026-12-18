import ExactModules
import Foundation
import UIKit
import WebKit

/// A navigation action for `url`, as the gate is asked about it.
final class Action: WKNavigationAction, @unchecked Sendable {
  let target: URLRequest
  init(_ url: String) {
    target = URLRequest(url: URL(string: url)!)
    super.init()
  }
  override var request: URLRequest { target }
}

@MainActor
func refusal(_ body: () throws -> Void) -> String? {
  do {
    try body()
    return nil
  } catch ModuleCallError.grantDenied(let capability) {
    return "grant:\(capability)"
  } catch ModuleCallError.cancelled {
    return "cancelled"
  } catch ModuleCallError.invalidArgument(let field, _) {
    return "invalid:\(field)"
  } catch ModuleCallError.declaredRefusal {
    return "declaredRefusal"
  } catch ModuleCallError.custom(let code, _) {
    return code
  } catch {
    return "raw:\(error)"
  }
}

func command(_ name: String) -> ViewCommandEnvelope {
  ViewCommandEnvelope(
    commandSeq: 1, viewId: 1, incarnation: 1, requiredMountRevision: 1, commandName: name,
    replay: .once)
}

@main
struct Probe {
  @MainActor
  static func checkReflow(_ checks: Checks) async {
    let web = ExactWebViewReader(frame: CGRect(x: 0, y: 0, width: 400, height: 250))
    var heights = [Double]()
    let gate = ExactWebViewNavigationGate(
      policy: ExactWebViewPolicy(allowedOrigins: []), onContentHeight: { heights.append($0) })
    gate.reader = web
    func waitFor(_ condition: () -> Bool) async {
      for _ in 0..<200 {
        if condition() { return }
        try? await Task.sleep(nanoseconds: 10_000_000)
      }
    }
    web.loadHTMLString(
      """
      <!doctype html><meta name="viewport" content="width=device-width,initial-scale=1">
      <style>body{margin:0;height:800px}@media(max-width:350px){body{height:1250px}}</style>
      """, baseURL: nil)
    await waitFor { !web.isLoading && web.scrollView.contentSize.height == 800 }
    gate.webView(web, didFinish: nil)
    await waitFor { !heights.isEmpty }
    checks.that(heights == [800], "initial height missing")

    func narrow(_ active: Bool) {
      if #available(iOS 26.0, *) {
        web.scrollView.contentInsetAdjustmentBehavior = .always
        web.updateViewport(UIEdgeInsets(top: 0, left: active ? 100 : 0, bottom: 0, right: 0))
      } else {
        web.frame.size.width = active ? 300 : 400
      }
    }
    narrow(true)
    await waitFor { heights.last == 1250 }
    checks.that(heights == [800, 1250], "a side inset left the old document height")
    narrow(false)
    await waitFor { heights.last == 800 }
    checks.that(heights == [800, 1250, 800], "withdrawing the inset did not restore height")
    gate.webView(web, didCommit: nil)
    narrow(true)
    await waitFor { web.scrollView.contentSize.height == 1250 }
    _ = try? await web.evaluateJavaScript("document.body.offsetHeight")
    checks.that(heights == [800, 1250, 800], "the prior observer survived commit")
    narrow(false)
    await waitFor { web.scrollView.contentSize.height == 800 }
    gate.webView(web, didFinish: nil)
    await waitFor { heights.count == 4 }
    checks.that(heights == [800, 1250, 800, 800], "the new document lost its first height")
    narrow(true)
    gate.detach()
    await waitFor { web.scrollView.contentSize.height == 1250 }
    _ = try? await web.evaluateJavaScript("document.body.offsetHeight")
    checks.that(heights == [800, 1250, 800, 800], "detached measurement delivered another height")
  }

  @MainActor
  static func main() async {
    let checks = Checks()
    let policy = ExactWebViewPolicy(allowedOrigins: ["https://Example.com", "https://a.test:8443"])
    let allowed = ["https://example.com/path?q=1", "HTTPS://EXAMPLE.COM/", "https://a.test:8443/x"]
    for url in allowed {
      checks.that(policy.allows(url: URL(string: url)!), "an allowlisted URL was refused: \(url)")
    }
    let refused = [
      "http://example.com/", "https://evil.test/", "https://example.com.evil.test/",
      "https://user:pw@example.com/", "https://a.test/", "https://a.test:9443/",
      "javascript:alert(1)", "file:///etc/hosts", "data:text/html,hi",
    ]
    for url in refused {
      checks.that(
        !policy.allows(url: URL(string: url)!), "a URL outside the allowlist passed: \(url)")
    }
    let plain = ExactWebViewPolicy(allowedOrigins: ["http://127.0.0.1:8080"], allowHttpsOnly: false)
    checks.that(
      plain.allows(url: URL(string: "http://127.0.0.1:8080/")!)
        && !plain.allows(url: URL(string: "ftp://127.0.0.1:8080/")!),
      "an http allowlist did not admit exactly http and https")

    let gate = ExactWebViewNavigationGate(policy: policy)
    let probeView = WKWebView(frame: .zero)
    let inside = await gate.webView(probeView, decidePolicyFor: Action("https://example.com/next"))
    let outside = await gate.webView(probeView, decidePolicyFor: Action("https://evil.test/"))
    checks.that(
      inside == .allow && outside == .cancel,
      "the navigation gate did not allow inside and cancel outside the allowlist")

    let suite = "exact.betapkg.embed.\(getpid())"
    let defaults = UserDefaults(suiteName: suite)!
    defer { defaults.removePersistentDomain(forName: suite) }
    let admin = ExactWebViewPartitionedSession(
      appId: "app", sessionId: 9, generation: 1, hasAdminGrant: true, index: defaults)
    let instance = ExactWebViewInstance(
      appId: "app", sessionId: 1, generation: 1, policy: policy,
      initialSize: MeasuredSize(width: 300, height: 600), partitionIndex: defaults)
    let size = instance.measure(maxWidth: 200, maxHeight: 1000)
    checks.that(size == MeasuredSize(width: 200, height: 600), "measure did not clamp the snapshot")
    checks.that(
      refusal { try instance.apply(command: command("navigate")) } == "NotMounted",
      "a command before mount was applied")

    let start = URL(string: "https://example.com/")!
    checks.that(
      refusal {
        _ = try instance.mount(
          partitionId: nil, hasAttachGrant: false, initialUrl: URL(string: "https://evil.test/")!)
      } == "invalid:src", "a mount outside the allowlist was accepted")
    checks.that(
      refusal {
        _ = try instance.mount(partitionId: "work", hasAttachGrant: false, initialUrl: start)
      }
        == "grant:webview.partition.attach",
      "a partitioned mount without the attach grant was accepted")
    let unlisted = try? await admin.listPartitions(context: context(session: 9), args: .init())
    checks.that(unlisted?.isEmpty == true, "a refused mount recorded its partition")

    let ephemeral = ExactWebViewInstance(
      appId: "app", sessionId: 2, generation: 1, policy: policy, partitionIndex: defaults)
    let shortLived = try? ephemeral.mount(
      partitionId: nil, hasAttachGrant: false, initialUrl: start)
    checks.that(
      shortLived?.configuration.websiteDataStore.isPersistent == false,
      "a mount without a partition was not ephemeral")
    let view = try? instance.mount(partitionId: "work", hasAttachGrant: true, initialUrl: start)
    let uuid = try? exactPartitionUUID(appId: "app", partitionId: "work")
    checks.that(
      view?.configuration.websiteDataStore.identifier == uuid
        && view?.configuration.websiteDataStore.isPersistent == true,
      "a partitioned mount did not use its own persistent store")
    let second = refusal {
      _ = try instance.mount(partitionId: nil, hasAttachGrant: false, initialUrl: start)
    }
    checks.that(second == "AlreadyMounted", "a second mount replaced the mounted view")
    let listed = try? await admin.listPartitions(context: context(session: 9), args: .init())
    checks.that(listed?.map(\.partitionId) == ["work"], "a partitioned mount was not recorded")
    checks.that(view?.navigationDelegate === nil ? false : true, "the mounted view has no gate")
    checks.that(
      refusal { try instance.navigate(to: URL(string: "https://evil.test/")!) } == "invalid:url",
      "a navigation outside the allowlist was accepted")
    checks.that(
      refusal { try instance.apply(command: command("evaluate")) } == "invalid:commandName",
      "an unsupported command was applied")
    checks.that(
      refusal { try instance.apply(command: command("navigate")) } == "declaredRefusal",
      "navigate without typed payload was silently accepted as a no-op")

    let host = UIView(frame: CGRect(x: 0, y: 0, width: 300, height: 600))
    if let view { host.addSubview(view) }
    if let reader = view as? ExactWebViewReader {
      checks.that(
        reader.scrollView.delegate === reader.navigationDelegate,
        "the reader missed changes to WebKit scroll adjustment")
      reader.frame = host.bounds
      let large = UIEdgeInsets(top: 0, left: 0, bottom: 74, right: 84)
      let small = UIEdgeInsets(top: 0, left: 0, bottom: 34, right: 84)
      reader.scrollView.contentInsetAdjustmentBehavior = .always
      reader.updateViewport(large)
      reader.updateViewport(small)
      checks.that(
        reader.minimumViewportInset == small && reader.maximumViewportInset == large,
        "a change at fixed size lost the range of local safe areas")
      func clears(_ insets: UIEdgeInsets) -> Bool {
        if #available(iOS 26.0, *) { return reader.obscuredContentInsets == insets }
        return true
      }
      checks.that(clears(small), "fixed content kept a stale inset")
      reader.frame.size.height -= 10
      reader.updateViewport(small)
      checks.that(reader.maximumViewportInset == small, "a resize kept the previous limits")
      reader.scrollView.contentInsetAdjustmentBehavior = .never
      reader.updateViewport(large)
      checks.that(
        reader.minimumViewportInset == .zero && reader.maximumViewportInset == .zero,
        "a full-bleed page inherited the inset range")
      checks.that(clears(.zero), "a full-bleed page lost its edges")
      reader.scrollView.contentInsetAdjustmentBehavior = .always
      reader.updateViewport(large)
      checks.that(
        reader.minimumViewportInset == large && reader.maximumViewportInset == large,
        "returning to automatic adjustment retained full-bleed bounds")
    }
    await instance.destroy(sessionId: 5)
    checks.that(
      refusal { try instance.navigate(to: start) } == nil,
      "a destroy naming another session ended this one")
    await instance.destroy(sessionId: 1)
    checks.that(view?.scrollView.delegate == nil, "destroy left the scroll delegate attached")
    checks.that(view?.navigationDelegate == nil, "destroy left the navigation gate attached")
    checks.that(view?.superview == nil, "destroy left the view in its hierarchy")
    checks.that(
      refusal { try instance.navigate(to: start) } == "cancelled", "navigate after destroy ran")
    checks.that(
      refusal { try instance.apply(command: command("navigate")) } == "cancelled",
      "a command after destroy was applied")
    checks.that(
      refusal { _ = try instance.mount(partitionId: nil, hasAttachGrant: false, initialUrl: start) }
        == "cancelled", "a mount after destroy was accepted")
    await instance.destroy(sessionId: 1)
    await ephemeral.destroy(sessionId: 2)
    await checkReflow(checks)
    checks.finish()
  }
}
