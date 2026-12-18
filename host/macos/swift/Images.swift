import AppKit
import CoreGraphics
import CryptoKit
import Foundation
import QuartzCore

/// Multi-session-safe persistent encoded image disk cache (`EXIC` v1, RFC 9111) + bounded
/// concurrent off-main `CGImageSource` decoder + native `SceneImageView` (`CALayer.contents`)
/// for macOS (`LLP 1240.003`, `LLP 1240.005`, `LLP 1252` Slice 1c).
///
/// Owns zero global state (`P12`) and installs zero per-node tracking areas (`D3.2`).
final class MacImageSessionDelegate: NSObject, URLSessionDataDelegate, @unchecked Sendable {
  private let lock = NSLock()
  private var buffers: [Int: Data] = [:]
  private var responses: [Int: HTTPURLResponse] = [:]
  private var refusals: [Int: Error] = [:]
  private var handlers: [Int: (Data?, HTTPURLResponse?, Error?) -> Void] = [:]
  private let maxBytes: Int

  init(maxBytes: Int = 16 * 1024 * 1024) {
    self.maxBytes = maxBytes
  }

  func register(
    _ task: URLSessionDataTask, done: @escaping (Data?, HTTPURLResponse?, Error?) -> Void
  ) {
    lock.lock()
    handlers[task.taskIdentifier] = done
    buffers[task.taskIdentifier] = Data()
    lock.unlock()
  }

  func urlSession(
    _ session: URLSession, task: URLSessionTask,
    willPerformHTTPRedirection response: HTTPURLResponse, newRequest request: URLRequest,
    completionHandler: @escaping (URLRequest?) -> Void
  ) {
    lock.lock()
    refusals[task.taskIdentifier] = NSError(
      domain: "redirect-admission: image redirect refused", code: response.statusCode)
    lock.unlock()
    completionHandler(nil)
  }

  func urlSession(
    _ session: URLSession, dataTask: URLSessionDataTask, didReceive response: URLResponse,
    completionHandler: @escaping (URLSession.ResponseDisposition) -> Void
  ) {
    lock.lock()
    responses[dataTask.taskIdentifier] = response as? HTTPURLResponse
    lock.unlock()
    completionHandler(.allow)
  }

  func urlSession(_ session: URLSession, dataTask: URLSessionDataTask, didReceive data: Data) {
    let id = dataTask.taskIdentifier
    lock.lock()
    if refusals[id] != nil {
      lock.unlock()
      return
    }
    let next = (buffers[id]?.count ?? 0) + data.count
    if next > maxBytes {
      refusals[id] = NSError(
        domain: "body-ceiling: image response \(next) exceeds \(maxBytes)", code: 413)
      buffers.removeValue(forKey: id)
      lock.unlock()
      dataTask.cancel()
      return
    }
    buffers[id, default: Data()].append(data)
    lock.unlock()
  }

  func urlSession(_ session: URLSession, task: URLSessionTask, didCompleteWithError error: Error?) {
    let id = task.taskIdentifier
    lock.lock()
    let done = handlers.removeValue(forKey: id)
    let buf = buffers.removeValue(forKey: id)
    let resp = responses.removeValue(forKey: id)
    let refusal = refusals.removeValue(forKey: id)
    lock.unlock()
    done?(refusal == nil && error == nil ? buf : nil, resp, refusal ?? error)
  }
}

final class MacLoadedImage {
  let cgImage: CGImage
  let natural: CGSize
  let isTemplate: Bool
  let decodedOnMain: Bool

  init(cgImage: CGImage, natural: CGSize, isTemplate: Bool = false, decodedOnMain: Bool = false) {
    self.cgImage = cgImage
    self.natural = natural
    self.isTemplate = isTemplate
    self.decodedOnMain = decodedOnMain
  }

  var bytes: Int { cgImage.bytesPerRow * cgImage.height }
}

final class MacImageLoader {
  private struct CacheKey: Hashable {
    let source: String
    let bundled: Bool
    let pixels: CGSize
    let fit: UInt32

    init(_ source: String, _ pixels: CGSize, _ fit: UInt32, bundled: Bool = false) {
      self.source = source
      self.bundled = bundled
      self.pixels = CGSize(width: ceil(pixels.width), height: ceil(pixels.height))
      self.fit = fit
    }

    static func == (a: Self, b: Self) -> Bool {
      a.bundled == b.bundled && a.fit == b.fit && a.pixels == b.pixels
        && a.source.utf8.elementsEqual(b.source.utf8)
    }
  }

  private final class Flight {
    let lock = NSLock()
    var task: URLSessionDataTask?
    var cancelled = false
    var decoding = false
    var data: Data?
    var pendingMeta: DiskMeta?
    var diskFile: URL?
    var waiters:
      [UUID: (
        pixels: CGSize, key: CacheKey, scale: CGFloat, done: (Result<MacLoadedImage, Error>) -> Void
      )] = [:]

    func start(_ task: URLSessionDataTask) {
      lock.lock()
      if cancelled {
        lock.unlock()
        task.cancel()
        return
      }
      self.task = task
      lock.unlock()
      task.resume()
    }
  }

  private struct DiskMeta {
    let url: String
    let storedAtWallMs: Int64
    let maxAgeMs: Int64
    let noCache: Bool
    let mustRevalidate: Bool
    let immutable: Bool
  }

