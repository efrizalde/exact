import AppKit

struct SchemeReading: Equatable {}
struct SchemeObservation {
  let reading = SchemeReading()
}

extension WindowSource {
  func followSystem(_ view: SessionView) {}
}

extension WindowSample {
  @MainActor func send(
    _ session: UnsafeMutableRawPointer, _ width: Float, _ height: Float, _ font: Float,
    _ insets: ExactSafeAreaInsets, _ frames: UnsafePointer<ExactWindowFrames>?
  ) -> Int32 {
    reportWindowInsets(
      session, width, height, font, insets, content != nil, edges(content), screen != nil,
      edges(screen), frames)
  }
}
