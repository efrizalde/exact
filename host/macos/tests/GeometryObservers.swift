let macCoreOffMain = false

struct Header {
  var session: UInt64 = 1
  var generation: UInt32 = 1
  var revision: UInt64 = 0
}
extension ExactSceneSite {
  init(
    node: UInt32, resize: UInt32 = 1, intersect: UInt32 = 1,
    content_width: Float = 80, content_height: Float = 40
  ) {
    self.init()
    self.node = node
    self.resize = resize
    self.intersect = intersect
    self.content_width = content_width
    self.content_height = content_height
  }
}

enum SceneTable: UInt32 { case node, site, cliprect }
struct Revision {
  let header: Header
  let sites: [ExactSceneSite]
  var removals: [(table: UInt32, key: UInt64)] = []
}

final class Snapshot {
  struct Authority { let raw = OpaquePointer(bitPattern: 1)! }
  let authority: Authority? = Authority()
  var header = Header()
  var site = ExactSceneSite(node: 2)
  var mount: UInt32 = 1
  var present = true
  var hidden = false
  var undisplayed: UInt32?
  var scroll = true
  var worker = true
  var refusals = 0
  var queueLimit = 0
  var queuedInFlight = 0
  var backpressureHits = 0
  var afterDeferral: (() -> Void)?
  var extra: [ExactSceneSite] = []
  var failing: UInt32?
  var attempts: [UInt32] = []
  var error = ""
  var reported: [String] = []
  var events: [String] = []
  var deliveredSizes: [UInt32: (Float, Float, UInt64)] = [:]
  func node(_ id: UInt32) -> ExactSceneTarget? {
    if id == 2 && !present { return nil }
    return ExactSceneTarget(revision: header.revision, node: id, generation: id == 2 ? mount : 1)
  }
  func parent(_ id: UInt32) -> Int { id == 2 && scroll ? 1 : -1 }
  func row<T>(_ id: UInt32, _ table: SceneTable) -> T? {
    guard present && table == .site else { return nil }
    if id == 2 { return site as? T }
    if id >= 3 {
      let index = Int(id - 3)
      if index < extra.count && extra[index].node == id { return extra[index] as? T }
    }
    return extra.first { $0.node == id } as? T
  }
  func hiddenByAuthor(_ id: UInt32) -> Bool { hidden }
  func displayNone(_ id: UInt32) -> Bool { id == undisplayed }
}

@MainActor func geometryCanDefer(_ scene: Snapshot) -> Bool { scene.worker }

func exact_session_native(
  _ session: UnsafeMutableRawPointer, _ target: inout ExactSceneTarget, _ authority: OpaquePointer,
  _ kind: UInt32, _ request: UInt64, _ bytes: UnsafePointer<UInt8>?, _ count: Int,
  _ queued: inout Bool
) -> Bool {
  let snapshot = Unmanaged<Snapshot>.fromOpaque(session).takeUnretainedValue()
  precondition(target.generation == snapshot.mount && target.revision == snapshot.header.revision)
  snapshot.attempts.append(target.node)
  if snapshot.worker && target.node == snapshot.failing {
    snapshot.error = "CommitRefused"
    return false
  }
  if snapshot.refusals > 0 {
    snapshot.refusals -= 1
    snapshot.backpressureHits += 1
    if let action = snapshot.afterDeferral {
      snapshot.afterDeferral = nil
      DispatchQueue.main.async { action() }
    }
    return false
  }
  if snapshot.worker && snapshot.queueLimit > 0 && snapshot.queuedInFlight >= snapshot.queueLimit {
    snapshot.backpressureHits += 1
    DispatchQueue.main.async { snapshot.queuedInFlight = 0 }
    return false
  }
  queued = true
  if snapshot.worker && snapshot.queueLimit > 0 { snapshot.queuedInFlight += 1 }
  if target.node != snapshot.failing {
    let value = String(decoding: UnsafeBufferPointer(start: bytes, count: count), as: UTF8.self)
    snapshot.events.append(kind == EXACT_GEOMETRY_RESIZE ? "size" : value)
    if kind == EXACT_GEOMETRY_RESIZE, let row: ExactSceneSite = snapshot.row(target.node, .site) {
      snapshot.deliveredSizes[target.node] = (
        row.content_width, row.content_height, target.revision
      )
    }
  }
  return true
}

