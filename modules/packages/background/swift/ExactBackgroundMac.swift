// ExactBackgroundMac: Native macOS Swift 6 `NSBackgroundActivityScheduler` adapter for
// `@exact/background` (`while-running` lifetime, App Nap coalescing, LLP 1266.003).
//
// Each logical task uses two distinct `NSBackgroundActivityScheduler` instances when both
// recurring and one-shot demand exist:
// - `<bundle>.bg.<task>.recurring` (`repeats = true`) for recurring schedules
// - `<bundle>.bg.<task>.oneshot` (`repeats = false`) for one-shot demand and retry backoffs
// Each activity sets `interval = wanted + tolerance` so the earliest App Nap coalescing edge
// honors the requested minimum delay/interval without skipping early fires.

import Foundation

public enum ExactMacActivityResult: Sendable, Equatable {
  case finished
  case deferred
}

public protocol ExactMacBackgroundActivity: AnyObject, Sendable {
  var identifier: String { get }
  var repeats: Bool { get set }
  var interval: TimeInterval { get set }
  var tolerance: TimeInterval { get set }
  var shouldDefer: Bool { get }
  func schedule(
    _ block: @escaping @Sendable (@escaping @Sendable (ExactMacActivityResult) -> Void) -> Void)
  func invalidate()
}

/// Production wrapper over `Foundation.NSBackgroundActivityScheduler`.
public final class ExactNSBackgroundActivity: ExactMacBackgroundActivity, @unchecked Sendable {
  private let scheduler: NSBackgroundActivityScheduler

  public init(identifier: String) {
    self.scheduler = NSBackgroundActivityScheduler(identifier: identifier)
    self.scheduler.qualityOfService = .utility
  }

  public var identifier: String { scheduler.identifier }

  public var repeats: Bool {
    get { scheduler.repeats }
    set { scheduler.repeats = newValue }
  }

  public var interval: TimeInterval {
    get { scheduler.interval }
    set { scheduler.interval = newValue }
  }

  public var tolerance: TimeInterval {
    get { scheduler.tolerance }
    set { scheduler.tolerance = newValue }
  }

  public var shouldDefer: Bool { scheduler.shouldDefer }

  public func schedule(
    _ block: @escaping @Sendable (@escaping @Sendable (ExactMacActivityResult) -> Void) -> Void
  ) {
    scheduler.schedule { completion in
      block { result in
        switch result {
        case .finished: completion(.finished)
        case .deferred: completion(.deferred)
        }
      }
    }
  }

  public func invalidate() {
    scheduler.invalidate()
  }
}

public struct ExactMacBackgroundAvailability: Sendable, Equatable {
  public let supported: Bool
  public let lifetime: String
  public let minRecurringIntervalMs: Int64?
  public let reason: String?
}

public enum ExactMacHandlerOutcome: String, Sendable, Equatable {
  case done
  case retry
}

public final class ExactMacWakeContext: @unchecked Sendable {
  public let taskId: String
  public let accountId: String
  public let accountPartitionEpoch: UInt64
  private let checkDeferred: @Sendable () -> Bool
  private let checkAuthorized: @Sendable () -> Bool
  private let lock = NSLock()
  private var canceled = false
  private var cancelHandlers: [@Sendable () -> Void] = []

  init(
    taskId: String,
    accountId: String,
    accountPartitionEpoch: UInt64,
    checkDeferred: @escaping @Sendable () -> Bool,
    checkAuthorized: @escaping @Sendable () -> Bool
  ) {
    self.taskId = taskId
    self.accountId = accountId
    self.accountPartitionEpoch = accountPartitionEpoch
    self.checkDeferred = checkDeferred
    self.checkAuthorized = checkAuthorized
  }

  public var isCanceled: Bool {
    lock.withLock { canceled }
  }

  public var shouldDefer: Bool {
    checkDeferred()
  }

  public var isAuthorized: Bool {
    !isCanceled && !shouldDefer && checkAuthorized()
  }

  func clearHandlers() {
    lock.withLock { cancelHandlers.removeAll() }
  }

  public func onCancel(_ handler: @escaping @Sendable () -> Void) {
    let fireNow: Bool = lock.withLock {
      if canceled { return true }
      cancelHandlers.append(handler)
      return false
    }
    if fireNow { handler() }
  }

