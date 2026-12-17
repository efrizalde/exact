// Shared navigation policy and the standalone AppKit reader (LLP 1253.002).

import Foundation
import WebKit

#if canImport(UIKit)
  import UIKit
#elseif canImport(AppKit)
  import AppKit
#endif

public struct ExactWebViewPolicy: Sendable, Equatable {
  public let allowedOrigins: Set<String>
  public let allowHttpsOnly: Bool

  public init(allowedOrigins: Set<String>, allowHttpsOnly: Bool = true) {
    self.allowedOrigins = Set(allowedOrigins.map { $0.lowercased() })
    self.allowHttpsOnly = allowHttpsOnly
  }

  public func allows(url: URL) -> Bool {
    guard let scheme = url.scheme?.lowercased(), let host = url.host?.lowercased() else {
      return false
    }
    if allowHttpsOnly, scheme != "https" {
      return false
    }
    if scheme != "https" && scheme != "http" {
      return false
    }
    if url.user != nil || url.password != nil {
      return false
    }
    let origin: String
    if let port = url.port {
      origin = "\(scheme)://\(host):\(port)"
    } else {
      origin = "\(scheme)://\(host)"
    }
    return allowedOrigins.contains(origin)
  }
}

@MainActor
func webConfiguration(
  scripts: Bool, base: WKWebViewConfiguration? = nil
) -> WKWebViewConfiguration {
  let config = base ?? WKWebViewConfiguration()
  config.defaultWebpagePreferences.allowsContentJavaScript = scripts
  config.websiteDataStore = .nonPersistent()
  return config
}

/// Navigation delegate gating every main-frame and redirect navigation against the allowlist
/// and optional async engine policy decision (`LLP 1253.002` D2, fail-closed on nil/error).
@MainActor
public final class ExactWebViewNavigationGate: NSObject, WKNavigationDelegate {
  private let policy: ExactWebViewPolicy
  private var detached = false
  private var local = false
  fileprivate var terminated: (() -> Void)?
  #if os(iOS)
    weak var reader: ExactWebViewReader?
    private var sizeObservation: NSKeyValueObservation?
    private var reportedHeight: Double?

    private func endDocument() {
      sizeObservation = nil
      reportedHeight = nil
      finished = false
      invalidateMeasurement()
    }

    private func scheduleMeasurement() {
      invalidateMeasurement()
      let stamp = probe
      Task { @MainActor [weak self] in
        guard let self, self.probe == stamp, let reader = self.reader else { return }
        self.measure(reader)
      }
    }

    private func followSize(_ reader: ExactWebViewReader) {
      guard onContentHeight != nil, !detached else { return }
      // The scroll size signals completed reflow. Its points include zoom, so
      // read the document in CSS pixels through the same isolated world as on load.
      sizeObservation = reader.scrollView.observe(\.contentSize, options: [.old, .new]) {
        [weak self] _, change in
        guard change.oldValue != change.newValue else { return }
        MainActor.assumeIsolated { self?.scheduleMeasurement() }
      }
      scheduleMeasurement()
    }
  #endif
  private var initialRequest = true
  private var finished = false
  private var probe: UInt64 = 0

  convenience init(
    localPolicy: @escaping @MainActor () -> Bool, height: @escaping (Double) -> Void
  ) {
    self.init(
      policy: ExactWebViewPolicy(allowedOrigins: []), onContentHeight: height,
      asyncPolicyDecider: { _, _ in
        await Task.yield()
        return localPolicy()
      })
    local = true
  }

  private var onLoadCommit: ((String) -> Void)?
  private var onContentHeight: ((Double) -> Void)?
  private var asyncPolicyDecider: (@MainActor (URL, WKNavigationType) async -> Bool)?

  public init(
    policy: ExactWebViewPolicy,
    onLoadCommit: ((String) -> Void)? = nil,
    onContentHeight: ((Double) -> Void)? = nil,
    asyncPolicyDecider: (@MainActor (URL, WKNavigationType) async -> Bool)? = nil
  ) {
    self.policy = policy
    self.onLoadCommit = onLoadCommit
    self.onContentHeight = onContentHeight
    self.asyncPolicyDecider = asyncPolicyDecider
    super.init()
  }

