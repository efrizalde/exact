import WebKit

/// One empty page per opted-in session. A view that has seen a document never returns.
@MainActor
final class ExactWebViewPreparation: NSObject, WKNavigationDelegate {
  private let scripts: Bool
  private let rules: String
  private var list: WKContentRuleList?
  private var base: WKWebViewConfiguration?
  private var pending: Task<Void, Never>?
  private var warming: WKWebView?
  private(set) var ready: WKWebView?
  private var closed = false
  private weak var latest: WKWebView?
  private var waiting: NSKeyValueObservation?
  private var refillDelay: UInt64 = 250_000_000

  init(scripts: Bool, rules: String) {
    self.scripts = scripts
    self.rules = rules
  }

  private func fresh() -> WKWebView? {
    guard let list, !closed else { return nil }
    let view = localReaderView(scripts: scripts, list: list, base: base)
    // Keep WebKit's initialized configuration, without retaining a guest's mutable objects.
    let next = view.configuration
    next.userContentController = WKUserContentController()
    next.websiteDataStore = .nonPersistent()
    next.preferences = WKPreferences()
    next.defaultWebpagePreferences = WKWebpagePreferences()
    base = next
    return view
  }

  func start() {
    guard !closed, pending == nil, warming == nil, ready == nil, waiting == nil else { return }
    pending = Task { @MainActor [weak self, rules, refillDelay] in
      defer { self?.pending = nil }
      do {
        try await Task.sleep(nanoseconds: refillDelay)
        if self?.list == nil {
          guard let list = try await localReaderRules(rules), let self, !self.closed else { return }
          self.list = list
        }
        self?.prepareBlank()
      } catch {
        // A demand load still has its own checked path.
      }
    }
  }

  private func prepareBlank() {
    guard !closed, warming == nil, ready == nil else { return }
    // A later request may have arrived during the delay. Starting another WebKit
    // process here can block the main thread before that document finishes.
    if let latest, latest.isLoading {
      waiting = latest.observe(\.isLoading) { [weak self] page, _ in
        DispatchQueue.main.async { [weak self] in
          guard let self, self.waiting != nil, self.latest === page, !page.isLoading else { return }
          self.waiting = nil
          self.prepareBlank()
        }
      }
      return
    }
    guard let view = fresh() else { return }
    warming = view
    view.navigationDelegate = self
    view.frame = CGRect(x: 0, y: 0, width: 640, height: 100)
    view.load(URLRequest(url: URL(string: "about:blank")!))
  }

  func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
    guard warming === webView else { return }
    warming = nil
    ready = webView
  }

  func webView(_ webView: WKWebView, didFail navigation: WKNavigation!, withError error: Error) {
    if warming === webView { warming = nil }
  }

  func webView(
    _ webView: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!,
    withError error: Error
  ) {
    if warming === webView { warming = nil }
  }

  func webViewWebContentProcessDidTerminate(_ webView: WKWebView) {
    if warming === webView { warming = nil }
    if ready === webView { ready = nil }
  }

  func take(scripts: Bool, rules: String) -> WKWebView? {
    guard self.scripts == scripts, self.rules == rules else { return nil }
    let view = ready ?? fresh()
    ready = nil
    view?.navigationDelegate = nil
    waiting = nil
    latest = view
    start()
    // Keep the longer delay at startup and after the first handoff.
    if view != nil { refillDelay = 50_000_000 }
    return view
  }

  func close() {
    closed = true
    waiting = nil
    latest = nil
    base = nil
    list = nil
    pending?.cancel()
    warming?.stopLoading()
    warming = nil
    ready = nil
  }
}
