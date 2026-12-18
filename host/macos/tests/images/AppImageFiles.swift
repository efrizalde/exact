extension MacImageLoader {
  @MainActor static func checkAppFiles() throws {
    let manager = FileManager.default
    // The temporary directory sits behind the /var alias, as `app:/tmp` does.
    let base = manager.temporaryDirectory.appendingPathComponent(UUID().uuidString)
    defer { try? manager.removeItem(at: base) }
    let loader = MacImageLoader()
    loader.appRoots = [:]
    for root in ["data", "cache", "tmp"] { loader.appRoots[root] = (base.path, "/app/\(root)/") }
    let png = try Data(contentsOf: URL(fileURLWithPath: "tests/mail/assets/sender.png"))
    for dir in ["app/data/d", "app/cache/d", "app/tmp/d", "outside"] {
      let url = base.appendingPathComponent(dir)
      try manager.createDirectory(at: url, withIntermediateDirectories: true)
      try png.write(to: url.appendingPathComponent("a b.png"))
    }
    func load(_ name: String) -> Result<MacLoadedImage, Error> {
      var result: Result<MacLoadedImage, Error>?
      loader.loadBundledAsset(name, pixels: CGSize(width: 40, height: 40), scale: 1) {
        result = $0
      }
      precondition(result != nil || loader.hasPendingLoads, "an app file read is not pending")
      let deadline = Date().addingTimeInterval(10)
      while result == nil && Date() < deadline {
        _ = RunLoop.main.run(mode: .default, before: deadline)
      }
      return result!
    }
    func refused(_ name: String, _ domain: String, _ code: Int) {
      guard case .failure(let error as NSError) = load(name), error.domain == domain,
        error.code == code
      else { preconditionFailure("\(name) was not refused with \(domain) \(code)") }
    }
    for root in ["data", "cache", "tmp"] {
      let image = try load("app:/\(root)/d/a b.png").get()
      precondition(image.natural == CGSize(width: 40, height: 20) && !image.decodedOnMain)
    }
    precondition(!loader.hasPendingLoads)

    let name = "app:/data/d/a b.png"
    let path = base.appendingPathComponent("app/data/d/a b.png")
    var shown: [CGSize?] = []
    let view = SceneImageView(nodeId: 4, frame: NSMakeRect(0, 0, 40, 20))
    view.configure(
      source: name, kind: 1, fit: 0, tint: nil, label: "", scale: 1, loader: loader
    ) { shown.append($0) }
    let deadline = Date().addingTimeInterval(10)
    while shown.isEmpty && Date() < deadline {
      _ = RunLoop.main.run(mode: .default, before: deadline)
    }
    precondition(shown == [CGSize(width: 40, height: 20)] && view.currentImage != nil)
    view.resetForRecycle(newId: 5, bundledSource: name)
    precondition(view.currentImage == nil, "a recycled row kept a file the app can replace")
    let wide = CGContext(
      data: nil, width: 30, height: 10, bitsPerComponent: 8, bytesPerRow: 0,
      space: CGColorSpaceCreateDeviceRGB(),
      bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!.makeImage()!
    let replacement = NSMutableData()
    let destination = CGImageDestinationCreateWithData(
      replacement, "public.png" as CFString, 1, nil)!
    CGImageDestinationAddImage(destination, wide, nil)
    precondition(CGImageDestinationFinalize(destination))
    try (replacement as Data).write(to: path, options: .atomic)
    let replaced = try load(name).get()
    precondition(replaced.natural == CGSize(width: 30, height: 10), "a replaced file stayed cached")
    let large = try FileHandle(forWritingTo: path)
    try large.truncate(atOffset: UInt64(ImagePixels.encodedLimit) + 1)
    try large.close()
    refused(name, NSCocoaErrorDomain, CocoaError.fileReadCorruptFile.rawValue)
    try Data("invalid".utf8).write(to: path)
    refused(name, "image header cannot be decoded", 1)
    try manager.removeItem(at: path)
    refused(name, NSPOSIXErrorDomain, Int(ENOENT))

    let dir = "app:/data/d"
    for invalid in [
      "app:/", "app:/data", "app:/data/", "app://data/a", "app:/unknown/a", "app:/../outside/a",
      "app:/data/../../outside/a b.png", "app:/data/%2e%2e/a", "app:/data/d/..", "\(dir)/./a",
      "\(dir)//a", "\(dir)/a\\b", "\(dir)/a\0b", "\(dir)/%252e%252e%2fa", "\(dir)/%5ca",
    ] {
      refused(invalid, NSCocoaErrorDomain, CocoaError.fileReadInvalidFileName.rawValue)
    }
    let outside = base.appendingPathComponent("outside")
    try manager.createSymbolicLink(
      at: path, withDestinationURL: outside.appendingPathComponent("a b.png"))
    try manager.createSymbolicLink(
      at: base.appendingPathComponent("app/data/d/link"), withDestinationURL: outside)
    for escaped in [name, "\(dir)/link/a b.png"] {
      refused(escaped, NSCocoaErrorDomain, CocoaError.fileReadNoPermission.rawValue)
    }

    let own = MacImageLoader.appRoots("org.example.app")
    let support = manager.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
    let caches = manager.urls(for: .cachesDirectory, in: .userDomainMask)[0]
    for (root, folder) in [("data", support), ("cache", caches)] {
      let (base, under) = own[root]!
      let expected = folder.appendingPathComponent("org.example.app/\(root)/").path + "/"
      precondition(base + under == expected, "\(root) is outside the app's own folder")
    }
    precondition(own.count == 3 && own["tmp"]! == (NSTemporaryDirectory(), "/org.example.app/"))
  }
}