  public func detach() {
    #if os(iOS)
      sizeObservation = nil
      if reader?.scrollView.delegate === self { reader?.scrollView.delegate = nil }
      reader = nil
    #endif
    detached = true
    probe &+= 1
    onLoadCommit = nil
    onContentHeight = nil
    asyncPolicyDecider = nil
    terminated = nil
  }

  public func webViewWebContentProcessDidTerminate(_ webView: WKWebView) {
    #if os(iOS)
      endDocument()
    #endif
    terminated?()
  }

  public func webView(
    _ webView: WKWebView,
    decidePolicyFor navigationAction: WKNavigationAction
  ) async -> WKNavigationActionPolicy {
    guard let url = navigationAction.request.url else {
      return .cancel
    }
    return await decision(
      url, navigationAction.navigationType,
      mainFrame: navigationAction.targetFrame?.isMainFrame == true)
  }

  func decision(_ url: URL, _ type: WKNavigationType, mainFrame: Bool) async
    -> WKNavigationActionPolicy
  {
    guard !detached else { return .cancel }
    if local {
      guard initialRequest, mainFrame, type == .other, url.absoluteString == "about:blank",
        let decider = asyncPolicyDecider
      else { return .cancel }
      initialRequest = false
      let allowed = await decider(url, type)
      return !detached && allowed ? .allow : .cancel
    }
    if !policy.allows(url: url) {
      return .cancel
    }
    if type == .linkActivated, let decider = asyncPolicyDecider {
      let allowed = await decider(url, type)
      return !detached && allowed ? .allow : .cancel
    }
    return .allow
  }

  public func webView(_ webView: WKWebView, didCommit navigation: WKNavigation!) {
    #if os(iOS)
      endDocument()
      reader?.resetViewport()
    #endif
    if let url = webView.url?.absoluteString {
      onLoadCommit?(url)
    }
  }

  public func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
    finished = true
    #if os(iOS)
      if let reader {
        followSize(reader)
        return
      }
    #endif
    measure(webView)
  }

  func invalidateMeasurement() {
    probe &+= 1
  }

  func measure(_ webView: WKWebView, attempt: Int = 0) {
    invalidateMeasurement()
    let stamp = probe
    guard finished, !detached, onContentHeight != nil else { return }
    let world = WKContentWorld.world(name: "exact.webview.measure")
    var viewportWidth = webView.bounds.width
    #if os(macOS)
      if #available(macOS 26.0, *) {
        let edges = webView.obscuredContentInsets
        viewportWidth -= edges.left + edges.right
      }
    #endif
    // The root scroll height includes the current viewport, so it cannot report a shrink.
    let expression =
      local
      ? """
      (() => {
        if (Math.abs(innerWidth - \(viewportWidth)) >= 1) return null;
        const body = document.body;
        if (!body) return 0;
        const html = document.documentElement;
        const margin = node => parseFloat(getComputedStyle(node).marginBottom) || 0;
        const box = body.getBoundingClientRect();
        let bottom = box.top + Math.max(box.height, body.clientTop + body.scrollHeight)
          + margin(body);
        // The root encloses floats and collapsed margins. A viewport-sized
        // root would keep the previous frame height when text reflows.
        const style = html.computedStyleMap?.();
        if (style && String(style.get("height")) === "auto"
            && !parseFloat(style.get("min-height"))) {
          bottom = Math.max(bottom, html.getBoundingClientRect().bottom + margin(html));
        }
        // A body made entirely of out-of-flow elements can have no box height.
        if (!box.height) {
          for (const child of body.children) {
            bottom = Math.max(bottom, child.getBoundingClientRect().bottom);
          }
        }
        return Math.max(1, Math.ceil(scrollY + bottom));
      })()
      """
      : "Math.max(document.documentElement?.scrollHeight || 0, document.body?.scrollHeight || 0)"
    let receive: @MainActor @Sendable (Result<Any, Error>) -> Void = {
      [weak self, weak webView] result in
      guard case .success(let value) = result else { return }
      // WebKit can run the script before applying the new viewport. A hidden
      // window may not deliver a resize event. Retry only the current width.
      if value is NSNull, attempt < 8 {
        Task { @MainActor [weak self, weak webView] in
          try? await Task.sleep(nanoseconds: 1_000_000 << attempt)
          guard let self, let webView, self.probe == stamp, !self.detached else { return }
          self.measure(webView, attempt: attempt + 1)
        }
        return
      }
      guard let num = value as? NSNumber else { return }
      let height = num.doubleValue
      guard height.isFinite, height > 0 else { return }
      Task { @MainActor [weak self] in
        guard let self, self.probe == stamp, !self.detached else { return }
        #if os(iOS)
          guard self.reportedHeight != height else { return }
          self.reportedHeight = height
        #endif
        self.onContentHeight?(height)
      }
    }
    #if os(iOS)
      if reader != nil, reportedHeight == nil, webView.window != nil {
        let first = """
          if (!document.hidden) await new Promise(requestAnimationFrame);
          return \(expression);
          """
        webView.callAsyncJavaScript(first, arguments: [:], in: nil, in: world) { result in
          receive(result.map { $0 as Any })
        }
        return
      }
    #endif
    webView.evaluateJavaScript(expression, in: nil, in: world, completionHandler: receive)
  }
}