func exact_session_run_shown(_ session: UnsafeMutableRawPointer, _ ran: inout Bool) -> Bool {
  let scene = Unmanaged<Snapshot>.fromOpaque(session).takeUnretainedValue()
  guard !scene.worker else { return true }
  ran = true
  // Each successful run clears any unread refusal from the previous callback.
  scene.error = scene.attempts.last == scene.failing ? "CommitRefused" : ""
  return scene.error.isEmpty
}

class Flipped: NSView {
  override var isFlipped: Bool { true }
}

final class SessionView: SessionViewBase {
  override var isFlipped: Bool { true }
  var observers: MacGeometryObservers { geometryObservers }
  var markerY: CGFloat = 80
  var session: UnsafeMutableRawPointer? { Unmanaged.passUnretained(scene).toOpaque() }
  let scene = Snapshot()
  var snapshot: Snapshot? { scene }
  var views = [UInt32: NSView]()
  var retired = false
  let port = NSScrollView(frame: CGRect(x: 0, y: 0, width: 100, height: 100))
  let document = Flipped(frame: CGRect(x: 0, y: 0, width: 100, height: 800))
  var samples = 0
  var takes = 0
  func sessionError() -> String {
    defer { scene.error = "" }
    return scene.error
  }
  func presentRefusal(_ message: String) { scene.reported.append(message) }
  func take() {
    takes += 1
    if !scene.error.isEmpty { presentRefusal(sessionError()) }
  }
  func placement(_ id: UInt32, in snapshot: Snapshot) -> (parent: NSView, frame: CGRect) {
    samples += 1
    return (scene.scroll ? document : self, CGRect(x: 0, y: markerY, width: 80, height: 40))
  }
  func apply(
    _ publishSite: Bool = false, accepted: Bool = true, extraSites: [ExactSceneSite] = []
  ) {
    scene.header.revision += 1
    let change = Revision(
      header: scene.header,
      sites: publishSite ? [scene.site] + scene.extra + extraSites : extraSites)
    observers.applied(self, change, accepted)
  }
  func move(_ offset: CGFloat) {
    port.contentView.scroll(to: CGPoint(x: 0, y: offset))
    observers.moved(self, 1)
  }
  func expect(_ expected: [String], line: UInt = #line) {
    let deadline = Date().addingTimeInterval(2)
    while observers.scheduled && Date() < deadline {
      RunLoop.main.run(mode: .default, before: deadline)
    }
    precondition(
      !observers.scheduled && scene.events == expected, "line \(line) got \(scene.events)")
    scene.events.removeAll()
  }
}

@MainActor func exercise() {
  _ = NSApplication.shared
  let a = SessionView(frame: CGRect(x: 0, y: 0, width: 100, height: 100))
  let b = SessionView(frame: a.frame)
  for host in [a, b] {
    host.addSubview(host.port)
    host.port.documentView = host.document
    host.views[1] = host.port
    host.move(0)
    host.apply(true)
  }
  a.expect(["size", "1,0.5"])
  b.expect(["size", "1,0.5"])
  precondition(a.takes == 1 && b.takes == 1)
  a.apply(true)
  a.expect([])
  let samples = a.samples
  a.observers.moved(a, 9)
  precondition(!a.observers.scheduled && a.samples == samples)
  a.move(30)
  a.expect([])
  a.move(121)
  a.expect(["0,0.0"])
  a.move(180)
  a.expect([])
  a.move(120)
  a.expect(["1,0.0"])
  a.scene.hidden = true
  a.apply()
  a.expect([])
  a.scene.undisplayed = 2
  a.apply()
  a.expect(["0,0.0"])
  a.scene.undisplayed = nil
  a.apply()
  a.expect(["1,0.0"])
  a.document.isHidden = true
  a.apply()
  a.expect(["0,0.0"])
  a.scene.hidden = false
  a.document.isHidden = false
  a.scene.mount += 1
  a.apply()
  a.expect(["size", "1,0.0"])
  a.move(160)
  a.scene.mount += 1
  a.expect([])
  a.apply()
  a.expect(["size", "0,0.0"])
  a.move(20)
  a.scene.present = false
  a.apply()
  a.expect([])
  a.move(140)
  precondition(!a.observers.scheduled)
  a.scene.present = true
  a.scene.site.margin.0 = 25
  a.apply(true)
  a.expect(["size", "1,0.125"])
  // A refused post keeps the old reading, so a later pass repeats it.
  a.scene.refusals = 2
  a.scene.site.content_width = 70
  a.apply(true)
  a.expect(["size"])
  a.scene.refusals = 1
  a.move(160)
  a.expect(["0,0.0"])
  a.move(140)
  a.expect(["1,0.125"])
  a.scene.site.content_width = 60
  a.apply(true, accepted: false)
  a.expect([])
  a.apply(true)
  a.expect(["size"])
  b.expect([])
  b.scene.scroll = false
  b.setFrameSize(CGSize(width: 90, height: 60))
  b.scene.site.content_width = 70
  b.apply(true)
  b.expect(["size", "0,0.0"])
  b.setFrameSize(CGSize(width: 90, height: 130))
  b.expect(["1,1.0"])
  b.scene.site.content_height = 60
  b.apply(true)
  b.retired = true
  b.expect([])
}

