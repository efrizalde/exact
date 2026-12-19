// Wire kinds come from host_command_wire. A command addresses the session that
// issued it even if another window became key before the acknowledgement.
@MainActor func applyMacWindowCommand(_ host: SessionView, _ kind: UInt32, _ arg: UInt32) {
  guard let window = host.window as? ExactWindow, window.sessionView === host else { return }
  switch kind {
  case 5:
    showMacWindow(window)
  case 6:
    if !hideMacWindowIfKept(window) {
      host.presentRefusal(
        macAccessory
          ? "hideWindow() requires a primary window with an enabled status item in accessory mode"
          : "hideWindow() requires a primary window with keepRunning or a status item")
    }
  case 7:
    let opacity = Float(bitPattern: arg)
    guard (0...1).contains(opacity) else {
      host.presentRefusal("setWindowOpacity() requires an opacity from 0 to 1")
      return
    }
    window.alphaValue = CGFloat(opacity)
  case 74, 75:
    applyMacPageZoom(host, kind, arg)
  case 8:
    if window.styleMask.contains(.fullScreen) { window.toggleFullScreen(nil) }
  default:
    break
  }
}