  private let decodeQueue = DispatchQueue(
    label: "exact.macos.image.decode", qos: .userInitiated, attributes: .concurrent)
  private let diskQueue = DispatchQueue(label: "exact.macos.image.disk", qos: .utility)
  // Only the serial disk queue resolves the cache path or starts HTTP.
  private lazy var cacheDir: URL = {
    let caches =
      FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask).first
      ?? FileManager.default.temporaryDirectory
    let bundlePart = MacImageLoader.sanitizeCachePart(Bundle.main.bundleIdentifier ?? "exact-macos")
    return
      caches
      .appendingPathComponent("exact-macos-image-cache", isDirectory: true)
      .appendingPathComponent(bundlePart, isDirectory: true)
  }()
  private lazy var delegate = MacImageSessionDelegate()
  private var session: URLSession?
  private let diskLimitBytes: Int64 = 128 * 1024 * 1024
  private var diskWriteCount = 0
  private var flights: [URL: Flight] = [:]
  // The dictionary owns the entries. Reordering a hit never scans other images.
  private final class Entry {
    let key: CacheKey
    let image: MacLoadedImage
    weak var older: Entry?
    weak var newer: Entry?

    init(_ key: CacheKey, _ image: MacLoadedImage) {
      self.key = key
      self.image = image
    }
  }

  private var decoded: [CacheKey: Entry] = [:]
  private var oldest: Entry?
  private var newest: Entry?
  private var decodedBytes = 0
  private let decodedLimit: Int
  var originOverride: String = ""

  init(decodedLimit: Int = 48 * 1024 * 1024) {
    self.decodedLimit = max(1, decodedLimit)
  }

  private func remoteSession() -> URLSession {
    if let session { return session }
    let cfg = URLSessionConfiguration.ephemeral
    cfg.urlCache = nil
    cfg.httpCookieStorage = nil
    cfg.urlCredentialStorage = nil
    cfg.requestCachePolicy = .reloadIgnoringLocalCacheData
    cfg.timeoutIntervalForRequest = 20
    cfg.timeoutIntervalForResource = 60
    cfg.httpMaximumConnectionsPerHost = 12
    let session = URLSession(configuration: cfg, delegate: delegate, delegateQueue: nil)
    self.session = session
    return session
  }

  deinit {
    session?.invalidateAndCancel()
  }

  private static func sanitizeCachePart(_ raw: String) -> String {
    let clean = raw.lowercased().filter {
      ($0 >= "a" && $0 <= "z") || ($0 >= "0" && $0 <= "9") || $0 == "." || $0 == "-" || $0 == "_"
    }
    return clean.isEmpty ? "exact-macos" : String(clean.prefix(64))
  }

  private func unlink(_ entry: Entry) {
    let older = entry.older
    let newer = entry.newer
    if let older { older.newer = newer } else { oldest = newer }
    if let newer { newer.older = older } else { newest = older }
  }

  private func append(_ entry: Entry) {
    entry.older = newest
    entry.newer = nil
    newest?.newer = entry
    newest = entry
    if oldest == nil { oldest = entry }
  }

  private func cachedImage(_ key: CacheKey) -> MacLoadedImage? {
    guard let entry = decoded[key] else { return nil }
    if entry !== newest {
      unlink(entry)
      append(entry)
    }
    return entry.image
  }

  private func evict(_ entry: Entry) {
    unlink(entry)
    decoded.removeValue(forKey: entry.key)
    decodedBytes -= entry.image.bytes
  }

  private func remember(_ img: MacLoadedImage, _ key: CacheKey) {
    if let old = decoded[key] { evict(old) }
    let bytes = img.bytes
    guard bytes <= decodedLimit else { return }
    while decodedBytes > decodedLimit - bytes, let oldest { evict(oldest) }
    let entry = Entry(key, img)
    decoded[key] = entry
    append(entry)
    decodedBytes += bytes
  }

  private func diskFile(for url: URL) -> URL {
    let digest = SHA256.hash(data: Data(url.absoluteString.utf8))
    let hex = digest.map { String(format: "%02x", $0) }.joined()
    return cacheDir.appendingPathComponent("\(hex).exic")
  }

  private static func parseDiskMeta(
    url: String, response: HTTPURLResponse?, nowWallMs: Int64
  ) -> DiskMeta? {
    var noStore = false
    var noCache = false
    var mustRevalidate = false
    var immutable = false
    var maxAgeMs: Int64 = 0
    var ageMs: Int64 = 0
    if let fields = response?.allHeaderFields {
      for (rawK, rawV) in fields {
        let k = String(describing: rawK).lowercased()
        let v = String(describing: rawV)
        if k == "vary" {
          for tok in v.split(separator: ",") {
            let t = tok.trimmingCharacters(in: .whitespaces).lowercased()
            if t == "*" || t == "authorization" || t == "cookie" { return nil }
          }
        } else if k == "cache-control" {
          for part in v.split(separator: ",") {
            let d = part.trimmingCharacters(in: .whitespaces)
            let dl = d.lowercased()
            if dl == "no-store" {
              noStore = true
            } else if dl == "no-cache" {
              noCache = true
            } else if dl == "must-revalidate" {
              mustRevalidate = true
            } else if dl == "immutable" {
              immutable = true
            } else if let eq = d.firstIndex(of: "=") {
              let dk = d[..<eq].trimmingCharacters(in: .whitespaces).lowercased()
              let dv = d[d.index(after: eq)...].trimmingCharacters(
                in: CharacterSet.whitespaces.union(CharacterSet(charactersIn: "\"")))
              if dk == "no-cache" {
                noCache = true
              } else if dk == "max-age", let secs = UInt64(dv) {
                let (ms, ov) = secs.multipliedReportingOverflow(by: 1000)
                maxAgeMs = (ov || ms > UInt64(Int64.max)) ? Int64.max : Int64(ms)
              }
            }
          }
        } else if k == "age", let secs = UInt64(v.trimmingCharacters(in: .whitespaces)) {
          let (ms, ov) = secs.multipliedReportingOverflow(by: 1000)
          ageMs = (ov || ms > UInt64(Int64.max)) ? Int64.max : Int64(ms)
        }
      }
    }
    if noStore { return nil }
    let effectiveMaxAge = maxAgeMs > ageMs ? (maxAgeMs - ageMs) : 0
    if !immutable && (noCache || effectiveMaxAge <= 0) { return nil }
    return DiskMeta(
      url: url, storedAtWallMs: nowWallMs, maxAgeMs: effectiveMaxAge,
      noCache: noCache, mustRevalidate: mustRevalidate, immutable: immutable)
  }

  private static func encodeExic(meta: DiskMeta, body: Data) -> Data {
    let flags =
      "\(meta.mustRevalidate ? "1" : "0")\(meta.noCache ? "1" : "0")\(meta.immutable ? "1" : "0")"
    let metaStr = "\(meta.url)\n\(meta.storedAtWallMs)\n\(meta.maxAgeMs)\n\(flags)"
    let metaBytes = Data(metaStr.utf8)
    var out = Data(capacity: 10 + metaBytes.count + body.count)
    out.append(contentsOf: [0x45, 0x58, 0x49, 0x43])
    var ver: UInt16 = 1
    withUnsafeBytes(of: &ver) { out.append(contentsOf: $0) }
    var mlen = UInt32(metaBytes.count).littleEndian
    withUnsafeBytes(of: &mlen) { out.append(contentsOf: $0) }
    out.append(metaBytes)
    out.append(body)
    return out
  }

  private static func decodeFreshExic(_ raw: Data, expectedURL: String, nowWallMs: Int64) -> Data? {
    guard raw.count >= 10,
      raw[0] == 0x45, raw[1] == 0x58, raw[2] == 0x49, raw[3] == 0x43
    else { return nil }
    let ver = UInt16(raw[4]) | (UInt16(raw[5]) << 8)
    guard ver == 1 else { return nil }
    let metaLen =
      Int(raw[6]) | (Int(raw[7]) << 8) | (Int(raw[8]) << 16) | (Int(raw[9]) << 24)
    guard metaLen > 0, 10 + metaLen < raw.count else { return nil }
    guard let metaStr = String(data: raw.subdata(in: 10..<(10 + metaLen)), encoding: .utf8) else {
      return nil
    }
    let lines = metaStr.split(separator: "\n", omittingEmptySubsequences: false).map(String.init)
    guard lines.count >= 4, lines[0] == expectedURL, lines[3].count >= 3,
      let storedAt = Int64(lines[1]), let maxAge = Int64(lines[2])
    else { return nil }
    let flags = Array(lines[3])
    let noCache = flags[1] == "1"
    let immutable = flags[2] == "1"
    if !immutable {
      if noCache || maxAge <= 0 { return nil }
      let (delta, overflow) = nowWallMs.subtractingReportingOverflow(storedAt)
      if overflow || delta < 0 || delta >= maxAge { return nil }
    }
    return raw.subdata(in: (10 + metaLen)..<raw.count)
  }

  private func evictDiskCacheIfNeeded() {
    guard
      let urls = try? FileManager.default.contentsOfDirectory(
        at: cacheDir, includingPropertiesForKeys: [.fileSizeKey, .contentModificationDateKey])
    else { return }
    var items: [(URL, Int64, Date)] = []
    var total: Int64 = 0
    for u in urls where u.pathExtension == "exic" {
      let rv = try? u.resourceValues(forKeys: [.fileSizeKey, .contentModificationDateKey])
      let sz = max(0, Int64(rv?.fileSize ?? 0))
      let dt = rv?.contentModificationDate ?? .distantPast
      items.append((u, sz, dt))
      let (next, ov) = total.addingReportingOverflow(sz)
      total = ov ? Int64.max : next
    }
    guard total > diskLimitBytes else { return }
    let target = (diskLimitBytes / 5) * 4
    items.sort { $0.2 != $1.2 ? $0.2 < $1.2 : $0.0.lastPathComponent < $1.0.lastPathComponent }
    for (u, sz, _) in items {
      guard total > target else { break }
      if (try? FileManager.default.removeItem(at: u)) != nil {
        total = max(0, total - sz)
      }
    }
  }

  private func rewriteURL(_ url: URL) -> URL {
    guard !originOverride.isEmpty, let base = URL(string: originOverride),
      let comps = URLComponents(url: url, resolvingAgainstBaseURL: false)
    else { return url }
    var next = comps
    next.scheme = base.scheme
    next.host = base.host
    next.port = base.port
    return next.url ?? url
  }

  static func decodeCGImage(_ data: Data, pixels: CGSize, fit: UInt32, scale: CGFloat) throws
    -> MacLoadedImage
  {
    let (cg, natural) = try ImagePixels.decode(data, pixels: pixels, fit: fit, allowFullImage: true)
    return MacLoadedImage(
      cgImage: cg, natural: natural, isTemplate: false, decodedOnMain: Thread.isMainThread)
  }

  @discardableResult
  func loadRemote(
    _ rawURL: URL, pixels: CGSize, fit: UInt32, scale: CGFloat,
    done: @escaping (Result<MacLoadedImage, Error>) -> Void
  ) -> UUID {
    let url = rewriteURL(rawURL)
    let key = CacheKey(url.absoluteString, pixels, fit)
    let ticket = UUID()
    if let cached = cachedImage(key) {
      done(.success(cached))
      return ticket
    }
    if let existing = flights[url] {
      existing.lock.lock()
      existing.waiters[ticket] = (pixels, key, scale, done)
      let readyData = existing.data
      existing.lock.unlock()
      if readyData != nil {
        decodeNextWaiterGroup(url: url, flight: existing)
      }
      return ticket
    }
    let flight = Flight()
    flight.waiters[ticket] = (pixels, key, scale, done)
    flights[url] = flight
    diskQueue.async { [weak self, weak flight] in
      guard let self, let flight else { return }
      let file = self.diskFile(for: url)
      let nowWallMs = Int64(Date().timeIntervalSince1970 * 1000)
      if let raw = try? Data(contentsOf: file),
        let diskBytes = Self.decodeFreshExic(
          raw, expectedURL: url.absoluteString, nowWallMs: nowWallMs),
        !diskBytes.isEmpty
      {
        self.decodeAndFinish(url: url, flight: flight, data: diskBytes, fromDisk: true)
        return
      }
      var req = URLRequest(url: url, cachePolicy: .reloadIgnoringLocalCacheData)
      req.setValue(
        "image/avif,image/webp,image/png,image/jpeg,*/*;q=0.8", forHTTPHeaderField: "Accept")
      let task = self.remoteSession().dataTask(with: req)
      self.delegate.register(task) { [weak self, weak flight] data, resp, err in
        guard let self, let flight else { return }
        let code = resp?.statusCode ?? 0
        if err == nil, let data, !data.isEmpty, (200..<300).contains(code) {
          // Defer EXIC disk persistence until `decodeCGImage` succeeds so corrupt HTTP 200 bytes
          // can never poison `ImageDiskCache` across relaunches (`LLP 1240.003`, `Wave 6b Bug #1`).
          let nowMs = Int64(Date().timeIntervalSince1970 * 1000)
          if let meta = Self.parseDiskMeta(
            url: url.absoluteString, response: resp, nowWallMs: nowMs)
          {
            flight.lock.lock()
            flight.pendingMeta = meta
            flight.diskFile = file
            flight.lock.unlock()
          }
          self.decodeAndFinish(url: url, flight: flight, data: data, fromDisk: false)
        } else {
          let failure = err ?? NSError(domain: "image HTTP \(code)", code: code)
          DispatchQueue.main.async {
            if self.flights[url] === flight {
              self.flights.removeValue(forKey: url)
            }
            flight.lock.lock()
            let waiters = Array(flight.waiters.values)
            flight.waiters.removeAll()
            flight.lock.unlock()
            for w in waiters { w.done(.failure(failure)) }
          }
        }
      }
      flight.start(task)
    }
    return ticket
  }

  private func decodeAndFinish(url: URL, flight: Flight, data: Data, fromDisk _: Bool) {
    flight.lock.lock()
    flight.data = data
    flight.lock.unlock()
    DispatchQueue.main.async { [weak self, weak flight] in
      guard let self, let flight else { return }
      self.decodeNextWaiterGroup(url: url, flight: flight)
    }
  }

  // Recheck the live waiters after delivery. A callback can request
  // another size using the same bytes before it returns.
  private func decodeNextWaiterGroup(url: URL, flight: Flight) {
    guard flights[url] === flight else { return }
    flight.lock.lock()
    if flight.decoding {
      flight.lock.unlock()
      return
    }
    guard let data = flight.data else {
      flight.lock.unlock()
      return
    }
    guard let first = flight.waiters.values.first else {
      flight.lock.unlock()
      if flights[url] === flight { flights.removeValue(forKey: url) }
      return
    }
    flight.decoding = true
    flight.lock.unlock()
    let targetKey = first.key
    if let cached = cachedImage(targetKey) {
      flight.lock.lock()
      flight.decoding = false
      let matchedIds = flight.waiters.compactMap { id, w in
        w.key == targetKey ? id : nil
      }
      let callbacks = matchedIds.compactMap { flight.waiters.removeValue(forKey: $0) }
      flight.lock.unlock()
      for w in callbacks { w.done(.success(cached)) }
      decodeNextWaiterGroup(url: url, flight: flight)
      return
    }
    decodeQueue.async { [weak self, weak flight] in
      guard let self, let flight else { return }
      let result: Result<MacLoadedImage, Error>
      do {
        let decodedImg =
          try Self.decodeCGImage(data, pixels: first.pixels, fit: targetKey.fit, scale: first.scale)
        result = .success(decodedImg)
        flight.lock.lock()
        let meta = flight.pendingMeta
        let file = flight.diskFile
        flight.pendingMeta = nil
        flight.diskFile = nil
        flight.lock.unlock()
        if let meta, let file {
          let encoded = Self.encodeExic(meta: meta, body: data)
          let tmp = file.appendingPathExtension("tmp.\(UUID().uuidString)")
          self.diskQueue.async {
            try? FileManager.default.createDirectory(
              at: self.cacheDir, withIntermediateDirectories: true)
            try? encoded.write(to: tmp, options: [])
            _ = try? FileManager.default.replaceItemAt(file, withItemAt: tmp)
            self.diskWriteCount += 1
            if self.diskWriteCount == 1 || self.diskWriteCount % 32 == 0 {
              self.evictDiskCacheIfNeeded()
            }
          }
        }
      } catch {
        result = .failure(error)
      }
      DispatchQueue.main.async {
        flight.lock.lock()
        flight.decoding = false
        let matchedIds = flight.waiters.compactMap { id, w in
          w.key == targetKey ? id : nil
        }
        let callbacks = matchedIds.compactMap { flight.waiters.removeValue(forKey: $0) }
        flight.lock.unlock()
        if !callbacks.isEmpty, case .success(let loaded) = result {
          self.remember(loaded, targetKey)
        }
        for w in callbacks { w.done(result) }
        self.decodeNextWaiterGroup(url: url, flight: flight)
      }
    }
  }

  func cancel(_ rawURL: URL, _ ticket: UUID) {
    let url = rewriteURL(rawURL)
    guard let flight = flights[url] else { return }
    flight.lock.lock()
    flight.waiters.removeValue(forKey: ticket)
    let empty = flight.waiters.isEmpty
    let task = empty ? flight.task : nil
    if empty { flight.cancelled = true }
    flight.lock.unlock()
    if empty {
      flights.removeValue(forKey: url)
      task?.cancel()
    }
  }

  private var assetWaiters: [CacheKey: [(Result<MacLoadedImage, Error>) -> Void]] = [:]
  private var appFileReads = 0

  var hasPendingLoads: Bool { !flights.isEmpty || !assetWaiters.isEmpty || appFileReads > 0 }
  lazy var appRoots = Self.appRoots(Bundle.main.bundleIdentifier ?? "org.exact.macos")

  // Folders named by the bundle identifier, under the home directory (a sandboxed app's container).
  static func appRoots(_ id: String) -> [String: (base: String, under: String)] {
    [
      "data": (NSHomeDirectory(), "/Library/Application Support/\(id)/data/"),
      "cache": (NSHomeDirectory(), "/Library/Caches/\(id)/cache/"),
      "tmp": (NSTemporaryDirectory(), "/\(id)/"),
    ]
  }

  func loadBundledAsset(
    _ relPath: String, pixels: CGSize, fit: UInt32 = 0, scale: CGFloat,
    done: @escaping (Result<MacLoadedImage, Error>) -> Void
  ) {
    if relPath.utf8.starts(with: "app:/".utf8) {
      // The app may replace its file, so each request reads it again, one at a time.
      appFileReads += 1
      diskQueue.async { [weak self, roots = appRoots] in
        let result = Result {
          let data = try ImagePixels.appFile(relPath) { roots[$0] }
          return try Self.decodeCGImage(data, pixels: pixels, fit: fit, scale: scale)
        }
        DispatchQueue.main.async {
          self?.appFileReads -= 1
          done(result)
        }
      }
      return
    }
    let key = CacheKey(relPath, pixels, fit, bundled: true)
    if let cached = cachedImage(key) {
      done(.success(cached))
      return
    }
    guard let resDir = Bundle.main.resourceURL else {
      done(.failure(NSError(domain: "missing bundle Resources directory", code: 1)))
      return
    }
    let fileURL = resDir.appendingPathComponent(relPath)
    assetWaiters[key, default: []].append(done)
    guard assetWaiters[key]?.count == 1 else { return }
    decodeQueue.async { [weak self] in
      guard let self else { return }
      let result: Result<MacLoadedImage, Error>
      do {
        let data = try Data(contentsOf: fileURL)
        result = .success(try Self.decodeCGImage(data, pixels: pixels, fit: fit, scale: scale))
      } catch {
        result = .failure(error)
      }
      DispatchQueue.main.async {
        let waiters = self.assetWaiters.removeValue(forKey: key) ?? []
        if case .success(let img) = result { self.remember(img, key) }
        for waiter in waiters { waiter(result) }
      }
    }
  }
}

