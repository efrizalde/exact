import AppKit
import UniformTypeIdentifiers

@MainActor
func bindDragLink(_ view: SceneControlView, _ node: ExactSceneNode?, _ snapshot: Snapshot?) {
  let current = view.gestureRecognizers.first { $0 is LinkDrag } as? LinkDrag
  guard let node, let snapshot,
    snapshot.row(node.node, .dragoffer) as ExactSceneDragOffer? != nil
  else {
    if let current { view.removeGestureRecognizer(current) }
    return
  }
  if let current {
    if current.id == node.node && current.generation == node.generation { return }
    view.removeGestureRecognizer(current)
  }
  view.addGestureRecognizer(LinkDrag(node))
}

extension SessionView {
  func postLinkDrag(_ id: UInt32, _ generation: UInt32, _ kind: SceneNativeEvent, _ scene: Snapshot)
  {
    guard !retired, let session else { return }
    let target = ExactSceneTarget(revision: scene.header.revision, node: id, generation: generation)
    if postAppNativeEvent(session, target, kind.rawValue, "", scene) { take() }
  }
}

private final class LinkDocumentData: NSObject, NSPasteboardItemDataProvider {
  let document: LinkDocument

  init(_ document: LinkDocument) { self.document = document }

  func pasteboard(
    _ pasteboard: NSPasteboard?, item: NSPasteboardItem,
    provideDataForType type: NSPasteboard.PasteboardType
  ) {
    if let data = document.render(type == .html ? .html : .flatRTFD) {
      item.setData(data, forType: type)
    }
  }
}

private final class LinkFile: NSObject, NSFilePromiseProviderDelegate {
  let photo: LinkPhoto
  let queue: OperationQueue

  init(_ photo: LinkPhoto, queue: OperationQueue) {
    self.photo = photo
    self.queue = queue
  }

  func filePromiseProvider(_ provider: NSFilePromiseProvider, fileNameForType type: String)
    -> String
  {
    photo.name
  }

  func operationQueue(for provider: NSFilePromiseProvider) -> OperationQueue { queue }

  func filePromiseProvider(
    _ provider: NSFilePromiseProvider, writePromiseTo url: URL,
    completionHandler: @escaping (Error?) -> Void
  ) {
    do {
      try FileManager.default.copyItem(at: photo.url, to: url)
      completionHandler(nil)
    } catch {
      completionHandler(error)
    }
  }
}

@MainActor
final class LinkSource: NSObject, NSDraggingSource {
  let localTransfer: LocalLinkTransfer?
  let item = NSPasteboardItem()
  let writers: [NSPasteboardWriting]
  private let style: LinkLiftStyle

  let lift: LinkLift?

  init?(_ offer: LinkOffer, lift: LinkLift?) {
    self.lift = lift
    style = offer.style
    localTransfer = offer.localTransfer
    if offer.files {
      let queue = OperationQueue()
      writers = offer.photos.map { photo in
        let file = LinkFile(photo, queue: queue)
        let promise = NSFilePromiseProvider(fileType: photo.type.identifier, delegate: file)
        // AppKit holds its delegate weakly. Retain it for the life of the promise.
        promise.userInfo = file
        return promise
      }
    } else {
      writers = [item]
      if let document = offer.document {
        let types = document.types.map { NSPasteboard.PasteboardType($0.identifier) }
        if !types.isEmpty && !item.setDataProvider(LinkDocumentData(document), forTypes: types) {
          return nil
        }
      } else if !offer.html.isEmpty && !item.setData(offer.html, forType: .html) {
        return nil
      }
      guard offer.plain.isEmpty || item.setString(offer.plain, forType: .string) else { return nil }
    }
    super.init()
  }

