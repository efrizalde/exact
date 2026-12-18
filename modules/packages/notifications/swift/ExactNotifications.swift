// ExactNotifications: iOS Swift 6 local reminders & tap-to-URL adapter for
// `@exact/notifications` (`local` Beta slice, LLP 1209.003 D1/D2, LLP 1172.008 E2/E9).
// Session-scoped (zero process-wide mutable state, P12); one cooperative forwarding delegate
// per notification center chains to the app's prior delegate (never replaces
// UIApplication.delegate).

import ExactModules
import Foundation
import UserNotifications

public struct ExactLocalReminder: Sendable, Equatable {
  public let id: String
  public let title: String
  public let body: String
  public let delaySeconds: TimeInterval?
  public let repeats: Bool
  public let tapUrl: String?

  public init(
    id: String,
    title: String,
    body: String,
    delaySeconds: TimeInterval? = nil,
    repeats: Bool = false,
    tapUrl: String? = nil
  ) {
    self.id = id
    self.title = title
    self.body = body
    self.delaySeconds = delaySeconds
    self.repeats = repeats
    self.tapUrl = tapUrl
  }
}

public struct ExactNotificationTap: Sendable, Equatable {
  public let notificationId: String
  public let actionId: String
  public let tapUrl: String?

  public init(notificationId: String, actionId: String, tapUrl: String?) {
    self.notificationId = notificationId
    self.actionId = actionId
    self.tapUrl = tapUrl
  }
}

/// Validates tap-to-URL payloads against session-scoped scheme and host allowlists.
/// Matches the Rust `validate_tap_url` rules: raw characters are checked before parsing,
/// and credentials, dangerous schemes, foreign hosts and traversal are refused.
public func exactValidateNotificationTapUrl(
  _ raw: String,
  allowedSchemes: Set<String>,
  allowedHosts: Set<String>
) throws -> URL {
  let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
  guard !trimmed.isEmpty, trimmed.utf8.count <= 2048 else {
    throw ModuleCallError.invalidArgument(
      field: "tapUrl",
      detail: "tap URL must be 1..=2048 bytes"
    )
  }
  let hasForbiddenByte = trimmed.utf8.contains { byte in
    byte < 0x20 || byte == 0x7f || byte == UInt8(ascii: "\\") || byte == UInt8(ascii: " ")
  }
  if hasForbiddenByte || trimmed.unicodeScalars.contains(where: { $0.properties.isWhitespace }) {
    throw ModuleCallError.invalidArgument(
      field: "tapUrl",
      detail: "tap URL contains whitespace, backslashes, or control characters"
    )
  }
  if let sepRange = trimmed.range(of: "://") {
    let afterScheme = trimmed[sepRange.upperBound...]
    if let pathStart = afterScheme.firstIndex(where: { $0 == "/" || $0 == "?" || $0 == "#" }),
      afterScheme[pathStart] == "/"
    {
      let pathTail = afterScheme[pathStart...]
      let rawPath =
        pathTail.split(whereSeparator: { $0 == "?" || $0 == "#" }).first.map(String.init) ?? ""
      if exactHasDotSegmentTraversal(rawPath) {
        throw ModuleCallError.invalidArgument(
          field: "tapUrl",
          detail: "tap URL path must not contain traversal segments"
        )
      }
    }
  }
  guard let url = URL(string: trimmed, encodingInvalidCharacters: false),
    let scheme = url.scheme?.lowercased()
  else {
    throw ModuleCallError.invalidArgument(
      field: "tapUrl",
      detail: "tap URL must be a well-formed URI with an explicit scheme"
    )
  }
  if ["javascript", "data", "file", "vbscript"].contains(scheme) {
    throw ModuleCallError.invalidArgument(
      field: "tapUrl",
      detail: "forbidden tap URL scheme \(scheme)"
    )
  }
  guard allowedSchemes.contains(scheme) else {
    throw ModuleCallError.invalidArgument(
      field: "tapUrl",
      detail: "scheme \(scheme) is not in the session allowlist"
    )
  }
  if url.user != nil || url.password != nil {
    throw ModuleCallError.invalidArgument(
      field: "tapUrl",
      detail: "tap URL authority must be a bare host without credentials"
    )
  }
  guard let host = url.host?.lowercased(), !host.isEmpty else {
    throw ModuleCallError.invalidArgument(
      field: "tapUrl",
      detail: "tap URL must include a non-empty host"
    )
  }
  if !allowedHosts.isEmpty, !allowedHosts.contains(host) {
    throw ModuleCallError.invalidArgument(
      field: "tapUrl",
      detail: "host \(host) is outside the session allowlist"
    )
  }
  if url.pathComponents.contains("..") || url.pathComponents.contains(".")
    || exactHasDotSegmentTraversal(url.path)
  {
    throw ModuleCallError.invalidArgument(
      field: "tapUrl",
      detail: "tap URL path must not contain traversal segments"
    )
  }
  return url
}