/// Native macOS layer-backed image view supporting remote HTTP(S), bundled `Resources/assets/`,
/// SF Symbols (`symbol:sf/<name>`), all 5 `object-fit` modes, tinting, and `RowRecycle`.
final class SceneImageView: SceneIdentifiedView, MacBorderSurface {
  var edgeLayers: MacBorderLayers?
  var nodeId: UInt32
  var incarnation: UInt64 = 1
  private weak var loader: MacImageLoader?
  private var interest: (URL, UUID)?
  private struct RasterTarget: Equatable {
    let pixels: CGSize
    let fit: UInt32
  }
  private var rasterTarget: RasterTarget?
  private var displayScale: CGFloat = 1
  private var loadingRaster = false
  private var source: String = ""
  private var kind: UInt32 = 0
  private var fit: UInt32 = 0
  private var natural: CGSize = .zero
  private(set) var currentImage: CGImage? {
    didSet { if currentImage !== oldValue { renderedTint = nil } }
  }
  private var renderedTint: CGColor?
  private var tintColor: NSColor?
  var symbolPaintConfiguration: NSImage.SymbolConfiguration?
  private var symbolAppearance: NSAppearance?
  private var imageGeneration: UInt32 = 0
  private var needsMeasurement = false
  private var requestedPointSize: CGFloat = 0
  private var requestedWeight = NSFont.Weight.regular
  private struct SymbolDrawing: Equatable {
    let size: CGSize
    let fit: UInt32
    let pointSize: CGFloat
    let weight: NSFont.Weight
    let scale: CGFloat
    let appearance: NSAppearance
    let tint: NSColor?
    let paint: NSImage.SymbolConfiguration?
  }
  private var symbolDrawing: SymbolDrawing?
  private var lastSymbolBounds: CGSize { symbolDrawing?.size ?? .zero }
  private var axLabel: String = ""
  var axHidden: Bool = false
  private var imageLayer = CALayer()
  weak var edgeBinding: NSLayoutConstraint?
  private var backdrop: NSView?
  var imageEdges: UInt32 = 0 {
    didSet { if oldValue != imageEdges { remountEdges() } }
  }
  override func viewDidMoveToWindow() {
    super.viewDidMoveToWindow()
    updateDisplayScale()
    if imageEdges != 0 && (window == nil || backdrop == nil) { remountEdges() }
  }
  override func viewDidMoveToSuperview() {
    super.viewDidMoveToSuperview()
    if imageEdges != 0 { remountEdges() }
  }
  private func remountEdges() {
    imageLayer.removeFromSuperlayer()
    backdrop?.removeFromSuperview()
    let pair = mountImageEdges(self, imageEdges)
    backdrop = pair?.0
    (pair?.1.layer ?? layer)?.insertSublayer(imageLayer, at: 0)
    updateClip()
  }
  private func updateClip() {
    guard let layer else { return }
    let clips = ((fit == 3 || fit == 4) && backdrop == nil) || layer.cornerRadius > 0
    if layer.masksToBounds != clips { layer.masksToBounds = clips }
  }

