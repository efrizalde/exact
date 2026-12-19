import UIKit

private final class Arrivals: @unchecked Sendable {
  var count: Int?
}

final class ReuseScene: UIResponder, UIWindowSceneDelegate {
  func scene(
    _ scene: UIScene, willConnectTo session: UISceneSession, options: UIScene.ConnectionOptions
  ) {
    guard let scene = scene as? UIWindowScene else { return }
    (UIApplication.shared.delegate as! ImageReuse).begin(scene)
  }
}

@main final class ImageReuse: UIResponder, UIApplicationDelegate {
  var window: UIWindow?

  func application(
    _ application: UIApplication, configurationForConnecting session: UISceneSession,
    options: UIScene.ConnectionOptions
  ) -> UISceneConfiguration {
    let configuration = UISceneConfiguration(name: "Images", sessionRole: session.role)
    configuration.delegateClass = ReuseScene.self
    return configuration
  }

  func begin(_ scene: UIWindowScene) {
    let args = CommandLine.arguments
    let window = UIWindow(windowScene: scene)
    let controller = UIViewController()
    window.rootViewController = controller
    self.window = window
    window.makeKeyAndVisible()
    let screenSize: CGSize? =
      switch args[3] {
      case "large-screen": CGSize(width: 2048, height: 2732)
      case "small-screen": CGSize(width: 1206, height: 2622)
      default: nil
      }
    let fixture = ImageList(
      window: window, parent: controller.view, seed: args[2], screenSize: screenSize)
    Task { @MainActor in
      var report: [String: Any] = [:]
      do {
        if args[3] == "same-turn" {
          report = try await fixture.sameTurn(args[1])
        } else if let screenSize {
          report = try await fixture.screen(args[1], size: screenSize)
        } else if args[3] == "cold" {
          _ = try await fixture.show(args[1] + "/fresh-control", row: 0)
          _ = try await fixture.show(args[1] + "/expired", row: 0)
        } else if args[3] == "app-files" {
          let portrait = CGSize(width: 20, height: 40)
          let asset = try await fixture.asset("rotated.png")
          guard asset.natural == portrait, asset.image.size == portrait else {
            throw NSError(domain: "bundled image ignored its orientation", code: 1)
          }
          try await fixture.checkAppImages()
          report["appFiles"] = true
        } else if args[3] == "refusal" {
          try await fixture.checkRefusal(args[1])
        } else if args[3] == "abort" {
          try await fixture.checkAbort(args[1])
        } else {
          for (name, count, expired) in [
            ("fresh-control", 2, false), ("fresh", 2, false), ("expired", 2, true),
            ("wide", 16, true),
          ] {
            report[name] = try await fixture.revisit(
              args[1] + "/" + name, count: count, expired: expired)
          }
          if args[2] == "control" {
            try await fixture.checkRefusal(args[1])
            try await fixture.checkAbort(args[1])
            report["disk"] = try await fixture.disk(args[1] + "/cache-probe")
          }
        }
      } catch {
        report["error"] = String(describing: error)
      }
      let directory = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
      try! JSONSerialization.data(withJSONObject: report).write(
        to: directory.appendingPathComponent("image-reuse.json"), options: .atomic)
    }
  }
}

@MainActor private final class ImageList {
  let scroll = UIScrollView()
  let loader: ImageLoader
  let scale: CGFloat
  var rows: [SceneImageView] = []

  init(window: UIWindow, parent: UIView, seed: String, screenSize: CGSize?) {
    scale = window.windowScene!.screen.scale
    scroll.frame = parent.bounds
    if let screenSize {
      scroll.frame.size = CGSize(width: screenSize.width / scale, height: screenSize.height / scale)
      loader = ImageLoader()
    } else {
      loader = ImageLoader(decodedLimit: 4096)
    }
    parent.addSubview(scroll)
    #if DEVELOPMENT
      loader.seed = seed
    #endif
  }

  func show(_ prefix: String, row index: Int) async throws -> UIImage {
    try await showPage(prefix, page: index, tiles: 1, pixels: CGSize(width: 40, height: 20))[0]
  }

  // The first requests must reach the server before the fixture releases its main-queue turn.
  private func awaitRequests(_ prefix: String, count: Int) throws {
    let until = CACurrentMediaTime() + 3
    while CACurrentMediaTime() < until {
      let response = Arrivals()
      let finished = DispatchSemaphore(value: 0)
      URLSession.shared.dataTask(with: URL(string: prefix + "/arrived")!) { data, _, _ in
        response.count = data.flatMap { Int(String(decoding: $0, as: UTF8.self)) }
        finished.signal()
      }.resume()
      if finished.wait(timeout: .now() + 1) == .success, response.count == count { return }
      Thread.sleep(forTimeInterval: 0.005)
    }
    throw NSError(
      domain: "the server did not receive \(count) initial requests at \(prefix)", code: 1)
  }

