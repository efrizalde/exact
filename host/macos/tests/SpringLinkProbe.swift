struct ExactSceneDragOffer {
  var drag_start: UInt32 = 0
  var drag_end: UInt32 = 0
  var plain_end: UInt32 = 3
  var html_end: UInt32 = 11
  var type_end: UInt32 = 15
  var data_end: UInt32 = 17
  var assets_end: UInt32 = 17
  var has_pictures: UInt32 = 0
  var lift_shape: UInt32 = 0
  var lift_inset: Float = 0
  var lift_radius: Float = 0
  var lift_ground: UInt32 = 0
}
enum SceneTable: UInt32 { case dragoffer }
func exact_snapshot_side_text(_ scene: Snapshot, _ table: UInt32, _ id: UInt64, _ count: inout Int)
  -> UnsafePointer<UInt8>?
{
  precondition(table == SceneTable.dragoffer.rawValue && id == 9)
  count = scene.bytes.length
  return scene.bytes.bytes.assumingMemoryBound(to: UInt8.self)
}

enum SceneFlag { static let disabled: UInt32 = 2 }
enum Table { case href }
struct ExactSceneNode {
  let node: UInt32 = 9
  var generation: UInt32 = 1
  var flags: UInt32 = 0
}
struct ExactSceneHref {
  var springload: UInt32 = 1
  var external: UInt32 = 0
}
enum SceneNativeEvent: UInt32 { case dragstart, dragend }
struct ExactSceneTarget {
  let revision: UInt64
  let node: UInt32
  let generation: UInt32
}
final class Snapshot {
  var header = (session: UInt64(2), generation: UInt32(3), revision: UInt64(4))
  func nativeTarget(_ id: UInt32) -> UInt32? { id }
  var raw: Snapshot { self }
  var bytes = Data("山<b>A</b>type42".utf8) as NSData
  var offer: ExactSceneDragOffer? = ExactSceneDragOffer()
  func row(_ id: UInt32, _ table: SceneTable) -> ExactSceneDragOffer? { offer }
  var link = ExactSceneHref()
  var published = ExactSceneNode()
  var path = "/first"
  var covered = false
  func row(_ id: UInt32, _ table: Table) -> ExactSceneHref? { link }
  func node(_ id: UInt32) -> ExactSceneNode? { published }
  func acceptsTarget(_ id: UInt32, generation: UInt32) -> Bool {
    id == 9 && generation == published.generation
  }
  func inert(_ id: UInt32) -> Bool { covered }
}
func appHrefValue(_ scene: Snapshot, _ id: UInt32) -> String { scene.path }
@MainActor
func postAppNativeEvent(
  _ host: SessionView, _ target: ExactSceneTarget, _ kind: UInt32, _ value: String,
  _ snapshot: Snapshot
) -> Bool {
  precondition(target.node == 9 && value.isEmpty)
  if host.refuseStart && kind == SceneNativeEvent.dragstart.rawValue { return false }
  host.actions.append(SceneNativeEvent(rawValue: kind)!)
  return true
}
final class SessionView: NSView {
  var pointerRoot: NSView { self }
  var session: SessionView? { self }
  var refuseStart = false
  var actions: [SceneNativeEvent] = []
  func take() {}
  var retired = false
  var views: [UInt32: NSView] = [:]
  var snapshot: Snapshot?
  var finishEditing: (() -> Void)?
  func performAccessiblePress(_ id: UInt32, stillEligible: () -> Bool) -> Bool {
    finishEditing?()
    guard stillEligible(), let snapshot else { return false }
    return followAppHref(self, id, snapshot)
  }
}
class SceneBoxView: NSView {
  var pointerEventsNone = false
  var isDisabled = false
  var expandedHitBounds: NSRect { bounds }
}
class SceneControlView: SceneBoxView {
  let nodeId: UInt32 = 9
  var presses = 0
  func enclosingSessionView() -> SessionView? { superview as? SessionView }
  var pressed = false
  var lifts: [NSRect] = []
  func setPressed(_ value: Bool) { pressed = value }

  private func recordLift(_ items: [NSDraggingItem], _ source: NSDraggingSource) {
    precondition(!pressed && items.count == 1 && !items[0].draggingFrame.isEmpty)
    precondition(source is LinkSource)
    lifts.append(convert(items[0].draggingFrame, to: nil))
  }

