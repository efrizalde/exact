import CoreGraphics
import Dispatch
import Foundation

/// Session-owned `URLSessionDataDelegate` enforcing unified fail-closed redirect refusal
/// (`LLP 1172.000` E18) and a streaming 16 MiB body ceiling (`E15`) for Apple images (`LLP 1240.003` D1).
final class ImageSessionDelegate: NSObject, URLSessionDataDelegate, @unchecked Sendable {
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

final class NearbyImageInterests {
  private final class Interest {
    var ticket: UUID?
  }
  private let limit = 12
  private var attempted = Set<URL>()
  private var pending: [URL: Interest] = [:]
  var isEmpty: Bool { pending.isEmpty }
  var exhausted: Bool { attempted.count == limit && isEmpty }

  func replace(
    _ urls: [URL], start: ((URL, @escaping () -> Void) -> UUID)?, cancel: (URL, UUID) -> Void
  ) {
    for (url, old) in pending where !urls.contains(url) {
      pending.removeValue(forKey: url)
      if let ticket = old.ticket { cancel(url, ticket) }
    }
    guard let start else { return }
    for url in urls where attempted.count < limit && attempted.insert(url).inserted {
      let interest = Interest()
      pending[url] = interest
      interest.ticket = start(url) { [weak self] in
        self?.pending.removeValue(forKey: url)
      }
    }
  }
}

func nearbyImageURL(_ source: String, from origin: URL) -> URL? {
  guard let url = URL(string: source), url.scheme == "https" || url.scheme == "http",
    url.host != nil, url.scheme == origin.scheme, url.host == origin.host, url.port == origin.port,
    url.user == nil, url.password == nil, origin.user == nil, origin.password == nil
  else { return nil }
  return url
}

/// Viewport priority ranking for image fetches and decodes (`LLP 1240.003` D1).
enum ImagePriority: Int, Comparable {
  case prefetch = 0
  case behind = 1
  case lookahead = 2
  case nearby = 3
  case visible = 4

  static func < (lhs: ImagePriority, rhs: ImagePriority) -> Bool {
    lhs.rawValue < rhs.rawValue
  }

  func canFetch(active: Int, limit: Int, lookahead: Int) -> Bool {
    active < limit
      && (self == .visible || active < lookahead)
  }

  var taskPriority: Float {
    switch self {
    case .nearby: return 0.60
    case .visible: return 0.85
    case .lookahead: return 0.55
    case .behind: return 0.25
    case .prefetch: return 0.10
    }
  }
}

/// Session-owned bounded concurrent priority decode scheduler (`LLP 1240.003` D1, `P12`).
/// Replaces a single serial decode queue with `maxConcurrent` parallel workers while ranking
/// queued jobs by viewport priority (LIFO within equal priority) and skipping cancelled jobs.
final class ImageDecodeScheduler: @unchecked Sendable {
  private struct Job {
    let id: UUID
    var priority: ImagePriority
    var seq: UInt64
    let isCancelled: () -> Bool
    let run: () -> Void
  }

  private let lock = NSLock()
  private let queue = DispatchQueue(
    label: "exact.image.decode", qos: .userInitiated, attributes: .concurrent)
  private var pending: [Job] = []
  private var active = 0
  private var seq: UInt64 = 0
  private(set) var maxConcurrent: Int

  init(maxConcurrent: Int? = nil) {
    let cores = max(2, ProcessInfo.processInfo.activeProcessorCount)
    let defaultCap = min(4, max(2, cores / 2))
    self.maxConcurrent = max(1, maxConcurrent ?? defaultCap)
  }

  func setMaxConcurrent(_ limit: Int) {
    lock.lock()
    maxConcurrent = max(1, limit)
    lock.unlock()
    drain()
  }

  @discardableResult
  func enqueue(
    priority: ImagePriority,
    isCancelled: @escaping () -> Bool = { false },
    work: @escaping () -> Void
  ) -> UUID {
    let id = UUID()
    lock.lock()
    seq &+= 1
    let job = Job(id: id, priority: priority, seq: seq, isCancelled: isCancelled, run: work)
    pending.append(job)
    lock.unlock()
    drain()
    return id
  }

