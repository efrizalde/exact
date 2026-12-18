import AppKit

/// The content view owns the sample. AppKit can change its safe area without
/// resizing it, for example when a toolbar is attached over full-size content.
@MainActor
final class AppViewport {
  private struct Sample: Equatable {
    let size: CGSize
    let font: Float
    let insets: NSEdgeInsets
    let window: WindowSample

    static func == (a: Self, b: Self) -> Bool {
      a.size == b.size && a.font == b.font && NSEdgeInsetsEqual(a.insets, b.insets)
        && a.window == b.window
    }
  }

  private var observation: NSKeyValueObservation?
  private let source = WindowSource()
  private var last: Sample?
  private var fitting = false
  private(set) var opening = false

  func start(_ view: SessionView, _ session: UnsafeMutableRawPointer) {
    opening = false
    last = Sample(
      size: view.bounds.size, font: Float(NSFont.systemFontSize), insets: NSEdgeInsets(),
      window: WindowSample())
    fit(view, cover: openingViewportCover(session))
    observation = view.observe(\.safeAreaInsets) { view, _ in
      // Sample only the settled value in layout. Changing window style can
      // issue several notifications, including intermediate zero insets.
      view.needsLayout = true
    }
    opening = true
  }

  func applied(_ view: SessionView, _ session: UnsafeMutableRawPointer, _ revision: Revision) {
    if revision.header.whole != 0 || !revision.viewports.isEmpty
      || revision.removals.contains(where: { $0.table == SceneTable.viewportfit.rawValue })
    {
      fit(view, cover: exact_session_viewport_cover(session))
    }
  }

  private func fit(_ view: SessionView, cover: Bool) {
    guard let window = view.window else { return }
    guard window.styleMask.contains(.fullSizeContentView) != cover else { return }
    // AppKit lays out synchronously while changing the style mask.
    fitting = true
    if cover {
      window.styleMask.insert(.fullSizeContentView)
    } else {
      window.styleMask.remove(.fullSizeContentView)
    }
    fitting = false
    view.routeSheets.fitChanged()
    view.needsLayout = true
  }

  func resize(_ view: SessionView, _ session: UnsafeMutableRawPointer) -> Int32 {
    let size = view.bounds.size
    guard !fitting, size.width > 0, size.height > 0 else { return 0 }
    let safe = view.safeAreaInsets
    let next = Sample(
      size: size, font: Float(NSFont.systemFontSize), insets: safe,
      window: source.sample(view, safe: safe))
    let changed = next != last
    let result = changed ? report(next, session) : 0
    if result == -2 {
      // A full worker queue leaves the last accepted sample unchanged.
      DispatchQueue.main.async { [weak view] in view?.needsLayout = true }
      return 0
    }
    guard result >= 0 else { return result }
    if changed && readsNativeChain { view.routeSheets.fitChanged() }
    if opening {
      // Opening can first reveal cover during this layout. Sample again
      // before returning because AppKit can clear needsLayout on exit.
      opening = false
      view.finishBoot(session)
      return resize(view, session)
    }
    // A direct session can accept a new credit without publishing a scene.
    if changed && result == 0 { refreshNavigationInsets(view) }
    return result
  }

  private func report(_ next: Sample, _ session: UnsafeMutableRawPointer) -> Int32 {
    let size = next.size
    let safe = next.insets
    let insets = ExactSafeAreaInsets(
      top: Float(safe.top), right: Float(safe.right),
      bottom: Float(safe.bottom), left: Float(safe.left))
    let result = next.window.report(
      session, Float(size.width), Float(size.height), next.font, insets)
    if result >= 0 { last = next }
    return result
  }
}