  // The event API requires a live session as its return value. Intercept
  // the concrete link source before AppKit starts tracking the mouse.
  func beginDraggingSession(with items: [NSDraggingItem], event: NSEvent, source: LinkSource) {
    precondition(event.type == .leftMouseDragged && event.window === window)
    recordLift(items, source)
  }

  // Swift 6.4 can target either AppKit 2685 (macOS 26) or 2775 (macOS 27).
  #if canImport(AppKit, _version: 2700)
    @available(macOS 27, *)
    override func beginDraggingSession(
      items: [NSDraggingItem], gesture: NSGestureRecognizer, source: NSDraggingSource
    ) -> NSDraggingSession? {
      recordLift(items, source)
      return nil
    }
  #endif
  func resetForRecycle(newId: UInt32) { bindDragLink(self, nil, nil) }
}

@MainActor
func followAppHref(_ host: SessionView, _ id: UInt32, _ scene: Snapshot) -> Bool {
  (host.views[id] as! SceneControlView).presses += 1
  return true
}

MainActor.assumeIsolated {
  _ = NSApplication.shared
  let folder = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
  let assets = folder.appendingPathComponent("assets")
  try! FileManager.default.createDirectory(at: assets, withIntermediateDirectories: true)
  defer { try? FileManager.default.removeItem(at: folder) }
  let firstBytes = Data("original jpeg".utf8)
  let secondBytes = Data("second png".utf8)
  try! firstBytes.write(to: assets.appendingPathComponent("z.jpg"))
  try! secondBytes.write(to: assets.appendingPathComponent("a b.png"))
  try! FileManager.default.createSymbolicLink(
    at: assets.appendingPathComponent("escape.jpg"),
    withDestinationURL: folder.appendingPathComponent("other.jpg"))
  try! firstBytes.write(to: folder.appendingPathComponent("other.jpg"))
  let sourceScene = Snapshot()
  let picture = "assets%2Fz.jpg\n"
  let markup = "<p>山</p><p><img alt=\"山 src='assets/a b.png'\" src=\"assets/z.jpg\"></p>"
  let textSize = UInt32("山".utf8.count + markup.utf8.count)
  sourceScene.bytes =
    Data(("山" + markup + "type42" + picture + "assets%2Fa%20b.png\n").utf8) as NSData
  sourceScene.offer?.html_end = textSize
  sourceScene.offer?.type_end = textSize + 4
  sourceScene.offer?.data_end = textSize + 6
  sourceScene.offer?.assets_end = UInt32(sourceScene.bytes.length)
  sourceScene.offer?.has_pictures = 1
  let cardOffer = LinkOffer(sourceScene, 9, resources: folder)!
  precondition(cardOffer.localTransfer?.data == "42" && !cardOffer.files)
  @MainActor func album(_ paths: String, _ names: String) -> LinkOffer? {
    sourceScene.bytes = Data((paths + names).utf8) as NSData
    sourceScene.offer = ExactSceneDragOffer(
      plain_end: 0, html_end: 0, type_end: 0, data_end: 0, assets_end: UInt32(paths.utf8.count))
    return LinkOffer(sourceScene, 9, resources: folder)
  }
  let pair = picture + "assets%2Fa%20b.png\n"
  let titles = "%E5%B1%B1\nA%25\n"
  precondition(album(picture, "Peak.jpeg\n")?.photos.first?.name == "Peak.jpeg")
  precondition(album(pair, "one\n") == nil)
  precondition(album(picture, "%2Fbad\n") == nil)
  precondition(album(picture + "assets%2Fmissing.jpg\n", titles) == nil)
  precondition(album("assets%2F..%2Fother.jpg\n", "X\n") == nil)
  precondition(album("assets%2Fescape.jpg\n", "X\n") == nil)
  precondition(album("", "") == nil)
  let fileOffer = album(pair, titles)!
  precondition(fileOffer.files && fileOffer.photos.map(\.name) == ["山.jpg", "A%.png"])
  @MainActor func missing(_ title: String, _ body: String) -> LinkOffer? {
    let markup = body + "<p><img src='assets/missing.jpg'></p>"
    let count = UInt32((title + markup).utf8.count)
    sourceScene.bytes = Data((title + markup + "assets%2Fmissing.jpg\n").utf8) as NSData
    sourceScene.offer = ExactSceneDragOffer(
      plain_end: UInt32(title.utf8.count), html_end: count,
      type_end: count, data_end: count, assets_end: UInt32(sourceScene.bytes.length),
      has_pictures: 1)
    return LinkOffer(sourceScene, 9, resources: folder)
  }
  precondition(missing("", "") == nil)
  precondition(missing("Peak", "")?.plain == "Peak")
  precondition(missing("", "<p>Peak</p>") != nil)
  for title in ["", "Peak"] {
    let html = "<img src='assets/z.jpg'>"
    let size = UInt32((title + html).utf8.count)
    sourceScene.offer = ExactSceneDragOffer(
      plain_end: UInt32(title.utf8.count), html_end: size,
      type_end: size, data_end: size, assets_end: size + UInt32(picture.utf8.count), has_pictures: 1
    )
    sourceScene.bytes = Data((title + html + picture).utf8) as NSData
    precondition(LinkOffer(sourceScene, 9, resources: folder)?.document?.types.first == .flatRTFD)
    sourceScene.bytes = Data((title + html).utf8) as NSData
    sourceScene.offer?.assets_end = size
    let empty = LinkOffer(sourceScene, 9, resources: folder)
    if title.isEmpty {
      precondition(empty == nil)
    } else {
      precondition(empty?.plain == title && empty?.document?.types.isEmpty == true)
    }
    sourceScene.offer?.has_pictures = 0
    precondition(LinkOffer(sourceScene, 9, resources: folder)?.html == Data(html.utf8))
  }
  sourceScene.bytes = NSData()
  sourceScene.offer = nil
  func checkDocument(_ rich: Data?, _ html: Data?) {
    let readable = String(decoding: html!, as: UTF8.self)
    precondition(
      readable
        == markup.replacingOccurrences(
          of: "assets/z.jpg",
          with: "data:image/jpeg;base64," + firstBytes.base64EncodedString()))
    let text = try! NSAttributedString(
      data: rich!,
      options: [.documentType: NSAttributedString.DocumentType.rtfd], documentAttributes: nil)
    precondition(text.string.hasPrefix("山\n"))
    let attachment = text.attribute(.attachment, at: 2, effectiveRange: nil) as? NSTextAttachment
    precondition(attachment?.fileWrapper?.regularFileContents == firstBytes)
  }
  let mixed = LinkSource(cardOffer, lift: nil)!
  let rich = NSPasteboard.PasteboardType(UTType.flatRTFD.identifier)
  precondition(mixed.writers.count == 1 && Set(mixed.item.types) == [rich, .string, .html])
  precondition(mixed.localTransfer?.data == "42")
  checkDocument(mixed.item.data(forType: rich), mixed.item.data(forType: .html))
  let promises = autoreleasepool {
    LinkSource(fileOffer, lift: nil)!.writers as! [NSFilePromiseProvider]
  }
  precondition(promises.map(\.fileType) == [UTType.jpeg.identifier, UTType.png.identifier])
  for (index, promise) in promises.enumerated() {
    let delegate = promise.delegate!
    let name = delegate.filePromiseProvider(promise, fileNameForType: promise.fileType)
    precondition(name == ["山.jpg", "A%.png"][index])
    let queue = delegate.operationQueue!(for: promise)
    precondition(queue !== OperationQueue.main)
    let target = folder.appendingPathComponent(name)
    precondition(!FileManager.default.fileExists(atPath: target.path))
    let written = DispatchSemaphore(value: 0)
    queue.addOperation {
      delegate.filePromiseProvider(promise, writePromiseTo: target) { error in
        precondition(error == nil)
        written.signal()
      }
    }
    precondition(written.wait(timeout: .now() + 3) == .success)
    let data = try! Data(contentsOf: target)
    precondition(data == [firstBytes, secondBytes][index])
  }
  let frame = NSRect(x: 0, y: 0, width: 400, height: 520)
  let window = NSWindow(
    contentRect: frame, styleMask: .borderless, backing: .buffered, defer: false)
  let host = SessionView(frame: frame)
  window.contentView = host
  let scene = Snapshot()
  host.snapshot = scene
  let link = AppSceneControl(frame: NSRect(x: 20, y: 80, width: 210, height: 110))
  host.addSubview(link)
  host.views[9] = link

  let point = NSPoint(x: 40, y: 90)
  @MainActor func bind() {
    bindSpringLink(link, scene.published, scene)
    bindDragLink(link, scene.published, scene)
  }
  @MainActor func drag() -> LinkDrag {
    let drags = link.gestureRecognizers.compactMap { $0 as? LinkDrag }
    precondition(drags.count == 1)
    return drags[0]
  }
  @MainActor func start() { precondition(link.updateSpring(1, at: point) == .enabled) }
  @MainActor func activate() { link.activateSpring(1, at: point) }
  bind()
  precondition(link.registeredDraggedTypes.contains(.fileURL))
  let child = NSView(frame: link.bounds)
  link.addSubview(child)
  let initial = drag()
  bind()
  precondition(drag() === initial)
  let id = scene.published.node
  @MainActor func actionPair() -> LinkLift? {
    LinkLift(LinkOffer(scene, id)!, host, scene, id, scene.published.generation)
  }
  precondition(actionPair() == nil)
  scene.offer?.drag_start = 1
  scene.offer?.drag_end = 1
  host.refuseStart = true
  let refused = actionPair()!
  refused.begin()
  refused.finish()
  refused.finish()
  precondition(host.actions == [.dragend])
  host.refuseStart = false
  scene.offer?.drag_start = 0
  let endOnly = actionPair()!
  endOnly.begin()
  endOnly.finish()
  precondition(host.actions == [.dragend, .dragend])
  scene.offer?.drag_start = 1
  scene.offer?.drag_end = 0
  let startOnly = actionPair()!
  startOnly.begin()
  startOnly.finish()
  precondition(host.actions == [.dragend, .dragend, .dragstart])
  scene.offer?.drag_end = 1
  host.actions.removeAll()
  let oldSession = actionPair()!
  oldSession.begin()
  scene.header.generation += 1
  oldSession.finish()
  precondition(host.actions == [.dragstart])
  host.actions.removeAll()
  let cancelled = actionPair()!
  cancelled.finish()
  precondition(host.actions.isEmpty)
  let actions = actionPair()!
  actions.begin()
  actions.begin()
  scene.header.revision += 1
  actions.finish()
  actions.finish()
  precondition(host.actions == [.dragstart, .dragend])
  let stale = actionPair()!
  stale.begin()
  scene.published.generation += 1
  stale.finish()
  scene.published.generation -= 1
  let replaced = actionPair()!
  scene.header.session += 1
  replaced.begin()
  replaced.finish()
  precondition(host.actions == [.dragstart, .dragend, .dragstart])
  scene.offer = ExactSceneDragOffer()
  @MainActor func press(_ recognizer: LinkDrag, at point: NSPoint) {
    // A background window can have no event server. Supply the recognition
    // callback and intercept AppKit at the start of its tracking session.
    func mouse(_ type: NSEvent.EventType) -> NSEvent {
      NSEvent.mouseEvent(
        with: type, location: point, modifierFlags: [], timestamp: 0,
        windowNumber: window.windowNumber, context: nil, eventNumber: 1, clickCount: 1,
        pressure: 1)!
    }
    link.setPressed(true)
    recognizer.mouseDown(with: mouse(.leftMouseDown))
    #if canImport(AppKit, _version: 2700)
      if #available(macOS 27, *) { return }
    #endif
    NSApp.postEvent(mouse(.leftMouseDragged), atStart: true)
    _ = NSApp.nextEvent(
      matching: .leftMouseDragged, until: .distantPast, inMode: .default, dequeue: true)
  }
  press(initial, at: point)
  initial.beginLift()
  initial.beginLift()
  precondition(link.lifts.count == 1, "expected one AppKit drag")
  precondition(link.lifts[0] == link.convert(link.bounds, to: nil))
  let retained = initial.source(at: point)!
  precondition(retained.responds(to: #selector(NSDraggingSource.draggingSession(_:willBeginAt:))))
  precondition(
    retained.responds(to: #selector(NSDraggingSource.draggingSession(_:endedAt:operation:))))
  precondition(Set(retained.item.types) == [.string, .html])
  precondition(retained.localTransfer?.type == "type" && retained.localTransfer?.data == "42")
  scene.offer = nil
  precondition(initial.source(at: point) == nil)
  bind()
  precondition(link.gestureRecognizers.isEmpty)
  scene.bytes = Data("<b>A</b>".utf8) as NSData
  scene.offer = ExactSceneDragOffer(
    plain_end: 0, html_end: 8, type_end: 8, data_end: 8, assets_end: 8)
  bind()
  precondition(drag().source(at: point)?.item.types == [.html])
  scene.bytes = Data("new".utf8) as NSData
  scene.offer = ExactSceneDragOffer(
    plain_end: 3, html_end: 3, type_end: 3, data_end: 3, assets_end: 3)
  bind()
  precondition(initial.source(at: point) == nil)
  let updated = drag().source(at: point)!
  precondition(updated.item.types == [.string] && updated.localTransfer == nil)
  precondition(updated.item.string(forType: .string) == "new")
  scene.published.flags = SceneFlag.disabled
  precondition(drag().source(at: point) == nil)
  scene.published.flags = 0
  let inner = NSButton(frame: link.bounds)
  link.addSubview(inner)
  precondition(drag().source(at: point) == nil)
  inner.removeFromSuperview()
  start()
  link.pointerEventsNone = true
  precondition(drag().source(at: point) == nil)
  precondition(host.hitTest(point) === child)
  activate()
  precondition(link.presses == 0, "a hittable child bypassed the link pointer policy")
  precondition(link.updateSpring(1, at: point).isEmpty)
  link.pointerEventsNone = false
  start()
  bind()
  link.activateSpring(2, at: point)
  precondition(link.presses == 0)
  activate()
  activate()
  let continued = link.updateSpring(1, at: point)
  activate()
  precondition(link.presses == 1, "a stationary hover opened the same link twice")
  precondition(continued.isEmpty)
  precondition(link.updateSpring(1, at: .zero).isEmpty)
  start()
  link.frame.origin.y += 200
  precondition(drag().source(at: point) == nil)
  activate()
  link.frame.origin.y -= 200
  start()
  scene.covered = true
  precondition(drag().source(at: point) == nil)
  activate()
  scene.covered = false
  start()
  scene.published.generation += 1
  precondition(drag().source(at: point) == nil)
  activate()
  bind()
  start()
  scene.path = "/second"
  bind()
  activate()
  start()
  let recycled = drag()
  link.resetForRecycle(newId: 9)
  bind()
  precondition(recycled.source(at: point) == nil)
  precondition(retained.item.string(forType: .string) == "山")
  precondition(retained.item.data(forType: .html) == Data("<b>A</b>".utf8))
  activate()
  precondition(link.presses == 1)
  start()
  host.finishEditing = { scene.path = "/changed-by-edit" }
  activate()
  precondition(link.presses == 1, "composition changed the destination")
  host.finishEditing = nil
  scene.path = "/caf\u{e9}"
  bind()
  start()
  scene.path = "/cafe\u{301}"
  activate()
  precondition(link.presses == 1, "a different UTF-8 path inherited activation")
  scene.path = "/caf\u{e9}"
  bind()
  start()
  scene.path = "/cafe\u{301}"
  bind()
  activate()
  precondition(link.presses == 1, "changing a path must cancel the dwell")
  start()
  scene.link.springload = 0
  bind()
  activate()
  precondition(link.presses == 1 && link.registeredDraggedTypes.isEmpty)
  precondition(link.updateSpring(1, at: point).isEmpty)
  scene.link.springload = 1
  bind()
  start()
  activate()
  precondition(link.updateSpring(1, at: .zero).isEmpty)
  start()
  activate()
  precondition(link.presses == 3, "leaving and returning should permit another activation")
  precondition(link.updateSpring(2, at: point) == .enabled)

  // AppKit can attach a toolbar during the final focus callback, before the
  // scene has moved the link to the new safe edge.
  window.styleMask = [.titled, .fullSizeContentView]
  window.layoutIfNeeded()
  let top = host.bounds.maxY - host.safeAreaInsets.top
  link.frame.origin.y = top - link.bounds.height
  let held = host.convert(NSPoint(x: link.frame.midX, y: top - 4), to: nil)
  precondition(link.updateSpring(3, at: held) == .enabled)
  precondition(drag().source(at: held) != nil)
  let exposed = link.convert(NSPoint(x: link.bounds.midX, y: link.bounds.midY), to: nil)
  press(drag(), at: exposed)
  host.finishEditing = { window.toolbar = NSToolbar(identifier: "navigation") }
  link.activateSpring(3, at: held)
  precondition(host.hitTest(host.superview!.convert(held, from: nil)) === child)
  precondition(!window.contentLayoutRect.contains(held))
  precondition(link.presses == 3, "link opened through the toolbar")
  precondition(link.updateSpring(4, at: held).isEmpty)
  precondition(drag().source(at: held) == nil, "drag lifted through the toolbar")
  // Extra safe padding can still contain interactive content.
  host.additionalSafeAreaInsets = NSEdgeInsets(
    top: link.bounds.height, left: 0, bottom: 0, right: 0)
  precondition(window.contentLayoutRect.contains(exposed))
  precondition(!host.safeAreaRect.contains(host.convert(exposed, from: nil)))
  precondition(link.updateSpring(4, at: exposed) == .enabled)
  precondition(drag().source(at: exposed) != nil)
  do {
    drag().beginLift()
    precondition(link.lifts.count == 2)
    let frame = link.convert(link.bounds, to: nil)
    let crop = frame.intersection(window.contentLayoutRect)
    precondition(crop.height < frame.height && crop.contains(exposed))
    precondition(link.lifts.last == crop, "preview included the part behind the toolbar")
    press(drag(), at: exposed)
    scene.offer?.lift_shape = 1
    scene.offer?.lift_inset = -12
    scene.offer?.lift_radius = 27
    scene.offer?.lift_ground = 4
    drag().beginLift()
    let plate = frame.insetBy(dx: -12, dy: -12).intersection(window.contentLayoutRect)
    precondition(link.lifts.count == 3 && link.lifts.last == plate)
    let visible = link.convert(crop, from: nil)
    let image = NSImage(size: visible.size, flipped: false) { r in
      NSColor.red.setFill()
      r.fill()
      return true
    }
    let (_, padded) = drag().source(at: exposed)!.preview(image, in: visible, on: link)
    let bitmap = NSBitmapImageRep(data: padded.tiffRepresentation!)!
    func alpha(_ x: Int, _ y: Int) -> CGFloat { bitmap.colorAt(x: x, y: y)!.alphaComponent }
    let center = bitmap.pixelsHigh / 2
    precondition(alpha(3, center) > 0.95, "missing background in the margin")
    precondition(min(alpha(1, 1), alpha(1, bitmap.pixelsHigh - 2)) < 0.05, "square corners")
    scene.offer?.lift_ground = 1
    let (_, clear) = drag().source(at: exposed)!.preview(image, in: visible, on: link)
    let clearRep = NSBitmapImageRep(data: clear.tiffRepresentation!)!
    precondition(clearRep.colorAt(x: 3, y: center)!.alphaComponent == 0)
    precondition(clearRep.colorAt(x: clearRep.pixelsWide / 2, y: center)!.alphaComponent == 1)

    // Nested scrollers may expose only the corner outside a rounded mask.
    scene.offer?.lift_radius = 50
    scene.offer?.lift_inset = 0
    let card = NSView(frame: NSRect(x: 50, y: 50, width: 100, height: 100))
    host.addSubview(card)
    let corner = NSRect(x: 0, y: 0, width: 8, height: 8)
    let rounded = drag().source(at: exposed)!
    let swatch = NSImage(size: corner.size, flipped: false) { r in
      NSColor.red.setFill()
      r.fill()
      return true
    }
    let (sliver, sample) = rounded.preview(swatch, in: corner, on: card)
    precondition(
      sliver == corner && window.contentLayoutRect.contains(card.convert(sliver, to: nil)))
    let cropRep = NSBitmapImageRep(data: sample.tiffRepresentation!)!
    precondition(cropRep.colorAt(x: 3, y: 3)!.alphaComponent == 1, "invisible corner lift")
    precondition(link.convert(link.bounds, to: nil) == frame)
    precondition(drag().source(at: held) == nil)
  }
}