@MainActor func exerciseViewport() {
  _ = NSApplication.shared
  let host = SessionView(frame: CGRect(x: 0, y: 0, width: 100, height: 350))
  host.scene.scroll = false
  // A 20% bottom margin extends this 100-by-350 viewport by 20 points.
  host.scene.site.margin.2 = 20
  host.scene.site.margin_percent = 4
  host.markerY = 400
  host.apply(true)
  host.expect(["size", "0,0.0"])
  host.setFrameSize(CGSize(width: 100, height: 380))
  host.expect(["1,0.0"])
  host.setFrameSize(CGSize(width: 100, height: 350))
  host.expect(["0,0.0"])
  host.setFrameSize(CGSize(width: 100, height: 450))
  host.expect(["1,1.0"])
  host.setFrameSize(CGSize(width: 100, height: 460))
  host.expect([])
  host.frame.size = CGSize(width: 100, height: 350)
  host.expect(["0,0.0"])
  // Page zoom changes the logical viewport without changing the window frame.
  host.setBoundsSize(CGSize(width: 150, height: 525))
  host.expect(["1,1.0"])
  host.setBoundsSize(host.frame.size)
  host.expect(["0,0.0"])
  precondition(host.scene.header.revision == 1)
}

@MainActor func exerciseCapturedResize() {
  let host = SessionView(frame: .zero)
  let scene = host.scene
  scene.worker = false
  scene.site.intersect = 0
  scene.extra = [ExactSceneSite(node: 3, intersect: 0)]
  scene.failing = 2
  host.apply(true)
  host.expect(["size"])
  precondition(host.takes == 1 && scene.attempts == [2, 3] && scene.reported == ["CommitRefused"])
  // Other native events still report admission when the run refuses.
  precondition(postAppNativeEvent(host.session!, scene.node(2)!, 8, "", scene))
  precondition(host.sessionError() == "CommitRefused")
}

@MainActor func exerciseRefusal() {
  let host = SessionView(frame: CGRect(x: 0, y: 0, width: 100, height: 150))
  let scene = host.scene
  scene.scroll = false
  scene.site.resize = 0
  scene.worker = false
  scene.failing = 2
  scene.extra = (3...19).map { ExactSceneSite(node: $0, resize: 0) }
  host.apply(true)
  host.expect(Array(repeating: "1,1.0", count: 17))
  precondition(scene.reported == ["CommitRefused"] && scene.attempts == Array(2...19))
  host.apply()
  host.expect([])
  precondition(scene.attempts.count == 18)
  precondition(host.takes == 2)
  scene.failing = nil
  host.setFrameSize(CGSize(width: 100, height: 70))
  host.expect(Array(repeating: "0,0.0", count: 18))
  scene.worker = true
  scene.failing = 2
  host.setFrameSize(CGSize(width: 100, height: 150))
  host.expect(Array(repeating: "1,1.0", count: 17))
  precondition(scene.reported == ["CommitRefused", "CommitRefused"])
  // A deferred crossing can disappear before the worker accepts another reading.
  scene.failing = nil
  scene.refusals = 1
  scene.afterDeferral = { host.setFrameSize(CGSize(width: 100, height: 150)) }
  let attempts = scene.attempts.count
  host.setFrameSize(CGSize(width: 100, height: 70))
  host.expect([])
  precondition(scene.attempts.count == attempts + 1)
}

