import CryptoKit
import Darwin
import Foundation
import ImageIO
import UIKit

/// Multi-session-safe persistent encoded image disk cache (`LLP 1240.003` D2, `P12`, `P13`).
///
/// Stores each image as one self-describing atomic file `<sha256(url)>.exic` with layout:
/// `[magic "EXIC" (4B) | version=1 (2B) | metaLen (4B) | metaUTF8 | encodedBytes]`.
/// Zero shared mutable index file prevents `--two` / multi-window corruption, supports >4 MiB
/// images (avoiding `URLCache`'s 5% single-entry cap), and strictly enforces RFC 9111
/// (`no-store`, `must-revalidate`, `no-cache`, `Vary: *`, `Age`, `ETag`/`304`,
/// `stale-while-revalidate`).
final class ImageDiskCache: @unchecked Sendable {
  static let encodedLimit = 16 * 1024 * 1024

  struct EntryMeta {
    let url: String
    let etag: String?
    let lastModified: String?
    let storedAtWallMs: Int64
    let maxAgeMs: Int64
    let swrMs: Int64
    let mustRevalidate: Bool
    let noCache: Bool
    let immutable: Bool
    let byteLen: Int
    let policyMaxAgeMs: Int64
    let policySwrMs: Int64
    let staleRemainingMs: Int64

    init(
      url: String,
      etag: String?,
      lastModified: String?,
      storedAtWallMs: Int64,
      maxAgeMs: Int64,
      swrMs: Int64,
      mustRevalidate: Bool,
      noCache: Bool,
      immutable: Bool,
      byteLen: Int,
      policyMaxAgeMs: Int64? = nil,
      policySwrMs: Int64? = nil,
      staleRemainingMs: Int64? = nil
    ) {
      let clampedMaxAge = max(0, maxAgeMs)
      let clampedSwr = max(0, swrMs)
      self.url = url
      self.etag = etag
      self.lastModified = lastModified
      self.storedAtWallMs = storedAtWallMs
      self.maxAgeMs = clampedMaxAge
      self.swrMs = clampedSwr
      self.mustRevalidate = mustRevalidate
      self.noCache = noCache
      self.immutable = immutable
      self.byteLen = byteLen
      self.policyMaxAgeMs = max(0, policyMaxAgeMs ?? clampedMaxAge)
      self.policySwrMs = max(0, policySwrMs ?? clampedSwr)
      if let staleRemainingMs {
        self.staleRemainingMs = max(0, staleRemainingMs)
      } else {
        self.staleRemainingMs =
          clampedSwr > 0 ? ImageDiskCache.saturatingAdd(clampedMaxAge, clampedSwr) : 0
      }
    }
  }

  struct CachedEntry {
    let meta: EntryMeta
    let data: Data
  }

  enum Freshness {
    case fresh
    case staleWhileRevalidate
    case revalidate
    case expired
  }

  private let dir: URL
  private let maxBytes: Int64
  private let io = DispatchQueue(label: "exact.image.disk", qos: .utility)
  private let lookupQueue = DispatchQueue(
    label: "exact.image.lookup", qos: .userInitiated, attributes: .concurrent)
  private let lock = NSLock()
  private var bytesUntilSweep: Int64 = 0
  private var activeLookups = 0
  private var pendingLookups: [(URL, (CachedEntry?) -> Void)] = []
  private let maxConcurrentLookups = 4