  func cancel(_ id: UUID) {
    lock.lock()
    pending.removeAll { $0.id == id }
    lock.unlock()
  }

  func updatePriority(_ id: UUID, to priority: ImagePriority) {
    lock.lock()
    if let idx = pending.firstIndex(where: { $0.id == id }) {
      pending[idx].priority = priority
      seq &+= 1
      pending[idx].seq = seq
    }
    lock.unlock()
  }

  private func drain() {
    while true {
      lock.lock()
      guard active < maxConcurrent else {
        lock.unlock()
        return
      }
      var bestIdx: Int?
      for i in pending.indices {
        if pending[i].isCancelled() { continue }
        if let cur = bestIdx {
          let a = pending[i]
          let b = pending[cur]
          if a.priority > b.priority || (a.priority == b.priority && a.seq > b.seq) {
            bestIdx = i
          }
        } else {
          bestIdx = i
        }
      }
      // Drop any cancelled jobs encountered when nothing live remains.
      guard let idx = bestIdx else {
        pending.removeAll { $0.isCancelled() }
        lock.unlock()
        return
      }
      let job = pending.remove(at: idx)
      active += 1
      lock.unlock()

      queue.async { [weak self] in
        if !job.isCancelled() {
          job.run()
        }
        guard let self else { return }
        self.lock.lock()
        self.active -= 1
        self.lock.unlock()
        self.drain()
      }
    }
  }
}

/// Pure viewport priority classifier shared by mount and scroll rebalancing (`LLP 1240.005` D2).
func classifyImagePriority(frame: CGRect, contentRect: CGRect, inWindow: Bool) -> ImagePriority {
  guard inWindow else { return .behind }
  if contentRect.insetBy(dx: -40, dy: -40).intersects(frame) { return .visible }
  if contentRect.insetBy(dx: -300, dy: -600).intersects(frame) { return .lookahead }
  return .behind
}

/// Bounded per-session remote image failure backoff (`LLP 1240.005` D2, `P11`, `P12`, `P13`).
/// Records only actual load failures (never cancellations, decoded `status-image` non-2xx replies,
/// or HTTP 200 corrupt-decode replies).
struct ImageFailureBackoff {
  private struct Entry {
    var attempts: Int
    var retryAfter: Double
  }

  private var entries: [URL: Entry] = [:]
  private let cap = 512

  func remainingSeconds(for url: URL, now: Double) -> Double? {
    guard let entry = entries[url] else { return nil }
    let left = entry.retryAfter - now
    return left > 0 ? left : nil
  }

  mutating func recordFailure(for url: URL, statusCode: Int?, now: Double) {
    if entries.count >= cap, entries[url] == nil {
      entries = entries.filter { $0.value.retryAfter > now }
      if entries.count >= cap,
        let oldest = entries.min(by: { $0.value.retryAfter < $1.value.retryAfter })?.key
      {
        entries.removeValue(forKey: oldest)
      }
    }
    let nextAttempts = (entries[url]?.attempts ?? 0) + 1
    let delay: Double
    if statusCode == 404 || statusCode == 410 {
      delay = 30.0
    } else {
      let shift = min(nextAttempts - 1, 4)
      delay = min(30.0, Double(2 << shift))
    }
    entries[url] = Entry(attempts: nextAttempts, retryAfter: now + delay)
  }

  mutating func clear(_ url: URL) {
    entries.removeValue(forKey: url)
  }