  func triggerCancel() {
    let pending: [@Sendable () -> Void] = lock.withLock {
      guard !canceled else { return [] }
      canceled = true
      let copy = cancelHandlers
      cancelHandlers.removeAll()
      return copy
    }
    for handler in pending { handler() }
  }
}

/// App-owned macOS background coordinator over `NSBackgroundActivityScheduler`.
public final class ExactMacBackgroundCoordinator: @unchecked Sendable {
  public static let minRecurringIntervalMs: Int64 = 60_000
  public static let maxDurationMs: Int64 = 31_536_000_000
  public static let retryBackoffMs: Int64 = 30_000

  private enum ActivityKind {
    case recurring
    case oneShot
  }

  private struct TaskEntry {
    let taskId: String
    var accountId: String
    var accountPartitionEpoch: UInt64
    var recurringIntervalMs: Int64?
    var recurringActivity: (any ExactMacBackgroundActivity)?
    var oneShotDueMs: Int64?
    var oneShotActivity: (any ExactMacBackgroundActivity)?
    var successorOneShotDueMs: Int64?
    var inFlightId: UUID?
    var activeContext: ExactMacWakeContext?
    var token: UUID
  }

  private let lock = NSLock()
  private let bundleId: String
  private let declaredTaskIds: Set<String>
  private let strictDeclarations: Bool
  private let clockMs: @Sendable () -> Int64
  private let activityFactory: @Sendable (String) -> any ExactMacBackgroundActivity
  private let handlerForTask:
    @Sendable (String) -> (@Sendable (ExactMacWakeContext) -> ExactMacHandlerOutcome)?
  private var entries: [String: TaskEntry] = [:]
  private var accountEpochs: [String: UInt64] = [:]

  public static let maxTaskIdBytes = 128

  public init(
    bundleId: String = Bundle.main.bundleIdentifier ?? "exact.macos",
    declaredTaskIds: Set<String> = [],
    strictDeclarations: Bool? = nil,
    clockMs: @escaping @Sendable () -> Int64 = { Int64(Date().timeIntervalSince1970 * 1000.0) },
    activityFactory: @escaping @Sendable (String) -> any ExactMacBackgroundActivity = {
      ExactNSBackgroundActivity(identifier: $0)
    },
    handlerForTask:
      @escaping @Sendable (String) -> (
        @Sendable (ExactMacWakeContext) -> ExactMacHandlerOutcome
      )?
  ) {
    self.bundleId = bundleId
    self.declaredTaskIds = declaredTaskIds
    self.strictDeclarations = strictDeclarations ?? !declaredTaskIds.isEmpty
    self.clockMs = clockMs
    self.activityFactory = activityFactory
    self.handlerForTask = handlerForTask
  }

  public func queryAvailability() -> ExactMacBackgroundAvailability {
    ExactMacBackgroundAvailability(
      supported: true,
      lifetime: "while-running",
      minRecurringIntervalMs: Self.minRecurringIntervalMs,
      reason: nil
    )
  }

  /// Idempotent recurring registration. Leaves any pending `oneShotActivity` and any
  /// same-account in-flight execution untouched.
  @discardableResult
  public func registerSync(taskId: String, accountId: String, minIntervalMs: Int64) throws -> Bool {
    try validate(taskId: taskId, accountId: accountId)
    guard minIntervalMs >= 15_000, minIntervalMs <= Self.maxDurationMs else {
      throw NSError(
        domain: "ExactBackgroundMac", code: 5,
        userInfo: [NSLocalizedDescriptionKey: "minIntervalMs out of bounds"])
    }
    let effective = max(minIntervalMs, Self.minRecurringIntervalMs)
    var oldContext: ExactMacWakeContext?

    let changed: Bool = lock.withLock {
      let epoch = accountEpochs[accountId] ?? 0
      if let existing = entries[taskId],
        existing.accountId == accountId,
        existing.accountPartitionEpoch == epoch,
        existing.recurringIntervalMs == effective,
        existing.recurringActivity != nil
      {
        return false
      }

      if var existing = entries[taskId],
        existing.accountId == accountId,
        existing.accountPartitionEpoch == epoch
      {
        // Invalidate the replaced activity UNDER lock BEFORE scheduling the new one on the same
        // XPC identifier so old.invalidate() never unregisters the replacement.
        existing.recurringActivity?.invalidate()
        let activity = makeRecurringActivity(taskId: taskId, intervalMs: effective)
        existing.recurringIntervalMs = effective
        existing.recurringActivity = activity
        entries[taskId] = existing
        armActivity(activity, taskId: taskId, kind: .recurring)
      } else {
        if let prev = entries[taskId] {
          prev.recurringActivity?.invalidate()
          prev.oneShotActivity?.invalidate()
          oldContext = prev.activeContext
        }
        let activity = makeRecurringActivity(taskId: taskId, intervalMs: effective)
        entries[taskId] = TaskEntry(
          taskId: taskId,
          accountId: accountId,
          accountPartitionEpoch: epoch,
          recurringIntervalMs: effective,
          recurringActivity: activity,
          oneShotDueMs: nil,
          oneShotActivity: nil,
          successorOneShotDueMs: nil,
          inFlightId: nil,
          activeContext: nil,
          token: UUID()
        )
        armActivity(activity, taskId: taskId, kind: .recurring)
      }
      return true
    }

    oldContext?.triggerCancel()
    return changed
  }