private func exactHasDotSegmentTraversal(_ path: String) -> Bool {
  for rawSeg in path.split(separator: "/", omittingEmptySubsequences: false) {
    let seg = String(rawSeg)
    if seg == "." || seg == ".." {
      return true
    }
    guard let decoded = seg.removingPercentEncoding else {
      return true
    }
    if decoded == "." || decoded == ".." || decoded.contains("/") || decoded.contains("\\") {
      return true
    }
  }
  return false
}

/// The notification center calls a session and its router make.
public protocol ExactNotificationCenter: AnyObject, Sendable {
  var delegate: (any UNUserNotificationCenterDelegate)? { get set }
  func add(_ request: UNNotificationRequest) async throws
  func removePendingNotificationRequests(withIdentifiers identifiers: [String])
  func removeDeliveredNotifications(withIdentifiers identifiers: [String])
}

extension UNUserNotificationCenter: ExactNotificationCenter {}

/// Per-session route: answers only for requests prefixed for one `(sessionId, generation)`.
public final class ExactNotificationsDelegateProxy: @unchecked Sendable {
  private let lock = NSLock()
  let prefix: String
  private let allowedSchemes: Set<String>
  private let allowedHosts: Set<String>
  private var onTap: (@Sendable (ExactNotificationTap) -> Void)?

  public init(
    sessionId: UInt64,
    generation: UInt64,
    allowedSchemes: Set<String>,
    allowedHosts: Set<String>,
    onTap: @escaping @Sendable (ExactNotificationTap) -> Void
  ) {
    self.prefix = "exact.\(sessionId).\(generation)."
    self.allowedSchemes = Set(allowedSchemes.map { $0.lowercased() })
    self.allowedHosts = Set(allowedHosts.map { $0.lowercased() })
    self.onTap = onTap
  }

  public func detach() {
    lock.withLock { onTap = nil }
  }

  func handle(identifier fullId: String, actionId: String, rawUrl: String?) {
    let localId = String(fullId.dropFirst(prefix.count))
    let validatedUrl = rawUrl.flatMap {
      try? exactValidateNotificationTapUrl(
        $0,
        allowedSchemes: allowedSchemes,
        allowedHosts: allowedHosts
      ).absoluteString
    }
    let handler = lock.withLock { onTap }
    handler?(
      ExactNotificationTap(notificationId: localId, actionId: actionId, tapUrl: validatedUrl)
    )
  }
}