  mutating func clearAll() {
    entries.removeAll()
  }
}

/// Parses RFC 9110 `Retry-After` (delta-seconds `1*DIGIT` or HTTP-date) for one-shot transient
/// 503/429 retry. Absent header uses a 0.25 s default; a present empty, malformed, negative, or
/// over-budget header returns `nil` so automatic retries never shorten a server-requested cooldown.
func parseImageRetryAfterDelay(
  header: String?, now: Date = Date(), maxBudgetSeconds: Double = 1.0
) -> Double? {
  guard let header else { return 0.25 }
  let raw = header.trimmingCharacters(in: .whitespacesAndNewlines)
  guard !raw.isEmpty else { return nil }
  if raw.utf8.allSatisfy({ $0 >= 48 && $0 <= 57 }) {
    guard let secs = UInt64(raw), Double(secs) <= maxBudgetSeconds else { return nil }
    return max(0.15, Double(secs))
  }
  let formats = [
    "EEE, dd MMM yyyy HH:mm:ss zzz",
    "EEEE, dd-MMM-yy HH:mm:ss zzz",
    "EEE MMM d HH:mm:ss yyyy",
  ]
  let formatter = DateFormatter()
  formatter.locale = Locale(identifier: "en_US_POSIX")
  formatter.timeZone = TimeZone(secondsFromGMT: 0)
  for fmt in formats {
    formatter.dateFormat = fmt
    if let date = formatter.date(from: raw) {
      let secs = date.timeIntervalSince(now)
      if secs > maxBudgetSeconds { return nil }
      return max(0.15, secs)
    }
  }
  return nil
}

extension ImageLoader.Flight {
  func isCancelled() -> Bool {
    lock.lock()
    defer { lock.unlock() }
    return cancelled
  }

  func currentTrackedPriority() -> ImagePriority {
    lock.lock()
    defer { lock.unlock() }
    return trackedPriority
  }

  func currentRevalidating() -> ImageDiskCache.CachedEntry? {
    lock.lock()
    defer { lock.unlock() }
    return revalidating
  }

  func attachTaskIfLive(
    revalidating: ImageDiskCache.CachedEntry?,
    make: (ImagePriority) -> URLSessionDataTask
  ) -> URLSessionDataTask? {
    lock.lock()
    guard !cancelled else {
      lock.unlock()
      return nil
    }
    let t = make(trackedPriority)
    self.task = t
    self.revalidating = revalidating
    lock.unlock()
    return t
  }

  func clearTask() {
    lock.lock()
    task = nil
    lock.unlock()
  }

  /// Preserves an in-flight download when it has already been dispatched so high-latency /
  /// lossy scroll-past does not cancel and re-download the same URL from scratch.
  /// Bounded by `maxDetached` to keep socket slots free for newly visible rows.
  func shouldPreserveInFlight(activeDetached: Int, maxDetached: Int = 12) -> Bool {
    lock.lock()
    defer { lock.unlock() }
    guard !cancelled, let t = task, t.state == .running else { return false }
    guard activeDetached < maxDetached else { return false }
    return true
  }

  func receivedByteCount() -> Int64 {
    lock.lock()
    defer { lock.unlock() }
    return task?.countOfBytesReceived ?? 0
  }

  func cancelAndTakeTask() -> URLSessionDataTask? {
    lock.lock()
    cancelled = true
    let t = task
    task = nil
    lock.unlock()
    return t
  }
}

extension ImageLoader {
  func detachedFlightCount() -> Int {
    flights.values.reduce(0) { $0 + ($1.detached ? 1 : 0) }
  }

  /// Evicts least-progressed detached background flights when a visible row needs a socket slot.
  func evictDetachedFlightIfNeeded(maxDetached: Int) {
    var detached = flights.filter { $0.value.detached }
    guard detached.count >= maxDetached else { return }
    let victim = detached.min { $0.value.receivedByteCount() < $1.value.receivedByteCount() }
    if let (url, flight) = victim {
      flight.cancelAndTakeTask()?.cancel()
      if let jobId = flight.decodeJobId { scheduler.cancel(jobId) }
      flights.removeValue(forKey: url)
    }
  }

