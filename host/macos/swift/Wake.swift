import AppKit
import QuartzCore

/// Session-owned monotonic deadline wake timer (`LLP 1172.005` E1, `LLP 1258.003` D3, `P12`).
func macHostNowMs() -> Double {
  Double(DispatchTime.now().uptimeNanoseconds) / 1_000_000.0
}

private final class MacDisplayLinkTarget: NSObject {
  weak var owner: MacWakeHost?

  init(owner: MacWakeHost) {
    self.owner = owner
  }

  @objc func step(_ link: CADisplayLink) {
    owner?.handleDisplayLink(link)
  }
}

final class MacWakeHost {
  private let framePaced: Bool
  private var timer: DispatchSourceTimer?
  private var displayLink: CADisplayLink?
  private lazy var displayLinkTarget = MacDisplayLinkTarget(owner: self)
  private weak var displayLinkHost: SessionView?
  private var occlusionObserver: NSObjectProtocol?
  private weak var observedWindow: NSWindow?
  private var armedAt: Double?
  private var armedToken: OpaquePointer?

  init(framePaced: Bool = false) {
    self.framePaced =
      framePaced && !ProcessInfo.processInfo.arguments.contains("--exact-background")
  }

  deinit {
    cancel()
  }

  func cancel() {
    if let token = disarm() { releaseAppDeadlineArm(token) }
    stopDisplayLink()
    removeOcclusionObserver()
  }

  private func disarm() -> OpaquePointer? {
    timer?.cancel()
    timer = nil
    armedAt = nil
    defer { armedToken = nil }
    return armedToken
  }

  private func stopDisplayLink() {
    displayLink?.invalidate()
    displayLink = nil
    displayLinkHost = nil
  }

  private func removeOcclusionObserver() {
    if let obs = occlusionObserver {
      NotificationCenter.default.removeObserver(obs)
      occlusionObserver = nil
    }
    observedWindow = nil
  }

  private func observeWindowOcclusionIfNeeded(_ host: SessionView, window: NSWindow) {
    guard observedWindow !== window else { return }
    stopDisplayLink()
    removeOcclusionObserver()
    observedWindow = window
    occlusionObserver = NotificationCenter.default.addObserver(
      forName: NSWindow.didChangeOcclusionStateNotification,
      object: window,
      queue: .main
    ) { [weak self, weak host] _ in
      guard let self, let host else { return }
      self.rearm(host)
    }
  }

  private static func clampedMicros(_ ms: Double, minimum: Int = 0) -> Int {
    guard ms.isFinite, ms > 0 else { return minimum }
    let maxMicros = Double(Int.max / 2)
    let raw = (ms * 1000.0).rounded(.up)
    if !raw.isFinite || raw >= maxMicros { return Int(maxMicros) }
    return max(minimum, Int(raw))
  }

  fileprivate func handleDisplayLink(_ link: CADisplayLink) {
    guard displayLink === link else { return }
    guard let host = displayLinkHost, let at = armedAt else { return cancel() }
    let now = macHostNowMs()
    guard now >= at else { return }
    fireArmed(host, now: now)
  }

  private func fireArmed(_ host: SessionView, now: Double) {
    guard let session = host.session else { return cancel() }
    let tok = disarm()
    let ran = postAppWake(session, tok, now)
    if let tok { releaseAppDeadlineArm(tok) }
    if ran {
      host.take()
    } else {
      rearm(host)
    }
    // A turn can end before take() queries the next deadline.
    if armedAt == nil { stopDisplayLink() }
  }

  func rearm(_ host: SessionView) {
    guard let session = host.session else { return cancel() }
    let canPace: Bool
    if framePaced, let window = host.window {
      observeWindowOcclusionIfNeeded(host, window: window)
      canPace = window.occlusionState.contains(.visible)
    } else {
      removeOcclusionObserver()
      canPace = false
    }
    var at = 0.0
    var leeway = 0.0
    var token: OpaquePointer?
    let now = macHostNowMs()
    guard queryAppDeadline(session, now, &at, &leeway, &token) else { return cancel() }
    let delayMs = max(0, at - now)
    let wantLink = canPace && delayMs <= 25.0
    if let prevAt = armedAt, abs(prevAt - at) < 0.01,
      sameAppDeadlineArm(armedToken, token),
      wantLink ? displayLink != nil : timer != nil
    {
      if let tok = token { releaseAppDeadlineArm(tok) }
      return
    }
    if let old = disarm() { releaseAppDeadlineArm(old) }
    armedAt = at
    armedToken = token

    if wantLink {
      // Consecutive frame deadlines on this window share the same display subscription.
      if displayLink != nil { return }
      let link = host.displayLink(
        target: displayLinkTarget, selector: #selector(MacDisplayLinkTarget.step(_:)))
      link.add(to: .main, forMode: .common)
      displayLinkHost = host
      displayLink = link
      return
    }

    stopDisplayLink()
    let source = DispatchSource.makeTimerSource(queue: .main)
    source.setEventHandler { [weak self, weak host, weak source] in
      guard let self, let host, let source, self.timer === source else { return }
      self.fireArmed(host, now: macHostNowMs())
    }
    timer = source
    source.schedule(
      deadline: .now() + .microseconds(Self.clampedMicros(delayMs)),
      repeating: .never,
      leeway: .microseconds(Self.clampedMicros(leeway, minimum: 100)))
    source.resume()
  }
}
