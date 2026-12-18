import AppKit

let exactModule: ExactModule.Type = PanelModule.self

final class PanelModule: ExactModule {
  var live = Set<ObjectIdentifier>()
  var firstRowRetired = false
  var scrolled = false
  var removed = false
  var updated = false
  var refused = false
  var deferred = false
  var auxiliary = false
  var scaled = false

  override class var views: [String: ExactNativeFactory] {
    [
      "sample-panel": ExactNativeFactory(for: PanelModule.self, firstFrame: true) {
        owner, props, events in
        Panel(owner, props["phase"]!, events)
      },
      "later-panel": ExactNativeFactory(for: PanelModule.self) { owner, _, events in
        Panel(owner, "later", events)
      },
    ]
  }

  override func destroy() {
    if auxiliary {
      precondition(live.isEmpty && !updated)
      print("auxiliary module closed")
      return
    }
    precondition(updated, "expected updated props")
    precondition(deferred, "expected the ordinary panel after first frame")
    precondition(scaled, "expected a fixed panel under a mounted parent")
    precondition(removed, "expected temporary view retirement")
    precondition(scrolled, "expected to scroll beyond the first row")
    precondition(live.isEmpty, "expected all instances to be released")
    if ProcessInfo.processInfo.arguments.contains("--close-at-quit") {
      let app = NSApp.delegate as! ExactMacAppDelegate
      let registry = app.windowRegistryStorage as! MacWindowRegistry
      let auxiliary = registry.findWindow(sessionId: 2, targetId: nil)!
      auxiliary.close()
      precondition(registry.liveCount == 1)
    }
    print("panel module closed")
  }
}

final class PanelSurface: NSView {
  private(set) var firstSize: CGSize?

  override func viewDidMoveToWindow() {
    super.viewDidMoveToWindow()
    if window != nil && firstSize == nil { firstSize = bounds.size }
  }
}

final class Panel: ExactNativeInstance {
  let box = PanelSurface()
  let owner: PanelModule
  let phase: String
  override var view: ExactNativeView { box }

  init(_ owner: PanelModule, _ phase: String, _ events: ExactNativeEvents) {
    self.owner = owner
    self.phase = phase
    super.init(events: events)
    precondition(owner.live.insert(ObjectIdentifier(self)).inserted)
    if phase == "auxiliary" { owner.auxiliary = true }
    if phase == "row-28" {
      precondition(owner.firstRowRetired, "first row must be retired before its replacement mounts")
      owner.scrolled = true
    }
    if phase == "first" {
      precondition(primaryWindow.firstFrameTime == nil)
      events.intrinsicSize(CGSize(width: 200, height: 120))
      events.message("mounted")
    }
    if phase == "later" {
      precondition(primaryWindow.firstFrameTime != nil)
      owner.deferred = true
    }
    if phase == "mounted" {
      precondition(owner.refused && !owner.updated)
      owner.updated = true
      print("panel recovered")
    }
  }

  private var primaryWindow: SessionView {
    NSApp.windows.compactMap { $0.contentView as? SessionView }.first(where: \.isPrimaryWindow)!
  }

  override func setProps(_ props: [String: String]) throws {
    precondition(phase == "first" && props["phase"] == "mounted" && !owner.updated)
    precondition(box.window != nil && box.frame.size == CGSize(width: 200, height: 120))
    let container = box.superview!
    precondition(!container.clipsToBounds && container.layer?.mask == nil)
    box.frame = container.bounds.insetBy(dx: -8, dy: -8)
    precondition(
      container.hitTest(NSPoint(x: container.frame.minX - 4, y: container.frame.midY)) == nil)
    box.frame = container.bounds
    if CommandLine.arguments.contains("--refuse-props") {
      precondition(!owner.refused)
      owner.refused = true
      events.message("stale")
      throw CocoaError(.userCancelled)
    }
    owner.updated = true
    try checkRebinding()
  }

  // A recycled container releases its module before any replacement is configured.
  private func checkRebinding() throws {
    var parent = box.superview
    while let view = parent, !(view is SessionView) { parent = view.superview }
    let session = parent as! SessionView
    precondition(AppModuleHost.attached(to: session) != nil)
    let container = SceneNativeViewContainer(frame: .zero)
    func bind(_ id: UInt32) throws {
      try container.configure(
        nodeId: id, payload: "sample-panel\0" + #"{"phase":"reuse"}"#, sessionView: session)
    }
    try bind(1)
    let old = container.instance!
    let source = UInt32.max - 1
    precondition(session.views[source] == nil)
    session.views[source] = container
    let detached = session.detachMacRecycledViews([(source, UInt32.max)])
    precondition(detached.first?.view === container && session.views[source] == nil)
    precondition(container.instance == nil && old.view.superview == nil)
    precondition(!owner.live.contains(ObjectIdentifier(old)))
    old.events.message("stale")
    try bind(2)
    precondition(container.instance !== old && old.view.superview == nil)
    precondition(!owner.live.contains(ObjectIdentifier(old)))
    old.events.message("stale")
    container.teardown()
  }

  override func destroy() {
    precondition(owner.live.remove(ObjectIdentifier(self)) != nil)
    let fixed: CGSize
    switch phase {
    // A sibling can refuse this revision between factory creation and attachment.
    // Only the restored panel can satisfy the module's size check in that case.
    case "scaled" where owner.refused && !owner.updated && box.firstSize == nil:
      fixed = .zero
    case "scaled":
      fixed = CGSize(width: 120, height: 60)
      owner.scaled = true
    case "temporary": fixed = CGSize(width: 100, height: 50)
    case "auxiliary": fixed = CGSize(width: 80, height: 60)
    case "later": fixed = CGSize(width: 24, height: 24)
    case "row-0": fixed = CGSize(width: 32, height: 32)
    case "row-28": fixed = CGSize(width: 48, height: 32)
    default: fixed = .zero
    }
    if fixed != .zero {
      precondition(
        box.firstSize == fixed,
        "\(phase) first mounted at \(String(describing: box.firstSize)), expected \(fixed)")
    }
    if phase == "temporary" {
      let container = box.superview!
      let mask = container.layer?.mask as? CAShapeLayer
      precondition(mask?.path?.boundingBox == container.bounds.insetBy(dx: 4, dy: 4))
      precondition(
        container.hitTest(NSPoint(x: container.frame.minX + 2, y: container.frame.midY)) == nil)
      precondition(
        container.hitTest(NSPoint(x: container.frame.midX, y: container.frame.midY)) != nil)
      owner.removed = true
    }
    if phase == "first" { precondition(owner.removed) }
    if phase == "row-0" { owner.firstRowRetired = true }
    events.message("stale")
  }
}
