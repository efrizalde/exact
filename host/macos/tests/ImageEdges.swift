extension MacImageLoader {
  static func checkCancelledStart() {
    let session = URLSession(configuration: .ephemeral)
    defer { session.invalidateAndCancel() }
    let flight = Flight()
    flight.cancelled = true
    let task = session.dataTask(with: URL(fileURLWithPath: "/dev/null"))
    flight.start(task)
    precondition(
      task.state == .canceling || task.state == .completed,
      "The last waiter left a suspended image task")
    precondition(flight.task == nil)
  }

  static func checkRasterFit() throws {
    let png = try Data(contentsOf: URL(fileURLWithPath: "tests/mail/assets/sender.png"))
    func check(_ fit: UInt32, _ w: Int, _ h: Int, _ expectedWidth: Int) throws {
      let image = try decodeCGImage(png, pixels: CGSize(width: w, height: h), fit: fit, scale: 2)
      precondition(image.natural == CGSize(width: 40, height: 20))
      precondition(
        image.cgImage.width == expectedWidth && image.cgImage.height == expectedWidth / 2,
        "Fit \(fit) in \(w) by \(h) decoded \(image.cgImage.width) by \(image.cgImage.height)")
    }
    try check(3, 10, 10, 20)
    try check(0, 10, 10, 20)
    try check(1, 10, 10, 20)
    try check(2, 40, 10, 20)
    try check(5, 40, 10, 20)
    try check(4, 10, 10, 40)
    try check(3, 80, 80, 40)
  }

  @MainActor static func checkSymbolFit() {
    let loader = MacImageLoader()
    let view = SceneImageView(nodeId: 3, frame: .zero)
    let intrinsic = NSImage(systemSymbolName: "paperclip", accessibilityDescription: nil)!
      .withSymbolConfiguration(.init(pointSize: 10.5, weight: .regular))!.size
    var reports: [CGSize] = []
    for scale: CGFloat in [1, 2] {
      func render(_ x: CGFloat, _ y: CGFloat, _ fit: UInt32) -> Data {
        view.setFrameSize(CGSize(width: intrinsic.width * x, height: intrinsic.height * y))
        view.configure(
          source: "sf/paperclip", kind: 2, fit: fit, tint: .red, label: "Attachment",
          symbolPointSize: 10.5, scale: scale, loader: loader,
          onNatural: { if let size = $0 { reports.append(size) } })
        view.layout()
        let image = view.currentImage!
        let data = image.dataProvider!.data! as Data
        var pixels = Data()
        for y in 0..<image.height {
          let start = y * image.bytesPerRow
          pixels.append(data[start..<(start + 4 * image.width)])
        }
        return pixels
      }
      let natural = render(1, 1, 1)
      let blank = Data(count: natural.count)
      precondition(natural != blank)
      let padded = blank + natural + blank
      precondition(render(1, 3, 2) == padded, "contain stretched the symbol vertically")
      let enlarged = render(3, 3, 1)
      let band = enlarged.count / 3
      let covered = render(3, 1, 3)
      precondition(covered == enlarged[band..<(2 * band)], "cover missed the middle third")
      precondition(render(3, 1, 1) != covered, "fill kept a cached crop")
      precondition(render(3, 1, 3) == covered, "cover reused stretched pixels")
      let unscaled = render(3, 3, 4)
      precondition(unscaled != enlarged && render(3, 3, 5) == unscaled, "scale-down grew a symbol")
      precondition(render(3, 3, 2) == enlarged, "contain kept a cached small image")
      let small = render(1, 0.5, 2)
      precondition(
        small == render(1, 0.5, 5) && small != render(1, 0.5, 4), "scale-down missed a shrink")
    }
    precondition(reports == [intrinsic], "fitting changed the paperclip's natural size")
  }

  @MainActor static func checkIntrinsicSymbol() {
    let loader = MacImageLoader()
    let view = SceneImageView(nodeId: 8, frame: NSMakeRect(0, 0, 48, 48))
    let parent = NSView(frame: view.frame)
    parent.addSubview(view)
    var reports: [CGSize] = []
    func render(_ points: CGFloat = 48, weight: NSFont.Weight = .regular) {
      view.configure(
        source: "sf/hexagon.fill", kind: 2, fit: 2, tint: .blue, label: "Badge",
        symbolPointSize: points, symbolWeight: weight,
        scale: 2, loader: loader, onNatural: { if let size = $0 { reports.append(size) } })
      view.layout()
    }
    render()
    let first = reports.first!
    view.setFrameSize(first)
    render()
    precondition(reports.count == 1, "placing the intrinsic hexagon changed its natural size")
    view.setFrameSize(NSSize(width: 80, height: 60))
    render()
    precondition(reports.count == 1, "resizing the drawing changed the intrinsic size")
    precondition(view.currentImage?.width == 160 && view.currentImage?.height == 120)
    func intrinsic(_ points: CGFloat) -> CGSize {
      NSImage(systemSymbolName: "hexagon.fill", accessibilityDescription: nil)!
        .withSymbolConfiguration(.init(pointSize: points, weight: .regular))!.size
    }
    precondition(first == intrinsic(48))
    render(24)
    precondition(reports == [first, intrinsic(24)], "a new point size needs a fresh measurement")
    view.setFrameSize(NSSize(width: 40, height: 40))
    view.layout()
    precondition(reports.count == 2 && view.currentImage?.width == 80)

    // A detached symbol can get an undrawable size hint before placement.
    // The bitmap guard rejects it without allocating a large buffer.
    view.removeFromSuperview()
    let prior = view.currentImage
    view.configure(
      source: "sf/hexagon.fill", kind: 2, fit: 2, tint: .blue, label: "Badge",
      symbolPointSize: 48, hintSize: CGSize(width: CGFloat.greatestFiniteMagnitude, height: 32),
      scale: 2, loader: loader, onNatural: { if let size = $0 { reports.append(size) } })
    precondition(view.currentImage === prior && reports.count == 2)
    view.setFrameSize(NSSize(width: 32, height: 32))
    view.layout()
    precondition(reports == [first, intrinsic(24), first], "retry lost the requested size")
    precondition(view.currentImage?.width == 64)

    let blue = view.currentImage
    view.configure(
      source: "sf/hexagon.fill", kind: 2, fit: 2, tint: .red, generation: 1, label: "Badge",
      symbolPointSize: 48, hintSize: CGSize(width: CGFloat.greatestFiniteMagnitude, height: 32),
      scale: 2, loader: loader, onNatural: { if let size = $0 { reports.append(size) } })
    precondition(view.currentImage === blue && reports.count == 3)
    view.layout()
    precondition(
      reports == [first, intrinsic(24), first, first], "retry skipped at the same bounds")
    let redPixels = view.currentImage!.dataProvider!.data! as Data
    precondition(redPixels != blue!.dataProvider!.data! as Data, "retry kept the old tint")

    parent.addSubview(view)
    render(24)
    let regular = view.currentImage!
    let heavy = NSImage(systemSymbolName: "hexagon.fill", accessibilityDescription: nil)!
      .withSymbolConfiguration(.init(pointSize: 24, weight: .black))!.size
    render(24, weight: .black)
    let bold = view.currentImage!
    precondition(
      !CFEqual(regular.dataProvider!.data!, bold.dataProvider!.data!),
      "a new symbol weight reused the previous glyph")
    precondition(reports.last == heavy, "natural size lost the symbol weight")
    let count = reports.count
    render(24, weight: .black)
    precondition(reports.count == count && view.currentImage === bold)
  }

  @MainActor static func checkSymbols() {
    let loader = MacImageLoader()
    let view = SceneImageView(nodeId: 7, frame: NSMakeRect(0, 0, 24, 20))
    let layer = view.layer!.sublayers!.first!
    let parent = NSView(frame: view.frame)
    parent.addSubview(view)
    var reports: [CGSize] = []
    var generation: UInt32 = 0
    func configure(_ scale: CGFloat, _ tint: NSColor = .red, label: String = "Star") {
      view.configure(
        source: "sf/star.fill", kind: 2, fit: 2, tint: tint, generation: generation, label: label,
        scale: scale, loader: loader, onNatural: { if let size = $0 { reports.append(size) } })
      view.layout()
    }
    for scale: CGFloat in [2, 1, 2] {
      configure(scale)
      let image = layer.contents as! CGImage
      configure(scale)
      precondition(image === view.currentImage, "unchanged symbol drew twice")
      guard image.width == Int(24 * scale), image.height == Int(20 * scale),
        layer.contentsScale == scale
      else {
        fatalError(
          "symbol drew \(image.width) by \(image.height) at \(layer.contentsScale)x for \(scale)x")
      }
    }
    func pixels() -> Data { view.currentImage!.dataProvider!.data! as Data }
    let red = pixels()
    let placed = view.currentImage
    view.configure(
      source: "sf/star.fill", kind: 2, fit: 2, tint: .red, label: "Star",
      hintSize: CGSize(width: 24.125, height: 20.125), scale: 2, loader: loader, onNatural: nil)
    precondition(view.currentImage === placed, "fractional hint replaced the placed symbol")
    configure(2, .blue)
    let blue = pixels()
    precondition(red != blue)
    configure(2, .red.withAlphaComponent(0.5))
    let half = pixels()
    precondition(half != red && half.max()! <= 128 && half.max()! > 0)
    configure(2, .blue)
    precondition(pixels() == blue, "translucent tint weakened the next color")
    configure(2, .clear)
    precondition(pixels().allSatisfy({ $0 == 0 }), "clear tint left symbol pixels")
    configure(2, .red)
    precondition(pixels() == red && reports.count == 1)
    view.symbolPaintConfiguration = .init(hierarchicalColor: .green)
    configure(2)
    precondition(pixels() != red)
    view.symbolPaintConfiguration = nil
    configure(2)
    precondition(pixels() == red, "symbol kept the old paint mode")
    let retained = view.currentImage
    generation += 1
    configure(2)
    configure(2)
    precondition(reports.count == 2 && reports[1] == reports[0])
    precondition(view.currentImage === retained, "A new generation redrew the same symbol")
    view.setAccessibilityIdentifier("star")
    for name in ["é", "e\u{301}"] {
      configure(2, label: name)
      guard view.accessibilityLabel()?.utf8.elementsEqual(name.utf8) == true else {
        fatalError("symbol retained the previous label spelling")
      }
    }
    view.resetForRecycle(newId: 8)
    precondition(view.accessibilityLabel() == nil && view.accessibilityIdentifier() == "")
    precondition(!view.isAccessibilityElement())
    configure(2, .blue)
    precondition(pixels() == blue && reports.count == 3, "recycled symbol kept its previous state")
  }

  @MainActor static func checkRasterChanges() {
    let loader = MacImageLoader()
    let source = "assets/photo.png"
    let url = URL(fileURLWithPath: "tests/mail/assets/sender.png").absoluteString
    let view = SceneImageView(nodeId: 2, frame: NSMakeRect(0, 0, 64, 64))
    let natural = CGSize(width: 512, height: 256)
    func stage(_ edge: Int, _ fit: UInt32, _ width: Int) {
      let pixels = CGSize(width: edge, height: edge)
      let context = CGContext(
        data: nil, width: width, height: width / 2, bitsPerComponent: 8, bytesPerRow: 0,
        space: CGColorSpaceCreateDeviceRGB(),
        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
      context.setFillColor(CGColor(gray: 1, alpha: 1))
      context.fill(CGRect(x: 0, y: 0, width: width, height: width / 2))
      let bitmap = MacLoadedImage(cgImage: context.makeImage()!, natural: natural)
      loader.remember(bitmap, CacheKey(source, pixels, fit, bundled: true))
      loader.remember(bitmap, CacheKey(url, pixels, fit))
    }
    stage(64, 2, 64)
    stage(64, 3, 128)
    stage(128, 3, 256)
    stage(192, 3, 384)
    stage(64, 4, 512)
    let size = CGSize(width: 64, height: 64)
    let first = loader.cachedImage(CacheKey(url, size, 2))!
    let second = loader.cachedImage(CacheKey(url, size, 3))!
    let missing = "assets/retry.png"
    let retry = CacheKey(missing, size, 2, bundled: true)
    loader.assetWaiters[retry] = [{ _ in }]
    var results: [CGSize?] = []
    func request(_ generation: UInt32) {
      view.configure(
        source: missing, kind: 1, fit: 2, tint: nil, generation: generation, label: "Retry",
        hintSize: size, scale: 1, loader: loader
      ) { results.append($0) }
    }
    request(1)
    for reply in loader.assetWaiters.removeValue(forKey: retry)! {
      reply(.failure(CocoaError(.fileReadUnknown)))
    }
    loader.remember(first, retry)
    request(1)
    precondition(results == [nil], "an unchanged image repeated a failed request")
    request(2)
    precondition(results == [nil, natural], "a replacement must retry the failed image")
    let a = "caf\u{e9}.png"
    let b = "cafe\u{301}.png"
    precondition(a == b && !a.utf8.elementsEqual(b.utf8))
    precondition(CacheKey(a, size, 2, bundled: true) != CacheKey(a, size, 2))
    precondition(CacheKey(a, size, 2) == CacheKey(a, CGSize(width: 63.5, height: 64), 2))
    for kind: UInt32 in [0, 1] {
      let bundled = kind == 1
      let prefix = bundled ? "assets/" : "file:///"
      for (path, image) in [(prefix + a, first), (prefix + b, second)] {
        let name = bundled ? path : URL(string: path)!.absoluteString
        loader.remember(image, CacheKey(name, size, 2, bundled: bundled))
      }
      for (path, image) in [(prefix + a, first), (prefix + b, second), (prefix + a, first)] {
        view.configure(
          source: path, kind: kind, fit: 2, tint: nil, label: "Photo", scale: 1,
          loader: loader, onNatural: nil)
        precondition(view.currentImage === image.cgImage, "A different path kept the old image")
        precondition(view.layer!.sublayers!.first!.contents as AnyObject? === image.cgImage)
      }
    }
    // Reusing the node number and generation cannot reuse the old size callback.
    let path = "assets/" + a
    let bitmap = view.layer!.sublayers!.first!
    let previous = view.incarnation
    view.resetForRecycle(newId: 12, bundledSource: path)
    precondition(view.incarnation != previous && view.accessibilityLabel() == nil)
    precondition(bitmap.contents as AnyObject? === first.cgImage)
    var nextSizes: [CGSize] = []
    for _ in 0..<2 {
      view.configure(
        source: path, kind: 1, fit: 2, tint: nil, label: "Next sender", hintSize: size, scale: 1,
        loader: loader
      ) { nextSizes.append($0!) }
    }
    precondition(nextSizes == [natural] && view.accessibilityLabel() == "Next sender")
    // Start a larger request while the small image is still on screen.
    let large = CGSize(width: 192, height: 192)
    let pending = CacheKey(path, large, 2, bundled: true)
    loader.assetWaiters[pending] = [{ _ in }]
    view.configure(
      source: path, kind: 1, fit: 2, tint: nil, label: "Loading", hintSize: large, scale: 1,
      loader: loader
    ) { _ in fatalError("retired image owner received the pending size") }
    let replies = loader.assetWaiters.removeValue(forKey: pending)!
    precondition(replies.count == 2 && view.currentImage === first.cgImage)
    view.resetForRecycle(newId: 13, bundledSource: path)
    precondition(view.currentImage == nil && bitmap.contents == nil)
    view.configure(
      source: path, kind: 1, fit: 2, tint: nil, label: "Next sender", hintSize: size, scale: 1,
      loader: loader, onNatural: nil)
    for reply in replies { reply(.success(second)) }
    precondition(view.currentImage === first.cgImage, "late reply replaced a recycled image")
    // The previous row could not upgrade its smaller bitmap. The new row must still try.
    loader.assetWaiters[pending] = [{ _ in }]
    view.configure(
      source: path, kind: 1, fit: 2, tint: nil, label: "Loading", hintSize: large, scale: 1,
      loader: loader, onNatural: nil)
    for reply in loader.assetWaiters.removeValue(forKey: pending)! {
      reply(.failure(CocoaError(.fileReadUnknown)))
    }
    precondition(view.currentImage === first.cgImage)
    view.resetForRecycle(newId: 13, bundledSource: path)
    loader.remember(second, pending)
    view.configure(
      source: path, kind: 1, fit: 2, tint: nil, label: "Retry", hintSize: large, scale: 1,
      loader: loader, onNatural: nil)
    precondition(view.currentImage === second.cgImage, "new row skipped a failed resize")
    view.configure(
      source: path, kind: 1, fit: 2, tint: .blue, label: "Tinted", hintSize: size, scale: 1,
      loader: loader, onNatural: nil)
    view.resetForRecycle(newId: 14, bundledSource: path)
    precondition(view.currentImage == nil && bitmap.contents == nil, "retained tinted layer")
    view.configure(
      source: path, kind: 1, fit: 2, tint: nil, label: "Untinted", hintSize: size, scale: 1,
      loader: loader, onNatural: nil)
    precondition(view.currentImage === first.cgImage)
    view.resetForRecycle(newId: 14, bundledSource: "assets/" + b)
    precondition(view.currentImage == nil && bitmap.contents == nil, "distinct UTF-8 paths")
    view.configure(
      source: url, kind: 0, fit: 2, tint: nil, label: "Remote", hintSize: size, scale: 1,
      loader: loader, onNatural: nil)
    precondition(view.currentImage != nil)
    view.resetForRecycle(newId: 15, bundledSource: url)
    precondition(view.currentImage == nil && bitmap.contents == nil, "a URL is not a bundle path")
    for kind: UInt32 in [1, 0] {
      view.resetForRecycle(newId: 3 + kind)
      view.frame.size = CGSize(width: 96, height: 96)
      var generation: UInt32 = 1
      var reports: [UInt32] = []
      func configure(_ fit: UInt32, _ scale: CGFloat = 1, tint: NSColor? = nil) {
        let owner = generation
        view.configure(
          source: kind == 1 ? source : url, kind: kind, fit: fit, tint: tint, generation: owner,
          label: "Photo", hintSize: size, scale: scale, loader: loader
        ) { measured in
          precondition(measured == natural)
          reports.append(owner)
        }
      }
      configure(2)
      precondition(view.currentImage?.width == 64, "Use the incoming size before placement")
      view.frame.size = CGSize(width: 64, height: 64)
      let layer = view.layer!.sublayers!.first!
      func rendered() -> CGImage { layer.contents as! CGImage }
      var paint = ExactScenePaint()
      paint.background_light = 0xffff_ffff
      func rounded(_ radius: Float) {
        paint.top_left_x = radius
        paint.top_left_y = radius
        paint.top_right_x = radius
        paint.top_right_y = radius
        paint.bottom_left_x = radius
        paint.bottom_left_y = radius
        paint.bottom_right_x = radius
        paint.bottom_right_y = radius
      }
      rounded(6)
      view.applyBoxChrome(paint, dark: false)
      view.layout()
      configure(2)
      precondition(rendered() === view.currentImage)
      precondition(view.layer!.backgroundColor == packedNSColor(0xffff_ffff).cgColor)
      configure(2, tint: .red)
      let red = rendered()
      precondition(red !== view.currentImage)
      rounded(8)
      paint.background_light = 0
      paint.top = 1
      paint.bottom = 1
      paint.left = 1
      paint.right = 1
      paint.top_light = 0xff00_00ff
      paint.bottom_light = paint.top_light
      paint.left_light = paint.top_light
      paint.right_light = paint.top_light
      view.applyBoxChrome(paint, dark: false)
      precondition(view.layer!.masksToBounds && view.layer!.borderWidth == 1)
      precondition(view.layer!.cornerCurve == .circular, "changed circular avatar corners")
      precondition(
        view.layer!.backgroundColor == nil
          && view.layer!.borderColor == packedNSColor(0xff00_00ff).cgColor)
      precondition(rendered() === red, "A border change redrew the tinted pixels")
      view.layout()
      configure(2, tint: .red)
      precondition(reports == [1])
      generation = 2
      configure(2, tint: .red)
      configure(2, tint: .red)
      precondition(reports == [1, 2], "The new image generation needs its own natural size")
      precondition(rendered() === red, "Layout, tint or generation redrew the same pixels")
      view.frame.size = CGSize(width: 52, height: 52)
      view.layout()
      precondition(rendered() === red && layer.frame == view.bounds)
      view.frame.size = CGSize(width: 64, height: 64)
      configure(2, tint: .blue)
      let blue = rendered()
      precondition(blue.dataProvider!.data! as Data != red.dataProvider!.data! as Data)
      paint.top = 0
      paint.left = 0
      paint.right = 0
      paint.bottom_dark = 0x00ff_00ff
      view.applyBoxChrome(paint, dark: true)
      let band = view.layer!.sublayers!.last as! CAShapeLayer
      precondition(band.fillColor == packedNSColor(paint.bottom_dark).cgColor)
      precondition(rendered() === blue && view.layer!.borderWidth == 0)
      view.frame.size.width = 58
      view.layout()
      precondition(view.layer!.sublayers!.last!.frame.width == 58)
      view.frame.size.width = 64
      view.applyBoxChrome(nil, dark: false)
      precondition(view.layer!.sublayers?.count == 1 && rendered() === blue)
      precondition(!view.layer!.masksToBounds && view.layer!.borderWidth == 0)
      configure(2, tint: .clear)
      guard (rendered().dataProvider!.data! as Data).allSatisfy({ $0 == 0 }) else {
        fatalError("clear tint left raster pixels")
      }
      configure(3, tint: .blue)
      precondition(rendered().width == 128 && rendered() !== view.currentImage)
      configure(3)
      precondition(rendered() === view.currentImage && view.layer!.masksToBounds)
      precondition(view.currentImage?.width == 128, "Cover needs more detail than contain")
      configure(3, 2)
      precondition(view.currentImage?.width == 256, "Decode for the new display scale")
      view.frame.size = CGSize(width: 96, height: 96)
      view.layout()
      precondition(view.currentImage?.width == 384, "Frame-only growth needs more pixels")
      view.frame.size = CGSize(width: 64, height: 64)
      view.layout()
      configure(2)
      precondition(view.currentImage?.width == 384, "Keep a sufficient bitmap on shrink")
      configure(4)
      precondition(view.currentImage?.width == 512, "Center the full original")
      precondition(reports == [1, 2], "A resolution change repeated the measurement")
      view.configure(
        source: "", kind: kind, fit: 2, tint: nil, label: "", scale: 1,
        loader: loader, onNatural: nil)
      precondition(
        layer.contents == nil && !view.layer!.masksToBounds,
        "Empty image retained the previous crop")
      precondition(!loader.hasPendingLoads)
    }
    loader.expectNoNetwork()
  }

  static func checkDecodedEviction() throws {
    let source = URL(fileURLWithPath: "tests/mail/assets/sender.png")
    let size = CGSize(width: 40, height: 20)
    let image = try decodeCGImage(Data(contentsOf: source), pixels: size, fit: 0, scale: 1)
    let loader = MacImageLoader(decodedLimit: 2 * image.bytes)
    let local = CacheKey("sender.png", size, 0, bundled: true)
    let remote = CacheKey(source.absoluteString, size, 0)
    let cropped = CacheKey(source.absoluteString, size, 3)
    loader.remember(image, local)
    loader.remember(image, remote)
    loader.loadBundledAsset("sender.png", pixels: size, scale: 1) { result in
      precondition(try! result.get() === image)
    }
    loader.remember(image, cropped)
    precondition(loader.decoded[local] != nil, "A bundled image hit must keep it in memory")
    precondition(loader.decoded[remote] == nil)
    loader.remember(image, remote)
    loader.loadRemote(source, pixels: size, fit: 3, scale: 1) { result in
      precondition(try! result.get() === image)
    }
    loader.remember(image, local)
    precondition(loader.decoded[cropped] != nil, "A remote image hit must keep it in memory")
    precondition(loader.decoded[remote] == nil && !loader.hasPendingLoads)
    loader.remember(image, local)
    precondition(loader.decoded.count == 2 && loader.decodedBytes == 2 * image.bytes)
    loader.expectNoNetwork()
  }

  @MainActor func checkFreshDiskHit() throws {
    let dir = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
    try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: dir) }
    let source = dir.appendingPathComponent("original.png")
    let png = try Data(contentsOf: URL(fileURLWithPath: "tests/mail/assets/sender.png"))
    try diskQueue.sync {
      cacheDir = dir
      let meta = DiskMeta(
        url: source.absoluteString, storedAtWallMs: 0, maxAgeMs: 0,
        noCache: false, mustRevalidate: false, immutable: true)
      try Self.encodeExic(meta: meta, body: png).write(to: diskFile(for: source))
    }
    var received = false
    let natural = CGSize(width: 40, height: 20)
    loadRemote(source, pixels: CGSize(width: 10, height: 10), fit: 2, scale: 1) { result in
      let image = try! result.get()
      precondition(!image.decodedOnMain && image.natural == natural && image.cgImage.width == 10)
      // A resize can request a second decode before the first callback returns.
      DispatchQueue.main.async {
        precondition(received || self.hasPendingLoads, "Lost the second image request")
      }
      self.loadRemote(source, pixels: natural, fit: 2, scale: 1) { next in
        let larger = try! next.get()
        precondition(!larger.decodedOnMain && larger.cgImage.width == 40)
        received = true
      }
    }
    let deadline = Date().addingTimeInterval(5)
    while !received && Date() < deadline {
      _ = RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.01))
    }
    precondition(received && !hasPendingLoads)

    let view = SceneImageView(nodeId: 2, frame: NSMakeRect(0, 0, 64, 64))
    var reports: [UInt32] = []
    for generation: UInt32 in [1, 2] {
      view.configure(
        source: source.absoluteString, kind: 0, fit: 2, tint: nil, generation: generation,
        label: "Photo", scale: 1, loader: self
      ) { measured in
        precondition(measured == natural)
        reports.append(generation)
      }
    }
    precondition(reports.isEmpty && hasPendingLoads)
    while hasPendingLoads && Date() < deadline {
      _ = RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.01))
    }
    precondition(reports == [2], "Only the current generation owns the pending result")
    expectNoNetwork()
  }

  func expectNoNetwork() {
    diskQueue.sync {
      precondition(session == nil, "Local images created a network session")
    }
  }
}