  /// Coalescing one-shot demand. Arms only the task's `oneShotActivity` without disturbing
  /// `recurringActivity`, keeps the earliest due time, and preserves in-flight successor demand.
  public func requestSync(taskId: String, accountId: String, minDelayMs: Int64 = 0) throws {
    try validate(taskId: taskId, accountId: accountId)
    guard minDelayMs >= 0, minDelayMs <= Self.maxDurationMs else {
      throw NSError(
        domain: "ExactBackgroundMac", code: 1,
        userInfo: [NSLocalizedDescriptionKey: "minDelayMs out of bounds"])
    }
    let now = clockMs()
    let dueMs = saturatingAdd(now, minDelayMs)
    var oldContext: ExactMacWakeContext?

    lock.withLock {
      let epoch = accountEpochs[accountId] ?? 0
      if var existing = entries[taskId],
        existing.accountId == accountId,
        existing.accountPartitionEpoch == epoch
      {
        if existing.inFlightId != nil {
          existing.successorOneShotDueMs =
            existing.successorOneShotDueMs.map { min($0, dueMs) } ?? dueMs
          entries[taskId] = existing
          return
        }
        let mergedDue = existing.oneShotDueMs.map { min($0, dueMs) } ?? dueMs
        if let prevDue = existing.oneShotDueMs, prevDue <= mergedDue,
          existing.oneShotActivity != nil
        {
          return
        }
        // Invalidate prior one-shot under lock BEFORE scheduling its replacement on the same id.
        existing.oneShotActivity?.invalidate()
        let activity = makeOneShotActivity(
          taskId: taskId, delayMs: saturatingDelayMs(due: mergedDue, now: now))
        existing.oneShotDueMs = mergedDue
        existing.oneShotActivity = activity
        entries[taskId] = existing
        armActivity(activity, taskId: taskId, kind: .oneShot)
      } else {
        if let prev = entries[taskId] {
          prev.recurringActivity?.invalidate()
          prev.oneShotActivity?.invalidate()
          oldContext = prev.activeContext
        }
        let activity = makeOneShotActivity(taskId: taskId, delayMs: minDelayMs)
        entries[taskId] = TaskEntry(
          taskId: taskId,
          accountId: accountId,
          accountPartitionEpoch: epoch,
          recurringIntervalMs: nil,
          recurringActivity: nil,
          oneShotDueMs: dueMs,
          oneShotActivity: activity,
          successorOneShotDueMs: nil,
          inFlightId: nil,
          activeContext: nil,
          token: UUID()
        )
        armActivity(activity, taskId: taskId, kind: .oneShot)
      }
    }

    oldContext?.triggerCancel()
  }

  @discardableResult
  public func unregisterSync(taskId: String) -> Bool {
    var oldContext: ExactMacWakeContext?
    let existed: Bool = lock.withLock {
      guard let removed = entries.removeValue(forKey: taskId) else { return false }
      removed.recurringActivity?.invalidate()
      removed.oneShotActivity?.invalidate()
      oldContext = removed.activeContext
      return true
    }
    oldContext?.triggerCancel()
    return existed
  }

