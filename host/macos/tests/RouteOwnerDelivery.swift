struct ExactContentOwnerId {
  var node: UInt32
  var generation: UInt32
}

struct ExactSafeAreaInsets {
  var top, right, bottom, left: Float
}

struct ExactOwnerSample {
  var width, height: Float
  var safe_area: ExactSafeAreaInsets
  var cover: UInt32
}

final class Snapshot {
  var generation: UInt32 = 1
  func node(_ id: UInt32) -> ExactContentOwnerId? {
    ExactContentOwnerId(node: id, generation: generation)
  }
}

final class DeliverySheet: NSWindow {
  weak var presenter: NSWindow?
  override var sheetParent: NSWindow? { presenter }
}

final class SessionView {
  let retired = false
  var window: NSWindow?
  let snapshot: Snapshot? = Snapshot()
  var session: UnsafeMutableRawPointer? { Unmanaged.passUnretained(self).toOpaque() }
  var full = false
  var result: Int32 = 1
  var received: [Float?] = []
  var samples: [ExactOwnerSample] = []
}

func exact_session_update_owner(
  _ session: UnsafeMutableRawPointer, _ id: ExactContentOwnerId,
  _ value: UnsafePointer<ExactOwnerSample>?
) -> Int32 {
  let host = Unmanaged<SessionView>.fromOpaque(session).takeUnretainedValue()
  precondition(host.snapshot?.generation == id.generation)
  guard !host.full else { return -2 }
  host.received.append(value?.pointee.width)
  if let value { host.samples.append(value.pointee) }
  return host.result
}

@MainActor func checkDelivery() {
  _ = NSApplication.shared
  let host = SessionView()
  func window() -> DeliverySheet {
    DeliverySheet(
      contentRect: NSMakeRect(0, 0, 400, 300), styleMask: .borderless, backing: .buffered,
      defer: false)
  }
  host.window = window()
  let outer = window()
  let sheet = window()
  outer.presenter = host.window
  sheet.presenter = outer
  let snapshot = host.snapshot!
  let pane = AppRoutePane(frame: NSRect(x: 0, y: 0, width: 400, height: 300))
  sheet.contentView = pane
  var reports = AppRouteOwners()
  var owner = snapshot.node(7)!
  reports.mounts[owner.node] = .init(generation: owner.generation, pane: pane)
  func update(_ width: CGFloat?) -> Int32? {
    if let width { sheet.setContentSize(CGSize(width: width, height: 300)) }
    return reports.update(host, owner, content: width == nil ? nil : pane)
  }
  precondition(update(400) == 1)
  host.full = true
  precondition(update(410) == -2 && update(420) == -2)
  host.full = false
  reports.retry(host)
  precondition(host.received == [400, 420])
  host.full = true
  precondition(update(440) == -2 && update(420) == nil)
  host.full = false
  reports.retry(host)
  precondition(host.received == [400, 420])
  host.full = true
  precondition(update(nil) == -2)
  host.full = false
  reports.retry(host)
  precondition(update(420) == 1 && update(420) == nil)
  precondition(host.received == [400, 420, nil, 420])
  host.full = true
  precondition(update(nil) == -2)
  snapshot.generation += 1
  reports.retainMounted(snapshot)
  host.full = false
  reports.retry(host)
  precondition(update(nil) == nil)
  owner = snapshot.node(7)!
  reports.mounts[owner.node] = .init(generation: owner.generation, pane: pane)
  precondition(update(420) == 1)
  precondition(host.received == [400, 420, nil, 420, 420])
  // An idle answer can change scroll clearance without changing the scene.
  host.result = 0
  precondition(update(460) == 0 && update(460) == nil)
  precondition(update(nil) == 0 && update(nil) == nil)
  precondition(host.received == [400, 420, nil, 420, 420, 460, nil])

  // AppKit can change the pane between a rejected report and the next layout callback.
  host.full = true
  precondition(update(475) == -2)
  sheet.setContentSize(CGSize(width: 520, height: 320))
  pane.additionalSafeAreaInsets = NSEdgeInsets(top: 17, left: 0, bottom: 9, right: 44)
  pane.layoutSubtreeIfNeeded()
  precondition(pane.safeAreaInsets.right == 44, "missing AppKit inset")
  host.full = false
  reports.retry(host)
  let latest = host.samples.last!
  precondition(latest.width == 520 && latest.height == 320, "replayed old sheet size")
  precondition(
    latest.safe_area.top == 17 && latest.safe_area.right == 44
      && latest.safe_area.bottom == 9 && latest.safe_area.left == 0, "replayed old sheet insets")

  let count = host.received.count
  // A later callback for the same layout, and a resize back to the last
  // admitted size before retry, each cost zero owner writes.
  precondition(reports.update(host, owner, content: pane) == nil)
  host.full = true
  precondition(update(575) == -2)
  sheet.setContentSize(CGSize(width: 520, height: 320))
  host.full = false
  reports.retry(host)
  precondition(host.received.count == count)
  // Inset-only changes can switch sides while a resize is waiting.
  host.full = true
  precondition(update(575) == -2)
  reports.retry(host)
  pane.additionalSafeAreaInsets = NSEdgeInsets(top: 0, left: 44, bottom: 9, right: 0)
  pane.layoutSubtreeIfNeeded()
  host.full = false
  reports.retry(host)
  let moved = host.samples.last!
  precondition(host.received.count == count + 1 && moved.width == 575)
  precondition(moved.safe_area.left == 44 && moved.safe_area.right == 0 && moved.safe_area.top == 0)
  // A covered page stays mounted but the next sample belongs to the pushed page.
  host.full = true
  precondition(update(577) == -2)
  reports.stopMeasuring(owner)
  host.full = false
  reports.retry(host)
  precondition(host.received.count == count + 1, "replayed a covered page")
  // The child can stay connected to its sheet while its ancestor detaches.
  host.full = true
  precondition(update(578) == -2)
  outer.presenter = nil
  host.full = false
  reports.retry(host)
  precondition(host.received.count == count + 1, "measured a detached sheet")
  outer.presenter = host.window
  // A different pane can host the same live generation.
  host.full = true
  precondition(update(580) == -2)
  let other = AppRoutePane(frame: pane.frame)
  let replacement = window()
  replacement.presenter = outer
  replacement.contentView = other
  precondition(pane.window === sheet && other.window === replacement)
  reports.mounts[owner.node] = .init(generation: owner.generation, pane: other)
  host.full = false
  reports.retry(host)
  precondition(host.received.count == count + 1, "replayed a replaced pane")
  precondition(reports.update(host, owner, content: other) == 0)
  precondition(host.samples.last!.safe_area.left == 0)
  host.full = true
  precondition(update(nil) == -2)
  reports.mounts[owner.node] = nil
  outer.presenter = nil
  reports.stopMeasuring(owner)
  host.full = false
  reports.retry(host)
  precondition(host.received.count == count + 3 && host.received.last! == nil)
}
MainActor.assumeIsolated { checkDelivery() }
