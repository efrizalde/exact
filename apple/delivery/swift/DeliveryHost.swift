import Dispatch
import Foundation

// Products with a synchronous session constructor supply the concrete hook in Links.swift.
@inline(__always) private func deliverySessionRefusal<T>(_ plan: T) -> String? { nil }

/// Coordinates cancellation from `DeliveryHost.close()` into any active `BoundedDeliveryFetcher`.
private final class DeliveryCancelGate: @unchecked Sendable {
  private let lock = NSLock()
  private var closed = false
  private var activeSessions: [ObjectIdentifier: URLSession] = [:]

  var isClosed: Bool {
    lock.lock()
    defer { lock.unlock() }
    return closed
  }

  func register(_ session: URLSession) -> Bool {
    lock.lock()
    defer { lock.unlock() }
    if closed { return false }
    activeSessions[ObjectIdentifier(session)] = session
    return true
  }

  func unregister(_ session: URLSession) {
    lock.lock()
    activeSessions.removeValue(forKey: ObjectIdentifier(session))
    lock.unlock()
  }

  func cancelAll() {
    lock.lock()
    closed = true
    let sessions = Array(activeSessions.values)
    activeSessions.removeAll()
    lock.unlock()
    for s in sessions { s.invalidateAndCancel() }
  }
}

/// Dedicated bounded HTTP/HTTPS fetcher enforcing HTTPS (or literal loopback HTTP for
/// local tests), refusing all redirects, and bounding response bytes as they arrive. A body
/// goes to memory (small metadata) or, chunk by chunk, to a file (blobs).
private final class BoundedDeliveryFetcher: NSObject, URLSessionDataDelegate, @unchecked Sendable {
  private let maxBytes: Int
  private let metadata: Bool
  private let sinkLock = NSLock()
  private var sink: FileHandle?
  private var sinkClosed = false
  private var buffer = Data()
  private var received = 0
  private var failure: Error?
  struct NoMetadata: LocalizedError {
    var errorDescription: String? { "delivery fetch returned HTTP 404" }
  }
  private var finished = false
  private let semaphore = DispatchSemaphore(value: 0)

  private init(maxBytes: Int, sink: FileHandle?) {
    self.maxBytes = maxBytes
    metadata = sink == nil
    self.sink = sink
  }

  /// Close the underlying `FileHandle` exactly once under `sinkLock`, serialized with
  /// delegate chunk writes so a timeout or cancellation never races `sink.write(contentsOf:)`.
  private func closeSinkLocked() throws {
    sinkLock.lock()
    let handle = sink
    let alreadyClosed = sinkClosed
    sink = nil
    sinkClosed = true
    sinkLock.unlock()
    if !alreadyClosed, let handle {
      try handle.close()
    }
  }

  static func validateOriginURL(_ url: URL) throws {
    guard let scheme = url.scheme?.lowercased(), let host = url.host, !host.isEmpty else {
      throw Self.err("invalid delivery origin URL")
    }
    if url.user != nil || url.password != nil || url.query != nil || url.fragment != nil {
      throw Self.err("delivery URL must not contain credentials, query, or fragment")
    }
    if scheme == "https" {
      return
    }
    if scheme == "http" && (host == "127.0.0.1" || host == "::1") {
      return
    }
    throw Self.err("delivery URL must use HTTPS (or literal loopback HTTP for local testing)")
  }

  static func fetch(
    url: URL, maxBytes: Int, timeoutSeconds: TimeInterval = 30,
    cancelGate: DeliveryCancelGate? = nil
  ) throws -> Data {
    try run(
      url: url, maxBytes: maxBytes, sink: nil, timeoutSeconds: timeoutSeconds,
      cancelGate: cancelGate
    ).buffer
  }

  /// Streams a bounded body into a new file at `file`, holding one received chunk at a time.
  static func download(
    url: URL, maxBytes: Int, to file: URL, timeoutSeconds: TimeInterval = 30,
    cancelGate: DeliveryCancelGate? = nil
  ) throws {
    guard FileManager.default.createFile(atPath: file.path, contents: nil) else {
      throw Self.err("cannot create delivery download at \(file.path)")
    }
    let handle = try FileHandle(forWritingTo: file)
    _ = try run(
      url: url, maxBytes: maxBytes, sink: handle, timeoutSeconds: timeoutSeconds,
      cancelGate: cancelGate)
  }