  /// Sign-out fencing: bumps `accountPartitionEpoch`, revokes active work, invalidates activities.
  @discardableResult
  public func signOut(accountId: String) -> Int {
    var oldContexts: [ExactMacWakeContext] = []
    let count: Int = lock.withLock {
      accountEpochs[accountId] = (accountEpochs[accountId] ?? 0) &+ 1
      let ids = entries.values.filter { $0.accountId == accountId }.map(\.taskId)
      for id in ids {
        if let removed = entries.removeValue(forKey: id) {
          removed.recurringActivity?.invalidate()
          removed.oneShotActivity?.invalidate()
          if let ctx = removed.activeContext { oldContexts.append(ctx) }
        }
      }
      return ids.count
    }
    for ctx in oldContexts { ctx.triggerCancel() }
    return count
  }

  /// Called on app termination (`applicationWillTerminate`) to cleanly invalidate all activities.
  public func invalidateAll() {
    let ctxs: [ExactMacWakeContext] = lock.withLock {
      var ctxs: [ExactMacWakeContext] = []
      for entry in entries.values {
        entry.recurringActivity?.invalidate()
        entry.oneShotActivity?.invalidate()
        if let c = entry.activeContext { ctxs.append(c) }
      }
      entries.removeAll()
      return ctxs
    }
    for ctx in ctxs { ctx.triggerCancel() }
  }

  private func makeRecurringActivity(taskId: String, intervalMs: Int64)
    -> any ExactMacBackgroundActivity
  {
    let wantedSec = Double(intervalMs) / 1000.0
    let tolSec = min(wantedSec * 0.2, 300.0)
    let activity = activityFactory("\(bundleId).bg.\(taskId).recurring")
    activity.repeats = true
    activity.tolerance = tolSec
    // Interval = wanted + tolerance so the earliest tolerance edge honors `minIntervalMs`.
    activity.interval = wantedSec + tolSec
    return activity
  }

  private func makeOneShotActivity(taskId: String, delayMs: Int64)
    -> any ExactMacBackgroundActivity
  {
    let delaySec = Double(max(0, delayMs)) / 1000.0
    let tolSec = min(delaySec * 0.2, 60.0)
    let activity = activityFactory("\(bundleId).bg.\(taskId).oneshot")
    activity.repeats = false
    activity.tolerance = tolSec
    activity.interval = max(1.0, delaySec + tolSec)
    return activity
  }

  private func validate(taskId: String, accountId: String) throws {
    guard !taskId.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty,
      taskId.utf8.count <= Self.maxTaskIdBytes
    else {
      throw NSError(
        domain: "ExactBackgroundMac", code: 2,
        userInfo: [
          NSLocalizedDescriptionKey: "taskId must be 1...\(Self.maxTaskIdBytes) UTF-8 bytes"
        ])
    }
    guard !accountId.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else {
      throw NSError(
        domain: "ExactBackgroundMac", code: 3,
        userInfo: [NSLocalizedDescriptionKey: "empty accountId"])
    }
    if strictDeclarations && !declaredTaskIds.contains(taskId) {
      throw NSError(
        domain: "ExactBackgroundMac", code: 4,
        userInfo: [NSLocalizedDescriptionKey: "undeclared task \(taskId)"])
    }
  }

  private func armActivity(
    _ activity: any ExactMacBackgroundActivity,
    taskId: String,
    kind: ActivityKind
  ) {
    activity.schedule { [weak self, weak activity] completion in
      guard let self, let activity else {
        completion(.finished)
        return
      }
      self.fire(taskId: taskId, kind: kind, activity: activity, completion: completion)
    }
  }