  func sameTurn(_ prefix: String) async throws -> [String: Any] {
    let start = CACurrentMediaTime()
    // Keep the lookahead slots occupied. Only a promotion can start the queued request.
    let queue = ImageLoader()
    queue.activeNetworkFetches = queue.maxConcurrentLookaheadFetches
    let path = prefix + "/promoted"
    let flight = ImageLoader.Flight()
    flight.trackedPriority = .lookahead
    let queued = URL(string: path + "/0")!
    queue.flights[queued] = flight
    queue.enqueueNetworkFetch(queued, flight, revalidating: nil)
    let pending = queue.load(queued, pixels: .zero, fit: 2, priority: .lookahead) { _ in }
    queue.updatePriority(queued, pending, to: .visible)
    try withExtendedLifetime(queue) { try awaitRequests(path, count: 1) }

    let direct = prefix + "/direct"
    let url = URL(string: direct + "/0")!
    let pixels = CGSize(width: 40, height: 20)
    var cancelled = 0
    let ticket = loader.load(url, pixels: pixels, fit: 2) { _ in cancelled += 1 }
    try awaitRequests(direct, count: 1)
    loader.cancel(url, ticket)
    try await load(url)
    guard cancelled == 0 else {
      throw NSError(domain: "the cancelled ticket received an image", code: 1)
    }
    for count in [2, 20] {
      let path = "\(prefix)/list-\(count)"
      rows = (0..<count).map { index in
        let view = SceneImageView(frame: .zero)
        view.configure(
          source: "\(path)/\(index)", kind: 0, fit: 2, tint: nil, label: "photo",
          loader: loader)
        return view
      }
      try awaitRequests(path, count: count)
      for (index, view) in rows.enumerated() {
        scroll.addSubview(view)
        view.frame = CGRect(x: 0, y: index * 20, width: 40, height: 20)
        view.setNeedsLayout()
        view.layoutIfNeeded()
      }
      let until = CACurrentMediaTime() + 3
      while rows.contains(where: { $0.image == nil }), CACurrentMediaTime() < until {
        try await Task.sleep(nanoseconds: 5_000_000)
      }
      guard rows.allSatisfy({ $0.image?.cgImage?.width == 40 }) else {
        throw NSError(domain: "the \(count) mounted images did not present", code: 1)
      }
      rows.forEach { $0.removeFromSuperview() }
    }
    return [
      "settled": 22, "cancelledDeliveries": cancelled,
      "elapsedMs": (CACurrentMediaTime() - start) * 1000,
    ]
  }

  private func showPage(_ prefix: String, page: Int, tiles: Int, pixels: CGSize) async throws
    -> [UIImage]
  {
    for row in rows {
      row.cancelImage()
      row.removeFromSuperview()
    }
    let height = scroll.bounds.height
    scroll.contentSize = CGSize(width: scroll.bounds.width, height: height * 17)
    scroll.contentOffset.y = height * CGFloat(page)
    let tileHeight = pixels.height / scale
    rows = (0..<tiles).map { offset in
      let row = SceneImageView(
        frame: CGRect(
          x: 0, y: scroll.contentOffset.y + CGFloat(offset) * tileHeight,
          width: pixels.width / scale, height: tileHeight))
      scroll.addSubview(row)
      row.configure(
        source: "\(prefix)/\(page * tiles + offset)", kind: 0, fit: 2, tint: nil, label: "photo",
        loader: loader)
      return row
    }
    let until = CACurrentMediaTime() + 2
    while rows.contains(where: { $0.image == nil }), CACurrentMediaTime() < until {
      try await Task.sleep(nanoseconds: 5_000_000)
    }
    return try rows.map { row in
      guard let image = row.image, let cg = image.cgImage,
        cg.width == Int(pixels.width), cg.height == Int(pixels.height)
      else {
        throw NSError(domain: "image list page \(page) did not present \(pixels) tiles", code: 1)
      }
      return image
    }
  }