  private var onNatural: ((CGSize?) -> Void)?

  init(nodeId: UInt32, frame: NSRect = .zero) {
    self.nodeId = nodeId
    super.init(frame: frame)
    wantsLayer = true
    layerContentsRedrawPolicy = .onSetNeedsDisplay
    imageLayer.actions = [
      "position": NSNull(), "bounds": NSNull(), "contents": NSNull(), "contentsGravity": NSNull(),
    ]
    layer?.cornerCurve = .continuous
    layer?.addSublayer(imageLayer)
  }

  required init?(coder: NSCoder) {
    preconditionFailure("create SceneImageView programmatically")
  }

  deinit {
    if let (url, ticket) = interest { loader?.cancel(url, ticket) }
  }

  override var isFlipped: Bool { true }
  override var isOpaque: Bool { false }

  override func hitTest(_ point: NSPoint) -> NSView? {
    // Non-interactive images pass clicks through to enclosing buttons (`apps/shop`, `apps/apple-images`).
    nil
  }

  private func clearImage() {
    incarnation &+= 1
    if let (url, ticket) = interest { loader?.cancel(url, ticket) }
    interest = nil
    rasterTarget = nil
    symbolDrawing = nil
    loadingRaster = false
    currentImage = nil
    natural = .zero
    needsMeasurement = false
    imageLayer.contents = nil
  }