/// Cooperative forwarding delegate, one per notification center. Requests whose identifier
/// carries a registered session prefix go to that session; everything else goes to the
/// delegate the app installed before. The prior delegate is restored when the last
/// session leaves.
///
/// Finding the installed router, changing its routes and installing or restoring
/// the center's delegate all run on the main actor, so two sessions joining or leaving at once
/// see one router and one prior delegate. The lock guards only the routes the delegate
/// callbacks read from the center's own queue.
public final class ExactNotificationsCenterRouter: NSObject, UNUserNotificationCenterDelegate,
  @unchecked Sendable
{
  private let lock = NSLock()
  private weak var prior: UNUserNotificationCenterDelegate?
  private var routes: [String: ExactNotificationsDelegateProxy] = [:]

  private init(prior: UNUserNotificationCenterDelegate?) {
    self.prior = prior
    super.init()
  }

  /// Joins `proxy` to the center's router, installing one that chains to the current delegate.
  @MainActor
  static func attach(
    _ proxy: ExactNotificationsDelegateProxy, to center: any ExactNotificationCenter
  )
    -> ExactNotificationsCenterRouter
  {
    let router =
      (center.delegate as? ExactNotificationsCenterRouter)
      ?? ExactNotificationsCenterRouter(prior: center.delegate)
    router.lock.withLock { router.routes[proxy.prefix] = proxy }
    center.delegate = router
    return router
  }

  /// Leaves the router; the last session out restores the prior delegate.
  @MainActor
  func detach(_ proxy: ExactNotificationsDelegateProxy, from center: any ExactNotificationCenter) {
    let empty = lock.withLock {
      routes.removeValue(forKey: proxy.prefix)
      return routes.isEmpty
    }
    if empty, center.delegate === self {
      center.delegate = prior
    }
  }

  private func route(for identifier: String) -> ExactNotificationsDelegateProxy? {
    lock.withLock { routes.first { identifier.hasPrefix($0.key) }?.value }
  }

  /// Hands a response to the session whose prefix `identifier` carries; false when none does.
  func deliverTap(identifier: String, actionId: String, userInfo: [AnyHashable: Any]) -> Bool {
    guard let proxy = route(for: identifier) else { return false }
    proxy.handle(
      identifier: identifier,
      actionId: actionId,
      rawUrl: userInfo["exact.tapUrl"] as? String
    )
    return true
  }

  public func userNotificationCenter(
    _ center: UNUserNotificationCenter,
    willPresent notification: UNNotification,
    withCompletionHandler completionHandler:
      @escaping @Sendable (UNNotificationPresentationOptions) -> Void
  ) {
    if route(for: notification.request.identifier) != nil {
      completionHandler([.banner, .list, .sound])
    } else if let prior,
      prior.responds(
        to: #selector(Self.userNotificationCenter(_:willPresent:withCompletionHandler:)))
    {
      prior.userNotificationCenter?(
        center,
        willPresent: notification,
        withCompletionHandler: completionHandler
      )
    } else {
      completionHandler([])
    }
  }

  public func userNotificationCenter(
    _ center: UNUserNotificationCenter,
    didReceive response: UNNotificationResponse,
    withCompletionHandler completionHandler: @escaping @Sendable () -> Void
  ) {
    let request = response.notification.request
    if deliverTap(
      identifier: request.identifier,
      actionId: response.actionIdentifier,
      userInfo: request.content.userInfo
    ) {
      completionHandler()
    } else if let prior,
      prior.responds(
        to: #selector(Self.userNotificationCenter(_:didReceive:withCompletionHandler:)))
    {
      prior.userNotificationCenter?(
        center,
        didReceive: response,
        withCompletionHandler: completionHandler
      )
    } else {
      completionHandler()
    }
  }
}

/// Session-scoped iOS local notifications adapter (`@exact/notifications`, `local` slice)
/// conforming directly to the schema-generated `ExactNotificationsLocalSlice` protocol.
public final class ExactNotificationsSession: ExactNotificationsLocalSlice, @unchecked Sendable {
  public let packageId = "@exact/notifications"
  public let sliceName = "local"

  private let lock = NSLock()
  private let sessionId: UInt64
  private let generation: UInt64
  private let allowedSchemes: Set<String>
  private let allowedHosts: Set<String>
  private var center: (any ExactNotificationCenter)?
  private var delegateProxy: ExactNotificationsDelegateProxy?
  /// The router `delegateProxy` joined. The center holds its delegate weakly, so the
  /// sessions joined to a router keep it alive.
  private var router: ExactNotificationsCenterRouter?
  private var scheduledIdentifiers: Set<String> = []
  private var opGenerations: [String: UInt64] = [:]
  private var nextOpGeneration: UInt64 = 0
  private var destroyed = false
  /// Posts that passed the destroyed check and have not yet been recorded or swept, and the
  /// teardowns waiting for them.
  private var postsInFlight = 0
  private var drainWaiters: [CheckedContinuation<Void, Never>] = []

  /// Joins the center's router before returning, so a notification response the center
  /// delivers as soon as the session exists, such as the tap that cold-launched the app,
  /// reaches `onTap`.
  @MainActor
  public init(
    sessionId: UInt64,
    generation: UInt64,
    allowedSchemes: Set<String>,
    allowedHosts: Set<String>,
    center: any ExactNotificationCenter = UNUserNotificationCenter.current(),
    onTap: (@Sendable (ExactNotificationTap) -> Void)? = nil
  ) {
    self.sessionId = sessionId
    self.generation = generation
    self.allowedSchemes = Set(allowedSchemes.map { $0.lowercased() })
    self.allowedHosts = Set(allowedHosts.map { $0.lowercased() })
    self.center = center
    if let onTap {
      let proxy = ExactNotificationsDelegateProxy(
        sessionId: sessionId,
        generation: generation,
        allowedSchemes: self.allowedSchemes,
        allowedHosts: self.allowedHosts,
        onTap: onTap
      )
      self.delegateProxy = proxy
      self.router = ExactNotificationsCenterRouter.attach(proxy, to: center)
    }
  }

  public func scopedIdentifier(for id: String) -> String {
    "exact.\(sessionId).\(generation).\(id)"
  }

  public func scheduleLocal(
    _ reminder: ExactLocalReminder,
    context: CallContext
  ) async throws {
    guard context.sessionId == sessionId, context.generation == generation else {
      throw ModuleCallError.staleLease(leaseId: context.requestId)
    }
    if reminder.id.isEmpty || reminder.id.utf8.count > 128 {
      throw ModuleCallError.invalidArgument(
        field: "id",
        detail: "reminder id must be 1..=128 bytes"
      )
    }
    if let delay = reminder.delaySeconds {
      guard delay.isFinite, delay >= 0, delay <= 365.0 * 10.0 * 86_400.0 else {
        throw ModuleCallError.invalidArgument(
          field: "delaySeconds",
          detail: "delaySeconds must be a finite non-negative number within bounds"
        )
      }
    }
    if reminder.repeats {
      guard let delay = reminder.delaySeconds, delay.isFinite, delay >= 60.0 else {
        throw ModuleCallError.invalidArgument(
          field: "delaySeconds",
          detail: "repeating triggers require at least 60 seconds"
        )
      }
    }
    var validatedTapUrl: String?
    if let tapUrl = reminder.tapUrl {
      validatedTapUrl = try exactValidateNotificationTapUrl(
        tapUrl,
        allowedSchemes: allowedSchemes,
        allowedHosts: allowedHosts
      ).absoluteString
    }

    let scopedId = scopedIdentifier(for: reminder.id)
    let (targetCenter, opGen): ((any ExactNotificationCenter)?, UInt64) = try lock.withLock {
      if destroyed {
        throw ModuleCallError.cancelled(requestId: context.requestId)
      }
      postsInFlight += 1
      nextOpGeneration &+= 1
      let gen = nextOpGeneration
      opGenerations[scopedId] = gen
      return (center, gen)
    }
    defer { postSettled() }

    let content = UNMutableNotificationContent()
    content.title = reminder.title
    content.body = reminder.body
    content.sound = .default
    if let validatedTapUrl {
      content.userInfo["exact.tapUrl"] = validatedTapUrl
    }

    let trigger: UNNotificationTrigger?
    if let delay = reminder.delaySeconds, delay > 0 {
      trigger = UNTimeIntervalNotificationTrigger(
        timeInterval: max(delay, 1.0),
        repeats: reminder.repeats
      )
    } else {
      trigger = nil
    }

    let request = UNNotificationRequest(identifier: scopedId, content: content, trigger: trigger)
    guard let targetCenter else { return }
    try await targetCenter.add(request)
    let (destroyedMeanwhile, cancelledMeanwhile): (Bool, Bool) = lock.withLock {
      if destroyed {
        return (true, false)
      }
      if opGenerations[scopedId] != opGen {
        return (false, true)
      }
      scheduledIdentifiers.insert(scopedId)
      return (false, false)
    }
    if destroyedMeanwhile {
      targetCenter.removePendingNotificationRequests(withIdentifiers: [scopedId])
      targetCenter.removeDeliveredNotifications(withIdentifiers: [scopedId])
      throw ModuleCallError.cancelled(requestId: context.requestId)
    }
    if cancelledMeanwhile {
      let shouldSweep = lock.withLock { opGenerations[scopedId] == nil }
      if shouldSweep {
        targetCenter.removePendingNotificationRequests(withIdentifiers: [scopedId])
        targetCenter.removeDeliveredNotifications(withIdentifiers: [scopedId])
      }
      throw ModuleCallError.cancelled(requestId: context.requestId)
    }
  }

  /// Ends one checked post; the last one out releases the teardowns waiting for it.
  private func postSettled() {
    let waiters: [CheckedContinuation<Void, Never>] = lock.withLock {
      postsInFlight -= 1
      guard postsInFlight == 0 else { return [] }
      defer { drainWaiters.removeAll() }
      return drainWaiters
    }
    for waiter in waiters { waiter.resume() }
  }

  /// Returns once every post that passed its check has been recorded or swept.
  private func postsDrained() async {
    await withCheckedContinuation { (waiter: CheckedContinuation<Void, Never>) in
      let drained = lock.withLock {
        if postsInFlight == 0 { return true }
        drainWaiters.append(waiter)
        return false
      }
      if drained { waiter.resume() }
    }
  }

  public func cancelLocal(id: String, context: CallContext) throws {
    guard context.sessionId == sessionId, context.generation == generation else {
      throw ModuleCallError.staleLease(leaseId: context.requestId)
    }
    let scopedId = scopedIdentifier(for: id)
    let targetCenter: (any ExactNotificationCenter)? = try lock.withLock {
      if destroyed {
        throw ModuleCallError.cancelled(requestId: context.requestId)
      }
      scheduledIdentifiers.remove(scopedId)
      opGenerations.removeValue(forKey: scopedId)
      return center
    }
    targetCenter?.removePendingNotificationRequests(withIdentifiers: [scopedId])
    targetCenter?.removeDeliveredNotifications(withIdentifiers: [scopedId])
  }

  public func scheduleLocal(
    context: CallContext,
    args: ExactNotifications_ScheduleLocalArgs
  ) async throws {
    try args.validate()
    try await scheduleLocal(
      ExactLocalReminder(id: args.id, title: args.title, body: ""),
      context: context
    )
  }

  public func destroy(sessionId: UInt64) async {
    guard sessionId == self.sessionId else { return }
    await destroy().value
  }

  /// Detaches delegate handlers and cancels only notifications belonging to this session.
  /// Taps stop at once; the returned task completes when the session has left the router and
  /// every post that passed its check before teardown has been swept from the center.
  @discardableResult
  public func destroy() -> Task<Void, Never> {
    let (targetCenter, ids, proxy, joined):
      (
        (any ExactNotificationCenter)?, [String], ExactNotificationsDelegateProxy?,
        ExactNotificationsCenterRouter?
      ) = lock.withLock {
        destroyed = true
        let currentIds = Array(scheduledIdentifiers)
        scheduledIdentifiers.removeAll()
        opGenerations.removeAll()
        defer {
          center = nil
          delegateProxy = nil
          router = nil
        }
        return (center, currentIds, delegateProxy, router)
      }
    proxy?.detach()
    if !ids.isEmpty {
      targetCenter?.removePendingNotificationRequests(withIdentifiers: ids)
      targetCenter?.removeDeliveredNotifications(withIdentifiers: ids)
    }
    return Task { @MainActor in
      if let proxy, let joined, let targetCenter {
        joined.detach(proxy, from: targetCenter)
      }
      await self.postsDrained()
    }
  }
}