  func preview(_ image: NSImage, in rect: NSRect, on control: NSView) -> (NSRect, NSImage) {
    guard let window = control.window else { return (rect, image) }
    let content = control.convert(window.contentLayoutRect, from: nil)
    let shape = style.outline(in: control.bounds, limit: content.size)
    let color: NSColor?
    switch style.ground {
    case .automatic, .transparent: color = nil
    case .background, .grouped: color = .windowBackgroundColor
    case .secondaryGrouped: color = .underPageBackgroundColor
    case .tertiaryGrouped: color = .controlBackgroundColor
    }
    guard shape != nil || color != nil else { return (rect, image) }
    let (outline, requested) = shape ?? (control.bounds, control.layer?.cornerRadius ?? 0)
    let radius = min(requested, min(outline.width, outline.height) / 2)
    // The plate may grow past a card edge. Only the original visible crop
    // supplies pixels, even if the card is partly hidden under a toolbar.
    let pad = min(0, outline.minX - control.bounds.minX)
    let frame = outline.intersection(rect.insetBy(dx: pad, dy: pad)).intersection(content)
    let visible = frame.intersection(rect)
    guard !visible.isEmpty else { return (rect, image) }
    if radius > 0 {
      // The rounded outline reaches one radius beyond its inner rectangle.
      // With a corner-only crop the two boxes can overlap and the mask miss.
      let dx = max(0, outline.minX + radius - visible.maxX, visible.minX - outline.maxX + radius)
      let dy = max(0, outline.minY + radius - visible.maxY, visible.minY - outline.maxY + radius)
      guard hypot(dx, dy) < radius else { return (rect, image) }
    }
    let box = outline.offsetBy(dx: -frame.minX, dy: -frame.minY)
    let source = rect.offsetBy(dx: -frame.minX, dy: -frame.minY)
    let appearance = control.effectiveAppearance
    let plate = NSImage(size: frame.size, flipped: control.isFlipped) { _ in
      let path = NSBezierPath(roundedRect: box, xRadius: radius, yRadius: radius)
      path.addClip()
      if let color {
        appearance.performAsCurrentDrawingAppearance {
          color.setFill()
          path.fill()
        }
      }
      image.draw(
        in: source, from: .zero, operation: .sourceOver, fraction: 1,
        respectFlipped: true, hints: nil)
      return true
    }
    return (frame, plate)
  }

  func draggingSession(_ session: NSDraggingSession, willBeginAt screenPoint: NSPoint) {
    lift?.begin()
  }

  func draggingSession(
    _ session: NSDraggingSession, endedAt screenPoint: NSPoint, operation: NSDragOperation
  ) {
    localTransfer?.end()?.finish()
    lift?.finish()
  }

  func draggingSession(
    _ session: NSDraggingSession, sourceOperationMaskFor context: NSDraggingContext
  ) -> NSDragOperation { .copy }
}

final class LinkDrag: NSPanGestureRecognizer {
  let id: UInt32
  let generation: UInt32
  private var origin: NSPoint?

  init(_ node: ExactSceneNode) {
    id = node.node
    generation = node.generation
    super.init(target: nil, action: nil)
    target = self
    action = #selector(lift)
  }

  required init?(coder: NSCoder) { nil }

  private func hit(_ point: NSPoint) -> (SessionView, Snapshot)? {
    guard let control = view as? SceneControlView, let host = control.enclosingSessionView(),
      !host.retired, host.views[id] === control, let scene = host.snapshot,
      scene.acceptsTarget(id, generation: generation), !scene.inert(id),
      let node = scene.node(id), node.flags & SceneFlag.disabled == 0,
      control.acceptsPointerPress(at: point)
    else { return nil }
    return (host, scene)
  }

  func source(at point: NSPoint) -> LinkSource? {
    guard let (host, scene) = hit(point), let offer = LinkOffer(scene, id) else { return nil }
    return LinkSource(offer, lift: LinkLift(offer, host, scene, id, generation))
  }

  override func mouseDown(with event: NSEvent) {
    let point = event.locationInWindow
    guard hit(point) != nil else {
      state = .failed
      return
    }
    origin = point
    super.mouseDown(with: event)
  }

  override func reset() {
    origin = nil
    super.reset()
  }

  @objc private func lift() {
    if state == .began { beginLift() }
  }

  func beginLift() {
    guard let origin, let control = view as? SceneControlView else { return }
    self.origin = nil
    control.setPressed(false)
    guard hit(origin) != nil else { return }
    func previewRect() -> NSRect {
      guard let window = control.window else { return .zero }
      // An unclipped view can see past its bounds, including behind a toolbar.
      let content = control.convert(window.contentLayoutRect, from: nil)
      return control.bounds.intersection(control.visibleRect).intersection(content)
    }
    let rect = previewRect()
    guard !rect.isEmpty, let rep = control.bitmapImageRepForCachingDisplay(in: rect) else { return }
    control.cacheDisplay(in: rect, to: rep)
    let image = NSImage(size: rect.size)
    image.addRepresentation(rep)
    // Drawing can run application code. Recheck the original window hit at handoff.
    guard previewRect() == rect, let source = source(at: origin) else { return }
    let (frame, preview) = source.preview(image, in: rect, on: control)
    let items = source.writers.enumerated().map { index, writer in
      let item = NSDraggingItem(pasteboardWriter: writer)
      item.setDraggingFrame(frame, contents: index == 0 ? preview : nil)
      return item
    }
    #if canImport(AppKit, _version: 2700)
      if #available(macOS 27, *) {
        _ = control.beginDraggingSession(items: items, gesture: self, source: source)
        return
      }
    #endif
    guard let event = NSApp.currentEvent, event.window === control.window,
      event.type == .leftMouseDragged
    else { return }
    control.beginDraggingSession(with: items, event: event, source: source)
  }
}
