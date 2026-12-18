import AppKit
import IOKit.pwr_mgt

@MainActor func syncMacWakelock(_ view: SessionView) {
  guard !view.retired, view.session != nil else { return }
  MacWakelock.attached(create: true)?.sync(view)
}

@MainActor func closeMacWakelock(_ view: SessionView) {
  MacWakelock.attached(create: false)?.close(view)
}

/// One display assertion belongs to the application, regardless of which window is key.
/// Other clients' assertions remain independent (LLP 1172.008.001 D2).
@MainActor final class MacWakelock: NSObject {
  private struct Weak {
    weak var view: SessionView?
  }

  private var views: [ObjectIdentifier: Weak] = [:]
  private(set) var combiner = WakeCombiner()
  private(set) var assertion: IOPMAssertionID?

  static func attached(create: Bool) -> MacWakelock? {
    let app: NSObject = NSApp
    let key = unsafeBitCast(MacWakelock.self, to: UnsafeRawPointer.self)
    if let current = objc_getAssociatedObject(app, key) as? MacWakelock { return current }
    guard create else { return nil }
    let made = MacWakelock()
    objc_setAssociatedObject(app, key, made, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
    return made
  }

  func sync(_ view: SessionView) {
    let id = ObjectIdentifier(view)
    if views.isEmpty {
      for name in [
        NSApplication.didHideNotification, NSApplication.didUnhideNotification,
        NSWindow.didMiniaturizeNotification, NSWindow.didDeminiaturizeNotification,
        NSWindow.didChangeOcclusionStateNotification,
      ] {
        NotificationCenter.default.addObserver(
          self, selector: #selector(resample), name: name, object: nil)
      }
    }
    views[id] = Weak(view: view)
    sample(view, id)
    apply()
  }

  func close(_ view: SessionView) {
    let id = ObjectIdentifier(view)
    views[id] = nil
    combiner.detach(id)
    apply()
  }

  /// Sample all windows before writing. A newly visible window may
  /// already hold a newer request than the one the main queue last delivered.
  @objc private func resample(_ note: Notification) {
    for (id, weak) in views {
      if let view = weak.view {
        sample(view, id)
      } else {
        views[id] = nil
        combiner.detach(id)
      }
    }
    apply()
  }

  private func sample(_ view: SessionView, _ id: ObjectIdentifier) {
    guard !NSApp.isHidden, let window = view.window, window.isVisible,
      !window.isMiniaturized, window.occlusionState.contains(.visible),
      !view.isHiddenOrHasHiddenAncestor, let session = view.session
    else {
      combiner.setForeground(id, false)
      return
    }
    var record = ExactWakeRecord()
    let ready = readWakelock(session, &record)
    combiner.setForeground(id, ready)
    guard ready else { return }
    let delivery = WakeCombiner.Delivery(
      session: view.sessionId, incarnation: record.incarnation, revision: record.revision,
      held: record.held)
    combiner.deliver(id, delivery)
  }

  private func apply() {
    if views.isEmpty { NotificationCenter.default.removeObserver(self) }
    guard let hold = combiner.apply(current: assertion != nil) else { return }
    let result: IOReturn
    if hold {
      var id = IOPMAssertionID()
      result = IOPMAssertionCreateWithName(
        kIOPMAssertPreventUserIdleDisplaySleep as CFString,
        IOPMAssertionLevel(kIOPMAssertionLevelOn),
        "Keep the display awake for visible content" as CFString, &id)
      if result == kIOReturnSuccess { assertion = id }
    } else {
      guard let id = assertion else { return }
      result = IOPMAssertionRelease(id)
      if result == kIOReturnSuccess { assertion = nil }
    }
    combiner.confirm(assertion != nil)
    if combiner.refused {
      NSLog("AppKit wakelock display assertion change refused (%d)", result)
    }
  }
}
