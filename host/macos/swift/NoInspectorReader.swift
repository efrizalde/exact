struct MacInspectorReader {
  func beforeInsetChange(_ scroll: SceneScrollView, bottom: CGFloat? = nil) {}
  func beforeResize(_ scroll: SceneScrollView) -> CGFloat? { nil }
  func recover(_ scroll: SceneScrollView) -> CGFloat? { nil }
  func afterResize(_ clip: NSClipView) {}
}
