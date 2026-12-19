import AppKit

struct SchemeReading: Equatable {
  var dark: Bool?
}

struct SchemeObservation {
  var observation: NSKeyValueObservation?
  var reading = SchemeReading()
}

extension WindowSample {
  @MainActor func send(
    _ session: UnsafeMutableRawPointer, _ width: Float, _ height: Float, _ font: Float,
    _ insets: ExactSafeAreaInsets, _ frames: UnsafePointer<ExactWindowFrames>?
  ) -> Int32 {
    reportWindowInsets(
      session, width, height, font, insets, content != nil, edges(content), screen != nil,
      edges(screen), frames, scheme.dark != nil, scheme.dark ?? false)
  }
}

extension WindowSource {
  // An application override hides the system value until it is cleared.
  // Exact's own overrides apply only to windows and their descendants.
  func followSystem(_ view: SessionView) {
    if let macLaunchAppearance {
      scheme.reading.dark = macLaunchAppearance.name == .darkAqua
      return
    }
    scheme.observation = NSApp.observe(\.effectiveAppearance, options: .initial) {
      [weak self, weak view] app, _ in
      MainActor.assumeIsolated {
        guard app.appearance == nil, let self else { return }
        let next = app.effectiveAppearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua
        guard self.scheme.reading.dark != next else { return }
        self.scheme.reading.dark = next
        view?.needsLayout = true
      }
    }
  }
}