  func resetForRecycle(newId: UInt32, bundledSource: @autoclosure () -> String? = nil) {
    imageEdges = 0
    nodeId = newId
    // A finished bundled raster is immutable, unlike a file the app wrote. The new row still
    // owns a fresh size report, even if both nodes had the same generation.
    if kind == 1, !loadingRaster, currentImage != nil, renderedTint == nil,
      !source.utf8.starts(with: "app:/".utf8),
      let next = bundledSource(), source.utf8.elementsEqual(next.utf8)
    {
      incarnation &+= 1
      rasterTarget = nil
      needsMeasurement = true
    } else {
      clearImage()
      source = ""
      kind = 0
      fit = 0
    }
    tintColor = nil
    symbolPaintConfiguration = nil
    symbolAppearance = nil
    requestedPointSize = 0
    requestedWeight = .regular
    if !axLabel.isEmpty {
      axLabel = ""
      setAccessibilityLabel(nil)
    }
    axHidden = false
    if !axIdentifier.isEmpty { setAccessibilityIdentifier("") }
    if appearance != nil { appearance = nil }
    onNatural = nil
    applyBoxChrome(nil, dark: false)
  }

  func configure(
    source: String, kind: UInt32, fit: UInt32, tint: NSColor?, drawing: NSAppearance? = nil,
    generation: UInt32 = 0, label: String, symbolPointSize: CGFloat? = nil,
    symbolWeight: NSFont.Weight = .regular,
    hintSize: CGSize = .zero, scale: CGFloat, loader: MacImageLoader,
    onNatural: ((CGSize?) -> Void)?
  ) {
    self.onNatural = onNatural
    self.tintColor = tint
    symbolAppearance = kind == 2 ? drawing : nil
    if imageGeneration != generation {
      imageGeneration = generation
      needsMeasurement = true
      if currentImage == nil && !loadingRaster { rasterTarget = nil }
    }
    if !axLabel.utf8.elementsEqual(label.utf8) {
      axLabel = label
      setAccessibilityLabel(label.isEmpty ? nil : label)
      setAccessibilityRole(.image)
    }
    // Canonically equivalent spellings can identify different image resources.
    let changed =
      self.kind != kind || self.loader !== loader || !self.source.utf8.elementsEqual(source.utf8)
    if self.fit != fit {
      self.fit = fit
      updateClip()
    }
    if changed {
      clearImage()
      self.loader = loader
      self.source = source
      self.kind = kind
    }
    if source.isEmpty {
      if changed { onNatural?(nil) }
      return
    }
    displayScale = scale
    if kind == 2 {
      requestedPointSize = symbolPointSize ?? NSFont.systemFontSize
      requestedWeight = symbolWeight
      renderSymbol(source, tint: tint, hintSize: hintSize)
      return
    }
    if !changed { displayImage(natural) }
    // The scene configures a recycled view before placing its new frame.
    let size = CGSize(
      width: hintSize.width > 0 ? hintSize.width : bounds.width,
      height: hintSize.height > 0 ? hintSize.height : bounds.height)
    sizeRaster(size)
  }

