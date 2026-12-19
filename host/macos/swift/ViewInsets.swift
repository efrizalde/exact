private let readsNativeChain = false
private struct WindowSample: Equatable {
  @MainActor func report(
    _ session: UnsafeMutableRawPointer, _ width: Float, _ height: Float, _ font: Float,
    _ insets: ExactSafeAreaInsets
  ) -> Int32 {
    exact_session_resize_with_insets(session, width, height, font, insets)
  }
}
private struct WindowSource {
  func followSystem(_ view: SessionView) {}
  func sample(_ view: SessionView, safe: NSEdgeInsets, _ zoom: MacPageZoom) -> WindowSample {
    WindowSample()
  }
}