  /// Off-main disk lookup and deadlock-free off-main cache-miss dispatch (`LLP 1240.005` D1).
  func startLookupAndFetch(_ url: URL, _ flight: Flight, inSession: Bool) {
    diskCache.lookupAsync(url) { [weak self, weak flight] disk in
      guard let self, let flight else { return }
      if flight.isCancelled() { return }
      var revalidating: ImageDiskCache.CachedEntry?
      if let disk {
        let nowMs = Int64(Date().timeIntervalSince1970 * 1000)
        switch self.diskCache.freshness(disk.meta, nowWallMs: nowMs, inSessionDelivered: inSession)
        {
        case .fresh:
          DispatchQueue.main.async {
            guard self.flights[url] === flight, !flight.demands.isEmpty else { return }
            flight.fromDisk = true
            flight.data = disk.data
            self.decodeNext(url, flight)
          }
          return
        case .staleWhileRevalidate:
          DispatchQueue.main.async {
            guard self.flights[url] === flight, !flight.demands.isEmpty else { return }
            flight.fromDisk = true
            flight.data = disk.data
            self.decodeNext(url, flight)
            self.revalidateBackground(url, existing: disk)
          }
          return
        case .revalidate:
          revalidating = disk
        case .expired:
          break
        }
      }
      // Queue cache-miss tasks behind a bounded priority gate (`maxConcurrentNetworkFetches`)
      // so off-screen rows never flood URLSession's socket queue ahead of visible rows on
      // high-latency / lossy networks, and cancelling a queued row never hits the server.
      self.enqueueNetworkFetch(url, flight, revalidating: revalidating)
    }
  }

  func enqueueNetworkFetch(
    _ url: URL, _ flight: Flight, revalidating: ImageDiskCache.CachedEntry?
  ) {
    fetchLock.lock()
    if !flight.isCancelled() {
      pendingNetworkFetches.append((url, flight, revalidating))
    }
    fetchLock.unlock()
    drainNetworkFetches()
  }

  func releaseNetworkFetchSlot() {
    fetchLock.lock()
    if activeNetworkFetches > 0 { activeNetworkFetches -= 1 }
    fetchLock.unlock()
    drainNetworkFetches()
  }

  func drainNetworkFetches() {
    while true {
      fetchLock.lock()
      pendingNetworkFetches.removeAll { $0.1.isCancelled() }
      // Break priority ties by the newest queue position.
      guard activeNetworkFetches < maxConcurrentNetworkFetches,
        let (priority, bestIdx) = pendingNetworkFetches.indices.lazy.map({ i in
          (self.pendingNetworkFetches[i].1.currentTrackedPriority(), i)
        }).max(by: <),
        priority.canFetch(
          active: activeNetworkFetches, limit: maxConcurrentNetworkFetches,
          lookahead: maxConcurrentLookaheadFetches)
      else {
        fetchLock.unlock()
        return
      }
      let (url, flight, revalidating) = pendingNetworkFetches.remove(at: bestIdx)
      guard
        let task = flight.attachTaskIfLive(
          revalidating: revalidating,
          make: { prio in
            let t = self.session.dataTask(
              with: ImageDiskCache.makeRequest(url, revalidating: revalidating))
            t.priority = prio.taskPriority
            return t
          })
      else {
        fetchLock.unlock()
        continue
      }
      activeNetworkFetches += 1
      fetchLock.unlock()
      self.recordNetworkRequest(url)
      let started = ProcessInfo.processInfo.systemUptime
      self.delegate.register(task) { [weak self, weak flight] data, response, error in
        let finished = ProcessInfo.processInfo.systemUptime
        self?.releaseNetworkFetchSlot()
        DispatchQueue.main.async {
          guard let self, let flight, self.flights[url] === flight else { return }
          if error == nil, (200..<300).contains(response?.statusCode ?? 0),
            finished - started >= 0.1
          {
            self.slowSite = (url.host, finished + 30)
          }
          self.finishFetch(url, flight, data: data, response: response, error: error)
        }
      }
      task.resume()
    }
  }

