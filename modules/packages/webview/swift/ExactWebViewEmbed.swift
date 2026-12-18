import Foundation
import WebKit

#if canImport(ExactModules)
  import ExactModules

  /// Session-scoped iOS WKWebView host conforming directly to the schema-generated
  /// `ExactWebviewEmbedSlice` protocol and `ExactNativeView`. Holds zero global state (P12).
  public final class ExactWebViewInstance: ExactWebviewEmbedSlice, ExactNativeView,
    @unchecked Sendable
  {
    public let packageId = "@exact/webview"
    public let sliceName = "embed"

    private let lock = NSLock()
    private let appId: String
    private let sessionId: UInt64
    private let generation: UInt64
    private let policy: ExactWebViewPolicy
    private let partitionIndex: ExactPartitionIndex
    private var snapshotSize: MeasuredSize
    private var destroyed = false

    @MainActor private var webView: WKWebView?
    @MainActor private var navGate: ExactWebViewNavigationGate?
    @MainActor private var scriptHandlerNames: [String] = []

    public init(
      appId: String,
      sessionId: UInt64,
      generation: UInt64,
      policy: ExactWebViewPolicy,
      initialSize: MeasuredSize = MeasuredSize(width: 320, height: 480),
      partitionIndex: UserDefaults = .standard
    ) {
      self.appId = appId
      self.sessionId = sessionId
      self.generation = generation
      self.policy = policy
      self.partitionIndex = ExactPartitionIndex(appId: appId, defaults: partitionIndex)
      self.snapshotSize = initialSize
    }

    /// Snapshot-only synchronous measurement; never acquires a door reservation (LLP 1172.008 E2).
    public func measure(maxWidth: Double, maxHeight: Double) -> MeasuredSize {
      lock.withLock {
        MeasuredSize(
          width: min(snapshotSize.width, maxWidth),
          height: min(snapshotSize.height, maxHeight)
        )
      }
    }

    @MainActor
    public func mount(
      partitionId: String?,
      hasAttachGrant: Bool,
      initialUrl: URL,
      allowsContentJavaScript: Bool = true,
      onLoadCommit: ((String) -> Void)? = nil,
      onContentHeight: ((Double) -> Void)? = nil,
      asyncPolicyDecider: (@MainActor (URL, WKNavigationType) async -> Bool)? = nil
    ) throws -> WKWebView {
      let isDead: Bool = lock.withLock { destroyed }
      if isDead {
        throw ModuleCallError.cancelled(requestId: 0)
      }
      // One instance hosts one view: a second mount would orphan the first, which `destroy`
      // could then no longer reach.
      guard webView == nil else {
        throw ModuleCallError.custom(
          code: "AlreadyMounted",
          message: "this WebView instance is mounted; destroy it before mounting another"
        )
      }
      guard policy.allows(url: initialUrl) else {
        throw ModuleCallError.invalidArgument(
          field: "src",
          detail: "URL origin is outside the WebView navigation allowlist"
        )
      }

      let config = webConfiguration(scripts: allowsContentJavaScript)
      if let partitionId {
        guard hasAttachGrant else {
          throw ModuleCallError.grantDenied(capability: "webview.partition.attach")
        }
        let uuid = try exactPartitionUUID(appId: appId, partitionId: partitionId)
        config.websiteDataStore = WKWebsiteDataStore(forIdentifier: uuid)
        // Recorded once the store exists, so the partitioned slice lists it after relaunch.
        partitionIndex.record(partitionId)
      }

      let gate = ExactWebViewNavigationGate(
        policy: policy,
        onLoadCommit: onLoadCommit,
        onContentHeight: { [weak self] h in
          self?.recordIntrinsicHeight(h)
          onContentHeight?(h)
        },
        asyncPolicyDecider: asyncPolicyDecider
      )
      #if os(iOS)
        let view = ExactWebViewReader(frame: .zero, configuration: config)
        gate.reader = view
        view.scrollView.delegate = gate
      #else
        let view = WKWebView(frame: .zero, configuration: config)
      #endif
      view.navigationDelegate = gate
      view.load(URLRequest(url: initialUrl))

      self.navGate = gate
      self.webView = view
      return view
    }

    /// Update the synchronous snapshot height after isolated WKContentWorld measurement (`LLP 1253.002` D3).
    public func recordIntrinsicHeight(_ height: Double) {
      guard height.isFinite && height > 0 else { return }
      lock.withLock {
        snapshotSize = MeasuredSize(width: snapshotSize.width, height: height)
      }
    }

    @MainActor
    public func apply(command: ViewCommandEnvelope) throws {
      let isDead: Bool = lock.withLock { destroyed }
      if isDead {
        throw ModuleCallError.cancelled(requestId: command.commandSeq)
      }
      guard webView != nil else {
        throw ModuleCallError.custom(
          code: "NotMounted",
          message: "mount WebView before applying view command \(command.commandName)"
        )
      }
      switch command.commandName {
      case "navigate", "postMessage":
        // ViewCommandEnvelope carries no typed command payload on Swift yet; refuse rather than
        // silently succeeding as a no-op (LLP 1172.008 E7). Callers must invoke `navigate(to:)`
        // directly until typed command payloads are carried in ViewCommandEnvelope.
        throw ModuleCallError.declaredRefusal(
          reason:
            "WebView command `\(command.commandName)` requires typed arguments; use `navigate(to:)` directly"
        )
      default:
        throw ModuleCallError.invalidArgument(
          field: "commandName",
          detail: "unsupported WebView command \(command.commandName)"
        )
      }
    }

    @MainActor
    public func navigate(to url: URL) throws {
      let isDead: Bool = lock.withLock { destroyed }
      if isDead {
        throw ModuleCallError.cancelled(requestId: 0)
      }
      guard policy.allows(url: url) else {
        throw ModuleCallError.invalidArgument(
          field: "url",
          detail: "navigation target origin is outside allowlist"
        )
      }
      webView?.load(URLRequest(url: url))
    }

    /// Protocol-required session teardown hopping to MainActor only for WKWebView cleanup.
    public func destroy(sessionId: UInt64) async {
      guard sessionId == self.sessionId else { return }
      await MainActor.run {
        self.destroy()
      }
    }

    /// Releases the WKWebView, removes all script message handlers, and detaches delegates.
    @MainActor
    public func destroy() {
      lock.withLock {
        destroyed = true
      }
      if let view = webView {
        view.stopLoading()
        view.navigationDelegate = nil
        for name in scriptHandlerNames {
          view.configuration.userContentController.removeScriptMessageHandler(forName: name)
        }
        view.configuration.userContentController.removeAllScriptMessageHandlers()
        view.removeFromSuperview()
      }
      scriptHandlerNames.removeAll()
      navGate?.detach()
      navGate = nil
      webView = nil
    }
  }
#endif