  private static func run(
    url: URL, maxBytes: Int, sink: FileHandle?, timeoutSeconds: TimeInterval,
    cancelGate: DeliveryCancelGate?
  ) throws -> BoundedDeliveryFetcher {
    let delegate = BoundedDeliveryFetcher(maxBytes: maxBytes, sink: sink)
    do {
      if cancelGate?.isClosed == true {
        throw Self.err("delivery host closed")
      }
      try validateOriginURL(url)
      let config = URLSessionConfiguration.ephemeral
      config.timeoutIntervalForRequest = timeoutSeconds
      config.timeoutIntervalForResource = timeoutSeconds
      config.httpShouldSetCookies = false
      config.urlCache = nil
      config.requestCachePolicy = .reloadIgnoringLocalCacheData
      let opQueue = OperationQueue()
      opQueue.maxConcurrentOperationCount = 1
      let session = URLSession(configuration: config, delegate: delegate, delegateQueue: opQueue)
      if let cancelGate, !cancelGate.register(session) {
        session.invalidateAndCancel()
        throw Self.err("delivery host closed")
      }
      defer {
        cancelGate?.unregister(session)
        session.invalidateAndCancel()
      }
      var request = URLRequest(
        url: url, cachePolicy: .reloadIgnoringLocalCacheData, timeoutInterval: timeoutSeconds)
      request.httpMethod = "GET"
      let task = session.dataTask(with: request)
      task.resume()
      if delegate.semaphore.wait(timeout: .now() + timeoutSeconds + 2) == .timedOut {
        task.cancel()
        session.invalidateAndCancel()
        try? delegate.closeSinkLocked()
        throw Self.err("delivery fetch timed out for \(url.absoluteString)")
      }
      session.invalidateAndCancel()
      try delegate.closeSinkLocked()
      if cancelGate?.isClosed == true {
        throw Self.err("delivery host closed")
      }
      if let err = delegate.failure { throw err }
      return delegate
    } catch {
      try? delegate.closeSinkLocked()
      throw error
    }
  }

  func urlSession(
    _ session: URLSession,
    task: URLSessionTask,
    willPerformHTTPRedirection response: HTTPURLResponse,
    newRequest request: URLRequest,
    completionHandler: @escaping (URLRequest?) -> Void
  ) {
    failure = Self.err("delivery fetch refused HTTP redirect (\(response.statusCode))")
    completionHandler(nil)
    task.cancel()
  }

  func urlSession(
    _ session: URLSession,
    dataTask: URLSessionDataTask,
    didReceive response: URLResponse,
    completionHandler: @escaping (URLSession.ResponseDisposition) -> Void
  ) {
    if let http = response as? HTTPURLResponse, http.statusCode != 200 {
      if metadata && http.statusCode == 404 {
        failure = NoMetadata()
      } else {
        failure = Self.err("delivery fetch returned HTTP \(http.statusCode)")
      }
      completionHandler(.cancel)
      return
    }
    if response.expectedContentLength > Int64(maxBytes) {
      failure = Self.err("delivery response exceeds declared byte limit (\(maxBytes))")
      completionHandler(.cancel)
      return
    }
    completionHandler(.allow)
  }

  func urlSession(_ session: URLSession, dataTask: URLSessionDataTask, didReceive data: Data) {
    guard failure == nil else { return }
    if received + data.count > maxBytes {
      failure = Self.err("delivery response body exceeded byte limit (\(maxBytes))")
      dataTask.cancel()
      return
    }
    received += data.count
    sinkLock.lock()
    defer { sinkLock.unlock() }
    guard !sinkClosed else {
      dataTask.cancel()
      return
    }
    guard let sink else {
      buffer.append(data)
      return
    }
    do {
      try sink.write(contentsOf: data)
    } catch {
      failure = Self.err("delivery download write failed: \(error.localizedDescription)")
      dataTask.cancel()
    }
  }