#if os(iOS)
  extension ExactWebViewNavigationGate: UIScrollViewDelegate {
    // A page can switch viewport-fit without changing the frame or safe area.
    public func scrollViewDidChangeAdjustedContentInset(_ scrollView: UIScrollView) {
      reader?.setNeedsLayout()
    }
  }

  final class ExactWebViewReader: WKWebView {
    private var viewportSize: CGSize?

    func resetViewport() {
      viewportSize = nil
      setNeedsLayout()
    }

    override func didMoveToWindow() {
      super.didMoveToWindow()
      resetViewport()
    }

    override func layoutSubviews() {
      super.layoutSubviews()
      guard window != nil, !bounds.isEmpty else { return }
      updateViewport(safeAreaInsets)
    }

    func updateViewport(_ local: UIEdgeInsets) {
      // WebKit opts out of scroll adjustment for viewport-fit=cover.
      // Leave those edges to the page's CSS safe-area environment.
      let cover = scrollView.contentInsetAdjustmentBehavior == .never
      let current = cover ? .zero : local
      if #available(iOS 26.0, *), obscuredContentInsets != current {
        obscuredContentInsets = current
      }
      if #available(iOS 15.5, *) {
        updateViewportRange(current, reset: cover || viewportSize != bounds.size)
        viewportSize = cover ? nil : bounds.size
      }
    }
  }
#endif

#if canImport(UIKit)
  private typealias ViewportInsets = UIEdgeInsets
#else
  private typealias ViewportInsets = NSEdgeInsets
#endif

@available(macOS 13.0, iOS 15.5, *)
extension WKWebView {
  fileprivate func updateViewportRange(_ current: ViewportInsets, reset: Bool) {
    func extend(_ prior: ViewportInsets, _ pick: (CGFloat, CGFloat) -> CGFloat) -> ViewportInsets {
      guard !reset else { return current }
      return ViewportInsets(
        top: pick(prior.top, current.top), left: pick(prior.left, current.left),
        bottom: pick(prior.bottom, current.bottom), right: pick(prior.right, current.right))
    }
    let low = extend(minimumViewportInset, min)
    let high = extend(maximumViewportInset, max)
    #if canImport(UIKit)
      if low == minimumViewportInset && high == maximumViewportInset { return }
    #else
      if NSEdgeInsetsEqual(low, minimumViewportInset)
        && NSEdgeInsetsEqual(high, maximumViewportInset)
      {
        return
      }
    #endif
    setMinimumViewportInset(low, maximumViewportInset: high)
  }
}

