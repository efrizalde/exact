import AppKit

@MainActor
func observeWallClock(_ view: SessionView) {
  let changed = #selector(SessionView.wallClockChanged(_:))
  for name in [Notification.Name.NSSystemClockDidChange, .NSSystemTimeZoneDidChange] {
    NotificationCenter.default.addObserver(view, selector: changed, name: name, object: nil)
  }
  NSWorkspace.shared.notificationCenter.addObserver(
    view, selector: changed, name: NSWorkspace.didWakeNotification, object: nil)
}

extension SessionView {
  // A notification can arrive off main or during another host turn.
  @objc fileprivate nonisolated func wallClockChanged(_ notification: Notification) {
    DispatchQueue.main.async { [weak self] in
      guard let self, !retired, let session else { return }
      NSTimeZone.resetSystemTimeZone()
      tzset()
      guard refreshSessionWallClock(session) else { return presentRefusal(sessionError()) }
      take()
    }
  }
}
