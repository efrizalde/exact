func macSymbolWeight(_ snapshot: Snapshot, _ id: UInt32) -> NSFont.Weight {
  let text: ExactSceneTextStyle? = snapshot.row(id, .textstyle)
  let weight = text?.weight ?? 0
  return weight == 0 ? .regular : macTextWeight(weight)
}

func configureMacButtonSymbol(
  _ view: MacButtonFace, _ id: UInt32?, leading: Bool, _ snapshot: Snapshot, _ host: SessionView
) {
  let cell = view.cell
  // A symbol can change or disappear independently of the title and bezel.
  let hadImage = cell.image != nil
  if id != nil || hadImage { view.needsDisplay = true }
  guard let id, let node = snapshot.node(id) else {
    cell.image = nil
    cell.imagePosition = .noImage
    if hadImage { view.fitBezel() }
    view.reported = nil
    return
  }
  let row: ExactSceneImageSource? = snapshot.row(id, .imagesource)
  let source =
    row?.kind != 2
    ? ""
    : stringBytes {
      exact_snapshot_side_text(snapshot.raw, SceneTable.imagesource.rawValue, UInt64(id), $0)
    }
  var config = NSImage.SymbolConfiguration(
    pointSize: CGFloat(snapshot.font(id) ?? Float(NSFont.systemFontSize)),
    weight: macSymbolWeight(snapshot, id))
  let style: ExactSceneImageStyle? = snapshot.row(id, .imagestyle)
  let tint = style.flatMap { $0.tint == 1 ? macCaptionColor($0.light, $0.dark) : nil }
  if let paint = symbolPaint(style, tint) {
    config = config.applying(paint)
  } else if let tint {
    config = config.applying(.init(paletteColors: [tint]))
  }
  cell.image =
    source.isEmpty
    ? nil
    : NSImage(systemSymbolName: source, accessibilityDescription: nil)?
      .withSymbolConfiguration(config)
  if cell.image == nil {
    cell.imagePosition = .noImage
  } else {
    cell.imagePosition =
      cell.title.isEmpty ? .imageOnly : (leading ? .imageLeading : .imageTrailing)
  }

  view.fitBezel()
  // The symbol belongs to the cell. Its intrinsic box includes the title and
  // platform spacing, independent of the frame that Core eventually assigns.
  // Keep the requested name even if AppKit has no glyph. A late clear
  // must never erase a newer symbol's measurement.
  var size = cell.image == nil ? .zero : cell.cellSize
  if let image = cell.image, cell.bezelStyle == .flexiblePush {
    // AppKit sizes a symbol by its alignment rect. Keep the cell's padding
    // around the full image unless the title already reserves that height.
    let title = cell.titleRect(forBounds: NSRect(origin: .zero, size: size))
    size.height += max(0, image.size.height - max(title.height, image.alignmentRect.height))
  }
  let measured = (id, node.generation, source, size)
  if let previous = view.reported, previous == measured { return }
  guard cell.image == nil || (size.width > 0 && size.height > 0) else { return }
  view.reported = measured
  let record = ExactSceneNaturalImageSize(
    session: snapshot.header.session, revision: snapshot.header.revision, node: id,
    generation: node.generation, width: Float(size.width), height: Float(size.height),
    source_offset: 0, source_count: 0)
  macWindowImages(host).report(record, source: source, to: host, caption: true)
}

func flushMacButtonSizes(_ host: SessionView) {
  (host.imageLoaderStorage as? MacWindowImages)?.flushCaptions(host)
}

func macWindowImages(_ host: SessionView) -> MacWindowImages {
  if let existing = host.imageLoaderStorage as? MacWindowImages { return existing }
  let images = MacWindowImages()
  #if DEVELOPMENT
    let args = ProcessInfo.processInfo.arguments
    if let idx = args.firstIndex(of: "--transport-origin"), idx + 1 < args.count {
      images.loader.originOverride = args[idx + 1]
    }
  #endif
  host.imageLoaderStorage = images
  return images
}

final class MacWindowImages {
  let loader = MacImageLoader()
  private var pendingSizes: [UInt32: (ExactSceneNaturalImageSize, String)] = [:]

  var hasPendingLoads: Bool {
    loader.hasPendingLoads || !pendingSizes.isEmpty
  }

  private var captionPending = false
  private var flushingCaptions = false

  // A symbol is already measured during apply. Submit that batch immediately
  // after acknowledgement so the first display uses the native width.
  func flushCaptions(_ host: SessionView) {
    guard captionPending, !flushingCaptions else { return }
    captionPending = false
    flushingCaptions = true
    defer { flushingCaptions = false }
    flushSizes(host)
  }

  // Cached images can finish inside apply(). Wait until the scene is mounted
  // and send all the rows from that turn in one batch.
  func report(
    _ record: ExactSceneNaturalImageSize, source: String, to host: SessionView,
    caption: Bool = false
  ) {
    let schedule = pendingSizes.isEmpty
    pendingSizes[record.node] = (record, source)
    if caption && !flushingCaptions {
      captionPending = true
    } else if schedule {
      DispatchQueue.main.async { [weak self, weak host] in self?.flushSizes(host) }
    }
  }

  private func flushSizes(_ host: SessionView?) {
    guard let host, !host.retired, let session = host.session, let snapshot = host.snapshot else {
      pendingSizes.removeAll()
      return
    }
    var records: [ExactSceneNaturalImageSize] = []
    var arena: [UInt8] = []
    for (record, source) in pendingSizes.values {
      guard record.session == snapshot.header.session,
        snapshot.node(record.node)?.generation == record.generation
      else { continue }
      var row = record
      row.source_offset = UInt32(arena.count)
      row.source_count = UInt32(source.utf8.count)
      arena.append(contentsOf: source.utf8)
      records.append(row)
    }
    if records.isEmpty {
      pendingSizes.removeAll()
      return
    }
    let result = records.withUnsafeBufferPointer { rows in
      arena.withUnsafeBufferPointer { postMacImageSizes(session, rows, $0) }
    }
    if result < 0 {
      DispatchQueue.main.asyncAfter(deadline: .now() + .milliseconds(1)) { [weak self, weak host] in
        self?.flushSizes(host)
      }
      return
    }
    pendingSizes.removeAll(keepingCapacity: true)
    if result == 0 {
      host.presentRefusal(host.sessionError())
    } else if !macCoreOffMain {
      host.take()
    }
  }
}

@inline(__always) private func symbolPaint<T>(_ style: T?, _ tint: NSColor?) -> NSImage
  .SymbolConfiguration?
{ nil }
