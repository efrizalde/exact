import AppKit

@MainActor
private final class SheetSource {
  private let source = WindowSource()

  struct Sample: Equatable {
    let window: WindowSample
    let embedded: Bool
    let parent: CGRect
    let session: CGRect
    let parentSafe: SIMD4<Float>
    let sessionSafe: SIMD4<Float>

    @MainActor func submit(
      _ handle: UnsafeMutableRawPointer, _ id: ExactContentOwnerId,
      _ report: UnsafePointer<ExactOwnerSample>
    ) -> Int32 {
      guard let frames = window.frames else { return -1 }
      var geometry = ExactSheetGeometry(
        pane: window.rect(frames.session), presenter: window.rect(parent),
        session: window.rect(session), display: window.rect(frames.display),
        presenter_safe: window.edges(parentSafe), session_safe: window.edges(sessionSafe),
        content: window.edges(window.content), screen: window.edges(window.screen),
        has_screen: window.screen == nil ? 0 : 1)
      if embedded {
        var document = ExactWindowFrames(
          session: geometry.session, content: window.rect(frames.content),
          display: geometry.display, content_safe: window.edges(frames.safe))
        return reportColumn(handle, id, report, &geometry, &document)
      }
      return reportSheet(handle, id, report, &geometry)
    }
  }

  func sample(_ pane: AppRoutePane, _ host: SessionView, safe: NSEdgeInsets) -> Sample? {
    guard let sheet = pane.window, let document = host.window,
      sheet === document || sheet.contentView === pane,
      let parent = sheet === document ? document : sheet.sheetParent,
      let container = sheet === document ? pane.split : parent.contentView
    else { return nil }
    func measure(_ view: NSView, in owner: NSWindow) -> (frame: CGRect, safe: SIMD4<Float>) {
      let screen = owner.convertToScreen(view.convert(view.bounds, to: nil))
      let frame = source.topDown(sheet.convertFromScreen(screen), in: sheet)
      let v = view.safeAreaInsets
      return (frame, SIMD4(Float(v.top), Float(v.right), Float(v.bottom), Float(v.left)))
    }
    let measured = measure(container, in: parent)
    let session = container === host ? measured : measure(host, in: document)
    return Sample(
      window: source.sample(pane, safe: safe), embedded: sheet === document, parent: measured.frame,
      session: session.frame, parentSafe: measured.safe, sessionSafe: session.safe)
  }

  func changed(_ pane: AppRoutePane, _ host: SessionView) {
    // A presenter change can leave its child's own allocation untouched.
    for child in host.routeSheets.windows where child.sheetParent === pane.window {
      child.measure()
    }
  }
}