  func cachedRemoteLoaded(url: URL, pixels: CGSize, fit: UInt32, scale: CGFloat) -> LoadedImage? {
    dispatchPrecondition(condition: .onQueue(.main))
    return lookupDecoded(remoteCacheKey(url, pixels, fit, scale))
  }

  func cachedAssetLoaded(named name: String, pixels: CGSize) -> LoadedImage? {
    dispatchPrecondition(condition: .onQueue(.main))
    let (cacheKey, _) = assetKey(name, pixels)
    return lookupDecoded(cacheKey)
  }

  func loadRemoteForRaster(
    _ url: URL, pixels: CGSize, fit: UInt32, scale: CGFloat, priority: ImagePriority = .visible,
    done: @escaping (Result<LoadedImage, Error>) -> Void
  ) -> (NSString, UUID)? {
    dispatchPrecondition(condition: .onQueue(.main))
    if let cached = lookupDecoded(remoteCacheKey(url, pixels, fit, scale)) {
      DispatchQueue.main.async { done(.success(cached)) }
      return nil
    }
    let ticket = load(url, pixels: pixels, fit: fit, scale: scale, priority: priority, done: done)
    return ("url:\(url.absoluteString)" as NSString, ticket)
  }

  func cancelRemoteForRaster(_ key: NSString, _ ticket: UUID) -> Bool {
    dispatchPrecondition(condition: .onQueue(.main))
    let raw = key as String
    guard raw.hasPrefix("url:"), let url = URL(string: String(raw.dropFirst(4))) else {
      return false
    }
    cancel(url, ticket)
    return true
  }

  func updateRemotePriorityForRaster(_ key: NSString, _ ticket: UUID, to priority: ImagePriority) {
    dispatchPrecondition(condition: .onQueue(.main))
    let raw = key as String
    guard raw.hasPrefix("url:"), let url = URL(string: String(raw.dropFirst(4))) else {
      return
    }
    updatePriority(url, ticket, to: priority)
  }

  /// Schedules a single bounded retry for transient HTTP 503/429 failures after establishing that
  /// no decodable image body was returned (preserving `/status-image` non-2xx image bodies) and
  /// honoring `Retry-After` (returning `false` if the server asks to wait longer than our 1 s cap).
  func scheduleTransientRetryIfEligible(
    _ url: URL, _ flight: Flight, statusCode: Int, response: HTTPURLResponse?
  ) -> Bool {
    guard statusCode == 503 || statusCode == 429,
      flight.retryCount == 0,
      self.flights[url] === flight,
      !flight.demands.isEmpty,
      !flight.isCancelled()
    else { return false }
    guard
      let delay = parseImageRetryAfterDelay(
        header: response?.value(forHTTPHeaderField: "Retry-After"))
    else { return false }
    flight.retryCount += 1
    flight.clearTask()
    flight.data = nil
    flight.response = nil
    flight.statusError = nil
    flight.fromDisk = false
    DispatchQueue.main.asyncAfter(deadline: .now() + delay) { [weak self, weak flight] in
      guard let self, let flight, self.flights[url] === flight, !flight.demands.isEmpty,
        !flight.isCancelled()
      else { return }
      self.startLookupAndFetch(url, flight, inSession: flight.inSession)
    }
    return true
  }

  func finishFetch(
    _ url: URL, _ flight: Flight, data: Data?, response: HTTPURLResponse?, error: Error?
  ) {
    let status = response?.statusCode ?? 200
    if status == 304, let rev = flight.currentRevalidating() {
      self.diskCache.refreshMetadata(url, existing: rev, response: response)
      self.failureBackoff.clear(url)
      flight.fromDisk = true
      flight.statusError = nil
      flight.data = rev.data
      self.decodeNext(url, flight)
      return
    }
    flight.response = response
    flight.statusError =
      (200..<300).contains(status) ? nil : NSError(domain: "image HTTP \(status)", code: status)
    if error == nil, data?.isEmpty ?? true,
      scheduleTransientRetryIfEligible(url, flight, statusCode: status, response: response)
    {
      return
    }
    guard error == nil, let data = data else {
      let isCancelled =
        (error as? URLError)?.code == .cancelled
        || (error as NSError?)?.code == NSURLErrorCancelled
      if self.backoffEnabled && !isCancelled {
        self.failureBackoff.recordFailure(
          for: url, statusCode: response?.statusCode, now: ProcessInfo.processInfo.systemUptime)
      }
      self.flights.removeValue(forKey: url)
      flight.demands.values.forEach {
        $0.done(
          .failure(
            error ?? flight.statusError ?? NSError(domain: "image has no bytes", code: 1)))
      }
      return
    }
    flight.data = data
    self.decodeNext(url, flight)
  }