  private func sizeRaster(_ size: CGSize) {
    let pixels = CGSize(
      width: ceil(max(64, size.width > 0 ? size.width : 256) * displayScale),
      height: ceil(max(64, size.height > 0 ? size.height : 256) * displayScale))
    let target = RasterTarget(pixels: pixels, fit: fit)
    guard target != rasterTarget else { return }
    rasterTarget = target
    loadRaster()
  }

  private func loadRaster() {
    guard !loadingRaster, let target = rasterTarget, let loader else { return }
    if let currentImage {
      let edge = ImagePixels.longestEdge(natural, pixels: target.pixels, fit: target.fit)
      guard !inLiveResize, CGFloat(max(currentImage.width, currentImage.height)) < edge else {
        return
      }
    }
    let expected = incarnation
    loadingRaster = true
    let finish: (Result<MacLoadedImage, Error>) -> Void = { [weak self] result in
      guard let self, self.incarnation == expected else { return }
      self.interest = nil
      self.loadingRaster = false
      switch result {
      case .success(let loaded):
        self.currentImage = loaded.cgImage
        self.displayImage(loaded.natural)
        // Collapse intervening resizes into at most one follow-up request.
        if self.incarnation == expected && self.rasterTarget != target { self.loadRaster() }
      case .failure:
        // A source change already cleared the layer. Keep a usable smaller image.
        if self.currentImage == nil { self.onNatural?(nil) }
      }
    }
    if kind == 0, let url = URL(string: source) {
      let ticket = loader.loadRemote(
        url, pixels: target.pixels, fit: target.fit, scale: displayScale, done: finish)
      if incarnation == expected && loadingRaster && rasterTarget == target {
        interest = (url, ticket)
      }
    } else if kind == 1 {
      loader.loadBundledAsset(
        source, pixels: target.pixels, fit: target.fit, scale: displayScale, done: finish)
    } else {
      loadingRaster = false
      if currentImage == nil { onNatural?(nil) }
    }
  }

