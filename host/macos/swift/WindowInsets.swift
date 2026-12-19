import AppKit

struct WindowSample: Equatable {
  var content, screen: SIMD4<Float>?
  var frames: Frames?
  var scheme = SchemeReading()

  struct Frames: Equatable {
    let session, content, display: CGRect
    let safe: SIMD4<Float>
  }

  func edges(_ value: SIMD4<Float>?) -> ExactSafeAreaInsets {
    let v = value ?? .zero
    return ExactSafeAreaInsets(top: v.x, right: v.y, bottom: v.z, left: v.w)
  }

  func rect(_ r: CGRect) -> ExactWindowRect {
    ExactWindowRect(
      x: Float(r.minX), y: Float(r.minY), width: Float(r.width), height: Float(r.height))
  }

  @MainActor func report(
    _ session: UnsafeMutableRawPointer, _ width: Float, _ height: Float, _ font: Float,
    _ insets: ExactSafeAreaInsets
  ) -> Int32 {
    func submit(_ frames: UnsafePointer<ExactWindowFrames>?) -> Int32 {
      send(session, width, height, font, insets, frames)
    }
    guard let frames else { return submit(nil) }
    var sample = ExactWindowFrames(
      session: rect(frames.session), content: rect(frames.content),
      display: rect(frames.display), content_safe: edges(frames.safe))
    return submit(&sample)
  }
}

@MainActor
final class WindowSource: NSObject {
  var scheme = SchemeObservation()
  private weak var window: NSWindow?
  private weak var view: NSView?
  private var observation: NSKeyValueObservation?

  @objc private func changed(_ notification: Notification) {
    view?.needsLayout = true
  }

  private func observe(_ host: NSView) {
    view = host
    window = host.window
    observation = nil
    let center = NotificationCenter.default
    center.removeObserver(self)
    guard let window else { return }
    if readsWindowContent {
      observation = window.observe(\.contentLayoutRect) { [weak host] _, _ in
        host?.needsLayout = true
      }
    }
    if readsNativeChain {
      center.addObserver(
        self, selector: #selector(changed), name: NSWindow.didMoveNotification, object: window)
    }
    if readsScreen {
      center.addObserver(
        self, selector: #selector(changed), name: NSWindow.didChangeScreenNotification,
        object: window)
      center.addObserver(
        self, selector: #selector(changed),
        name: NSApplication.didChangeScreenParametersNotification, object: nil)
    }
  }

  func topDown(_ rect: CGRect, in window: NSWindow) -> CGRect {
    CGRect(
      x: rect.minX, y: window.frame.height - rect.maxY, width: rect.width,
      height: rect.height)
  }

  func sample(
    _ host: NSView, safe hostSafe: NSEdgeInsets, _ zoom: MacPageZoom = MacPageZoom()
  ) -> WindowSample {
    if window !== host.window { observe(host) }
    var result = WindowSample(scheme: scheme.reading)
    guard let window else { return result }
    // Page zoom maps both window-point readings to the session's logical points.
    if readsWindowContent, let content = window.contentView {
      let frame = content.convert(content.bounds, to: nil)
      let rect = window.contentLayoutRect
      let safe = zoom.insets(
        NSEdgeInsets(
          top: max(0, frame.maxY - rect.maxY), left: max(0, rect.minX - frame.minX),
          bottom: max(0, rect.minY - frame.minY), right: max(0, frame.maxX - rect.maxX)))
      result.content = SIMD4(
        Float(safe.top), Float(safe.right), Float(safe.bottom), Float(safe.left))
    }
    if readsNativeChain, let content = window.contentView {
      let safe = content === host ? hostSafe : content.safeAreaInsets
      let session = topDown(host.convert(host.bounds, to: nil), in: window)
      result.frames = WindowSample.Frames(
        session: session,
        content: content === host
          ? session : topDown(content.convert(content.bounds, to: nil), in: window),
        display: window.screen.map { topDown(window.convertFromScreen($0.frame), in: window) }
          ?? .zero,
        safe: SIMD4(Float(safe.top), Float(safe.right), Float(safe.bottom), Float(safe.left)))
    }
    if readsScreen, let display = window.screen {
      let safe = zoom.insets(display.safeAreaInsets)
      result.screen = SIMD4(
        Float(safe.top), Float(safe.right), Float(safe.bottom), Float(safe.left))
    }
    return result
  }
}