  private func fire(
    taskId: String,
    kind: ActivityKind,
    activity: any ExactMacBackgroundActivity,
    completion: @escaping @Sendable (ExactMacActivityResult) -> Void
  ) {
    let wakeId = UUID()
    enum Prep {
      case skip(ExactMacActivityResult)
      case run(ExactMacWakeContext, UUID)
    }

    let prep: Prep = lock.withLock {
      guard var entry = entries[taskId] else { return .skip(.finished) }
      let matches: Bool =
        switch kind {
        case .recurring: entry.recurringActivity === activity
        case .oneShot: entry.oneShotActivity === activity
        }
      guard matches else { return .skip(.finished) }
      guard (accountEpochs[entry.accountId] ?? 0) == entry.accountPartitionEpoch else {
        return .skip(.finished)
      }
      guard entry.inFlightId == nil, !activity.shouldDefer else { return .skip(.deferred) }
      let expectedEpoch = entry.accountPartitionEpoch
      let expectedAccount = entry.accountId
      let expectedToken = entry.token
      let context = ExactMacWakeContext(
        taskId: taskId,
        accountId: expectedAccount,
        accountPartitionEpoch: expectedEpoch,
        checkDeferred: { [weak activity] in activity?.shouldDefer ?? true },
        checkAuthorized: { [weak self] in
          guard let self else { return false }
          return self.lock.withLock {
            guard let cur = self.entries[taskId] else { return false }
            return cur.inFlightId == wakeId
              && cur.accountId == expectedAccount
              && cur.accountPartitionEpoch == expectedEpoch
              && cur.token == expectedToken
              && (self.accountEpochs[expectedAccount] ?? 0) == expectedEpoch
          }
        }
      )
      entry.inFlightId = wakeId
      entry.activeContext = context
      entries[taskId] = entry
      return .run(context, expectedToken)
    }

    switch prep {
    case .skip(let result):
      completion(result)
    case .run(let context, let expectedToken):
      let outcome: ExactMacHandlerOutcome?
      if let handler = handlerForTask(taskId) {
        outcome = handler(context)
      } else {
        outcome = nil
      }
      let wasCanceled = context.isCanceled
      let osDeferred = !wasCanceled && outcome != .done && activity.shouldDefer
      context.clearHandlers()

      // Decide completion result under lock. For `.finished`, keep `inFlightId = wakeId` across
      // `completion(.finished)` so any concurrent `requestSync` during completion coalesces into
      // `successorOneShotDueMs` instead of overwriting an earlier deadline before follow-up arming.
      let completionResult: ExactMacActivityResult = lock.withLock {
        guard var entry = entries[taskId],
          entry.inFlightId == wakeId,
          entry.token == expectedToken
        else {
          return .finished
        }
        if osDeferred && entry.successorOneShotDueMs == nil {
          entry.inFlightId = nil
          entry.activeContext = nil
          entries[taskId] = entry
          return .deferred
        }
        return .finished
      }

      completion(completionResult)
      guard completionResult == .finished else { return }

      let finishedAt = clockMs()
      lock.withLock {
        guard var entry = entries[taskId],
          entry.inFlightId == wakeId,
          entry.token == expectedToken,
          (accountEpochs[entry.accountId] ?? 0) == entry.accountPartitionEpoch
        else {
          return
        }
        entry.inFlightId = nil
        entry.activeContext = nil

        if kind == .oneShot && entry.oneShotActivity === activity {
          activity.invalidate()
          entry.oneShotDueMs = nil
          entry.oneShotActivity = nil
        }

        var needsNewOneShot = false
        var desiredOneShotDue = entry.oneShotDueMs
        if let successor = entry.successorOneShotDueMs {
          entry.successorOneShotDueMs = nil
          desiredOneShotDue = desiredOneShotDue.map { min($0, successor) } ?? successor
          needsNewOneShot = true
        }
        let shouldRetry =
          !wasCanceled && (outcome == .retry || (outcome == nil && kind == .oneShot) || osDeferred)
        if shouldRetry {
          let backoff =
            entry.recurringIntervalMs.map { min(Self.retryBackoffMs, $0) } ?? Self.retryBackoffMs
          let retryAt = saturatingAdd(finishedAt, backoff)
          desiredOneShotDue = desiredOneShotDue.map { min($0, retryAt) } ?? retryAt
          needsNewOneShot = true
        }

        if needsNewOneShot, let due = desiredOneShotDue {
          let delayMs = saturatingDelayMs(due: due, now: finishedAt)
          entry.oneShotActivity?.invalidate()
          let nextAct = makeOneShotActivity(taskId: taskId, delayMs: delayMs)
          entry.oneShotDueMs = due
          entry.oneShotActivity = nextAct
          entries[taskId] = entry
          armActivity(nextAct, taskId: taskId, kind: .oneShot)
        } else if entry.recurringActivity == nil && entry.oneShotActivity == nil {
          entries.removeValue(forKey: taskId)
        } else {
          entries[taskId] = entry
        }
      }
    }
  }
}

private func saturatingAdd(_ lhs: Int64, _ rhs: Int64) -> Int64 {
  let (sum, overflow) = lhs.addingReportingOverflow(rhs)
  if overflow {
    return rhs >= 0 ? Int64.max : Int64.min
  }
  return sum
}

private func saturatingDelayMs(due: Int64, now: Int64) -> Int64 {
  if due <= now { return 0 }
  let (diff, overflow) = due.subtractingReportingOverflow(now)
  return overflow ? Int64.max : diff
}