  func urlSession(_ session: URLSession, task: URLSessionTask, didCompleteWithError error: Error?) {
    if failure == nil, let error {
      failure = Self.err("delivery fetch failed: \(error.localizedDescription)")
    }
    if !finished {
      finished = true
      semaphore.signal()
    }
  }

  private static func err(_ msg: String) -> NSError {
    NSError(domain: "ExactDelivery", code: 2, userInfo: [NSLocalizedDescriptionKey: msg])
  }
}

/// Session-owned host for opt-in signed OTA delivery and crash rollback (LLP 1172.014 E1, E3,
/// E4, E5; LLP 1193 D1; P9, P12). Session calls run on its serial queue; network transfers run
/// on a separate queue and take the session queue only for each short staging call, so closing
/// from the main thread never waits on the network. Call `close()` and
/// `notifyFirstPixelAndScheduleHealth()` from the main thread.
public final class DeliveryHost: @unchecked Sendable {
  public static let metadataLimitBytes = 256 * 1024
  private static let stabilityDelaySeconds: TimeInterval = 30.0

  private let queue = DispatchQueue(label: "Exact Delivery")
  private let fetchQueue = DispatchQueue(label: "Exact Delivery Fetch", qos: .utility)
  private let cancelGate = DeliveryCancelGate()
  private var raw: UnsafeMutableRawPointer?
  /// This host's own crash-marker handle; it never refers to `raw`, so a fault path writes it
  /// without the queue, and it is released only when the host is deinitialized.
  private let marker: UnsafeMutableRawPointer?
  /// The configured update origin, checked once after first pixel.
  public let origin: URL?
  enum CheckStatus: Sendable { case idle, checking, current, selected, failed }
  typealias Report = @MainActor @Sendable (CheckStatus, UInt64, Bool) -> Void
  private var observers: [ObjectIdentifier: Report] = [:]
  private var status = CheckStatus.idle
  private var staged = false
  private var checkedLaunch = false
  private var firstPixelRequested = false
  private var healthTimer: DispatchWorkItem?
  public var onError: ((Error) -> Void)?
  /// Called on the transfer queue with each background update check's result.
  public var onUpdate: ((Result<UInt64, Error>) -> Void)?
  /// Runs after a committed demotion, outside the delivery queue. The payload is empty
  /// if the host could not reopen the recovered generation. Carriers must still retire.
  public var onDemoted: ((Data) -> Void)?

  public init(configJSON: Data, priorOsBootId: UInt64 = 0, origin: URL? = nil) throws {
    let h = configJSON.withUnsafeBytes {
      exact_delivery_open_with_prior(
        $0.bindMemory(to: UInt8.self).baseAddress, $0.count, priorOsBootId)
    }
    self.origin = origin
    (raw, marker) = try Self.opened(h)
  }

  public init(
    bootstrapJSON: Data,
    storeRoot: URL,
    embeddedDir: URL,
    embeddedAssetsJSON: Data,
    priorOsBootId: UInt64 = 0,
    origin: URL? = nil
  ) throws {
    let storePath = storeRoot.path
    let embPath = embeddedDir.path
    let h: UnsafeMutableRawPointer? = bootstrapJSON.withUnsafeBytes { bs in
      storePath.utf8CString.withUnsafeBufferPointer { st in
        embPath.utf8CString.withUnsafeBufferPointer { em in
          embeddedAssetsJSON.withUnsafeBytes { ea in
            exact_delivery_open_bootstrap(
              bs.bindMemory(to: UInt8.self).baseAddress,
              bs.count,
              UnsafeRawPointer(st.baseAddress)?.assumingMemoryBound(to: UInt8.self),
              max(0, st.count - 1),
              UnsafeRawPointer(em.baseAddress)?.assumingMemoryBound(to: UInt8.self),
              max(0, em.count - 1),
              ea.bindMemory(to: UInt8.self).baseAddress,
              ea.count,
              priorOsBootId
            )
          }
        }
      }
    }
    self.origin = origin
    (raw, marker) = try Self.opened(h)
  }