@MainActor func exerciseBackpressure() {
  let host = SessionView(frame: CGRect(x: 0, y: 0, width: 100, height: 150))
  let scene = host.scene
  scene.scroll = false
  scene.site.resize = 0
  host.apply(true)
  host.expect(["1,1.0"])
  // A press fails between two refusals of the same crossing.
  scene.refusals = 2
  scene.afterDeferral = { scene.error = "worker input QueueFull" }
  let before = scene.attempts.count
  host.setFrameSize(CGSize(width: 100, height: 70))
  host.expect(["0,0.0"])
  precondition(scene.attempts.dropFirst(before).elementsEqual([2, 2, 2]))
  precondition(scene.reported == ["worker input QueueFull"])
  host.apply()
  host.expect([])
  precondition(scene.attempts.count == before + 3)
  scene.error = "Earlier failure"
  scene.failing = 2
  host.setFrameSize(CGSize(width: 100, height: 150))
  host.expect([])
  precondition(scene.reported == ["worker input QueueFull", "Earlier failure", "CommitRefused"])
  precondition(scene.attempts.count == before + 4)
}

@MainActor func afterMainHops(_ count: Int, _ action: @escaping @MainActor () -> Void) {
  guard count > 0 else {
    action()
    return
  }
  DispatchQueue.main.async { afterMainHops(count - 1, action) }
}

@MainActor func exerciseBurstAndDeduplication() {
  precondition(MacGeometryObservers.batchLimit == 16)
  precondition(MacGeometryObservers.backpressureDelay <= 0.008)
  let host = SessionView(frame: CGRect(x: 0, y: 0, width: 200, height: 200))
  let scene = host.scene
  scene.scroll = false
  scene.site = ExactSceneSite(
    node: 2, resize: 1, intersect: 0, content_width: 80, content_height: 40)
  scene.extra = (3...13).map {
    ExactSceneSite(node: $0, resize: 1, intersect: 0, content_width: 80, content_height: 40)
  }
  func setWidth(_ width: Float) {
    scene.site.content_width = width
    for index in scene.extra.indices { scene.extra[index].content_width = width }
  }
  // 12-observer initial mount drains in a single pass on the first main-queue turn.
  var firstTurnDone = false
  host.apply(true, extraSites: [scene.site])
  afterMainHops(1) {
    firstTurnDone = !host.observers.scheduled && host.takes == 1 && scene.events.count == 12
  }
  host.expect(Array(repeating: "size", count: 12))
  precondition(firstTurnDone, "12-observer burst did not drain in a single immediate pass")
  precondition(scene.attempts == Array(2...13) && scene.reported.isEmpty)

  // Multiple resize updates collapsing before drain() deliver once per target at the final revision.
  scene.attempts.removeAll()
  firstTurnDone = false
  let beforeCollapseTakes = host.takes
  setWidth(100)
  host.apply(true)
  setWidth(120)
  host.apply(true)
  setWidth(140)
  host.apply(true, extraSites: [scene.site])
  let finalRev = scene.header.revision
  afterMainHops(1) {
    firstTurnDone =
      !host.observers.scheduled && host.takes == beforeCollapseTakes + 1 && scene.events.count == 12
  }
  host.expect(Array(repeating: "size", count: 12))
  precondition(firstTurnDone, "collapsed 12-observer resize did not drain in one pass")
  precondition(scene.attempts == Array(2...13))
  for id: UInt32 in 2...13 {
    let delivered = scene.deliveredSizes[id]
    precondition(delivered?.0 == 140 && delivered?.1 == 40 && delivered?.2 == finalRev)
  }

  // Resizing away and back to the last delivered size before drain() suppresses redundant delivery.
  scene.attempts.removeAll()
  let takesBeforeBounce = host.takes
  setWidth(160)
  host.apply(true)
  setWidth(140)
  host.apply(true)
  host.expect([])
  precondition(scene.attempts.isEmpty && host.takes == takesBeforeBounce)

  // A new acknowledged revision preempts a pending backpressure timer without duplicate delivery.
  scene.attempts.removeAll()
  scene.refusals = 1
  setWidth(180)
  let preemptRev = scene.header.revision + 2
  var preemptedOnFirstTurn = false
  host.apply(true)
  afterMainHops(2) {
    precondition(host.observers.scheduled && scene.attempts == [2])
    setWidth(200)
    host.apply(true)
    afterMainHops(1) {
      preemptedOnFirstTurn = !host.observers.scheduled && scene.events.count == 12
    }
  }
  host.expect(Array(repeating: "size", count: 12))
  precondition(preemptedOnFirstTurn && scene.reported.isEmpty)
  for id: UInt32 in 2...13 {
    precondition(scene.deliveredSizes[id]?.0 == 200 && scene.deliveredSizes[id]?.2 == preemptRev)
  }

  // A second deferred delivery also outlives the canceled retry from the first revision.
  scene.refusals = 1
  host.scene.site.content_height = 50
  host.apply(true)
  host.expect(["size"])
  precondition(scene.attempts.count == 15 && scene.reported.isEmpty)
}

