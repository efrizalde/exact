import UIKit
import os  // https://developer.apple.com/documentation/os/osallocatedunfairlock

private final class OriginWake: Sendable {
  private let pending = OSAllocatedUnfairLock(
    initialState: (current: 0, queued: false, wanted: nil as Int?))
  private let drain: @MainActor @Sendable (Int) -> Void
  init(_ drain: @escaping @MainActor @Sendable (Int) -> Void) { self.drain = drain }
  func advance() -> Int {
    pending.withLock {
      $0.current += 1
      return $0.current
    }
  }
  // https://developer.apple.com/documentation/dispatch/dispatchqueue/main
  func signal(_ attempt: Int) {
    let enqueue = pending.withLock {
      guard $0.current == attempt else { return false }
      $0.wanted = attempt
      guard !$0.queued else { return false }
      $0.queued = true
      return true
    }
    guard enqueue else { return }
    DispatchQueue.main.async {
      let attempt = self.pending.withLock { state -> Int? in
        state.queued = false
        return state.wanted == state.current ? state.current : nil
      }
      if let attempt { self.drain(attempt) }
    }
  }
}

// The writer's thread calls OriginWake.signal and nothing else.
@MainActor
final class OriginStartup: UIViewController, UIWindowSceneDelegate {
  var window: UIWindow?
  private(set) var mounted: SessionView?
  private var start: OpaquePointer?
  private var deadline: DispatchWorkItem?
  private var attempt = 0
  private var automaticRetry: DispatchWorkItem?
  private var usedAutomaticRetry = false
  private var openingViewport: (size: CGSize, font: Float)?
  private var hasPositiveLayout = false
  private var pendingReadySession: UnsafeMutableRawPointer?
  private var pendingReadyViewport: (size: CGSize, font: Float)?
  private var refusal: UIStackView?
  private lazy var retryButton = UIButton(type: .system)
  private lazy var wake = OriginWake { [weak self] in self?.woke($0) }

  override func viewDidLayoutSubviews() {
    super.viewDidLayoutSubviews()
    let area = view.safeAreaLayoutGuide.layoutFrame
    guard area.width > 0, area.height > 0 else {
      hasPositiveLayout = false
      return
    }
    hasPositiveLayout = true
    guard attempt >= 0 else { return }
    if let mounted {
      _ = mounted.resize(area)
    } else if pendingReadySession != nil {
      self.pump(attempt)
    } else if attempt == 0 {
      begin()
    }
  }

  private func predictedViewport(for scene: UIWindowScene) -> (size: CGSize, font: Float)? {
    let size = scene.coordinateSpace.bounds.size
    guard size.width > 0, size.height > 0 else { return nil }
    let font = Float(
      UIFont.preferredFont(forTextStyle: .body, compatibleWith: scene.traitCollection).pointSize)
    return (size, font)
  }

  private func begin(viewport predicted: (size: CGSize, font: Float)? = nil) {
    attempt = wake.advance()
    refusal?.removeFromSuperview()
    refusal = nil
    do {
      let plan =
        originDeliveryPlan(self) ?? Bundle.main.path(forResource: "origin", ofType: "plan") ?? ""
      // https://developer.apple.com/documentation/foundation/filemanager/url(for:in:appropriatefor:create:)
      let support = try FileManager.default.url(
        for: .applicationSupportDirectory, in: .userDomainMask, appropriateFor: nil, create: false)
      let layoutArea = view.safeAreaLayoutGuide.layoutFrame
      let initial =
        predicted
        ?? (layoutArea.width > 0 && layoutArea.height > 0
          ? (layoutArea.size, bodyFont)
          : window?.windowScene.flatMap(predictedViewport) ?? (layoutArea.size, bodyFont))
      let width = Float(initial.size.width)
      let height = Float(initial.size.height)
      let font = initial.font
      openingViewport = initial
      let context = Unmanaged.passRetained(wake).toOpaque()
      start = exact_origin_begin(
        plan, support.appendingPathComponent("Origin").path, width, height,
        font, measureStyledText, attempt, context,
        { Unmanaged<OriginWake>.fromOpaque($0!).takeUnretainedValue().signal($1) },
        { Unmanaged<OriginWake>.fromOpaque($0!).release() })
      pump(attempt)
    } catch { show(error.localizedDescription, retry: ExactOriginNever) }
  }

  private var bodyFont: Float {
    Float(UIFont.preferredFont(forTextStyle: .body, compatibleWith: traitCollection).pointSize)
  }

  private func woke(_ token: Int) {
    guard token == attempt else { return }
    if automaticRetry != nil {
      retryAutomatically(token)
    } else {
      pump(token)
    }
  }

