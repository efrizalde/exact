struct MacPointerTarget {
  var down = false
  var motion = false
  var up = false
  var cursor: NSCursor?
  var touch: UInt32 = 0

  var listens: Bool { down || motion || up || touch & 4 != 0 }
  var hits: Bool { listens || cursor != nil }
}

func macHasPointerTarget(_ snapshot: Snapshot, _ id: UInt32) -> Bool {
  exact_snapshot_row(snapshot.raw, SceneTable.pointertarget.rawValue, UInt64(id)) != nil
    || exact_snapshot_row(snapshot.raw, SceneTable.transform.rawValue, UInt64(id)) != nil
}

@MainActor func applyMacPointerTarget(_ view: NSView, _ snapshot: Snapshot, _ id: UInt32) {
  guard let box = view as? SceneBoxView else { return }
  let transform: ExactSceneTransform? = snapshot.row(id, .transform)
  let touch = transform?.touch_action ?? 0
  guard let row: ExactScenePointerTarget = snapshot.row(id, .pointertarget) else {
    box.pointerTarget = MacPointerTarget(touch: touch)
    return
  }
  let name = stringBytes {
    exact_snapshot_side_text(snapshot.raw, SceneTable.pointertarget.rawValue, UInt64(id), $0)
  }
  let cursor: NSCursor?
  switch name {
  case "col-resize", "ew-resize": cursor = .resizeLeftRight
  case "row-resize", "ns-resize": cursor = .resizeUpDown
  case "e-resize": cursor = .resizeRight
  case "w-resize": cursor = .resizeLeft
  case "n-resize": cursor = .resizeUp
  case "s-resize": cursor = .resizeDown
  case "grab": cursor = .openHand
  case "grabbing": cursor = .closedHand
  case "pointer": cursor = .pointingHand
  case "text": cursor = .iBeam
  case "crosshair": cursor = .crosshair
  case "not-allowed": cursor = .operationNotAllowed
  case "copy": cursor = .dragCopy
  case "default": cursor = .arrow
  default: cursor = nil
  }
  box.pointerTarget = MacPointerTarget(
    down: row.down != 0, motion: row.motion != 0, up: row.up != 0, cursor: cursor, touch: touch)
}

@MainActor final class MacPointerInput {
  private final class Contact {
    weak var owner: SceneBoxView?
    let node: UInt32
    let generation: UInt32
    let start: NSPoint
    var last: NSEvent
    var dragged = false
    var ending = false
    let touch: UInt32
    var panning = false
    var delivered: NSPoint
    var velocity: NSPoint = .zero
    private var lastMotion: TimeInterval

    @MainActor init(_ box: SceneBoxView, _ node: ExactSceneNode, _ event: NSEvent) {
      owner = box
      self.node = node.node
      generation = node.generation
      start = event.locationInWindow
      last = event
      touch = box.pointerTarget.touch
      delivered = start
      lastMotion = event.timestamp
    }

    func recognize(_ event: NSEvent) {
      let p = event.locationInWindow
      let dx = abs(p.x - start.x)
      let dy = abs(p.y - start.y)
      guard !dragged, hypot(dx, dy) > 4 else { return }
      dragged = true
      guard event.type == .leftMouseDragged, touch & 4 != 0 else { return }
      switch touch & 3 {
      case 2: panning = dy > dx
      case 3: panning = dx > dy
      default: panning = true
      }
    }

    // Use the raw samples for speed, even when one frame combines several deltas.
    func record(_ event: NSEvent) {
      defer { last = event }
      guard panning else { return }
      let p = event.locationInWindow
      let q = last.locationInWindow
      let dt = event.timestamp - last.timestamp
      if p != q {
        velocity = dt > 0 ? NSPoint(x: (p.x - q.x) / dt, y: (q.y - p.y) / dt) : .zero
        lastMotion = event.timestamp
      } else if event.timestamp - lastMotion > 0.1 {
        velocity = .zero
      }
    }
  }

  private var held: Contact?
  private var pending: Contact?
  private var frame: CADisplayLink?
  private weak var host: SessionView?

  func cursor(_ hit: NSView?) -> NSCursor? {
    if let held, !held.ending, let host, let box = live(held, host),
      let cursor = box.pointerTarget.cursor
    {
      return cursor
    }
    var view = hit
    while let box = view as? SceneBoxView {
      if !box.isDisabled, !box.pointerEventsNone, let cursor = box.pointerTarget.cursor {
        return cursor
      }
      if box.isPressable { break }
      view = box.superview
    }
    return nil
  }

  private func contact(_ host: SessionView, _ event: NSEvent, _ hit: NSView?) -> Contact? {
    guard let snapshot = host.snapshot else { return nil }
    var view = hit
    while let box = view as? SceneBoxView {
      if box.pointerTarget.listens, !box.isDisabled, !box.pointerEventsNone,
        let node = snapshot.node(box.nodeId), !snapshot.inert(box.nodeId)
      {
        return Contact(box, node, event)
      }
      if box.isPressable { break }
      view = box.superview
    }
    return nil
  }

  private func live(_ contact: Contact, _ host: SessionView) -> SceneBoxView? {
    guard let box = contact.owner, host.views[contact.node] === box, box.nodeId == contact.node,
      let snapshot = host.snapshot, snapshot.node(contact.node)?.generation == contact.generation,
      !snapshot.inert(contact.node), !box.isDisabled, !box.pointerEventsNone,
      !box.isHiddenOrHasHiddenAncestor, box.window === host.pointerRoot.window
    else { return nil }
    return box
  }