  init(
    partition: String = "public",
    maxBytes: Int64 = 128 * 1024 * 1024,
    baseDirectory: URL? = nil
  ) {
    let safePart = Self.sanitizePartition(partition)
    let caches =
      baseDirectory
      ?? FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask).first
      ?? FileManager.default.temporaryDirectory
    self.dir = caches.appendingPathComponent("exact-image-cache", isDirectory: true)
      .appendingPathComponent(safePart, isDirectory: true)
    self.maxBytes = max(1, maxBytes)
    let directory = self.dir
    io.async {
      try? FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
    }
  }

  /// Lock-bounded off-main disk lookup (`LLP 1240.005` D1, `P2`, `P6`).
  /// Caps concurrent disk reads at `maxConcurrentLookups` without blocking GCD threads on semaphores,
  /// and runs `completion` directly on `lookupQueue` so cache-miss callers can start `URLSessionDataTask`
  /// off-main without waiting on the main run loop.
  func lookupAsync(_ url: URL, completion: @escaping (CachedEntry?) -> Void) {
    lock.lock()
    pendingLookups.append((url, completion))
    lock.unlock()
    drainLookups()
  }

  private func drainLookups() {
    while true {
      lock.lock()
      guard activeLookups < maxConcurrentLookups, !pendingLookups.isEmpty else {
        lock.unlock()
        return
      }
      let (url, completion) = pendingLookups.removeFirst()
      activeLookups += 1
      lock.unlock()
      lookupQueue.async { [weak self] in
        guard let self else {
          completion(nil)
          return
        }
        let entry = self.readEntry(url, deferTouch: true)
        completion(entry)
        self.lock.lock()
        self.activeLookups -= 1
        self.lock.unlock()
        self.drainLookups()
      }
    }
  }

  func lookup(_ url: URL) -> CachedEntry? {
    readEntry(url, deferTouch: false)
  }

  private func readEntry(_ url: URL, deferTouch: Bool) -> CachedEntry? {
    let file = entryURL(for: url.absoluteString)
    guard let raw = try? Data(contentsOf: file),
      let entry = Self.decodeExic(raw),
      entry.meta.url == url.absoluteString
    else { return nil }
    // Touch mtime lazily (at most once per 60 s) to minimize flash writes.
    if let attrs = try? FileManager.default.attributesOfItem(atPath: file.path),
      let mtime = attrs[.modificationDate] as? Date,
      Date().timeIntervalSince(mtime) > 60
    {
      if deferTouch {
        io.async {
          try? FileManager.default.setAttributes(
            [.modificationDate: Date()], ofItemAtPath: file.path)
        }
      } else {
        try? FileManager.default.setAttributes(
          [.modificationDate: Date()], ofItemAtPath: file.path)
      }
    }
    return entry
  }

  func cachedByteCount(for url: URL) -> Int? {
    lookup(url)?.data.count
  }

  func freshness(_ meta: EntryMeta, nowWallMs: Int64, inSessionDelivered: Bool) -> Freshness {
    if meta.immutable { return .fresh }
    let (rawDelta, overflow) = nowWallMs.subtractingReportingOverflow(meta.storedAtWallMs)
    // Clamp against backward wall-clock jumps so TTL never extends past maxAgeMs.
    let delta: Int64
    if overflow || rawDelta < 0 {
      delta = Int64.max
    } else {
      delta = rawDelta
    }
    if !meta.noCache && delta < meta.maxAgeMs {
      return .fresh
    }
    if inSessionDelivered && !meta.mustRevalidate && !meta.noCache {
      return .fresh
    }
    if !meta.mustRevalidate && !meta.noCache && meta.staleRemainingMs > 0
      && delta < meta.staleRemainingMs
    {
      return .staleWhileRevalidate
    }
    if meta.etag != nil || meta.lastModified != nil {
      return .revalidate
    }
    return .expired
  }

  func store(
    _ url: URL,
    response: HTTPURLResponse?,
    data: Data,
    nowWallMs: Int64 = Int64(Date().timeIntervalSince1970 * 1000)
  ) {
    guard !data.isEmpty, data.count <= Self.encodedLimit else { return }
    let headers = Self.extractHeaders(response)
    guard
      let meta = Self.parseMeta(
        url: url.absoluteString, headers: headers, byteLen: data.count, nowWallMs: nowWallMs)
    else { return }
    let target = entryURL(for: url.absoluteString)
    io.async { [self] in
      writeAtomic(target: target, meta: meta, body: data)
    }
  }

  func storeSync(
    _ url: URL,
    response: HTTPURLResponse?,
    data: Data,
    nowWallMs: Int64 = Int64(Date().timeIntervalSince1970 * 1000)
  ) {
    store(url, response: response, data: data, nowWallMs: nowWallMs)
    io.sync {}
  }

  func refreshMetadata(
    _ url: URL,
    existing: CachedEntry,
    response: HTTPURLResponse?,
    nowWallMs: Int64 = Int64(Date().timeIntervalSince1970 * 1000)
  ) {
    let headers = Self.extractHeaders(response)
    let target = entryURL(for: url.absoluteString)
    guard
      let merged = Self.parseMeta(
        url: url.absoluteString,
        headers: headers,
        byteLen: existing.data.count,
        nowWallMs: nowWallMs,
        prior: existing.meta)
    else {
      io.async { try? FileManager.default.removeItem(at: target) }
      return
    }
    io.async { [self] in
      writeAtomic(target: target, meta: merged, body: existing.data)
    }
  }

  func remove(_ url: URL) {
    let target = entryURL(for: url.absoluteString)
    io.async { try? FileManager.default.removeItem(at: target) }
  }

  func wipe() {
    let directory = dir
    io.async {
      if let files = try? FileManager.default.contentsOfDirectory(
        at: directory, includingPropertiesForKeys: nil)
      {
        for f in files { try? FileManager.default.removeItem(at: f) }
      }
    }
  }

  func currentDiskUsage() -> Int64 {
    guard
      let files = try? FileManager.default.contentsOfDirectory(
        at: dir, includingPropertiesForKeys: [.fileSizeKey])
    else { return 0 }
    var total: Int64 = 0
    for f in files where f.pathExtension == "exic" {
      let sz = max(0, Int64((try? f.resourceValues(forKeys: [.fileSizeKey]).fileSize) ?? 0))
      total = Self.saturatingAdd(total, sz)
    }
    return total
  }

  private func writeAtomic(target: URL, meta: EntryMeta, body: Data) {
    let payload = Self.encodeExic(meta: meta, body: body)
    let tmp = dir.appendingPathComponent(
      "\(target.lastPathComponent).\(getpid()).\(UUID().uuidString).tmp")
    do {
      try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
      try payload.write(to: tmp)
      guard rename(tmp.path, target.path) == 0 else {
        try? FileManager.default.removeItem(at: tmp)
        return
      }
    } catch {
      try? FileManager.default.removeItem(at: tmp)
      return
    }

    // Charge replacements in full until the next scan reconciles the directory.
    bytesUntilSweep = max(0, bytesUntilSweep - Int64(payload.count))
    guard bytesUntilSweep == 0 else { return }
    guard
      let urls = try? FileManager.default.contentsOfDirectory(
        at: dir, includingPropertiesForKeys: [.fileSizeKey, .contentModificationDateKey])
    else { return }
    var items: [(URL, Int64, Date)] = []
    var total: Int64 = 0
    for u in urls where u.pathExtension == "exic" {
      let rv = try? u.resourceValues(forKeys: [.fileSizeKey, .contentModificationDateKey])
      let sz = max(0, Int64(rv?.fileSize ?? 0))
      let dt = rv?.contentModificationDate ?? .distantPast
      items.append((u, sz, dt))
      total = Self.saturatingAdd(total, sz)
    }
    // Limit the gap between checks for writes by other sessions.
    defer { bytesUntilSweep = min(max(0, maxBytes - total), maxBytes / 8) }
    guard total > maxBytes else { return }
    let target = (maxBytes / 5) * 4 + ((maxBytes % 5) * 4) / 5
    items.sort { $0.2 != $1.2 ? $0.2 < $1.2 : $0.0.lastPathComponent < $1.0.lastPathComponent }
    for (u, sz, _) in items {
      guard total > target else { break }
      if (try? FileManager.default.removeItem(at: u)) != nil {
        total = max(0, total - sz)
      }
    }
  }

  private func entryURL(for urlString: String) -> URL {
    let digest = SHA256.hash(data: Data(urlString.utf8))
    let hex = digest.map { String(format: "%02x", $0) }.joined()
    return dir.appendingPathComponent("\(hex).exic")
  }

  static func sanitizePartition(_ raw: String) -> String {
    let filtered = raw.lowercased().filter {
      ($0 >= "a" && $0 <= "z") || ($0 >= "0" && $0 <= "9") || $0 == "_" || $0 == "-"
    }
    let trimmed = String(filtered.prefix(64))
    return trimmed.isEmpty ? "public" : trimmed
  }

  private static func extractHeaders(_ response: HTTPURLResponse?) -> [(String, String)] {
    guard let fields = response?.allHeaderFields else { return [] }
    return fields.map { (String(describing: $0.key), String(describing: $0.value)) }
  }

  static func parseMeta(
    url: String,
    headers: [(String, String)],
    byteLen: Int,
    nowWallMs: Int64,
    prior: EntryMeta? = nil
  ) -> EntryMeta? {
    var hasCacheControl = false
    var noStore = false
    var ccNoCache = false
    var ccMustRevalidate = false
    var ccImmutable = false
    var ccMaxAgeMs: Int64 = 0
    var ccSwrMs: Int64 = 0
    var ageMs: Int64 = 0
    var etag = prior?.etag
    var lastModified = prior?.lastModified

    for (rawName, rawVal) in headers {
      let k = rawName.lowercased()
      if k == "vary" {
        for tok in rawVal.split(separator: ",") {
          let t = tok.trimmingCharacters(in: .whitespaces).lowercased()
          if t == "*" || t == "authorization" || t == "cookie" {
            return nil
          }
        }
      } else if k == "cache-control" {
        hasCacheControl = true
        for part in rawVal.split(separator: ",") {
          let d = part.trimmingCharacters(in: .whitespaces)
          let dl = d.lowercased()
          if dl == "no-store" {
            noStore = true
          } else if dl == "no-cache" {
            ccNoCache = true
          } else if dl == "must-revalidate" {
            ccMustRevalidate = true
          } else if dl == "immutable" {
            ccImmutable = true
          } else if let eq = d.firstIndex(of: "=") {
            let dk = d[..<eq].trimmingCharacters(in: .whitespaces).lowercased()
            let dv = d[d.index(after: eq)...].trimmingCharacters(
              in: CharacterSet.whitespaces.union(CharacterSet(charactersIn: "\"")))
            if dk == "no-cache" {
              ccNoCache = true
            } else if let ms = parseDeltaSecondsMs(dv) {
              if dk == "max-age" {
                ccMaxAgeMs = ms
              } else if dk == "stale-while-revalidate" {
                ccSwrMs = ms
              }
            }
          }
        }
      } else if k == "age" {
        if let ms = parseDeltaSecondsMs(rawVal.trimmingCharacters(in: .whitespaces)) {
          ageMs = ms
        }
      } else if k == "etag" {
        let t = rawVal.trimmingCharacters(in: .whitespaces)
        if !t.isEmpty { etag = t }
      } else if k == "last-modified" {
        let t = rawVal.trimmingCharacters(in: .whitespaces)
        if !t.isEmpty { lastModified = t }
      }
    }
    if noStore { return nil }
    // RFC 9111 §4.3.4: a 304 response replaces supplied header fields and preserves omitted ones.
    let noCache: Bool
    let mustRevalidate: Bool
    let immutable: Bool
    let policyMaxAgeMs: Int64
    let policySwrMs: Int64
    if let prior, !hasCacheControl {
      noCache = prior.noCache
      mustRevalidate = prior.mustRevalidate
      immutable = prior.immutable
      policyMaxAgeMs = prior.policyMaxAgeMs
      policySwrMs = prior.policySwrMs
    } else {
      noCache = ccNoCache
      mustRevalidate = ccMustRevalidate
      immutable = ccImmutable
      policyMaxAgeMs = ccMaxAgeMs
      policySwrMs = ccSwrMs
    }
    let effectiveMaxAge = saturatingSub(policyMaxAgeMs, ageMs)
    let staleRemaining: Int64
    let effectiveSwr: Int64
    if mustRevalidate || noCache || policySwrMs == 0 {
      staleRemaining = 0
      effectiveSwr = 0
    } else {
      let staleTotal = saturatingAdd(policyMaxAgeMs, policySwrMs)
      staleRemaining = saturatingSub(staleTotal, ageMs)
      effectiveSwr = saturatingSub(staleRemaining, effectiveMaxAge)
    }
    return EntryMeta(
      url: url,
      etag: etag,
      lastModified: lastModified,
      storedAtWallMs: nowWallMs,
      maxAgeMs: effectiveMaxAge,
      swrMs: effectiveSwr,
      mustRevalidate: mustRevalidate,
      noCache: noCache,
      immutable: immutable,
      byteLen: byteLen,
      policyMaxAgeMs: policyMaxAgeMs,
      policySwrMs: policySwrMs,
      staleRemainingMs: staleRemaining)
  }

  private static func parseDeltaSecondsMs(_ s: String) -> Int64? {
    guard !s.isEmpty, s.utf8.allSatisfy({ $0 >= 48 && $0 <= 57 }) else { return nil }
    guard let secs = UInt64(s) else { return Int64.max }
    return saturatingSecondsToMs(secs)
  }

  private static func saturatingAdd(_ a: Int64, _ b: Int64) -> Int64 {
    let (sum, overflow) = a.addingReportingOverflow(b)
    if overflow { return b >= 0 ? Int64.max : Int64.min }
    return sum
  }

  private static func saturatingSub(_ a: Int64, _ b: Int64) -> Int64 {
    if a <= b { return 0 }
    let (diff, overflow) = a.subtractingReportingOverflow(b)
    return overflow ? Int64.max : max(0, diff)
  }

  private static func saturatingSecondsToMs(_ secs: UInt64) -> Int64 {
    let (ms, overflow) = secs.multipliedReportingOverflow(by: 1000)
    if overflow || ms > UInt64(Int64.max) { return Int64.max }
    return Int64(ms)
  }

  private static func encodeExic(meta: EntryMeta, body: Data) -> Data {
    let flags =
      "\(meta.mustRevalidate ? "1" : "0")\(meta.noCache ? "1" : "0")\(meta.immutable ? "1" : "0")"
    let metaStr =
      "\(meta.url)\n\(meta.etag ?? "")\n\(meta.lastModified ?? "")\n\(meta.storedAtWallMs)\n\(meta.maxAgeMs)\n\(meta.swrMs)\n\(flags)\n\(meta.policyMaxAgeMs)\n\(meta.policySwrMs)\n\(meta.staleRemainingMs)"
    let metaBytes = Data(metaStr.utf8)
    var out = Data(capacity: 10 + metaBytes.count + body.count)
    out.append(contentsOf: [0x45, 0x58, 0x49, 0x43])  // "EXIC"
    var ver: UInt16 = 1
    withUnsafeBytes(of: &ver) { out.append(contentsOf: $0) }
    var mlen = UInt32(metaBytes.count).littleEndian
    withUnsafeBytes(of: &mlen) { out.append(contentsOf: $0) }
    out.append(metaBytes)
    out.append(body)
    return out
  }

  static func decodeImage(_ source: CGImageSource?, limit: (CGSize) -> CGFloat) throws
    -> (CGImage, CGSize)
  {
    try ImagePixels.decode(source, limit: limit)
  }

  // Only a bundle lookup can fall back to a named UIKit asset.
  static func decodeAsset(_ name: String, appFile: Bool, bucket: Int) throws -> LoadedImage? {
    func decode(_ source: CGImageSource?) throws -> LoadedImage {
      let (cg, natural) = try decodeImage(source) {
        min(CGFloat(bucket), max($0.width, $0.height))
      }
      return LoadedImage(cg, natural: natural, mode: .automatic)
    }
    if appFile { return try decode(appImageSource(name)) }
    // A computed URL can first become known here. Keep its payload out of asset names and logs.
    let scheme = name.utf8.drop(while: { $0 == UInt8(ascii: " ") }).prefix(5)
    if String(decoding: scheme, as: UTF8.self).lowercased() == "data:" {
      throw URLError(
        .unsupportedURL,
        userInfo: [
          NSLocalizedDescriptionKey:
            "iOS images cannot load data URLs. Use an inline `svg` or a PNG asset."
        ])
    }
    guard let url = Bundle.main.url(forResource: name, withExtension: nil) else { return nil }
    return try? decode(CGImageSourceCreateWithURL(url as CFURL, nil))
  }

  // The host can preview its own files (LLP 1069.002 D7). Paths are literal filesystem
  // components. Split on bytes so a combining mark cannot hide a separator.
  private static func appImageSource(_ name: String) throws -> CGImageSource? {
    let parts = name.utf8.split(separator: UInt8(ascii: "/"), omittingEmptySubsequences: false)
      .map { String(decoding: $0, as: UTF8.self) }
    guard parts.count >= 3, parts[0] == "app:",
      !name.utf8.contains(0), !name.utf8.contains(UInt8(ascii: "\\")),
      !name.utf8.contains(UInt8(ascii: "%")),
      parts.dropFirst(2).allSatisfy({ !$0.isEmpty && $0 != "." && $0 != ".." })
    else { throw CocoaError(.fileReadInvalidFileName) }

    // Resolve the system's /var alias before opening anything inside the container.
    guard let container = realpath(NSHomeDirectory(), nil) else {
      throw NSError(domain: NSPOSIXErrorDomain, code: Int(errno))
    }
    defer { free(container) }
    let home = String(cString: container)
    let root: String
    switch parts[1] {
    case "data": root = home + "/Library/Application Support/data/"
    case "cache": root = home + "/Library/Caches/cache/"
    case "tmp": root = home + "/tmp/"
    default: throw CocoaError(.fileReadInvalidFileName)
    }
    let path = root + parts.dropFirst(2).joined(separator: "/")
    guard let resolved = realpath(path, nil) else {
      throw NSError(domain: NSPOSIXErrorDomain, code: Int(errno))
    }
    defer { free(resolved) }
    guard String(cString: resolved).utf8.starts(with: root.utf8) else {
      throw CocoaError(.fileReadNoPermission)
    }
    // A component can change after realpath. Refuse links throughout the open and pass
    // ImageIO bytes from that descriptor so it never reopens a mutable path.
    let fd = open(path, O_RDONLY | O_CLOEXEC | O_NOFOLLOW_ANY | O_NONBLOCK)
    guard fd >= 0 else { throw NSError(domain: NSPOSIXErrorDomain, code: Int(errno)) }
    let file = FileHandle(fileDescriptor: fd, closeOnDealloc: true)
    defer { try? file.close() }
    var info = stat()
    guard fstat(fd, &info) == 0, info.st_mode & mode_t(S_IFMT) == mode_t(S_IFREG),
      info.st_size > 0, info.st_size <= encodedLimit,
      let data = try file.read(upToCount: Int(info.st_size)), data.count == Int(info.st_size)
    else { throw CocoaError(.fileReadCorruptFile) }
    return CGImageSourceCreateWithData(data as CFData, nil)
  }

  static func decodeRemote(_ data: Data, pixels: CGSize, fit: UInt32, scale: CGFloat) throws
    -> LoadedImage
  {
    let (cg, natural) = try ImagePixels.decode(data, pixels: pixels, fit: fit)
    if fit == 4 {
      let safeScale = (scale.isFinite && scale > 0) ? scale : 1.0
      let boxW = max(1, pixels.width.isFinite ? pixels.width : 1)
      let boxH = max(1, pixels.height.isFinite ? pixels.height : 1)
      let cropW = min(natural.width, boxW)
      let cropH = min(natural.height, boxH)
      let rect = CGRect(
        x: (natural.width - cropW) / 2, y: (natural.height - cropH) / 2,
        width: cropW, height: cropH
      ).integral
      guard rect.width > 0, rect.height > 0, let crop = cg.cropping(to: rect),
        let context = CGContext(
          data: nil, width: max(1, Int(ceil(rect.width))),
          height: max(1, Int(ceil(rect.height))), bitsPerComponent: 8, bytesPerRow: 0,
          space: CGColorSpaceCreateDeviceRGB(),
          bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
      else { throw NSError(domain: "image crop cannot be allocated", code: 1) }
      context.draw(crop, in: CGRect(x: 0, y: 0, width: context.width, height: context.height))
      guard let visible = context.makeImage() else {
        throw NSError(domain: "image crop cannot be retained", code: 1)
      }
      return LoadedImage(visible, natural: natural, mode: .alwaysOriginal, scale: safeScale)
    }
    return LoadedImage(cg, natural: natural, mode: .alwaysOriginal)
  }

  static func makeRequest(_ url: URL, revalidating: CachedEntry? = nil) -> URLRequest {
    var request = URLRequest(url: url, cachePolicy: .reloadIgnoringLocalCacheData)
    request.setValue(
      "image/avif,image/webp,image/png,image/jpeg,*/*;q=0.8", forHTTPHeaderField: "Accept")
    if let rev = revalidating {
      if let etag = rev.meta.etag { request.setValue(etag, forHTTPHeaderField: "If-None-Match") }
      if let lm = rev.meta.lastModified {
        request.setValue(lm, forHTTPHeaderField: "If-Modified-Since")
      }
    }
    return request
  }

  static func decodeExic(_ raw: Data) -> CachedEntry? {
    guard raw.count >= 10,
      raw[0] == 0x45, raw[1] == 0x58, raw[2] == 0x49, raw[3] == 0x43
    else { return nil }
    let ver = UInt16(raw[4]) | (UInt16(raw[5]) << 8)
    guard ver == 1 else { return nil }
    let metaLen =
      Int(raw[6]) | (Int(raw[7]) << 8) | (Int(raw[8]) << 16) | (Int(raw[9]) << 24)
    guard metaLen > 0, 10 + metaLen <= raw.count else { return nil }
    let metaData = raw.subdata(in: 10..<(10 + metaLen))
    guard let metaStr = String(data: metaData, encoding: .utf8) else { return nil }
    let lines = metaStr.split(separator: "\n", omittingEmptySubsequences: false).map(String.init)
    guard lines.count >= 7, lines[6].count >= 3,
      let storedAt = Int64(lines[3]),
      let maxAge = Int64(lines[4]),
      let swr = Int64(lines[5])
    else { return nil }
    let body = raw.subdata(in: (10 + metaLen)..<raw.count)
    let flags = Array(lines[6])
    let clampedMaxAge = max(0, maxAge)
    let clampedSwr = max(0, swr)
    let policyMaxAge = lines.count >= 8 ? max(0, Int64(lines[7]) ?? clampedMaxAge) : clampedMaxAge
    let policySwr = lines.count >= 9 ? max(0, Int64(lines[8]) ?? clampedSwr) : clampedSwr
    let staleRemaining = lines.count >= 10 ? Int64(lines[9]).map { max(0, $0) } : nil
    let meta = EntryMeta(
      url: lines[0],
      etag: lines[1].isEmpty ? nil : lines[1],
      lastModified: lines[2].isEmpty ? nil : lines[2],
      storedAtWallMs: storedAt,
      maxAgeMs: clampedMaxAge,
      swrMs: clampedSwr,
      mustRevalidate: flags[0] == "1",
      noCache: flags[1] == "1",
      immutable: flags[2] == "1",
      byteLen: body.count,
      policyMaxAgeMs: policyMaxAge,
      policySwrMs: policySwr,
      staleRemainingMs: staleRemaining)
    return CachedEntry(meta: meta, data: body)
  }
}
