import os

private let probingSettings = CommandLine.arguments.contains("--exact-settings-dir")
private let settingsFailure = Notification.Name("ExactProbeSettingsFailure")

// The engine can save on its worker. Keep the first failure until the
// primary window checks it before publishing the report.
private final class ProbeFailure: NSObject {
  let message = OSAllocatedUnfairLock(initialState: nil as String?)

  @objc func record(_ note: Notification) {
    message.withLock { $0 = $0 ?? note.object as? String }
  }
}

@_cdecl("exact_mac_probe_failure")
public func macProbeFailure(_ reason: CFString) {
  NotificationCenter.default.post(name: settingsFailure, object: reason)
}

@MainActor func macProbeSettingsError(_ view: SessionView) -> String? {
  guard probingSettings else { return nil }
  let key = unsafeBitCast(ProbeFailure.self, to: UnsafeRawPointer.self)
  if let failure = objc_getAssociatedObject(view, key) as? ProbeFailure {
    return failure.message.withLock { $0 }
  }
  let failure = ProbeFailure()
  NotificationCenter.default.addObserver(
    failure, selector: #selector(ProbeFailure.record), name: settingsFailure, object: nil)
  objc_setAssociatedObject(view, key, failure, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
  exact_mac_prepare_probe_settings()
  return failure.message.withLock { $0 }
}