  override func viewDidChangeBackingProperties() {
    super.viewDidChangeBackingProperties()
    updateDisplayScale()
  }

  private func updateDisplayScale() {
    guard let window, !source.isEmpty, displayScale != window.backingScaleFactor else { return }
    displayScale = window.backingScaleFactor
    needsLayout = true
  }

  override func viewDidEndLiveResize() {
    super.viewDidEndLiveResize()
    loadRaster()
  }

  private func renderSymbol(
    _ name: String, tint: NSColor?, hintSize: CGSize
  ) {
    let pointSize = requestedPointSize
    let drawing = symbolAppearance ?? effectiveAppearance
    // The scene hint can differ from the placed frame by a fraction of a pixel.
    let placed = superview != nil && bounds.width > 1 && bounds.height > 1
    let size = placed || hintSize.width <= 1 || hintSize.height <= 1 ? bounds.size : hintSize
    let next = SymbolDrawing(
      size: size, fit: fit, pointSize: pointSize, weight: requestedWeight, scale: displayScale,
      appearance: drawing,
      tint: tint,
      paint: symbolPaintConfiguration)
    if symbolDrawing == next && currentImage != nil && natural != .zero {
      displayImage(natural)
      return
    }
    drawing.performAsCurrentDrawingAppearance {
      // Opaque template ink preserves the entire mask. Recolor it without
      // keeping another bitmap or asking AppKit to draw the symbol again.
      if let previous = symbolDrawing, previous.paint == nil, next.paint == nil,
        previous.size == size, previous.fit == fit, previous.pointSize == pointSize,
        previous.weight == requestedWeight, previous.scale == displayScale,
        previous.tint?.cgColor.alpha == 1, let tint, let image = currentImage, natural != .zero
      {
        let result = tintedRasterImage(image, tint: tint.cgColor)
        if result !== image {
          symbolDrawing = next
          currentImage = result
          displayImage(natural)
          return
        }
      }
      drawSymbol(name, next)
    }
  }

  private func drawSymbol(_ name: String, _ drawing: SymbolDrawing) {
    let refSize = drawing.size
    let symbolName = name.hasPrefix("sf/") ? String(name.dropFirst(3)) : name
    // Feeding the placed frame into AppKit's measurement can make the next frame grow.
    var cfg = NSImage.SymbolConfiguration(pointSize: drawing.pointSize, weight: drawing.weight)
    let paint = drawing.paint
    if let paint { cfg = cfg.applying(paint) }
    guard
      let img = NSImage(systemSymbolName: symbolName, accessibilityDescription: axLabel)?
        .withSymbolConfiguration(cfg)
    else {
      if currentImage == nil { onNatural?(nil) }
      return
    }
    let targetSize = refSize.width > 1 && refSize.height > 1 ? refSize : img.size
    // Untinted template SF Symbols default to adaptive light/dark foreground ink instead of
    // hard black so they remain legible in dark mode (`Wave 3b Bug #6`).
    let effectiveTint =
      drawing.tint
      ?? (drawing.appearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
        ? NSColor(srgbRed: 0.92, green: 0.93, blue: 0.96, alpha: 1)
        : NSColor(srgbRed: 0.12, green: 0.13, blue: 0.16, alpha: 1))
    if let cg = symbolBitmap(img, size: targetSize, tint: paint == nil ? effectiveTint : nil) {
      symbolDrawing = drawing
      currentImage = cg
      displayImage(img.size)
    } else {
      // Keep the previous pixels visible but retry even if placement is unchanged.
      symbolDrawing = nil
    }
  }

  // The symbol bitmap already fills the layer. Fit the glyph inside it before
  // rasterizing, so a crop only allocates pixels for the visible box.
  private func symbolRect(_ natural: CGSize, in box: CGRect) -> CGRect {
    guard natural.width > 0, natural.height > 0 else { return box }
    let x = box.width / natural.width
    let y = box.height / natural.height
    let factor: CGFloat
    switch fit {
    case 2: factor = min(x, y)
    case 3: factor = max(x, y)
    case 4: factor = 1
    case 5: factor = min(1, x, y)
    default: return box
    }
    let width = natural.width * factor
    let height = natural.height * factor
    return CGRect(x: box.midX - width / 2, y: box.midY - height / 2, width: width, height: height)
  }

