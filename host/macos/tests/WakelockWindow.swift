import AppKit
import IOKit.pwr_mgt

// Supply deterministic activation and window ordering without bringing a test app to the front.
@MainActor final class Application: NSObject {
  var isActive = true
  var isHidden = false
  var refuse = false
  var writes = 0
}
// The doubles shadow the platform names used by the unmodified adapter.
// swift-format-ignore: AlwaysUseLowerCamelCase
@MainActor let NSApp = Application()

final class Window {
  var isVisible = true
  var isMiniaturized = false
  var occlusionState: NSWindow.OcclusionState = [.visible]
}

struct ExactWakeRecord {
  var incarnation: UInt64 = 1
  var revision: UInt64 = 1
  var held = true
}

final class SessionView {
  var window: Window? = Window()
  var retired = false
  var isHiddenOrHasHiddenAncestor = false
  let sessionId: UInt64 = 1
  var session: ExactWakeRecord? = ExactWakeRecord()
}

func readWakelock(_ session: ExactWakeRecord, _ out: inout ExactWakeRecord) -> Bool {
  out = session
  return true
}

// Count real platform writes and inject a refusal only at the IOKit boundary.
// swift-format-ignore: AlwaysUseLowerCamelCase
@MainActor func IOPMAssertionCreateWithName(
  _ type: CFString, _ level: IOPMAssertionLevel, _ name: CFString, _ id: inout IOPMAssertionID
) -> IOReturn {
  NSApp.writes += 1
  if NSApp.refuse { return kIOReturnNotPermitted }
  return IOKit.IOPMAssertionCreateWithName(type, level, name, &id)
}

// swift-format-ignore: AlwaysUseLowerCamelCase
@MainActor func IOPMAssertionRelease(_ id: IOPMAssertionID) -> IOReturn {
  NSApp.writes += 1
  return IOKit.IOPMAssertionRelease(id)
}

func active(_ id: IOPMAssertionID) -> Bool {
  guard let properties = IOPMAssertionCopyProperties(id)?.takeRetainedValue() as? [String: Any]
  else { return false }
  return properties[kIOPMAssertionTypeKey] as? String == kIOPMAssertPreventUserIdleDisplaySleep
    && properties[kIOPMAssertionLevelKey] as? Int == kIOPMAssertionLevelOn
}

@main struct Check {
  @MainActor static func main() {
    var other = IOPMAssertionID()
    precondition(
      IOKit.IOPMAssertionCreateWithName(
        kIOPMAssertPreventUserIdleDisplaySleep as CFString,
        IOPMAssertionLevel(kIOPMAssertionLevelOn),
        "Independent display user" as CFString, &other) == kIOReturnSuccess)
    defer { precondition(IOKit.IOPMAssertionRelease(other) == kIOReturnSuccess) }

    let a = SessionView()
    let b = SessionView()
    let window = b.window!
    func notify(_ name: Notification.Name) {
      NotificationCenter.default.post(name: name, object: window)
    }
    syncMacWakelock(a)
    let host = MacWakelock.attached(create: false)!
    let first = host.assertion!
    precondition(first != other && active(first))
    a.session = .init(revision: 7)
    syncMacWakelock(a)
    a.session = .init(revision: 7, held: false)
    syncMacWakelock(a)
    a.session = .init(revision: 2, held: false)
    syncMacWakelock(a)
    syncMacWakelock(b)
    a.session = .init(incarnation: 2, revision: 0, held: false)
    syncMacWakelock(a)
    a.session = .init(revision: 100)
    syncMacWakelock(a)
    precondition(host.assertion == first && NSApp.writes == 1)

    window.isMiniaturized = true
    notify(NSWindow.didMiniaturizeNotification)
    precondition(host.assertion == nil && !active(first) && active(other))
    b.session = .init(revision: 2, held: false)
    window.isMiniaturized = false
    notify(NSWindow.didDeminiaturizeNotification)
    precondition(NSApp.writes == 2 && !host.combiner.desired)
    b.session = .init(revision: 3)
    syncMacWakelock(b)
    let visible = host.assertion!
    precondition(active(visible))
    // A player can stay visible on another display while a different app has focus.
    NSApp.isActive = false
    notify(NSApplication.didResignActiveNotification)
    syncMacWakelock(b)
    precondition(host.assertion == visible && active(visible) && NSApp.writes == 3)
    b.session = .init(revision: 4, held: false)
    syncMacWakelock(b)
    precondition(host.assertion == nil && NSApp.writes == 4)
    b.session = .init(revision: 5)
    syncMacWakelock(b)
    precondition(active(host.assertion!) && NSApp.writes == 5)
    NSApp.isActive = true
    notify(NSApplication.didBecomeActiveNotification)
    precondition(NSApp.writes == 5)
    NSApp.isHidden = true
    notify(NSApplication.didHideNotification)
    precondition(host.assertion == nil)
    NSApp.isHidden = false
    notify(NSApplication.didUnhideNotification)
    precondition(active(host.assertion!))
    window.occlusionState = []
    notify(NSWindow.didChangeOcclusionStateNotification)
    precondition(host.assertion == nil)
    window.isVisible = false
    window.occlusionState = [.visible]
    notify(NSWindow.didChangeOcclusionStateNotification)
    precondition(host.assertion == nil)
    window.isVisible = true
    notify(NSWindow.didChangeOcclusionStateNotification)
    precondition(active(host.assertion!))
    b.window = nil
    syncMacWakelock(b)
    precondition(host.assertion == nil && NSApp.writes == 10)
    b.session = .init(revision: 6, held: false)
    b.window = window
    syncMacWakelock(b)
    precondition(host.assertion == nil && NSApp.writes == 10)

    NSApp.refuse = true
    b.session = .init(revision: 7)
    syncMacWakelock(b)
    syncMacWakelock(b)
    precondition(host.combiner.desired && host.combiner.refused && host.assertion == nil)
    precondition(NSApp.writes == 11)
    NSApp.refuse = false
    window.isMiniaturized = true
    notify(NSWindow.didMiniaturizeNotification)
    window.isMiniaturized = false
    notify(NSWindow.didDeminiaturizeNotification)
    let last = host.assertion!
    precondition(active(last) && !host.combiner.refused)
    b.retired = true
    closeMacWakelock(b)
    syncMacWakelock(b)
    closeMacWakelock(a)
    notify(NSApplication.didBecomeActiveNotification)
    precondition(!active(last) && active(other) && NSApp.writes == 13)
  }
}