  /// Checks a freshly opened handle and retains its crash marker; closes it on refusal.
  private static func opened(_ h: UnsafeMutableRawPointer?) throws -> (
    UnsafeMutableRawPointer, UnsafeMutableRawPointer?
  ) {
    guard let h else { throw Self.err("failed to allocate delivery host") }
    var ptr: UnsafePointer<UInt8>?
    var len = 0
    guard exact_delivery_status(h, &ptr, &len) else {
      let error = lastErr(h)
      exact_delivery_close(h)
      throw error
    }
    return (h, exact_delivery_crash_marker_retain(h))
  }

  /// Opens the bundled `delivery.json` with the asset digests the build recorded in
  /// `delivery-assets.json`, so launch reads no plan bytes to hash them. Throws on any refusal.
  public static func loadBundled(priorOsBootId: UInt64 = 0) throws -> DeliveryHost {
    guard let configURL = Bundle.main.url(forResource: "delivery", withExtension: "json") else {
      throw Self.err("delivery.json missing from application bundle")
    }
    guard let assetsURL = Bundle.main.url(forResource: "delivery-assets", withExtension: "json")
    else {
      throw Self.err("delivery-assets.json missing from application bundle; rebuild it")
    }
    let bootstrapJSON = try Data(contentsOf: configURL)
    let baseDir =
      FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first
      ?? URL(fileURLWithPath: NSTemporaryDirectory(), isDirectory: true)
    #if os(macOS)
      guard let id = Bundle.main.bundleIdentifier, !id.isEmpty else {
        throw Self.err("macOS delivery requires a bundle identifier")
      }
      let container = baseDir.appendingPathComponent(id, isDirectory: true)
    #else
      let container = baseDir
    #endif
    let storeRoot = container.appendingPathComponent("ExactDelivery", isDirectory: true)
    try FileManager.default.createDirectory(at: storeRoot, withIntermediateDirectories: true)
    let config = try JSONSerialization.jsonObject(with: bootstrapJSON) as? [String: Any]
    guard let originText = config?["origin"] as? String, let origin = URL(string: originText)
    else {
      throw Self.err("delivery.json has no origin URL")
    }
    try BoundedDeliveryFetcher.validateOriginURL(origin)
    return try DeliveryHost(
      bootstrapJSON: bootstrapJSON,
      storeRoot: storeRoot,
      embeddedDir: Bundle.main.resourceURL ?? Bundle.main.bundleURL,
      embeddedAssetsJSON: try Data(contentsOf: assetsURL),
      priorOsBootId: priorOsBootId,
      origin: origin
    )
  }

  /// Opens the bundled host for this launch, or logs why it did not open and returns nil so
  /// the app runs its embedded plan (LLP 1172.014 E5).
  public static func launchBundled() -> DeliveryHost? {
    do {
      return try loadBundled()
    } catch {
      NSLog("ExactDelivery: running the embedded release: %@", error.localizedDescription)
      return nil
    }
  }

  /// The host `owner` holds for its session. It hangs off the owner (a session's view), so an
  /// app that never attaches one stores nothing for it.
  public static func attached(to owner: AnyObject) -> DeliveryHost? {
    objc_getAssociatedObject(owner, key) as? DeliveryHost
  }