#if canImport(AppKit) && !canImport(UIKit)
  /// Only the host's isolated world can reach the native message handler.
  /// A new document gets its own controller, listener and pending deliveries.
  @MainActor
  private final class LocalReaderEvents: NSObject, WKScriptMessageHandler, WKUIDelegate {
    private weak var view: WKWebView?
    private let world = WKContentWorld.world(name: "exact.webview.reader")
    private let receive: @MainActor (String?) -> Bool
    private var waiting: [String?] = []
    private var retry: Task<Void, Never>?
    private var closed = false

    init(receive: @escaping @MainActor (String?) -> Bool) {
      self.receive = receive
    }

    func attach(_ view: WKWebView) {
      self.view = view
      view.uiDelegate = self
      view.allowsLinkPreview = false
      let controller = view.configuration.userContentController
      controller.add(self, contentWorld: world, name: "reader")
      let listener = """
        (() => {
          const channel = window.webkit.messageHandlers.reader;
          let start = performance.now(), count = 0;
          addEventListener("message", event => {
            if (!event.isTrusted || event.source !== window ||
                typeof event.data !== "string" || event.data.length > 4096) return;
            const now = performance.now();
            if (now - start >= 1000) { start = now; count = 0; }
            if (++count <= 64) channel.postMessage(event.data);
          });
        })();
        """
      controller.addUserScript(
        WKUserScript(
          source: listener, injectionTime: .atDocumentStart, forMainFrameOnly: true, in: world))
    }

    func detach() {
      retry?.cancel()
      retry = nil
      waiting.removeAll()
      view?.configuration.userContentController.removeScriptMessageHandler(
        forName: "reader", contentWorld: world)
      view?.uiDelegate = nil
      view = nil
    }

    func userContentController(
      _ userContentController: WKUserContentController, didReceive message: WKScriptMessage
    ) {
      guard let view, message.webView === view, message.frameInfo.isMainFrame, !closed,
        let value = message.body as? String, value.utf8.count <= 4096, waiting.count < 64
      else { return }
      post(value)
    }

    func webViewDidClose(_ webView: WKWebView) {
      guard view === webView, !closed else { return }
      closed = true
      post(nil)
    }

    private func post(_ value: String?) {
      if retry != nil {
        waiting.append(value)
        return
      }
      guard !receive(value), view != nil else { return }
      waiting.append(value)
      retry = Task { @MainActor [weak self] in
        while !Task.isCancelled {
          do { try await Task.sleep(nanoseconds: 1_000_000) } catch { return }
          guard let self, self.view != nil, !self.waiting.isEmpty else { return }
          if self.receive(self.waiting[0]) && !self.waiting.isEmpty { self.waiting.removeFirst() }
          if self.waiting.isEmpty {
            self.retry = nil
            return
          }
        }
      }
    }
  }

  @MainActor
  func localReaderRules(_ rules: String) async throws -> WKContentRuleList? {
    let list = try await WKContentRuleListStore.default().compileContentRuleList(
      forIdentifier: "exact.webview.reader", encodedContentRuleList: rules)
    return Task.isCancelled ? nil : list
  }

  @MainActor
  func localReaderView(
    scripts: Bool, list: WKContentRuleList, base: WKWebViewConfiguration? = nil
  ) -> WKWebView {
    let config = webConfiguration(scripts: scripts, base: base)
    config.preferences.javaScriptCanOpenWindowsAutomatically = false
    config.mediaTypesRequiringUserActionForPlayback = .all
    config.userContentController.add(list)
    return WKWebView(frame: .zero, configuration: config)
  }

  /// A single local document. The host resolves its declaration in the live session.
  @MainActor
  final class ExactWebViewReader: NSView {
    nonisolated static func decode(_ source: String) -> String? {
      guard let comma = source.firstIndex(of: ",") else { return nil }
      let header = source[..<comma].lowercased()
      let encoded = source[source.index(after: comma)...]
      switch header {
      case "data:text/html", "data:text/html;charset=utf-8":
        return String(encoded).removingPercentEncoding
      case "data:text/html;base64", "data:text/html;charset=utf-8;base64":
        guard let bytes = Data(base64Encoded: String(encoded)) else { return nil }
        return String(data: bytes, encoding: .utf8)
      default:
        return nil
      }
    }

    private struct Document: Equatable {
      let session: UInt64
      let node: UInt32
      let generation: UInt32
      let resource: UInt32
      let source: String

      static func == (lhs: Document, rhs: Document) -> Bool {
        lhs.session == rhs.session && lhs.node == rhs.node
          && lhs.generation == rhs.generation && lhs.resource == rhs.resource
          && lhs.source.utf8.elementsEqual(rhs.source.utf8)
      }
    }

    private var current: Document?
    private var width: Float = 0
    private var height: Float?
    private var gate: ExactWebViewNavigationGate?
    private var content: WKWebView?
    private var events: LocalReaderEvents?
    private var refusal: NSTextField?

    // A full engine queue can defer a height. Only retry the latest measurement
    // of the same document, even if its replacement has the same dimensions.
    private var retry: Task<Void, Never>?

    private func report(_ next: Float, _ send: @escaping @MainActor (Float, Float) -> Bool) {
      retry?.cancel()
      retry = nil
      height = next
      let measuredWidth = width
      guard !send(measuredWidth, next) else { return }
      retry = Task { @MainActor [weak self] in
        while !Task.isCancelled {
          do { try await Task.sleep(nanoseconds: 1_000_000) } catch { return }
          if Task.isCancelled { return }
          if send(measuredWidth, next) {
            if !Task.isCancelled { self?.retry = nil }
            return
          }
        }
      }
    }

    private func measureRefusal(
      _ label: NSTextField, _ resized: @escaping @MainActor (Float, Float) -> Bool
    ) {
      // A width change can arrive mid-apply. Publish on the next turn and
      // discard the measurement if another document took this frame.
      Task { @MainActor [weak self, weak label] in
        guard let self, let label, self.refusal === label, self.width > 0,
          let cell = label.cell
        else { return }
        let rect = NSRect(x: 0, y: 0, width: CGFloat(self.width), height: .greatestFiniteMagnitude)
        let next = Float(ceil(cell.cellSize(forBounds: rect).height))
        guard next.isFinite, next > 0, next != self.height else { return }
        self.report(next, resized)
      }
    }

    private func refuse(_ resized: @escaping @MainActor (Float, Float) -> Bool) {
      gate?.detach()
      let label = NSTextField(
        wrappingLabelWithString:
          "Unable to display this document. Use a local HTML file or UTF-8 HTML data.")
      label.frame = bounds
      label.autoresizingMask = [.width, .height]
      refusal = label
      addSubview(label)
      measureRefusal(label, resized)
    }

    private var pending: Task<Void, Never>?
    private var measureAfterLayout = false

    override func viewDidMoveToSuperview() {
      super.viewDidMoveToSuperview()
      guard superview == nil else { return }
      // Reparenting briefly removes a live frame within the same apply turn.
      Task { @MainActor [weak self] in
        guard let self, self.superview == nil else { return }
        self.detach()
      }
    }

    private var safeAreaObservation: NSKeyValueObservation?
    private var viewportSize: CGSize?

    override func viewDidMoveToWindow() {
      super.viewDidMoveToWindow()
      viewportSize = nil
      if window != nil { needsLayout = true }
    }

    private func updateViewport(_ web: WKWebView) {
      guard window != nil, !bounds.isEmpty else { return }
      let current = safeAreaInsets
      if #available(macOS 26.0, *) {
        let old = web.obscuredContentInsets
        if !NSEdgeInsetsEqual(old, current) {
          web.obscuredContentInsets = current
          if old.left + old.right != current.left + current.right {
            if let retry {
              retry.cancel()
              self.retry = nil
              height = nil
            }
            measureAfterLayout = true
          }
        }
      }
      // WebKit owns the range used by large and small CSS viewport units.
      // A new document, window or allocation starts at its own current edges.
      if #available(macOS 13.0, *) {
        web.updateViewportRange(current, reset: viewportSize != bounds.size)
        viewportSize = bounds.size
      }
    }

    override func layout() {
      super.layout()
      guard let content else { return }
      if content.frame != bounds { content.frame = bounds }
      updateViewport(content)
      if measureAfterLayout {
        measureAfterLayout = false
        gate?.measure(content)
      }
    }

    func detach() {
      retry?.cancel()
      retry = nil
      safeAreaObservation = nil
      viewportSize = nil
      measureAfterLayout = false
      pending?.cancel()
      pending = nil
      current = nil
      height = nil
      gate?.detach()
      events?.detach()
      events = nil
      content?.stopLoading()
      refusal?.removeFromSuperview()
      refusal = nil
      content?.removeFromSuperview()
      content = nil
      gate = nil
    }

    func present(
      session: UInt64, node: UInt32, generation: UInt32, document: UInt32, source: String,
      width: Float,
      policy: @escaping @MainActor () -> Bool,
      resized: @escaping @MainActor (Float, Float) -> Bool,
      loaded: (@MainActor () -> Bool)? = nil, receive: (@MainActor (String?) -> Bool)? = nil,
      prepared: (@MainActor (Bool, String) -> WKWebView?)? = nil,
      csp: String, rules: String
    ) {
      let key = Document(
        session: session, node: node, generation: generation, resource: document, source: source)
      guard current != key else {
        if self.width != width {
          retry?.cancel()
          self.width = width
          height = nil
          if let refusal {
            measureRefusal(refusal, resized)
            return
          }
          gate?.invalidateMeasurement()
          measureAfterLayout = true
          needsLayout = true
        }
        return
      }
      detach()
      self.width = width
      current = key
      var firstLoad = loaded
      let gate = ExactWebViewNavigationGate(localPolicy: policy) { [weak self] measured in
        guard let self, self.current == key, self.width > 0, policy() else { return }
        let next = Float(measured)
        guard next.isFinite, next != self.height else { return }
        // A refusal can size its label too. Only a measured document completes a load.
        var sentSize = false
        self.report(next) { [weak self] width, height in
          if !sentSize {
            guard resized(width, height) else { return false }
            sentSize = true
          }
          guard let notify = firstLoad, let self, self.current == key, policy() else { return true }
          guard notify() else { return false }
          firstLoad = nil
          return true
        }
      }
      self.gate = gate
      pending = Task { @MainActor [weak self] in
        // Only a literal file declaration has a resource at this index. Never resolve
        // a path from the guest, even when a computed source looks like a file URL.
        let url = Bundle.main.url(
          forResource: String(document), withExtension: "html", subdirectory: "WebViews")
        let body = await Task.detached {
          if let url { return try? String(contentsOf: url, encoding: .utf8) }
          return ExactWebViewReader.decode(source)
        }.value
        guard !Task.isCancelled, self?.gate === gate, policy() else { return }
        guard let body else {
          self?.refuse(resized)
          return
        }
        do {
          let candidate: WKWebView?
          if let prepared = prepared?(receive != nil, rules) {
            candidate = prepared
          } else {
            candidate = try await localReaderRules(rules).map {
              localReaderView(scripts: receive != nil, list: $0)
            }
          }
          guard let self, !Task.isCancelled, self.gate === gate, policy() else { return }
          guard let view = candidate else {
            self.refuse(resized)
            return
          }
          view.frame = self.bounds
          view.navigationDelegate = gate
          if let receive {
            let events = LocalReaderEvents { [weak self] message in
              guard let self, self.gate === gate, policy() else { return true }
              return receive(message)
            }
            self.events = events
            events.attach(view)
            gate.terminated = { [weak self, weak view] in
              guard let self, let view, self.content === view else { return }
              self.events?.webViewDidClose(view)
              if self.content === view {
                view.removeFromSuperview()
                self.content = nil
                self.refuse(resized)
              }
            }
          }
          self.content = view
          self.addSubview(view)
          self.safeAreaObservation = self.observe(\.safeAreaInsets) { [weak view] reader, _ in
            guard let view, reader.window != nil else { return }
            // A surrounding clip can scroll past unchanged edges.
            if #available(macOS 26.0, *),
              NSEdgeInsetsEqual(view.obscuredContentInsets, reader.safeAreaInsets)
            {
              return
            }
            reader.needsLayout = true
          }
          self.updateViewport(view)
          let policyMeta = "<meta http-equiv=\"Content-Security-Policy\" content=\"\(csp)\">"
          view.loadHTMLString("<!doctype html>" + policyMeta + body, baseURL: nil)
        } catch {
          // No guest bytes enter WebKit when the content blocker is unavailable.
          if let self, self.gate === gate { self.refuse(resized) }
        }
      }
    }
  }
#endif