  func clearFailureBackoff() {
    dispatchPrecondition(condition: .onQueue(.main))
    failureBackoff.clearAll()
  }

  func prefetch(_ urls: [URL], priority: ImagePriority = .prefetch) {
    dispatchPrecondition(condition: .onQueue(.main))
    let now = ProcessInfo.processInfo.systemUptime
    for url in urls {
      if flights[url] != nil || prefetching.contains(url) { continue }
      if backoffEnabled, failureBackoff.remainingSeconds(for: url, now: now) != nil { continue }
      prefetching.insert(url)
      diskCache.lookupAsync(url) { [weak self] existing in
        guard let self else { return }
        var revalidating: ImageDiskCache.CachedEntry?
        if let existing {
          let nowMs = Int64(Date().timeIntervalSince1970 * 1000)
          switch self.diskCache.freshness(
            existing.meta, nowWallMs: nowMs, inSessionDelivered: false)
          {
          case .fresh:
            DispatchQueue.main.async { self.prefetching.remove(url) }
            return
          case .staleWhileRevalidate, .revalidate:
            revalidating = existing
          case .expired:
            break
          }
        }
        let task = self.session.dataTask(
          with: ImageDiskCache.makeRequest(url, revalidating: revalidating))
        task.priority = priority.taskPriority
        self.delegate.register(task) { [weak self] data, response, error in
          guard let self else { return }
          defer { DispatchQueue.main.async { self.prefetching.remove(url) } }
          guard error == nil, let http = response else { return }
          if http.statusCode == 304, let rev = revalidating {
            self.diskCache.refreshMetadata(url, existing: rev, response: http)
            return
          }
          guard let data, !data.isEmpty, (200..<300).contains(http.statusCode) else { return }
          self.scheduler.enqueue(priority: priority) {
            if (try? Self.decode(data, pixels: CGSize(width: 64, height: 64), fit: 2, scale: 1))
              != nil
            {
              self.diskCache.store(url, response: http, data: data)
            }
          }
        }
        task.resume()
      }
    }
  }

  func revalidateBackground(_ url: URL, existing: ImageDiskCache.CachedEntry) {
    let task = session.dataTask(with: ImageDiskCache.makeRequest(url, revalidating: existing))
    task.priority = ImagePriority.prefetch.taskPriority
    delegate.register(task) { [weak self] data, response, error in
      guard let self, error == nil, let http = response else { return }
      if http.statusCode == 304 {
        self.diskCache.refreshMetadata(url, existing: existing, response: http)
      } else if (200..<300).contains(http.statusCode), let data, !data.isEmpty {
        self.scheduler.enqueue(priority: .prefetch) {
          if (try? Self.decode(data, pixels: CGSize(width: 64, height: 64), fit: 2, scale: 1))
            != nil
          {
            self.diskCache.store(url, response: http, data: data)
          }
        }
      }
    }
    task.resume()
  }

  func updatePriority(_ url: URL, _ ticket: UUID, to priority: ImagePriority) {
    dispatchPrecondition(condition: .onQueue(.main))
    guard let flight = flights[url], let demand = flight.demands[ticket],
      demand.priority != priority
    else { return }
    flight.demands[ticket]?.priority = priority
    refreshPriority(flight)
  }
}
