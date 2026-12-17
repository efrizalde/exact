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

final class SessionView: NSView {
  let viewport = AppViewport()
  var routeSheets: SessionView { self }
  var fitChanges = 0
  func fitChanged() { fitChanges += 1 }
  var samples: [ExactSafeAreaInsets] = []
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

MainActor.assumeIsolated {
  NSApplication.shared.setActivationPolicy(.accessory)
  let frame = NSMakeRect(100, 100, 600, 400)
  let window = NSWindow(
    contentRect: frame, styleMask: [.titled, .resizable], backing: .buffered, defer: false)
  let workerView = SessionView(frame: frame)
  window.contentView = workerView
  workerView.openingCover = true
  workerView.ready = true
  workerView.needsLayout = true
  workerView.verify(1)
  precondition(workerView.openings == 1)
  window.contentView = nil
  window.styleMask.remove(.fullSizeContentView)
  let firstView = SessionView(frame: frame)
  window.contentView = firstView
  window.setFrame(window.frameRect(forContentRect: frame), display: false)
  firstView.ready = true
  firstView.needsLayout = true
  firstView.layoutSubtreeIfNeeded()
  precondition(
    firstView.openings == 1 && firstView.samples.last?.top == Float(firstView.safeAreaInsets.top))
  precondition(firstView.safeAreaInsets.top > 0)
  window.contentView = nil
  window.styleMask.remove(.fullSizeContentView)
  let view = SessionView(frame: frame)
  window.contentView = view
  view.autoresizingMask = [.width, .height]
  window.setFrame(window.frameRect(forContentRect: frame), display: false)
  view.additionalSafeAreaInsets = NSEdgeInsets(top: 0, left: 4, bottom: 0, right: 0)
  view.ready = true
  view.refused = true
  view.needsLayout = true
  view.layoutSubtreeIfNeeded()
  precondition(view.openings == 0)
  view.refused = false
  view.needsLayout = true
  view.layoutSubtreeIfNeeded()
  precondition(view.openings == 1)
  precondition(view.samples.count == 3 && view.samples[2].top > 0)
  view.samples.removeFirst(2)
  view.verify(1)
  let first = view.safeAreaInsets.top
  precondition(first > 0)
  window.toolbar = NSToolbar(identifier: "toolbar")
  view.verify(2)
  precondition(view.bounds.size == frame.size && view.safeAreaInsets.top > first)
  window.toolbar = nil
  view.verify(3)
  precondition(view.safeAreaInsets.top == first)
  view.additionalSafeAreaInsets = NSEdgeInsets(top: 3, left: 7, bottom: 33, right: 17)
  view.verify(4)
  view.needsLayout = true
  view.verify(4)
  precondition(view.fitChanges == 1)
  view.viewport.applied(view, view.raw, Revision(viewports: [1]))
  precondition(view.fitChanges == 1, "unchanged fit resampled sheets")
  view.cover = false
  view.viewport.applied(view, view.raw, Revision(viewports: [1]))
  precondition(view.fitChanges == 2)
  view.verify(5)
  precondition(view.safeAreaInsets.top == 3)
  view.refused = true
  view.additionalSafeAreaInsets = NSEdgeInsets()
  precondition(view.viewport.resize(view, view.raw) == -1)
  view.refused = false
  precondition(view.viewport.resize(view, view.raw) == 1)
  view.verify(7)
  precondition(view.refreshes == 0)
  view.additionalSafeAreaInsets = NSEdgeInsets(top: 12, left: 0, bottom: 0, right: 0)
  view.result = -2
  precondition(view.viewport.resize(view, view.raw) == 0 && view.refreshes == 0)
  view.result = 0
  precondition(view.viewport.resize(view, view.raw) == 0 && view.refreshes == 1)
  precondition(view.viewport.resize(view, view.raw) == 0 && view.refreshes == 1)
  precondition(view.openings == 1)
}
