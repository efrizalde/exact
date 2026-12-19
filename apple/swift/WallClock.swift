import UIKit

@MainActor
func observeWallClock(_ screen: ScreenController) {
  for name in [UIApplication.significantTimeChangeNotification, .NSSystemTimeZoneDidChange] {
    NotificationCenter.default.addObserver(
      screen, selector: #selector(ScreenController.wallClockChanged(_:)), name: name, object: nil)
  }
}

extension ScreenController {
  // A zone change can arrive on a background thread or during another host turn.
  @objc fileprivate nonisolated func wallClockChanged(_ notification: Notification) {
    DispatchQueue.main.async { [weak self] in
      if let self { refreshWallClock(self) }
    }
  }
}

@MainActor
func refreshWallClock(_ screen: ScreenController) {
  NSTimeZone.resetSystemTimeZone()
  tzset()
  for view in screen.sessions {
    guard let session = view.session else { continue }
    guard refreshSessionWallClock(session) else {
      view.refuse(view.sessionError())
      continue
    }
    view.take()
  }
}