  // AppKit can choose a single-resolution bitmap when drawing without a context.
  private func symbolBitmap(_ image: NSImage, size: CGSize, tint: NSColor?) -> CGImage? {
    guard let width = Int(exactly: ceil(size.width * displayScale)),
      let height = Int(exactly: ceil(size.height * displayScale)), width > 0, height > 0,
      let space = CGColorSpace(name: CGColorSpace.sRGB),
      let context = CGContext(
        data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: 0,
        space: space, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
    else { return nil }
    context.scaleBy(x: displayScale, y: displayScale)
    NSGraphicsContext.saveGraphicsState()
    defer { NSGraphicsContext.restoreGraphicsState() }
    NSGraphicsContext.current = NSGraphicsContext(cgContext: context, flipped: false)
    let rect = NSRect(origin: .zero, size: size)
    image.draw(in: symbolRect(image.size, in: rect))
    if let tint {
      context.setBlendMode(.sourceIn)
      context.setFillColor(tint.cgColor)
      context.fill(rect)
    }
    return context.makeImage()
  }

  override func layout() {
    if backdrop != nil && edgeBinding?.isActive != true { remountEdges() }
    super.layout()
    edgeLayers?.layout(self)
    if kind == 2 && !source.isEmpty && bounds.width > 1 && bounds.height > 1
      && (bounds.size != lastSymbolBounds || displayScale != symbolDrawing?.scale)
    {
      renderSymbol(source, tint: tintColor, hintSize: bounds.size)
      return
    }
    if rasterTarget != nil && bounds.width > 0 && bounds.height > 0 { sizeRaster(bounds.size) }
    applyImageLayer()
  }

  func applyBoxChrome(_ paint: ExactScenePaint?, dark: Bool) {
    applySurfacePaint(paint, dark: dark, curve: .circular)
    updateClip()
  }

  private func tintedRasterImage(_ cg: CGImage, tint: CGColor) -> CGImage {
    let w = cg.width
    let h = cg.height
    guard w > 0, h > 0,
      let cs = CGColorSpace(name: CGColorSpace.sRGB),
      let ctx = CGContext(
        data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: 0, space: cs,
        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
    else { return cg }
    let rect = CGRect(x: 0, y: 0, width: w, height: h)
    ctx.draw(cg, in: rect)
    ctx.setBlendMode(.sourceIn)
    ctx.setFillColor(tint)
    ctx.fill(rect)
    return ctx.makeImage() ?? cg
  }

  // Core retires the size on a generation change. Keep valid pixels, but
  // wait for a successful drawing before reporting a replacement's size.
  private func displayImage(_ size: CGSize) {
    if natural != size {
      natural = size
      needsMeasurement = true
    }
    applyImageLayer()
    if needsMeasurement, let onNatural, size.width > 0, size.height > 0 {
      needsMeasurement = false
      onNatural(size)
    }
  }

  private func applyImageLayer() {
    CATransaction.begin()
    CATransaction.setDisableActions(true)
    defer { CATransaction.commit() }
    let scale = displayScale
    if imageLayer.frame != bounds { imageLayer.frame = bounds }
    // The layer already holds the tinted pixels. Layout only changes how they fit.
    if let cg = currentImage, kind != 2, let tint = tintColor?.cgColor {
      if renderedTint != tint || imageLayer.contents == nil {
        let result = tintedRasterImage(cg, tint: tint)
        imageLayer.contents = result
        renderedTint = result === cg ? nil : tint
      }
    } else {
      renderedTint = nil
      if imageLayer.contents as AnyObject? !== currentImage { imageLayer.contents = currentImage }
    }
    let usesCenter =
      fit == 4
      || (fit == 5 && natural.width <= bounds.width && natural.height <= bounds.height)
    // For `.center` (`object-fit: none` or unscaled `scale-down`), keep `contentsScale = 1.0`
    // so 1 image pixel maps 1:1 to 1 CSS point even on Retina 2x displays (`Wave 6b Bug #3`).
    imageLayer.contentsScale = usesCenter && kind != 2 ? 1.0 : scale
    // On a flipped NSView (`layer.isGeometryFlipped == true`), `CALayer.contents` CGImages
    // render upright when `imageLayer.isGeometryFlipped = false` (or inverted if true); explicitly
    // keep `imageLayer.isGeometryFlipped = false` so decoded photos and symbols are right-side-up.
    imageLayer.isGeometryFlipped = false
    switch fit {
    case 2:
      imageLayer.contentsGravity = .resizeAspect
    case 3:
      imageLayer.contentsGravity = .resizeAspectFill
    case 4:
      imageLayer.contentsGravity = .center
    case 5:
      imageLayer.contentsGravity =
        (natural.width <= bounds.width && natural.height <= bounds.height) ? .center : .resizeAspect
    default:
      imageLayer.contentsGravity = .resize
    }
  }

  override func isAccessibilityElement() -> Bool { !axHidden && !axLabel.isEmpty }
  override func accessibilityRole() -> NSAccessibility.Role? { .image }
  override func accessibilityLabel() -> String? { axLabel.isEmpty ? nil : axLabel }
}

@MainActor @inline(__always)
func mountImageEdges<T: NSView>(_: T, _: UInt32) -> (NSView, NSView)? { nil }