  func screen(_ prefix: String, size: CGSize) async throws -> [String: Any] {
    let start = CACurrentMediaTime()
    let pixels = CGSize(width: size.width, height: size.height / 2)
    let previous = try await showPage(prefix, page: 0, tiles: 2, pixels: pixels).map { image in
      { [weak image] (next: UIImage) in image === next }
    }
    let screenBytes = loader.decodedBytes
    _ = try await showPage(prefix, page: 1, tiles: 2, pixels: pixels)
    try await Task.sleep(nanoseconds: 1_400_000_000)
    let disk = (0..<2).map { tile in
      loader.diskCache.cachedByteCount(for: URL(string: "\(prefix)/\(tile)")!) ?? 0
    }
    #if DEVELOPMENT
      let before = loader.decodes
    #endif
    let returned = try await showPage(prefix, page: 0, tiles: 2, pixels: pixels)
    let retained = zip(previous, returned).filter { matches, image in matches(image) }.count
    var usage = rusage()
    guard getrusage(RUSAGE_SELF, &usage) == 0 else {
      throw NSError(domain: "could not read the peak resident size", code: 1)
    }
    var result: [String: Any] = [
      "elapsedMs": (CACurrentMediaTime() - start) * 1000,
      "decodedLimit": loader.decodedLimit,
      "diskBytes": disk,
      "screenBytes": screenBytes,
      "retained": retained,
      "peakResidentBytes": usage.ru_maxrss,
    ]
    #if DEVELOPMENT
      result["returnDecodes"] = loader.decodes - before
    #endif
    return result
  }

  func revisit(_ prefix: String, count: Int, expired: Bool) async throws -> [String: Any] {
    let start = CACurrentMediaTime()
    var first: UIImage?
    for index in 0...count {
      let image = try await show(prefix, row: index)
      if index == 0 { first = image }
    }
    if expired { try await Task.sleep(nanoseconds: 1_400_000_000) }
    let returnedAt = CACurrentMediaTime()
    let cachedBytes = loader.diskCache.cachedByteCount(for: URL(string: "\(prefix)/0")!)
    #if DEVELOPMENT
      let before = loader.decodes
    #endif
    for index in 0..<count {
      let image = try await show(prefix, row: index)
      if image === first {
        throw NSError(domain: "the first row was still in the decoded cache", code: 1)
      }
    }
    var result: [String: Any] = [
      "diskBytes": cachedBytes ?? 0,
      "returnAfterMs": (returnedAt - start) * 1000,
      "elapsedMs": (CACurrentMediaTime() - start) * 1000,
    ]
    #if DEVELOPMENT
      result["returnDecodes"] = loader.decodes - before
    #endif
    return result
  }

  private func load(_ url: URL) async throws {
    let _: LoadedImage = try await withCheckedThrowingContinuation { continuation in
      loader.load(url, pixels: CGSize(width: 40, height: 20), fit: 2) {
        continuation.resume(with: $0)
      }
    }
  }

  func asset(_ name: String) async throws -> LoadedImage {
    try await withCheckedThrowingContinuation { reply in
      loader.loadAsset(name, pixels: CGSize(width: 20, height: 40)) { reply.resume(with: $0) }
    }
  }

  private func refused(_ name: String, domain: String, code: Int) async throws {
    do {
      _ = try await asset(name)
    } catch let error as NSError where error.domain == domain && error.code == code {
      return
    }
    throw NSError(domain: "unexpected image at \(name)", code: 1)
  }