  private func post(_ host: SessionView, _ c: Contact, _ kind: SceneNativeEvent) {
    guard let box = live(c, host) else { return }
    let event = c.last
    let offset = box.convert(event.locationInWindow, from: nil)
    let point = host.pointerRoot.convert(event.locationInWindow, from: nil)
    let modifiers = macMouseModifiers(event)
    let pressed = kind != .pointerup && event.type != .mouseMoved
    let pressure = pressed ? (event.pressure > 0 ? min(event.pressure, 1) : 0.5) : 0
    let payload =
      "\(offset.x),\(offset.y),\(point.x),\(point.y),\(pressure),\(pressed ? 1 : 0),\(modifiers)"
    send(host, c, kind, payload)
  }

  private func pan(
    _ host: SessionView, _ c: Contact, ending: Bool = false, interrupted: Bool = false
  ) {
    guard c.panning, live(c, host)?.pointerTarget.touch == c.touch else { return }
    let p = c.last.locationInWindow
    let scale = host.pointerRoot === host ? host.pageZoom.factor : 1
    if p != c.delivered {
      let previous = c.delivered
      c.delivered = p
      send(host, c, .pan, "\((p.x - previous.x) / scale),\((previous.y - p.y) / scale)")
    }
    guard ending, held === c, live(c, host)?.pointerTarget.touch == c.touch else { return }
    if interrupted && c.touch & 16 != 0 {
      send(host, c, .pancancel, "")
    } else if c.touch & 8 != 0 {
      send(host, c, .panrelease, "\(c.velocity.x / scale),\(c.velocity.y / scale)")
    }
  }

  private func send(_ host: SessionView, _ c: Contact, _ kind: SceneNativeEvent, _ payload: String)
  {
    guard let snapshot = host.snapshot, let session = host.session else { return }
    let target = ExactSceneTarget(
      revision: snapshot.header.revision, node: c.node, generation: c.generation)
    if postAppNativeEvent(session, target, kind.rawValue, payload, snapshot) { host.take() }
  }

  // Keep only the latest position per display frame. A hidden view has no display callbacks.
  private func schedule(_ host: SessionView, _ c: Contact) {
    let waiting = pending != nil
    pending = c
    guard !waiting else { return }
    self.host = host
    let root = host.pointerRoot
    if root.window?.occlusionState.contains(.visible) == true {
      if let frame {
        frame.isPaused = false
        return
      }
      let link = root.displayLink(target: self, selector: #selector(step))
      link.add(to: .main, forMode: .common)
      frame = link
    } else {
      DispatchQueue.main.async { [weak self] in self?.step() }
    }
  }

  @objc private func step() {
    if held != nil {
      frame?.isPaused = true
    } else {
      frame?.invalidate()
      frame = nil
    }
    guard let c = pending, let host else { return }
    pending = nil
    if c.owner?.pointerTarget.motion == true { post(host, c, .pointermove) }
    if held === c { pan(host, c) }
  }

  // A page can hide and reveal the same row between two mouse events.
  func revalidate(_ host: SessionView) {
    if let c = held ?? pending, live(c, host) == nil { cancel() }
  }

  func cancel() {
    frame?.invalidate()
    frame = nil
    pending = nil
    (held?.owner as? SceneControlView)?.setPressed(false)
    held = nil
  }

  @discardableResult func end(_ host: SessionView, release: NSEvent? = nil) -> Bool {
    // A final delta can open a dialog. Keep the contact cancellable through each callback.
    guard let c = held ?? pending, !c.ending else { return false }
    c.ending = true
    if pending != nil { step() }
    guard held === c else { return false }
    if let release { c.record(release) } else { c.velocity = .zero }
    pan(host, c, ending: true, interrupted: release == nil)
    guard held === c else { return false }
    if c.owner?.pointerTarget.up == true { post(host, c, .pointerup) }
    guard held === c else { return false }
    cancel()
    return true
  }

  func moved(_ host: SessionView, _ event: NSEvent, _ hit: NSView?) {
    if held == nil, let c = contact(host, event, hit), c.owner?.pointerTarget.motion == true {
      schedule(host, c)
    }
  }

  func route(_ host: SessionView, _ event: NSEvent, from sender: NSWindow? = nil) -> Bool {
    guard
      event.type == .leftMouseDown || event.type == .leftMouseDragged || event.type == .leftMouseUp
    else { return false }
    // An offscreen window can receive an event with no associated window object.
    guard let window = sender ?? host.window,
      event.window === window || (event.window == nil && event.windowNumber == window.windowNumber)
    else { return false }
    func active() -> Bool {
      host.activePointerRoot(in: window) != nil
    }
    guard active() else { return false }
    switch event.type {
    case .leftMouseDown:
      if pending != nil || held != nil { end(host) }
      guard held == nil, active() else { return false }
      let hit = host.contentHit(at: event.locationInWindow)
      guard let c = contact(host, event, hit) else { return false }
      host.flushPendingFocusOut()
      guard held == nil, active(), let box = live(c, host) else { return true }
      self.host = host
      held = c
      (box as? SceneControlView)?.setPressed(true)
      if box.pointerTarget.down { post(host, c, .pointerdown) }
    case .leftMouseDragged, .leftMouseUp:
      guard let c = held, !c.ending else { return false }
      let p = event.locationInWindow
      c.recognize(event)
      if event.type == .leftMouseUp {
        if end(host, release: event), !c.dragged, active(), let box = live(c, host),
          box.isPressable,
          box.acceptsPointerPress(at: p)
        {
          _ = host.performAccessiblePress(c.node, mouse: event)
        }
      } else {
        c.record(event)
        if c.panning || c.owner?.pointerTarget.motion == true { schedule(host, c) }
      }
    default: return false
    }
    return true
  }
}
