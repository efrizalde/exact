// The session boundary records samples from a real AppKit window.
struct ExactSafeAreaInsets: Equatable {
  let top, right, bottom, left: Float
}

struct Revision {
  var header = Header()
  struct Header { var whole = 0 }
  var viewports: [Int] = []
  var removals: [Removal] = []
  struct Removal { var table = 0 }
}

enum SceneTable: Int { case viewportfit }

@MainActor
func openingViewportCover(_ raw: UnsafeMutableRawPointer) -> Bool {
  Unmanaged<SessionView>.fromOpaque(raw).takeUnretainedValue().openingCover
}

@MainActor
func exact_session_viewport_cover(_ raw: UnsafeMutableRawPointer) -> Bool {
  Unmanaged<SessionView>.fromOpaque(raw).takeUnretainedValue().cover
}

@MainActor
func exact_session_resize_with_insets(
  _ raw: UnsafeMutableRawPointer, _ width: Float, _ height: Float, _ font: Float,
  _ insets: ExactSafeAreaInsets
) -> Int32 {
  let view = Unmanaged<SessionView>.fromOpaque(raw).takeUnretainedValue()
  precondition(width == Float(view.bounds.width) && height == Float(view.bounds.height))
  view.samples.append(insets)
  return view.refused ? -1 : view.result
}

final class SceneLinkTextView: NSView { let textView = NSView() }
@MainActor func zoomMacPresentations(_ view: SessionView) {}

final class SessionView: NSView {
  let viewport = AppViewport()
  var pageZoom = MacPageZoom()
  let views: [UInt32: NSView] = [:]
  var textScale: CGFloat = 1
  func updateWindowTextScale() { textScale = pageZoom.factor }
  func presentRefusal(_ reason: String) { fatalError(reason) }
  var routeSheets: SessionView { self }
  var fitChanges = 0
  func fitChanged() { fitChanges += 1 }
  var samples: [ExactSafeAreaInsets] = []
  var schemes: [Bool] = []
  var ready = false
  var started = false
  var openingCover = false
  var openings = 0
  func finishBoot(_ session: UnsafeMutableRawPointer) {
    precondition(session == raw)
    if openingCover {
      precondition(!cover && safeAreaInsets.top > 0)
      precondition(samples.count == 1 && samples.first?.top == Float(safeAreaInsets.top))
    }
    openings += 1
    cover = true
    viewport.applied(self, session, Revision(viewports: [1]))
  }
  var cover = false
  var refused = false
  var result: Int32 = 1
  var refreshes = 0
  var raw: UnsafeMutableRawPointer { Unmanaged.passUnretained(self).toOpaque() }
  override var isFlipped: Bool { true }

  override func layout() {
    super.layout()
    guard ready else { return }
    if !started {
      started = true
      viewport.start(self, raw)
    }
    _ = viewport.resize(self, raw)
  }

  func verify(_ count: Int) {
    layoutSubtreeIfNeeded()
    let i = safeAreaInsets
    precondition(samples.count == count, "unexpected deliveries \(samples)")
    precondition(
      samples.last
        == ExactSafeAreaInsets(
          top: Float(i.top), right: Float(i.right), bottom: Float(i.bottom), left: Float(i.left)))
  }
}

@MainActor func refreshNavigationInsets(_ view: SessionView) {
  view.refreshes += 1
}