  func checkAppImages() async throws {
    for source in ["data:image/svg+xml,%3Csvg/%3E", " DATA:IMAGE/SVG+XML;base64,PHN2Zy8+"] {
      try await refused(source, domain: NSURLErrorDomain, code: NSURLErrorUnsupportedURL)
    }
    let manager = FileManager.default
    let support = try manager.url(
      for: .applicationSupportDirectory, in: .userDomainMask, appropriateFor: nil, create: true)
    let caches = try manager.url(
      for: .cachesDirectory, in: .userDomainMask, appropriateFor: nil, create: true)
    let key = UUID().uuidString
    let data = support.appendingPathComponent("data/\(key)")
    let sibling = support.appendingPathComponent("data-evil/\(key)")
    let cache = caches.appendingPathComponent("cache/\(key)")
    let tmp = manager.temporaryDirectory.appendingPathComponent(key)
    let directories = [data, sibling, cache, tmp]
    defer {
      for dir in directories { try? manager.removeItem(at: dir) }
    }
    let format = UIGraphicsImageRendererFormat()
    format.scale = 1
    let size = CGSize(width: 512, height: 256)
    let renderer = UIGraphicsImageRenderer(size: size, format: format)
    let draw = { (context: UIGraphicsImageRendererContext) in
      context.fill(CGRect(origin: .zero, size: size))
    }
    let png = renderer.pngData(actions: draw)
    for dir in directories {
      try manager.createDirectory(at: dir, withIntermediateDirectories: true)
      try png.write(to: dir.appendingPathComponent("a b.png"))
    }
    try renderer.jpegData(withCompressionQuality: 0.9, actions: draw).write(
      to: tmp.appendingPathComponent("preview.jpg"))
    loader.setDecodedLimit(1024 * 1024)
    for source in ["data/\(key)/a b.png", "cache/\(key)/a b.png", "tmp/\(key)/preview.jpg"] {
      let image = try await asset("app:/\(source)")
      guard image.natural == size, image.image.cgImage?.width == 128, !image.decodedOnMain else {
        throw NSError(domain: "app image ignored its decode bucket or queue", code: 1)
      }
    }

    let base = "app:/data/\(key)"
    let name = "\(base)/a b.png"
    let path = data.appendingPathComponent("a b.png")
    let rotated = try Data(
      contentsOf: Bundle.main.url(forResource: "rotated.png", withExtension: nil)!)
    try rotated.write(to: path, options: .atomic)
    let replaced = try await asset(name)
    guard replaced.natural == CGSize(width: 20, height: 40) else {
      throw NSError(domain: "a replaced app image stayed cached", code: 1)
    }
    let large = try FileHandle(forWritingTo: path)
    try large.truncate(atOffset: 16 * 1024 * 1024 + 1)
    try large.close()
    try await refused(
      name, domain: NSCocoaErrorDomain, code: CocoaError.fileReadCorruptFile.rawValue)
    try Data("invalid".utf8).write(to: path)
    try await refused(name, domain: "image header cannot be decoded", code: 1)
    try manager.removeItem(at: path)
    try await refused(name, domain: NSPOSIXErrorDomain, code: Int(ENOENT))

    for invalid in [
      "app:/", "app:/data", "app:/data/", "app://data/a", "app:/unknown/a",
      "app:/../secret.jpg", "app:/data/../../secret.jpg", "app:/data/%2e%2e/secret.jpg",
      "app:/data/sub/..", "\(base)/./a", "\(base)//a", "\(base)/a\\b", "\(base)/a\0b",
      "\(base)/%252e%252e%2fsecret.jpg", "\(base)/%5csecret.jpg",
    ] {
      try await refused(
        invalid, domain: NSCocoaErrorDomain, code: CocoaError.fileReadInvalidFileName.rawValue)
    }

    try manager.createSymbolicLink(
      at: path, withDestinationURL: sibling.appendingPathComponent("a b.png"))
    try manager.createSymbolicLink(
      at: data.appendingPathComponent("link"), withDestinationURL: sibling)
    for escaped in [name, "\(base)/link/a b.png"] {
      try await refused(
        escaped, domain: NSCocoaErrorDomain, code: CocoaError.fileReadNoPermission.rawValue)
    }
  }

  func checkRefusal(_ prefix: String) async throws {
    let corrupt = URL(string: prefix + "/corrupt")!
    var refused = false
    do { try await load(corrupt) } catch { refused = true }
    guard refused else { throw NSError(domain: "a corrupt image was delivered", code: 1) }
    guard loader.diskCache.cachedByteCount(for: corrupt) == nil else {
      throw NSError(domain: "corrupt bytes were persisted to disk cache", code: 1)
    }
    try await Task.sleep(nanoseconds: 1_400_000_000)
    do { try await load(corrupt) } catch {
      throw NSError(domain: "refused bytes were reused", code: 1)
    }
  }

  func checkAbort(_ prefix: String) async throws {
    let abort = URL(string: prefix + "/abort")!
    let (primed, resp) = try await loader.session.data(for: URLRequest(url: abort))
    loader.diskCache.storeSync(abort, response: resp as? HTTPURLResponse, data: primed)
    guard loader.diskCache.cachedByteCount(for: abort) == primed.count else {
      throw NSError(domain: "the abort fixture did not prime the disk cache", code: 1)
    }
    try await Task.sleep(nanoseconds: 1_400_000_000)
    var called = false
    let ticket = loader.load(abort, pixels: CGSize(width: 40, height: 20), fit: 2) { _ in
      called = true
    }
    try await Task.sleep(nanoseconds: 200_000_000)
    loader.cancel(abort, ticket)
    try await Task.sleep(nanoseconds: 700_000_000)
    guard !called else { throw NSError(domain: "a cancelled load settled", code: 1) }
    try await load(abort)
  }

  func disk(_ prefix: String) async throws -> [String: Any] {
    var stored: [String: Bool] = [:]
    for size in [1, 1024, 2048, 3072, 3200, 3276, 3277, 4096] {
      let url = URL(string: "\(prefix)/\(size)")!
      let (data, resp) = try await loader.session.data(for: URLRequest(url: url))
      guard data.count == size * 1024 else {
        throw NSError(domain: "cache probe size \(size) KiB was truncated", code: 1)
      }
      loader.diskCache.storeSync(url, response: resp as? HTTPURLResponse, data: data)
      stored[String(size)] = loader.diskCache.cachedByteCount(for: url) == data.count
    }
    return [
      "storedKiB": stored, "memoryCapacity": 0,
      "diskUsage": loader.diskCache.currentDiskUsage(),
    ]
  }
}
