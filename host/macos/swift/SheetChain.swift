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

  func sample(_ pane: AppRoutePane, _ host: SessionView) -> Sample? {
    guard let sheet = pane.window, sheet.contentView === pane,
      let parent = sheet.sheetParent, let presenter = parent.contentView,
      let document = host.window
    else { return nil }
    let window = source.sample(pane)
    func frame(_ view: NSView, in owner: NSWindow) -> CGRect {
      let screen = owner.convertToScreen(view.convert(view.bounds, to: nil))
      return source.topDown(sheet.convertFromScreen(screen), in: sheet)
    }
    func safe(_ view: NSView) -> SIMD4<Float> {
      let v = view.safeAreaInsets
      return SIMD4(Float(v.top), Float(v.right), Float(v.bottom), Float(v.left))
    }
    return Sample(
      window: window, presenter: frame(presenter, in: parent),
      session: frame(host, in: document), presenterSafe: safe(presenter), sessionSafe: safe(host))
  }

  func changed(_ pane: AppRoutePane, _ host: SessionView) {
    // A presenter change can leave its child's own allocation untouched.
    for child in host.routeSheets.windows where child.sheetParent === pane.window {
      child.measure()
    }
  }
}
