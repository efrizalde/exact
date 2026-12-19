// An inherited AppKit appearance lets this process change the source without
// changing the user's settings. The session window keeps its own override.
private let NSApp = NSView()
private let macLaunchAppearance: NSAppearance? = nil
private let readsWindowContent = false
private let readsScreen = false
private let readsNativeChain = false

struct ExactWindowRect {
  let x, y, width, height: Float
}
struct ExactWindowFrames {
  let session, content, display: ExactWindowRect
  let content_safe: ExactSafeAreaInsets
}

@MainActor func reportWindowInsets(
  _ raw: UnsafeMutableRawPointer, _ width: Float, _ height: Float, _ font: Float,
  _ insets: ExactSafeAreaInsets, _ hasContent: Bool, _ content: ExactSafeAreaInsets,
  _ hasScreen: Bool, _ screen: ExactSafeAreaInsets, _ frames: UnsafePointer<ExactWindowFrames>?,
  _ hasScheme: Bool, _ dark: Bool
) -> Int32 {
  let view = Unmanaged<SessionView>.fromOpaque(raw).takeUnretainedValue()
  if hasScheme { view.schemes.append(dark) }
  return exact_session_resize_with_insets(raw, width, height, font, insets)
}

MainActor.assumeIsolated {
  _ = NSApplication.shared
  let system = NSView()
  system.addSubview(NSApp)
  let light = NSAppearance(named: .aqua)!
  let dark = NSAppearance(named: .darkAqua)!
  system.appearance = dark
  let frame = NSMakeRect(0, 0, 400, 300)
  let window = NSWindow(contentRect: frame, styleMask: .borderless, backing: .buffered, defer: true)
  let host = SessionView(frame: frame)
  window.contentView = host
  window.appearance = light
  host.appearance = light
  func acceptRetry() {
    host.result = 1
    let attempts = host.schemes.count
    let deadline = Date().addingTimeInterval(5)
    while !host.needsLayout && host.schemes.count == attempts {
      precondition(Date() < deadline, "missing retry after queue full")
      RunLoop.main.run(mode: .default, before: deadline)
    }
    host.layoutSubtreeIfNeeded()
  }
  host.result = -2
  host.ready = true
  host.needsLayout = true
  host.layoutSubtreeIfNeeded()
  precondition(host.schemes == [true] && host.openings == 0, "missing system dark before open")
  acceptRetry()
  precondition(host.schemes == [true, true] && host.openings == 1)
  host.schemes.removeAll()
  NSApp.appearance = light
  host.additionalSafeAreaInsets = NSEdgeInsets(top: 8, left: 0, bottom: 0, right: 0)
  host.layoutSubtreeIfNeeded()
  precondition(host.schemes == [true])
  system.appearance = light
  NSApp.appearance = nil
  host.layoutSubtreeIfNeeded()
  precondition(host.schemes == [true, false])
  host.result = -2
  system.appearance = dark
  host.layoutSubtreeIfNeeded()
  precondition(host.schemes == [true, false, true])
  acceptRetry()
  precondition(host.schemes == [true, false, true, true])
  host.needsLayout = true
  host.layoutSubtreeIfNeeded()
  precondition(host.schemes.count == 4 && host.samples.last?.top == 8)
  precondition(host.bounds.size == frame.size)
  host.viewport.stop()
  system.appearance = light
  precondition(!host.needsLayout)
}