@MainActor func exerciseIntersectionBatches() {
  let host = SessionView(frame: CGRect(x: 0, y: 0, width: 100, height: 150))
  host.scene.scroll = false
  host.scene.site.resize = 0
  host.scene.extra = (3...211).map { ExactSceneSite(node: $0, resize: 0) }
  host.apply(true)
  host.expect(Array(repeating: "1,1.0", count: 210))
  precondition(host.samples == 210, "sampled \(host.samples) boxes for 210 listeners")

  // A crossing between batches must reach the listeners already visited.
  host.setFrameSize(CGSize(width: 100, height: 70))
  afterMainHops(1) { host.setFrameSize(CGSize(width: 100, height: 150)) }
  let batch = MacGeometryObservers.batchLimit
  host.expect(Array(repeating: "0,0.0", count: batch) + Array(repeating: "1,1.0", count: batch))
}

@MainActor func exerciseLargeBurstAndQueueFull() {
  let host = SessionView(frame: CGRect(x: 0, y: 0, width: 400, height: 400))
  let scene = host.scene
  scene.scroll = false
  let count: UInt32 = 210
  let lastId: UInt32 = 1 + count
  func setSizes(scale: Float, heightOffset: Float) {
    scene.site = ExactSceneSite(
      node: 2, resize: 1, intersect: 0, content_width: 2 * scale, content_height: 2 + heightOffset)
    scene.extra = (3...lastId).map { id in
      ExactSceneSite(
        node: id, resize: 1, intersect: 0,
        content_width: Float(id) * scale, content_height: Float(id) + heightOffset)
    }
  }

  // 210-observer burst drains cleanly across 14 immediate main-queue turns (zero timer deferral).
  setSizes(scale: 2, heightOffset: 0)
  var drainedAcrossImmediateTurns = false
  host.apply(true)
  afterMainHops(14) {
    drainedAcrossImmediateTurns =
      !host.observers.scheduled && host.takes == 14 && scene.events.count == Int(count)
  }
  host.expect(Array(repeating: "size", count: Int(count)))
  precondition(
    drainedAcrossImmediateTurns,
    "210-observer batch-cap continuation deferred onto a timer instead of immediate main turns")
  precondition(scene.attempts == Array(2...lastId) && scene.reported.isEmpty)
  for id in 2...lastId {
    let delivered = scene.deliveredSizes[id]
    precondition(delivered?.0 == Float(id) * 2 && delivered?.1 == Float(id))
  }

  // 210-observer burst under repeated worker QueueFull backpressure retries cleanly without drops.
  scene.attempts.removeAll()
  scene.backpressureHits = 0
  scene.queueLimit = 32
  scene.queuedInFlight = 0
  setSizes(scale: 3, heightOffset: 10)
  host.apply(true)
  host.expect(Array(repeating: "size", count: Int(count)))
  precondition(scene.backpressureHits >= 6, "expected repeated QueueFull backpressure")
  precondition(scene.reported.isEmpty, "QueueFull must not fail the session: \(scene.reported)")
  for id in 2...lastId {
    let delivered = scene.deliveredSizes[id]
    precondition(delivered?.0 == Float(id) * 3 && delivered?.1 == Float(id) + 10)
  }

  // A superseding resize during QueueFull backpressure settles every observer to final geometry.
  scene.queueLimit = 0
  scene.queuedInFlight = 0
  scene.refusals = 1
  setSizes(scale: 4, heightOffset: 20)
  scene.afterDeferral = {
    setSizes(scale: 5, heightOffset: 30)
    host.apply(true)
  }
  host.apply(true)
  host.expect(Array(repeating: "size", count: Int(count)))
  let finalRev = scene.header.revision
  precondition(scene.reported.isEmpty)
  for id in 2...lastId {
    let delivered = scene.deliveredSizes[id]
    precondition(
      delivered?.0 == Float(id) * 5 && delivered?.1 == Float(id) + 30 && delivered?.2 == finalRev)
  }
}

MainActor.assumeIsolated {
  exerciseBackpressure()
  exerciseBurstAndDeduplication()
  exerciseIntersectionBatches()
  exerciseLargeBurstAndQueueFull()
  exerciseCapturedResize()
  exerciseRefusal()
  exerciseViewport()
  exercise()
}