MainActor.assumeIsolated {
  let edge = CALayer()
  let shape = CAShapeLayer()
  let keys = [
    "position", "bounds", "frame", "backgroundColor", "borderColor", "borderWidth", "cornerRadius",
    "path", "fillColor", "strokeColor", "mask", "opacity", "zPosition",
  ]
  for layer in [edge, shape] {
    MacBoxBorder.suppress(layer)
    precondition(layer.actions?.count == keys.count)
    for key in keys {
      precondition(layer.actions?[key] is NSNull && layer.action(forKey: key) == nil, key)
    }
  }
  // Read the Objective-C objects before Swift bridges them back into dictionaries.
  let getter = #selector(getter: CALayer.actions)
  precondition(
    edge.perform(getter)!.takeUnretainedValue() === shape.perform(getter)!.takeUnretainedValue(),
    "Every layer should share one actions dictionary")
}

MainActor.assumeIsolated {
  try! MacImageLoader.checkRasterFit()
  try! MacImageLoader.checkDecodedEviction()
  MacImageLoader.checkCancelledStart()
  try! MacImageLoader().checkFreshDiskHit()
  try! MacImageLoader.checkAppFiles()
  MacImageLoader.checkRasterChanges()
  MacImageLoader.checkSymbols()
  MacImageLoader.checkIntrinsicSymbol()
  MacImageLoader.checkSymbolFit()
  guard #available(macOS 26, *) else { return }
  NSApplication.shared.setActivationPolicy(.accessory)
  let frame = NSMakeRect(100, 100, 600, 400)
  let window = NSWindow(
    contentRect: frame, styleMask: [.titled, .resizable, .fullSizeContentView],
    backing: .buffered, defer: false)
  let root = NSView(frame: frame)
  window.contentView = root
  let rect = NSMakeRect(20, 110, 310, 200)
  let view = SceneImageView(nodeId: 1, frame: rect)
  root.addSubview(view)
  let bitmap = view.layer!.sublayers!.first!
  view.imageEdges = 9
  let loader = MacImageLoader()
  view.configure(
    source: "star", kind: 2, fit: 3, tint: nil, label: "Star", scale: window.backingScaleFactor,
    loader: loader, onNatural: nil)
  loader.expectNoNetwork()
  let bg = view.subviews.compactMap { $0 as? NSBackgroundExtensionView }.first!
  let photo = bg.contentView!
  for height: CGFloat in [10, 20, 0] {
    root.additionalSafeAreaInsets = NSEdgeInsets(top: height, left: 20, bottom: 12, right: 17)
    root.layoutSubtreeIfNeeded()
    precondition(view.frame == rect && view.convert(photo.bounds, from: photo) == view.bounds)
    let top = root.safeAreaInsets.top
    precondition(top >= height && bg.frame == NSMakeRect(-20, -top, 330, 200 + top))
    precondition(bitmap.superlayer === photo.layer && bitmap.contents != nil)
    precondition(bitmap.contentsGravity == .resizeAspectFill && photo.layer!.masksToBounds)
    precondition(!view.layer!.masksToBounds && view.accessibilityLabel() == "Star")
    precondition(view.hitTest(.zero) == nil)
  }
  let wrapper = NSView(frame: root.bounds)
  let first = NSScrollView(frame: root.bounds)
  let second = NSScrollView(frame: root.bounds)
  root.addSubview(first)
  root.addSubview(second)
  first.additionalSafeAreaInsets = NSEdgeInsets(top: 10, left: 0, bottom: 0, right: 0)
  first.documentView = wrapper
  wrapper.addSubview(view)
  root.layoutSubtreeIfNeeded()
  second.documentView = wrapper
  for height: CGFloat in [30, 50] {
    second.additionalSafeAreaInsets = NSEdgeInsets(top: height, left: 0, bottom: 0, right: 0)
    root.layoutSubtreeIfNeeded()
    let edge = view.subviews.compactMap { $0 as? NSBackgroundExtensionView }.first!
    precondition(
      edge.frame.minY == -second.safeAreaInsets.top && second.safeAreaInsets.top >= height)
    precondition(bitmap.superlayer === edge.contentView?.layer && view.frame == rect)
  }
  view.imageEdges = 0
  precondition(bg.superview == nil && bitmap.superlayer === view.layer && bitmap.contents != nil)
  precondition(view.layer!.masksToBounds)
  view.configure(
    source: "assets/next.png", kind: 1, fit: 3, tint: nil, label: "Next",
    scale: window.backingScaleFactor, loader: loader,
    onNatural: nil)
  loader.expectNoNetwork()
  precondition(bitmap.contents == nil, "previous image survived a source change")
  view.imageEdges = 2
  view.resetForRecycle(newId: 2)
  precondition(view.subviews.isEmpty && bitmap.contents == nil && view.imageEdges == 0)
}
