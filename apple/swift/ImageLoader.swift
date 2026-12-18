import UIKit

final class LoadedImage {
  let image: UIImage
  let natural: CGSize
  let decodedOnMain = Thread.isMainThread
  init(_ cg: CGImage, natural: CGSize, mode: UIImage.RenderingMode, scale: CGFloat? = nil) {
    let scale = scale ?? CGFloat(cg.width) / natural.width
    image = UIImage(cgImage: cg, scale: scale, orientation: .up).withRenderingMode(mode)
    self.natural = natural
  }
  var bytes: Int { image.cgImage.map { $0.bytesPerRow * $0.height } ?? 0 }
}

// URLSession + ImageDiskCache own encoded bytes; bounded concurrent priority scheduler owns decodes.
final class ImageLoader {
  struct Demand {
    let pixels: CGSize
    let fit: UInt32
    let scale: CGFloat
    var priority: ImagePriority
    let done: (Result<LoadedImage, Error>) -> Void
  }
  // A flight stays registered through its decodes and a same-turn gap between waiters.
  final class Flight {
    let lock = NSLock()
    var task: URLSessionDataTask?, cancelled = false, trackedPriority: ImagePriority = .visible
    var demands: [UUID: Demand] = [:], decodeJobId: UUID?
    var data: Data?, statusError: Error?, response: HTTPURLResponse?, decoding = false
    var fromDisk = false, cancellationPosted = false
    var revalidating: ImageDiskCache.CachedEntry?
    var retryCount = 0
    var inSession = false
    var detached = false
    var lastCacheDemand: (pixels: CGSize, fit: UInt32, scale: CGFloat)?
  }
  let session: URLSession
  let diskCache: ImageDiskCache
  let delegate: ImageSessionDelegate
  let scheduler: ImageDecodeScheduler
  let backoffEnabled: Bool
  var slowSite: (host: String?, deadline: TimeInterval)?
  let nearby = NearbyImageInterests()
  var lastLookahead: (list: UInt32, revision: UInt64, forward: Bool)?
  var flights: [URL: Flight] = [:]
  var prefetching: Set<URL> = []
  let fetchLock = NSLock()
  var activeNetworkFetches = 0
  var pendingNetworkFetches: [(URL, Flight, ImageDiskCache.CachedEntry?)] = []
  let maxConcurrentNetworkFetches = 24
  let maxConcurrentLookaheadFetches = 6
  private var assetFlights:
    [NSString: (jobId: UUID, waiters: [UUID: (Result<LoadedImage, Error>) -> Void])] = [:]
  var failureBackoff = ImageFailureBackoff()
  var priorityRebalancePending = false
  private var delivered: NSMutableSet?
  private var decoded: [NSString: LoadedImage] = [:]
  private var decodedOrder: [NSString] = []
  private(set) var decodedBytes = 0
  private var memoryObserver: NSObjectProtocol?
  private var foregroundObserver: NSObjectProtocol?
  private(set) var decodedLimit: Int
  private func remember(_ image: LoadedImage, _ key: NSString) {
    if let old = decoded.removeValue(forKey: key) {
      decodedBytes -= old.bytes
      decodedOrder.removeAll { $0 == key }
    }
    guard image.bytes <= decodedLimit else { return }
    while decodedBytes + image.bytes > decodedLimit, !decodedOrder.isEmpty {
      if let old = decoded.removeValue(forKey: decodedOrder.removeFirst()) {
        decodedBytes -= old.bytes
      }
    }
    decoded[key] = image
    decodedOrder.append(key)
    decodedBytes += image.bytes
  }
  private func touch(_ key: NSString) {
    if let idx = decodedOrder.firstIndex(of: key), idx + 1 < decodedOrder.count {
      decodedOrder.remove(at: idx)
      decodedOrder.append(key)
    }
  }
  func setDecodedLimit(_ bytes: Int) {
    dispatchPrecondition(condition: .onQueue(.main))
    decodedLimit = max(1, bytes)
    trimDecodedCache(to: decodedLimit)
  }
  func trimDecodedCache(to targetBytes: Int) {
    dispatchPrecondition(condition: .onQueue(.main))
    let limit = max(0, targetBytes)
    while decodedBytes > limit, !decodedOrder.isEmpty {
      if let old = decoded.removeValue(forKey: decodedOrder.removeFirst()) {
        decodedBytes -= old.bytes
      }
    }
  }
  func lookupDecoded(_ key: NSString) -> LoadedImage? {
    guard let cached = decoded[key] else { return nil }
    touch(key)
    return cached
  }
  func remoteCacheKey(_ url: URL, _ pixels: CGSize, _ fit: UInt32, _ scale: CGFloat) -> NSString {
    key(url, pixels, fit, scale)
  }
  // The cache and a flight's coalesced decode share this key; a backing at one display scale is not another's.
  private func key(_ url: URL, _ pixels: CGSize, _ fit: UInt32, _ scale: CGFloat) -> NSString {
    return "\(url.absoluteString):\(pixels.width)x\(pixels.height):\(fit):\(scale)" as NSString
  }
  private func key(_ url: URL, _ demand: Demand) -> NSString {
    key(url, demand.pixels, demand.fit, demand.scale)
  }
  #if DEVELOPMENT
    var beforeDecode: ((URL) -> Void)?
    private(set) var decodes = 0
    private(set) var requests = 0
    private(set) var requestCounts: [String: Int] = [:]
    private(set) var decodeMain = false
    private let statsLock = NSLock()
  #endif
  func recordNetworkRequest(_ url: URL) {
    #if DEVELOPMENT
      statsLock.lock()
      requests += 1
      requestCounts[url.absoluteString, default: 0] += 1
      statsLock.unlock()
    #endif
  }
  func cachedAssetImage(named name: String, pixels: CGSize) -> CGImage? {
    dispatchPrecondition(condition: .onQueue(.main))
    let (cacheKey, _) = assetKey(name, pixels)
    return lookupDecoded(cacheKey)?.image.cgImage
  }
  func assetKey(_ name: String, _ pixels: CGSize) -> (NSString, Int) {
    let styleRaw = UITraitCollection.current.userInterfaceStyle.rawValue
    let rawMax = max(1, Int(ceil(max(pixels.width, pixels.height))))
    let bucket = rawMax <= 128 ? 128 : (rawMax <= 384 ? 384 : 768)
    return ("asset:\(name):\(bucket):\(styleRaw)" as NSString, bucket)
  }
  init(
    decodedLimit: Int = 32 * 1024 * 1024,
    partition: String = "public",
    maxConcurrentDecodes: Int? = nil,
    backoffEnabled: Bool = true
  ) {
    precondition(decodedLimit > 0)
    self.decodedLimit =
      decodedLimit == 32 * 1024 * 1024 && UIScreen.main.bounds.width >= 700
      ? 48 * 1024 * 1024 : decodedLimit
    self.backoffEnabled = backoffEnabled
    self.diskCache = ImageDiskCache(partition: partition)
    self.scheduler = ImageDecodeScheduler(maxConcurrent: maxConcurrentDecodes)
    let del = ImageSessionDelegate(maxBytes: ImageDiskCache.encodedLimit)
    self.delegate = del
    let config = URLSessionConfiguration.ephemeral
    config.urlCache = nil
    config.httpCookieStorage = nil
    config.urlCredentialStorage = nil
    config.requestCachePolicy = .reloadIgnoringLocalCacheData
    config.timeoutIntervalForRequest = 20
    config.timeoutIntervalForResource = 60
    config.httpMaximumConnectionsPerHost = 12
    // Cap concurrent remote network tasks in flight inside URLSession so off-screen lookahead
    // rows don't flood the server queue ahead of visible rows on choppy LTE.
    session = URLSession(configuration: config, delegate: del, delegateQueue: nil)
    memoryObserver = NotificationCenter.default.addObserver(
      forName: UIApplication.didReceiveMemoryWarningNotification,
      object: nil, queue: .main
    ) { [weak self] _ in self?.trimDecodedCache(to: 0) }
    foregroundObserver = NotificationCenter.default.addObserver(
      forName: UIApplication.willEnterForegroundNotification,
      object: nil, queue: .main
    ) { [weak self] _ in self?.clearFailureBackoff() }
  }
  deinit {
    memoryObserver.map(NotificationCenter.default.removeObserver)
    foregroundObserver.map(NotificationCenter.default.removeObserver)
    session.invalidateAndCancel()
  }
  @discardableResult func load(
    _ url: URL, pixels: CGSize, fit: UInt32, scale: CGFloat = 1,
    priority: ImagePriority = .visible,
    done: @escaping (Result<LoadedImage, Error>) -> Void
  ) -> UUID {
    dispatchPrecondition(condition: .onQueue(.main))
    let ticket = UUID()
    let demand = Demand(pixels: pixels, fit: fit, scale: scale, priority: priority, done: done)
    let cacheKey = key(url, demand)
    if let cached = lookupDecoded(cacheKey) {
      done(.success(cached))
      return ticket
    }
    if let flight = flights[url] {
      flight.detached = false
      flight.lastCacheDemand = (pixels, fit, scale)
      flight.demands[ticket] = demand
      refreshPriority(flight)
      decodeNext(url, flight)
      return ticket
    }
    if backoffEnabled,
      let wait = failureBackoff.remainingSeconds(
        for: url, now: ProcessInfo.processInfo.systemUptime)
    {
      DispatchQueue.main.async {
        done(.failure(NSError(domain: "image backoff (\(Int(ceil(wait)))s)", code: 503)))
      }
      return ticket
    }
    if priority >= .visible {
      evictDetachedFlightIfNeeded(maxDetached: 12)
    }
    let flight = Flight()
    flight.trackedPriority = priority
    flight.inSession = delivered?.contains(url as NSURL) == true
    flight.lastCacheDemand = (pixels, fit, scale)
    flight.demands[ticket] = demand
    flights[url] = flight
    beforeLookup(url)
    startLookupAndFetch(url, flight, inSession: flight.inSession)
    return ticket
  }
  private func beforeLookup(_ url: URL) {
    let _ = url
  }
  // One decode per key at a time: picks the highest-priority pending demand first (`LLP 1240.003` D1).
  func decodeNext(_ url: URL, _ flight: Flight) {
    guard flights[url] === flight, !flight.decoding, let data = flight.data else { return }
    if flight.demands.isEmpty {
      if flight.detached, flight.statusError == nil, !flight.fromDisk,
        let cached = flight.lastCacheDemand
      {
        flight.detached = false
        flight.decoding = true
        let response = flight.response
        let cacheKey = self.key(url, cached.pixels, cached.fit, cached.scale)
        flight.decodeJobId = scheduler.enqueue(priority: .prefetch) {
          let result = Result {
            try Self.decode(data, pixels: cached.pixels, fit: cached.fit, scale: cached.scale)
          }
          if case .success = result {
            self.diskCache.store(url, response: response, data: data)
          }
          DispatchQueue.main.async {
            flight.decoding = false
            flight.decodeJobId = nil
            if case .success(let loaded) = result {
              self.failureBackoff.clear(url)
              self.remember(loaded, cacheKey)
              if (self.delivered?.count ?? 0) < 1024 {
                self.rememberDelivery(url)
              }
            }
            self.decodeNext(url, flight)
          }
        }
        return
      }
      if !flight.cancellationPosted { flights.removeValue(forKey: url) }
      return
    }
    flight.decoding = true
    #if DEVELOPMENT
      beforeDecode?(url)
    #endif
    guard let first = flight.demands.values.max(by: { $0.priority < $1.priority }) else {
      flight.decoding = false
      return
    }
    let key = self.key(url, first)
    let statusError = flight.statusError
    let priority = first.priority
    let fromDisk = flight.fromDisk
    let response = flight.response
    let work = {
      let result = Result {
        try Self.decode(data, pixels: first.pixels, fit: first.fit, scale: first.scale)
      }.mapError { statusError ?? $0 }
      if !fromDisk, statusError == nil, case .success = result {
        self.diskCache.store(url, response: response, data: data)
      }
      DispatchQueue.main.async {
        flight.decoding = false
        flight.decodeJobId = nil
        let tickets = flight.demands.compactMap { ticket, demand in
          self.key(url, demand) == key ? ticket : nil
        }
        // Waiters that all cancelled during the decode leave nothing in the cache.
        if !tickets.isEmpty {
          let accepted = result
          #if DEVELOPMENT
            if case .success(let image) = accepted {
              self.decodeMain = self.decodeMain || image.decodedOnMain
            }
          #endif
          if case .success(let loaded) = accepted {
            self.failureBackoff.clear(url)
            self.remember(loaded, key)
            // Further URLs use normal HTTP freshness after decoded eviction.
            if statusError == nil, (self.delivered?.count ?? 0) < 1024 {
              self.rememberDelivery(url)
            }
          } else if let err = statusError {
            if self.scheduleTransientRetryIfEligible(
              url, flight, statusCode: (err as NSError).code, response: response)
            {
              return
            }
            if self.backoffEnabled {
              self.failureBackoff.recordFailure(
                for: url, statusCode: (err as NSError).code,
                now: ProcessInfo.processInfo.systemUptime)
            }
          }
          for ticket in tickets { flight.demands.removeValue(forKey: ticket)?.done(accepted) }
        }
        self.decodeNext(url, flight)
      }
    }
    #if DEVELOPMENT
      decodes += 1
    #endif
    flight.decodeJobId = scheduler.enqueue(priority: priority, work: work)
  }
  func refreshPriority(_ flight: Flight) {
    let nextPriority = flight.demands.values.lazy.map(\.priority).max() ?? .prefetch
    flight.lock.lock()
    let promoted = nextPriority >= .nearby && nextPriority > flight.trackedPriority
    flight.trackedPriority = nextPriority
    let task = flight.task
    flight.lock.unlock()
    task?.priority = nextPriority.taskPriority
    // A promotion can open a slot without waiting for a fetch to finish.
    if promoted && task == nil {
      DispatchQueue.global(qos: .userInitiated).async { [weak self] in self?.drainNetworkFetches() }
    }
    if let jobId = flight.decodeJobId {
      scheduler.updatePriority(jobId, to: nextPriority)
    }
  }
  func cancel(_ url: URL, _ ticket: UUID) {
    dispatchPrecondition(condition: .onQueue(.main))
    guard let flight = flights[url], let demand = flight.demands.removeValue(forKey: ticket) else {
      return
    }
    if !flight.demands.isEmpty {
      refreshPriority(flight)
      return
    }
    let speculative = demand.priority == .nearby
    guard !flight.cancellationPosted else { return }
    flight.cancellationPosted = true
    DispatchQueue.main.async { [weak self, weak flight] in
      guard let self, let flight, self.flights[url] === flight else { return }
      flight.cancellationPosted = false
      if flight.demands.isEmpty {
        if !speculative && flight.shouldPreserveInFlight(activeDetached: self.detachedFlightCount())
        {
          flight.detached = true
          refreshPriority(flight)
          return
        }
        flight.cancelAndTakeTask()?.cancel()
        if let jobId = flight.decodeJobId { self.scheduler.cancel(jobId) }
        self.flights.removeValue(forKey: url)
      }
    }
  }
  private func rememberDelivery(_ url: URL) {
    let delivered = delivered ?? NSMutableSet()
    delivered.add(url as NSURL)
    self.delivered = delivered
  }
  // UIKit permits off-main named asset lookup on iOS 9 and later. Immutable images are safe on any thread.
  // https://developer.apple.com/documentation/uikit/uiimage/init(named:)
  @discardableResult func loadAsset(
    _ name: String, pixels: CGSize, priority: ImagePriority = .visible,
    done: @escaping (Result<LoadedImage, Error>) -> Void
  ) -> (NSString, UUID)? {
    dispatchPrecondition(condition: .onQueue(.main))
    let (cacheKey, maxBucket) = assetKey(name, pixels)
    let appFile = name.utf8.starts(with: "app:/".utf8)
    if !appFile {
      if let cached = lookupDecoded(cacheKey) {
        done(.success(cached))
        return nil
      }
    }
    let ticket = UUID()
    // A replacement may arrive even while an earlier read of the same path is in flight.
    let flightKey = appFile ? ticket.uuidString as NSString : cacheKey
    if var existing = assetFlights[flightKey] {
      existing.waiters[ticket] = done
      assetFlights[flightKey] = existing
      scheduler.updatePriority(existing.jobId, to: priority)
      return (flightKey, ticket)
    }
    let traits = UITraitCollection.current
    let jobId = scheduler.enqueue(priority: priority) { [weak self] in
      let result: Result<LoadedImage, Error> = Result {
        if let loaded = try ImageDiskCache.decodeAsset(name, appFile: appFile, bucket: maxBucket) {
          return loaded
        }
        guard let image = UIImage(named: name, in: .main, compatibleWith: traits) else {
          throw NSError(domain: "bundled image \(name) is missing", code: 1)
        }
        let natW = image.size.width * image.scale
        let natH = image.size.height * image.scale
        let scale = min(1.0, max(pixels.width / max(1, natW), pixels.height / max(1, natH)))
        let target = CGSize(
          width: max(1, (natW * scale).rounded()),
          height: max(1, (natH * scale).rounded()))
        guard let prepared = image.preparingThumbnail(of: target), let cg = prepared.cgImage else {
          throw NSError(domain: "bundled image \(name) is missing", code: 1)
        }
        return LoadedImage(cg, natural: image.size, mode: image.renderingMode)
      }
      DispatchQueue.main.async {
        guard let self else { return }
        if !appFile, case .success(let loaded) = result {
          // Always cache completed bundled-asset decodes even if scrolling outpaced the waiter,
          // so subsequent rows referencing the same bundled JPEG hit cache immediately.
          self.remember(loaded, cacheKey)
        }
        guard let entry = self.assetFlights.removeValue(forKey: flightKey) else { return }
        for waiter in entry.waiters.values { waiter(result) }
      }
    }
    assetFlights[flightKey] = (jobId, [ticket: done])
    return (flightKey, ticket)
  }
  func cancelAsset(_ key: NSString, _ ticket: UUID) {
    dispatchPrecondition(condition: .onQueue(.main))
    guard var entry = assetFlights[key], entry.waiters.removeValue(forKey: ticket) != nil else {
      return
    }
    if entry.waiters.isEmpty {
      assetFlights.removeValue(forKey: key)
      scheduler.cancel(entry.jobId)
    } else {
      assetFlights[key] = entry
    }
  }
  static func decode(_ data: Data, pixels: CGSize, fit: UInt32, scale: CGFloat) throws
    -> LoadedImage
  {
    try ImageDiskCache.decodeRemote(data, pixels: pixels, fit: fit, scale: scale)
  }
}
