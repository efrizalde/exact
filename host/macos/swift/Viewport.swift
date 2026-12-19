import AppKit

/// The content view owns the sample. AppKit can change its safe area without
/// resizing it, for example when a toolbar is attached over full-size content.
@MainActor
final class AppViewport {
  private struct Sample: Equatable {
    let size: CGSize
    let zoom: CGFloat
    let font = Float(NSFont.systemFontSize)
    let insets: SIMD4<Float>
    let window: WindowSample
  }

  private var observation: NSKeyValueObservation?
  private var source: WindowSource?
  private var last: Sample?
  private var fitting = false
  private(set) var opening = false

  func start(_ view: SessionView, _ session: UnsafeMutableRawPointer) {
    opening = false
    source = WindowSource()
    source?.followSystem(view)
    last = Sample(
      size: view.bounds.size, zoom: view.pageZoom.factor, insets: .zero, window: WindowSample())
    fit(view, cover: openingViewportCover(session))
    observation = view.observe(\.safeAreaInsets) { view, _ in
      // Sample only the settled value in layout. Changing window style can
      // issue several notifications, including intermediate zero insets.
      view.needsLayout = true
    }
    opening = true
  }

  func stop() {
    observation = nil
    source = nil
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
    // An opaque title bar takes the hit before AppKit can ask the pressed view about dragging.
    window.titlebarAppearsTransparent = cover
    fitting = false
    view.routeSheets.fitChanged()
    view.needsLayout = true
  }

  func resize(_ view: SessionView, _ session: UnsafeMutableRawPointer) -> Int32 {
    let size = view.bounds.size
    guard let source, !fitting, size.width > 0, size.height > 0 else { return 0 }
    let points = view.safeAreaInsets
    let safe = view.pageZoom.insets(points)
    let edges = SIMD4(Float(safe.top), Float(safe.right), Float(safe.bottom), Float(safe.left))
    let next = Sample(
      size: size, zoom: view.pageZoom.factor, insets: edges,
      window: source.sample(view, safe: points, view.pageZoom))
    let changed = next != last
    var result: Int32 = 0
    if changed {
      view.updateWindowTextScale()
      let insets = ExactSafeAreaInsets(top: edges.x, right: edges.y, bottom: edges.z, left: edges.w)
      result = next.window.report(session, Float(size.width), Float(size.height), next.font, insets)
      if result >= 0 { last = next }
    }
    if result == -2 {
      // A full worker queue leaves the last accepted sample unchanged.
      DispatchQueue.main.async { [weak self, weak view] in
        if self?.source != nil { view?.needsLayout = true }
      }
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
}