  private func pump(_ token: Int) {
    guard token == attempt else { return }
    if let mounted, let raw = mounted.session {
      exact_origin_session_pump(raw)
      mounted.take()
    } else if pendingReadySession != nil || start != nil {
      deadline?.cancel()
      var session: UnsafeMutableRawPointer?
      let fromParked = pendingReadySession != nil
      let status: ExactOriginStatus
      if let parked = pendingReadySession {
        pendingReadySession = nil
        openingViewport = pendingReadyViewport
        pendingReadyViewport = nil
        session = parked
        status = ExactOriginReady
      } else if let start {
        status = exact_origin_pump(start, &session)
      } else {
        return
      }
      switch status {
      case ExactOriginWaiting:
        guard let start else { return }
        let work = DispatchWorkItem { [weak self] in self?.pump(token) }
        deadline = work
        let clampedNs = Int(min(exact_origin_deadline_ns(start), UInt64(Int.max)))
        DispatchQueue.main.asyncAfter(deadline: .now() + .nanoseconds(clampedNs), execute: work)
      case ExactOriginReady:
        if !fromParked {
          originStartupWitness(self, "ready")
        }
        guard let session, let openingViewport else {
          preconditionFailure("Ready must transfer a session with its opening viewport")
        }
        let area = view.safeAreaLayoutGuide.layoutFrame
        guard hasPositiveLayout && area.width > 0 && area.height > 0 else {
          pendingReadySession = session
          pendingReadyViewport = openingViewport
          dropStart()
          return
        }
        let font = bodyFont
        let host = SessionView(frame: area, identity: 1, openAtCreation: false)
        transferOriginDelivery(self, to: host)
        host.session = session
        let changed = area.size != openingViewport.size || font != openingViewport.font
        if changed
          && !exact_origin_view_resize(session, Float(area.width), Float(area.height), font)
        {
          let message = host.sessionError()
          host.dispose()
          dropStart()
          show(message, retry: ExactOriginNever)
          return
        }
        host.font = font
        mounted = host
        view.addSubview(host)
        host.open("exact3:///", launching: true)
        originStartupWitness(self, "mounted")
        dropStart()
      default:
        guard let start else { return }
        let retry = exact_origin_retry(start)
        let message = String(cString: exact_origin_message(start))
        dropStart()
        show(message, retry: retry)
      }
    }
  }

  private func show(_ message: String, retry: ExactOriginRetry) {
    let token = attempt
    let label = UILabel()
    label.text = message
    label.font = .preferredFont(forTextStyle: .body)
    label.textColor = .label
    label.textAlignment = .center
    label.numberOfLines = 0
    let stack = UIStackView(arrangedSubviews: [label])
    stack.axis = .vertical
    stack.spacing = 8
    stack.alignment = .center
    // https://developer.apple.com/documentation/uikit/uibutton
    let action = UIAction.Identifier("origin.retry")
    retryButton.removeAction(identifiedBy: action, for: .touchUpInside)
    if mounted == nil && (retry == ExactOriginLater || retry == ExactOriginBusy) {
      retryButton.setTitle("Retry", for: .normal)
      retryButton.addAction(
        UIAction(identifier: action) { [weak self] _ in self?.retry(token) }, for: .touchUpInside)
      stack.addArrangedSubview(retryButton)
    }
    refusal?.removeFromSuperview()
    refusal = stack
    stack.translatesAutoresizingMaskIntoConstraints = false
    view.addSubview(stack)
    let margins = view.layoutMarginsGuide
    NSLayoutConstraint.activate([
      stack.leadingAnchor.constraint(equalTo: margins.leadingAnchor),
      stack.trailingAnchor.constraint(equalTo: margins.trailingAnchor),
      stack.centerYAnchor.constraint(equalTo: view.safeAreaLayoutGuide.centerYAnchor),
      label.widthAnchor.constraint(lessThanOrEqualTo: stack.widthAnchor),
    ])
    if retry == ExactOriginBusy && !usedAutomaticRetry {
      let timer = DispatchWorkItem { [weak self] in self?.retryAutomatically(token) }
      automaticRetry = timer
      DispatchQueue.main.asyncAfter(deadline: .now() + .milliseconds(150), execute: timer)
    }
    originStartupWitness(self, "refused")
  }

  private func retryAutomatically(_ token: Int) {
    guard token == attempt, automaticRetry != nil else { return }
    usedAutomaticRetry = true
    retry(token)
  }

  private func retry(_ token: Int) {
    guard token > 0, token == attempt, start == nil, mounted == nil, pendingReadySession == nil
    else { return }
    cancelAutomaticRetry()
    begin()
  }

  private func cancelAutomaticRetry() {
    automaticRetry?.cancel()
    automaticRetry = nil
  }

  private func dropStart() {
    deadline?.cancel()
    deadline = nil
    if let start { exact_origin_drop(start) }
    start = nil
    openingViewport = nil
  }

  // https://developer.apple.com/documentation/uikit/uiscenedelegate/scene(_:willconnectto:options:)
  func scene(
    _ scene: UIScene, willConnectTo session: UISceneSession, options: UIScene.ConnectionOptions
  ) {
    guard let scene = scene as? UIWindowScene else { return }
    let window = UIWindow(windowScene: scene)
    originStartupWitness(self, "connected")
    view.backgroundColor = .systemBackground
    window.rootViewController = self
    self.window = window
    window.makeKeyAndVisible()
    if attempt == 0, let predicted = predictedViewport(for: scene) {
      begin(viewport: predicted)
    }
  }
  // https://developer.apple.com/documentation/uikit/uiscenedelegate/scenediddisconnect(_:)
  func sceneDidDisconnect(_ scene: UIScene) {
    attempt = -1
    hasPositiveLayout = false
    _ = wake.advance()
    cancelAutomaticRetry()
    dropStart()
    if let pending = pendingReadySession {
      exact_session_free(pending)
      pendingReadySession = nil
      pendingReadyViewport = nil
    }
    mounted?.dispose()
    mounted = nil
    closeOriginDelivery(self)
    window = nil
  }
}

// Delivery hooks for an origin product without `delivery.json`; one with it gets non-generic
// hooks in `Links.swift`, which outrank these and resolve the delivered plan before the start.
private func originDeliveryPlan(_: some UIViewController) -> String? { nil }

private func transferOriginDelivery(_: some UIViewController, to _: SessionView) {}

private func closeOriginDelivery(_: some UIViewController) {}