  public static func attach(_ host: DeliveryHost?, to owner: AnyObject) {
    if let previous = attached(to: owner), previous !== host {
      let id = ObjectIdentifier(owner)
      previous.queue.async { [weak previous] in previous?.observers[id] = nil }
    }
    objc_setAssociatedObject(owner, key, host, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
  }

  /// Closes the host `owner` holds and detaches it.
  public static func detach(from owner: AnyObject) {
    attached(to: owner)?.close()
    attach(nil, to: owner)
  }

  /// Hands the host `owner` holds to `view`, which then reports first pixel and runs the
  /// update check after it.
  public static func transfer(from owner: AnyObject, to view: AnyObject) {
    let host = attached(to: owner)
    attach(nil, to: owner)
    attach(host, to: view)
  }

  /// For an origin product, whose start reads its plan from a file before any view exists: the
  /// host, opened once for `owner` with `open`, stays attached to `owner` until `transfer`; the
  /// active release's `name` is written to `directory` and its path returned. Nil runs the
  /// embedded plan; a refused read or write abandons and detaches the host first.
  public static func originPlanPath(
    attachedTo owner: AnyObject,
    name: String = "origin.plan",
    directory: URL = FileManager.default.temporaryDirectory,
    open: () -> DeliveryHost? = DeliveryHost.launchBundled
  ) -> String? {
    if attached(to: owner) == nil { attach(open(), to: owner) }
    guard let host = attached(to: owner), host.runsStaged,
      let plan = loadPlan(attachedTo: owner, name: name)
    else { return nil }
    let file = directory.appendingPathComponent("ExactDelivery-\(name)")
    do {
      try plan.write(to: file, options: .atomic)
      return file.path
    } catch {
      NSLog("ExactDelivery: running the embedded release: %@", error.localizedDescription)
      do { try host.abandon() } catch {
        NSLog("ExactDelivery: abandon failed: %@", error.localizedDescription)
      }
      detach(from: owner)
      return nil
    }
  }

  private var runsStaged: Bool {
    queue.sync { exact_delivery_is_staged(raw) }
  }

  private static let key = unsafeBitCast(DeliveryHost.self, to: UnsafeRawPointer.self)

  public static func loadPlan(attachedTo owner: AnyObject, name: String = "hello.plan") -> Data? {
    launchAssets(owner, plan: name, names: [name])?[name]
  }

  /// Read both files from the same pin, including after a session refusal.
  public static func loadPlanAndAsset(
    attachedTo owner: AnyObject,
    planName: String = "hello.plan",
    assetName: String
  ) -> (plan: Data, asset: Data)? {
    guard let files = launchAssets(owner, plan: planName, names: [planName, assetName]),
      let plan = files[planName], let asset = files[assetName]
    else { return nil }
    return (plan, asset)
  }

  private static func launchAssets(
    _ owner: AnyObject, plan: String, names: [String]
  ) -> [String: Data]? {
    guard let host = attached(to: owner) else { return nil }
    do {
      return try host.queue.sync {
        guard let h = host.raw else { throw Self.err("delivery host is closed") }
        var files = try readAssets(h, names)
        // Transport, the view and the carrier can all request this launch.
        if host.checkedLaunch { return files }
        while exact_delivery_is_staged(h), let data = files[plan],
          let refusal = deliverySessionRefusal(data)
        {
          NSLog("ExactDelivery: session refused the update: %@", refusal)
          guard exact_delivery_reject_launch(h) else { throw Self.lastErr(h) }
          files = try readAssets(h, names)
        }
        host.checkedLaunch = true
        return files
      }
    } catch {
      NSLog("ExactDelivery: running the embedded release: %@", error.localizedDescription)
      do { try host.abandon() } catch {
        NSLog("ExactDelivery: abandon failed: %@", error.localizedDescription)
      }
      detach(from: owner)
      return nil
    }
  }

  public func statusJSON() throws -> Data {
    try runBytes { exact_delivery_status($0, $1, $2) }
  }

  public func openAsset(_ name: String) throws -> Data {
    var s = name
    return try runBytes { h, p, n in
      s.withUTF8 { exact_delivery_open_asset(h, $0.baseAddress, $0.count, p, n) }
    }
  }

  /// Reads every named asset from the active pinned generation in one serial queue turn,
  /// preventing mid-read demotion from splitting assets across generations.
  public func openAssets(_ names: [String]) throws -> [String: Data] {
    try queue.sync {
      guard let h = raw else { throw Self.err("delivery host is closed") }
      return try Self.readAssets(h, names)
    }
  }

  private static func readAssets(
    _ h: UnsafeMutableRawPointer, _ names: [String]
  ) throws -> [String: Data] {
    var out: [String: Data] = [:]
    out.reserveCapacity(names.count)
    for name in names {
      var s = name
      var ptr: UnsafePointer<UInt8>?
      var len = 0
      let ok = s.withUTF8 { exact_delivery_open_asset(h, $0.baseAddress, $0.count, &ptr, &len) }
      guard ok else { throw Self.lastErr(h) }
      out[name] = (ptr != nil && len > 0) ? Data(bytes: ptr!, count: len) : Data()
    }
    return out
  }

  public func markFirstPixel(nowMs: UInt64) throws {
    try runBool { exact_delivery_mark_first_pixel($0, nowMs) }
  }

  public func markHealthy(nowMs: UInt64) throws {
    try runBool { exact_delivery_mark_healthy($0, nowMs) }
  }

  public func markAbnormalExit(nowMs: UInt64) throws {
    try runBool { exact_delivery_mark_abnormal_exit($0, nowMs) }
  }

  public func markCleanExit() throws {
    try runBool { exact_delivery_mark_clean_exit($0) }
  }

  /// Writes this host's crash marker without waiting on its queue.
  public func markCrashMarker(nowMs: UInt64) -> Bool {
    guard let marker else { return false }
    return exact_delivery_crash_marker_mark(marker, nowMs)
  }

  /// A crash-marker handle for a fault handler that stays valid after this host closes. Write
  /// it with `markCrashMarker(_:nowMs:)`; release it with `releaseCrashMarker(_:)` only after
  /// the handler that writes it is removed.
  public func retainCrashMarker() -> UnsafeMutableRawPointer? {
    queue.sync { raw.flatMap { exact_delivery_crash_marker_retain($0) } }
  }

  public static func markCrashMarker(_ handle: UnsafeRawPointer, nowMs: UInt64) -> Bool {
    exact_delivery_crash_marker_mark(handle, nowMs)
  }

  public static func releaseCrashMarker(_ handle: UnsafeMutableRawPointer) {
    exact_delivery_crash_marker_release(handle)
  }

  public func suspend() throws {
    try runBool { exact_delivery_suspend($0) }
  }

  public func resume() throws {
    try runBool { exact_delivery_resume($0) }
  }

  public func abandon() throws {
    try runBool { exact_delivery_abandon($0) }
  }

  public func reportUnhealthy(_ reason: String, nowMs: UInt64) throws -> Data {
    var s = reason
    var demoted = false
    var result = Data()
    defer { if demoted { onDemoted?(result) } }
    result = try runBytes { h, p, n in
      // A refused report keeps the boot attempt. Quarantine ends it before reopening.
      let pending = exact_delivery_has_boot_attempt(h)
      let ok = s.withUTF8 {
        exact_delivery_report_unhealthy(h, $0.baseAddress, $0.count, nowMs, p, n)
      }
      demoted = pending && !exact_delivery_has_boot_attempt(h)
      return ok
    }
    return result
  }

  public func stageMetadata(metadataJSON: Data, nowUnixSeconds: UInt64) throws -> Data {
    try runBytes { h, p, n in
      metadataJSON.withUnsafeBytes {
        exact_delivery_stage_metadata(
          h, $0.bindMemory(to: UInt8.self).baseAddress, $0.count, nowUnixSeconds, p, n
        )
      }
    }
  }

  /// Streams one declared blob from `fileURL`, verifying its signed length and digest.
  public func stageBlob(
    sequence: UInt64, manifestSha256: String, digestSha256: String, fileURL: URL
  ) throws {
    var m = manifestSha256
    var d = digestSha256
    var path = fileURL.path
    try runBool { h in
      m.withUTF8 { mp in
        d.withUTF8 { dp in
          path.withUTF8 { pp in
            exact_delivery_stage_blob_file(
              h, sequence, mp.baseAddress, mp.count, dp.baseAddress, dp.count, pp.baseAddress,
              pp.count)
          }
        }
      }
    }
  }

  /// Activates against the host clock, which the native side reads after verification.
  public func activate(sequence: UInt64, manifestSha256: String) throws {
    var m = manifestSha256
    try runBool { h in
      m.withUTF8 { mp in
        exact_delivery_activate(h, sequence, mp.baseAddress, mp.count)
      }
    }
  }

  public func applyUpdate(bundleJSON: Data, nowUnixSeconds: UInt64) throws {
    try runBool { h in
      bundleJSON.withUnsafeBytes {
        exact_delivery_apply_update(
          h, $0.bindMemory(to: UInt8.self).baseAddress, $0.count, nowUnixSeconds
        )
      }
    }
  }

  /// Two-phase bounded update on the transfer queue: verifies bounded signed metadata before
  /// streaming only the missing blobs to files under their signed byte limits, then activates
  /// against a freshly sampled host clock.
  public func fetchAndApplyUpdate(
    from metadataURL: URL,
    blobsBaseURL: URL? = nil,
    nowClock: @escaping @Sendable () -> UInt64 = { UInt64(Date().timeIntervalSince1970) },
    completion: @escaping @Sendable (Result<UInt64, Error>) -> Void
  ) {
    fetchQueue.async { [weak self] in
      guard let self else {
        completion(.failure(Self.err("delivery host released")))
        return
      }
      do {
        completion(
          .success(
            try self.fetchAndApply(
              metadataURL: metadataURL, blobsBaseURL: blobsBaseURL, nowClock: nowClock)))
      } catch {
        self.reportError(error)
        completion(.failure(error))
      }
    }
  }

  /// Synchronous bounded two-phase update for tests and background callers.
  public func fetchAndApplyUpdateSync(
    from metadataURL: URL,
    blobsBaseURL: URL? = nil,
    nowUnixSeconds: UInt64
  ) throws -> UInt64 {
    try fetchAndApply(
      metadataURL: metadataURL, blobsBaseURL: blobsBaseURL, nowClock: { nowUnixSeconds })
  }

  /// Each window observes the launch it borrowed. A window opened later receives
  /// the last result even when the automatic check has already completed.
  func observeChecks(_ owner: AnyObject, report: @escaping Report) {
    let id = ObjectIdentifier(owner)
    queue.async { [weak self] in
      guard let self, let h = self.raw, self.observers[id] == nil else { return }
      self.observers[id] = report
      if self.status != .idle {
        self.publish(report, h)
      }
    }
  }

  private func publish(_ report: @escaping Report, _ h: UnsafeMutableRawPointer) {
    let sequence = exact_delivery_launch_sequence(h)
    DispatchQueue.main.async { [status, staged] in report(status, sequence, staged) }
  }

  func checkForUpdate() {
    queue.async { [weak self] in self?.beginCheck() }
  }

  // The first pixel and manual requests share this latch on the delivery queue.
  private func beginCheck() {
    guard firstPixelRequested, status != .checking, let h = raw, let origin else { return }
    status = .checking
    for report in observers.values { publish(report, h) }
    fetchAndApplyUpdate(from: origin) { [weak self] result in
      guard let self else { return }
      self.queue.async { [weak self] in
        guard let self, let h = self.raw else { return }
        switch result {
        case .success(let sequence):
          self.staged = sequence != exact_delivery_launch_sequence(h)
          self.status = self.staged ? .selected : .current
        case .failure(is BoundedDeliveryFetcher.NoMetadata):
          self.status = .current
        case .failure:
          self.status = .failed
        }
        for report in self.observers.values { self.publish(report, h) }
      }
      self.onUpdate?(result)
    }
  }

  /// Marks first pixel once, schedules the 30-second stability mark, and starts one
  /// background update check from the configured origin. Later calls return at once while
  /// a request is in flight or after first pixel has been recorded; a transient failure
  /// clears the latch so a subsequent call retries cleanly.
  public func notifyFirstPixelAndScheduleHealth() {
    let nowMs = DispatchTime.now().uptimeNanoseconds / 1_000_000
    queue.async { [weak self] in
      guard let self, !self.firstPixelRequested, let h = self.raw else { return }
      self.firstPixelRequested = true
      if !exact_delivery_mark_first_pixel(h, nowMs) {
        self.firstPixelRequested = false
        self.reportError(Self.lastErr(h))
        return
      }
      let work = DispatchWorkItem { [weak self] in
        guard let self, let handle = self.raw else { return }
        let healthMs = DispatchTime.now().uptimeNanoseconds / 1_000_000
        if !exact_delivery_mark_healthy(handle, healthMs) {
          self.reportError(Self.lastErr(handle))
        }
      }
      self.healthTimer = work
      self.queue.asyncAfter(deadline: .now() + Self.stabilityDelaySeconds, execute: work)
      self.beginCheck()
    }
  }

  public func close() {
    cancelGate.cancelAll()
    queue.sync {
      healthTimer?.cancel()
      healthTimer = nil
      guard let h = raw else { return }
      raw = nil
      exact_delivery_close(h)
    }
  }

  // ARC gives deinit exclusive access, and deinit runs on this host's queue when a block there
  // drops the last reference, so it never waits on the queue.
  deinit {
    cancelGate.cancelAll()
    healthTimer?.cancel()
    if let h = raw { exact_delivery_close(h) }
    if let marker { exact_delivery_crash_marker_release(marker) }
  }

  private func fetchAndApply(
    metadataURL: URL,
    blobsBaseURL: URL?,
    nowClock: () -> UInt64
  ) throws -> UInt64 {
    guard !cancelGate.isClosed else { throw Self.err("delivery host closed") }
    let metaBytes = try BoundedDeliveryFetcher.fetch(
      url: metadataURL, maxBytes: Self.metadataLimitBytes, cancelGate: cancelGate
    )
    guard !cancelGate.isClosed else { throw Self.err("delivery host closed") }
    let replyData = try stageMetadata(metadataJSON: metaBytes, nowUnixSeconds: nowClock())
    guard
      let obj = try JSONSerialization.jsonObject(with: replyData) as? [String: Any],
      let seq = (obj["sequence"] as? NSNumber)?.uint64Value,
      let manifestSha = obj["manifest_sha256"] as? String,
      let missing = obj["missing_blobs"] as? [[String: Any]]
    else {
      throw Self.err("malformed stage_metadata reply")
    }
    let base =
      blobsBaseURL ?? metadataURL.deletingLastPathComponent().appendingPathComponent("blobs")
    let scratch = FileManager.default.temporaryDirectory.appendingPathComponent(
      "ExactDelivery-\(UUID().uuidString)", isDirectory: true)
    try FileManager.default.createDirectory(at: scratch, withIntermediateDirectories: true)
    defer {
      do { try FileManager.default.removeItem(at: scratch) } catch {
        NSLog("ExactDelivery: download cleanup failed: %@", error.localizedDescription)
      }
    }
    for item in missing {
      guard !cancelGate.isClosed else { throw Self.err("delivery host closed") }
      guard
        let digest = item["sha256"] as? String,
        let declaredBytes = (item["bytes"] as? NSNumber)?.intValue,
        declaredBytes >= 0
      else {
        throw Self.err("malformed missing blob entry")
      }
      let file = scratch.appendingPathComponent(digest)
      try BoundedDeliveryFetcher.download(
        url: base.appendingPathComponent(digest), maxBytes: declaredBytes, to: file,
        cancelGate: cancelGate)
      guard !cancelGate.isClosed else { throw Self.err("delivery host closed") }
      try stageBlob(
        sequence: seq, manifestSha256: manifestSha, digestSha256: digest, fileURL: file)
      try FileManager.default.removeItem(at: file)
    }
    guard !cancelGate.isClosed else { throw Self.err("delivery host closed") }
    try activate(sequence: seq, manifestSha256: manifestSha)
    return seq
  }

  private func reportError(_ error: Error) {
    if let onError {
      onError(error)
    } else {
      NSLog("ExactDelivery error: %@", error.localizedDescription)
    }
  }

  private func runBool(_ op: (UnsafeMutableRawPointer) -> Bool) throws {
    try queue.sync {
      guard let h = raw else { throw Self.err("delivery host is closed") }
      guard op(h) else { throw Self.lastErr(h) }
    }
  }

  private func runBytes(
    _ op: (
      UnsafeMutableRawPointer,
      UnsafeMutablePointer<UnsafePointer<UInt8>?>,
      UnsafeMutablePointer<Int>
    ) -> Bool
  ) throws -> Data {
    try queue.sync {
      guard let h = raw else { throw Self.err("delivery host is closed") }
      var ptr: UnsafePointer<UInt8>?
      var len = 0
      guard op(h, &ptr, &len) else { throw Self.lastErr(h) }
      return ptr.map { Data(bytes: $0, count: len) } ?? Data()
    }
  }

  private static func lastErr(_ h: UnsafeMutableRawPointer) -> NSError {
    var n = 0
    let p = exact_delivery_error(h, &n)
    let msg =
      p.map { String(decoding: UnsafeBufferPointer(start: $0, count: n), as: UTF8.self) }
      ?? "delivery operation failed"
    return err(msg)
  }

  private static func err(_ msg: String) -> NSError {
    NSError(domain: "ExactDelivery", code: 1, userInfo: [NSLocalizedDescriptionKey: msg])
  }
}
