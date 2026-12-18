import AppKit

@MainActor
private final class SheetSource {
  private let source = WindowSource()

  struct Sample: Equatable {
    let window: WindowSample
    let presenter: CGRect
    let session: CGRect
    let presenterSafe: SIMD4<Float>
    let sessionSafe: SIMD4<Float>

    @MainActor func submit(
      _ handle: UnsafeMutableRawPointer, _ id: ExactContentOwnerId,
      _ report: UnsafePointer<ExactOwnerSample>
    ) -> Int32 {
      guard let frames = window.frames else { return -1 }
      var geometry = ExactSheetGeometry(
        pane: window.rect(frames.content), presenter: window.rect(presenter),
        session: window.rect(session), display: window.rect(frames.display),
        presenter_safe: window.edges(presenterSafe), session_safe: window.edges(sessionSafe),
        content: window.edges(window.content), screen: window.edges(window.screen),
        has_screen: window.screen == nil ? 0 : 1)
      return reportSheet(handle, id, report, &geometry)
    }
  }

  func sample(_ pane: AppRoutePane, _ host: SessionView, safe: NSEdgeInsets) -> Sample? {
    guard let sheet = pane.window, sheet.contentView === pane,
      let parent = sheet.sheetParent, let presenter = parent.contentView,
      let document = host.window
    else { return nil }
    func measure(_ view: NSView, in owner: NSWindow) -> (frame: CGRect, safe: SIMD4<Float>) {
      let screen = owner.convertToScreen(view.convert(view.bounds, to: nil))
      let frame = source.topDown(sheet.convertFromScreen(screen), in: sheet)
      let v = view.safeAreaInsets
      return (frame, SIMD4(Float(v.top), Float(v.right), Float(v.bottom), Float(v.left)))
    }
    let presenting = measure(presenter, in: parent)
    let session = presenter === host ? presenting : measure(host, in: document)
    return Sample(
      window: source.sample(pane, safe: safe), presenter: presenting.frame,
      session: session.frame, presenterSafe: presenting.safe, sessionSafe: session.safe)
  }

  func changed(_ pane: AppRoutePane, _ host: SessionView) {
    // A presenter change can leave its child's own allocation untouched.
    for child in host.routeSheets.windows where child.sheetParent === pane.window {
      child.measure()
    }
  }
}
