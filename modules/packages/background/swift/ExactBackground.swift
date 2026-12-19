// ExactBackground: Consolidated iOS Swift 6 BGTaskScheduler adapter for `@exact/background`
// (`sync` slice, LLP 1209.003 D1/D2, LLP 1192 D4, LLP 1266.003).
//
// Ownership model:
// - `ExactBackgroundCoordinator` is the single app-owned scheduling authority (zero process-wide
//   mutable state, P12). It maps logical tasks onto deduplicated physical `BGTaskScheduler` slots,
//   enforces due-aware persistent round-robin fairness per physical slot, maintains durable
//   `accountPartitionEpoch` sign-out fencing, reconciles pending slots at launch, and drives
//   non-destructive store-revision reconciliation.
// - `ExactBackgroundSession` is a thin scene call-lease adapter conforming to `ExactBackgroundSyncSlice`.
//   Destroying a scene releases only that scene's call lease and never cancels app-owned schedules.

import BackgroundTasks
import ExactModules
import Foundation

/// Implicit invocation authority checked at every owner admission boundary.
public final class ExactBackgroundWakeAuthority: Sendable {
  public let taskId: String
  public let accountId: String
  public let accountPartitionEpoch: UInt64
  public let registrationToken: String
  private let store: ExactBackgroundRegistrationStore
  private let live: @Sendable () -> Bool

  init(
    registration: ExactBackgroundRegistration,
    store: ExactBackgroundRegistrationStore,
    live: @escaping @Sendable () -> Bool
  ) {
    self.taskId = registration.request.taskId
    self.accountId = registration.request.accountId
    self.accountPartitionEpoch = registration.accountPartitionEpoch
    self.registrationToken = registration.token
    self.store = store
    self.live = live
  }

  /// Executes `claim` atomically inside `store.exclusive` only if this wake is still authorized.
  public func claim<T>(_ claim: () throws -> T) rethrows -> T? {
    try store.exclusive {
      guard live(),
        (try? store.loadAccountEpoch(accountId: accountId)) == accountPartitionEpoch,
        let persisted = try? store.load(taskId: taskId),
        persisted.token == registrationToken,
        persisted.request.accountId == accountId,
        persisted.accountPartitionEpoch == accountPartitionEpoch
      else {
        return nil
      }
      return try claim()
    }
  }

  public func isCurrent() -> Bool {
    claim { () } != nil
  }
}

/// Single app-owned background scheduling coordinator (`LLP 1266.003`).
/// Never owned by a UI scene; zero process-wide mutable state (`P12`).
public final class ExactBackgroundCoordinator: @unchecked Sendable {
  public static let minSyncIntervalMs: Int64 = 15_000
  public static let maxDurationMs: Int64 = 31_536_000_000  // 365 days in ms
  public static let defaultRetryBackoffMs: Int64 = 30_000
  public static let maxTaskIdBytes = 128
  public static let maxReconcileRetryAttempts = 3
  private static let reconcileRetryDelaysSeconds: [TimeInterval] = [5, 15, 30]

  private enum NormalizedRegistration {
    case accepted(ExactBackgroundRegistration)
    case none
    case blocked
  }

  private let lock = NSLock()
  private let store: ExactBackgroundRegistrationStore
  private let scheduler: ExactBackgroundTaskScheduling
  private let catalog: ExactBackgroundSlotCatalog
  private let clockMs: @Sendable () -> Int64
  private let reconcileRetry: @Sendable (TimeInterval, @escaping @Sendable () -> Void) -> Void
  private var registeredSlots: Set<String> = []
  private var slotRegistrationAttempted = false
  private var reconcileIncomplete = false
  private var reconcileRetryScheduled = false
  private var reconcileRetryAttempts = 0
  private var activeWakes: [String: ExactBackgroundActiveWake] = [:]
  private var inMemoryAccountEpochs: [String: UInt64] = [:]
  private var failedSignOutAccounts: Set<String> = []
  private var pendingEpochBumpAccounts: Set<String> = []
  private var pendingSlotSubmissions: Set<String> = []
  private var pendingRollbacks: [String: ExactBackgroundRegistration?] = [:]

  /// Lock order: `store.exclusive` -> `lock` -> `gate.lock`; never the reverse.
  public init(
    store: ExactBackgroundRegistrationStore,
    scheduler: ExactBackgroundTaskScheduling = BGTaskScheduler.shared,
    bundleId: String = Bundle.main.bundleIdentifier ?? "exact.app",
    declarations: [ExactBackgroundTaskDeclaration] = [],
    strictDeclarations: Bool? = nil,
    clockMs: @escaping @Sendable () -> Int64 = { Int64(Date().timeIntervalSince1970 * 1000.0) },
    reconcileRetry: (@Sendable (TimeInterval, @escaping @Sendable () -> Void) -> Void)? = nil
  ) {
    self.store = store
    self.scheduler = scheduler
    self.catalog = ExactBackgroundSlotCatalog(
      bundleId: bundleId, declarations: declarations, strictDeclarations: strictDeclarations)
    self.clockMs = clockMs
    self.reconcileRetry =
      reconcileRetry
      ?? { delay, work in
        DispatchQueue.global(qos: .utility).asyncAfter(deadline: .now() + delay, execute: work)
      }
  }

  public func queryAvailability() -> BackgroundAvailability {
    BackgroundAvailability(
      supported: true,
      lifetime: .systemRelaunch,
      minRecurringIntervalMs: nil,
      reason: nil
    )
  }

  /// Atomically reserves and attempts to register every declared physical slot once before
  /// scenes connect, then optionally reconciles pending work on accepted slots.
  public func registerDeclaredSlots(
    using registerSlot: (String, @escaping @Sendable (BGTask) -> Void) -> Bool,
    reconcile: Bool = true,
    handler: @escaping @Sendable (String) -> (any ExactBackgroundTaskHandler)?
  ) -> Bool {
    lock.withLock { slotRegistrationAttempted = true }
    let slots = catalog.allDeclaredSlots()
    var allAccepted = true
    var acceptedSlots: Set<String> = []
    for slot in slots {
      if registerPhysicalSlot(slot, using: registerSlot, handler: handler) {
        acceptedSlots.insert(slot)
      } else {
        allAccepted = false
      }
    }
    if reconcile {
      _ = reconcilePendingSlots(onlySlots: acceptedSlots)
    }
    return allAccepted
  }

  /// Normalizes persisted state (reverting unconfirmed tentative records, removing retired tasks,
  /// folding orphaned mid-wake successors into `oneShotDueMs`, and persisting rebound slots),
  /// completes any deferred sign-out epoch fences, and re-submits a `BGTaskRequest` for every
  /// accepted physical slot that has stored due work or pending repair.
  @discardableResult
  public func reconcilePendingSlots(onlySlots: Set<String>? = nil) -> Bool {
    let now = clockMs()
    let complete: Bool = store.exclusive {
      reconcilePendingSlotsLocked(onlySlots: onlySlots, nowMs: now)
    }
    if complete {
      lock.withLock { reconcileRetryAttempts = 0 }
    } else {
      scheduleBoundedReconcileRetryIfNeeded()
    }
    return complete
  }

  private func scheduleBoundedReconcileRetryIfNeeded() {
    let delay: TimeInterval? = lock.withLock {
      guard reconcileIncomplete || !pendingSlotSubmissions.isEmpty else { return nil }
      guard !reconcileRetryScheduled, reconcileRetryAttempts < Self.maxReconcileRetryAttempts else {
        return nil
      }
      let idx = min(reconcileRetryAttempts, Self.reconcileRetryDelaysSeconds.count - 1)
      reconcileRetryScheduled = true
      reconcileRetryAttempts += 1
      return Self.reconcileRetryDelaysSeconds[idx]
    }
    guard let delay else { return }
    reconcileRetry(delay) { [weak self] in
      guard let self else { return }
      self.lock.withLock { self.reconcileRetryScheduled = false }
      _ = self.reconcilePendingSlots()
    }
  }

  private func reconcilePendingSlotsLocked(onlySlots: Set<String>?, nowMs: Int64) -> Bool {
    var anyFailed = false
    if (try? applyPendingStoreOpsLocked()) == nil {
      anyFailed = true
    }
    let fencedAccounts = lock.withLock { pendingEpochBumpAccounts.union(failedSignOutAccounts) }
    for accountId in fencedAccounts.sorted() {
      if (try? syncAccountEpochBeforeWriteLocked(accountId: accountId)) == nil {
        anyFailed = true
      }
    }
    guard let all = try? store.loadAll() else {
      lock.withLock { reconcileIncomplete = true }
      return false
    }
    var activeSlots: Set<String> = []
    for raw in all {
      switch normalizePersistedRegistrationLocked(raw, nowMs: nowMs) {
      case .blocked:
        anyFailed = true
        markSlotPendingLocked(raw.slotIdentifier)
        if let priorSlot = raw.tentativePrior?.slotIdentifier {
          markSlotPendingLocked(priorSlot)
        }
      case .none:
        continue
      case .accepted(let normalized):
        guard normalized.earliestDueMs != nil else { continue }
        do {
          guard try isAccountRegistrationCurrentLocked(normalized) else { continue }
        } catch {
          anyFailed = true
          continue
        }
        if let onlySlots, !onlySlots.contains(normalized.slotIdentifier) { continue }
        guard isSlotPermittedLocked(normalized.slotIdentifier) else { continue }
        activeSlots.insert(normalized.slotIdentifier)
      }
    }
    let pendingSlots: Set<String> = lock.withLock {
      if slotRegistrationAttempted {
        pendingSlotSubmissions.formIntersection(registeredSlots)
      }
      return pendingSlotSubmissions
    }
    for slotId in pendingSlots {
      if let onlySlots, !onlySlots.contains(slotId) { continue }
      guard isSlotPermittedLocked(slotId) else { continue }
      activeSlots.insert(slotId)
    }
    for slotId in activeSlots.sorted() {
      do {
        try submitSlotLocked(slotIdentifier: slotId, nowMs: nowMs)
      } catch {
        anyFailed = true
        markSlotPendingLocked(slotId)
      }
    }
    let stillPending = lock.withLock { !pendingSlotSubmissions.isEmpty }
    let incomplete = anyFailed || (onlySlots == nil && stillPending)
    lock.withLock { reconcileIncomplete = incomplete }
    return !incomplete
  }

  private func reconcilePendingIfNeededLocked(nowMs: Int64) {
    let needed = lock.withLock { reconcileIncomplete || !pendingSlotSubmissions.isEmpty }
    guard needed else { return }
    if reconcilePendingSlotsLocked(onlySlots: nil, nowMs: nowMs) {
      lock.withLock { reconcileRetryAttempts = 0 }
    }
  }

  /// Atomically reserves a physical slot identifier for once-only `BGTaskScheduler` registration.
  public func registerPhysicalSlot(
    _ slotIdentifier: String,
    using registerSlot: (String, @escaping @Sendable (BGTask) -> Void) -> Bool,
    handler: @escaping @Sendable (String) -> (any ExactBackgroundTaskHandler)?
  ) -> Bool {
    let reserved = lock.withLock { () -> Bool in
      if registeredSlots.contains(slotIdentifier) { return false }
      registeredSlots.insert(slotIdentifier)
      return true
    }
    guard reserved else { return false }
    let accepted = registerSlot(slotIdentifier) { [weak self] task in
      guard let self else {
        task.setTaskCompleted(success: false)
        return
      }
      self.handleSystemWake(task: task, handler: handler)
    }
    if !accepted {
      lock.withLock { _ = registeredSlots.remove(slotIdentifier) }
    }
    return accepted
  }

  /// Idempotent recurring registration: repeating the same account, epoch, slot, constraints,
  /// and interval preserves the existing `nextRecurringDueMs` without postponing eligibility.
  /// Same-account interval updates keep the existing registration token so a running wake is not revoked.
  public func registerSync(_ request: ExactBackgroundSyncRequest) throws {
    try catalog.validate(
      taskId: request.taskId, accountId: request.accountId, maxTaskIdBytes: Self.maxTaskIdBytes)
    guard request.minIntervalMs >= Self.minSyncIntervalMs,
      request.minIntervalMs <= Self.maxDurationMs
    else {
      throw ModuleCallError.invalidArgument(
        field: "minIntervalMs",
        detail: "minIntervalMs must be in \(Self.minSyncIntervalMs)...\(Self.maxDurationMs)"
      )
    }
    let (slotId, resolvedConstraints) = try catalog.resolve(
      taskId: request.taskId, fallback: request.constraints)
    let resolvedRequest = ExactBackgroundSyncRequest(
      taskId: request.taskId,
      accountId: request.accountId,
      minIntervalMs: request.minIntervalMs,
      constraints: resolvedConstraints
    )
    let now = clockMs()
    var revokeHandlers: [@Sendable (ExactBackgroundCancelReason) -> Void] = []
    var needsRetry = false
    defer {
      if needsRetry {
        scheduleBoundedReconcileRetryIfNeeded()
      }
    }

    try store.exclusive {
      try ensureSlotPermittedLocked(slotId)
      try applyPendingStoreOpsLocked()
      let epoch = try syncAccountEpochBeforeWriteLocked(accountId: resolvedRequest.accountId)
      let prior = try loadAcceptedRegistrationLocked(taskId: resolvedRequest.taskId)
      let slotNeedsRepair = lock.withLock {
        pendingSlotSubmissions.contains(slotId) || reconcileIncomplete
      }
      if !slotNeedsRepair,
        let prior,
        prior.request.accountId == resolvedRequest.accountId,
        prior.accountPartitionEpoch == epoch,
        prior.slotIdentifier == slotId,
        prior.request.constraints == resolvedConstraints,
        prior.recurringIntervalMs == resolvedRequest.minIntervalMs,
        prior.nextRecurringDueMs != nil
      {
        return
      }

      let sameOwner =
        prior?.request.accountId == resolvedRequest.accountId
        && prior?.accountPartitionEpoch == epoch
      let preservedDue: Int64? =
        if sameOwner,
          let prior,
          prior.recurringIntervalMs == resolvedRequest.minIntervalMs,
          let existingDue = prior.nextRecurringDueMs
        {
          min(existingDue, exactBgSaturatingAdd(now, resolvedRequest.minIntervalMs))
        } else {
          nil
        }
      let nextDue = preservedDue ?? exactBgSaturatingAdd(now, resolvedRequest.minIntervalMs)
      let token = sameOwner ? (prior?.token ?? UUID().uuidString) : UUID().uuidString
      let registration = ExactBackgroundRegistration(
        request: resolvedRequest,
        token: token,
        slotIdentifier: slotId,
        accountPartitionEpoch: epoch,
        recurringIntervalMs: resolvedRequest.minIntervalMs,
        nextRecurringDueMs: nextDue,
        oneShotDueMs: sameOwner ? prior?.oneShotDueMs : nil,
        successorOneShotDueMs: sameOwner ? prior?.successorOneShotDueMs : nil,
        isTentative: true,
        tentativePrior: prior.map(ExactBackgroundPriorSnapshot.init)
      )
      try store.save(registration)
      var submittedSlot = false
      do {
        try submitSlotLocked(
          slotIdentifier: slotId, nowMs: now, allowingTentativeTaskId: resolvedRequest.taskId)
        submittedSlot = true
        try store.save(registration.confirmed())
        resubmitOldSlotIfChangedLocked(oldSlot: prior?.slotIdentifier, newSlot: slotId, nowMs: now)
      } catch {
        var restored = false
        if let prior {
          if (try? store.save(prior)) != nil { restored = true }
        } else {
          if (try? store.remove(taskId: resolvedRequest.taskId)) != nil { restored = true }
        }
        if !restored {
          lock.withLock { pendingRollbacks[resolvedRequest.taskId] = prior }
        }
        if submittedSlot {
          needsRetry = reconcileAfterFailedConfirmLocked(
            slotId: slotId, restored: restored, nowMs: now)
        }
        throw error
      }
      reconcilePendingIfNeededLocked(nowMs: now)
      if !sameOwner {
        revokeHandlers = lock.withLock {
          activeWakes[resolvedRequest.taskId]?.context.detachCancelHandlers(.revoked) ?? []
        }
      }
    }
    for handler in revokeHandlers {
      handler(.revoked)
    }
  }

  /// Coalescing one-shot demand. Preserves successor demand arriving while `taskId` is executing.
  public func requestSync(_ request: ExactBackgroundOneShotRequest) throws {
    try catalog.validate(
      taskId: request.taskId, accountId: request.accountId, maxTaskIdBytes: Self.maxTaskIdBytes)
    guard request.minDelayMs >= 0, request.minDelayMs <= Self.maxDurationMs else {
      throw ModuleCallError.invalidArgument(
        field: "minDelayMs",
        detail: "minDelayMs must be in 0...\(Self.maxDurationMs)"
      )
    }
    let (slotId, resolvedConstraints) = try catalog.resolve(
      taskId: request.taskId, fallback: ExactBackgroundConstraints())
    let now = clockMs()
    let dueMs = exactBgSaturatingAdd(now, request.minDelayMs)
    var revokeHandlers: [@Sendable (ExactBackgroundCancelReason) -> Void] = []
    var needsRetry = false
    defer {
      if needsRetry {
        scheduleBoundedReconcileRetryIfNeeded()
      }
    }

    try store.exclusive {
      try ensureSlotPermittedLocked(slotId)
      try applyPendingStoreOpsLocked()
      let epoch = try syncAccountEpochBeforeWriteLocked(accountId: request.accountId)
      let prior = try loadAcceptedRegistrationLocked(taskId: request.taskId)
      let sameOwner =
        prior?.request.accountId == request.accountId && prior?.accountPartitionEpoch == epoch
      let isSameActive: Bool = lock.withLock {
        guard let active = activeWakes[request.taskId] else { return false }
        return active.context.cancellationReason != .revoked
          && active.accountId == request.accountId
          && active.accountPartitionEpoch == epoch
      }
      let baseRequest = ExactBackgroundSyncRequest(
        taskId: request.taskId,
        accountId: request.accountId,
        minIntervalMs: prior?.recurringIntervalMs ?? Self.minSyncIntervalMs,
        constraints: resolvedConstraints
      )
      let tentativePrior = isSameActive ? nil : prior.map(ExactBackgroundPriorSnapshot.init)
      let updated: ExactBackgroundRegistration
      if sameOwner, let prior {
        let nextOneShot =
          isSameActive
          ? prior.oneShotDueMs
          : (prior.oneShotDueMs.map { min($0, dueMs) } ?? dueMs)
        let nextSuccessor =
          isSameActive
          ? (prior.successorOneShotDueMs.map { min($0, dueMs) } ?? dueMs)
          : prior.successorOneShotDueMs
        updated = ExactBackgroundRegistration(
          request: baseRequest,
          token: prior.token,
          slotIdentifier: slotId,
          accountPartitionEpoch: epoch,
          recurringIntervalMs: prior.recurringIntervalMs,
          nextRecurringDueMs: prior.nextRecurringDueMs,
          oneShotDueMs: nextOneShot,
          successorOneShotDueMs: nextSuccessor,
          isTentative: !isSameActive,
          tentativePrior: tentativePrior
        )
      } else {
        updated = ExactBackgroundRegistration(
          request: baseRequest,
          token: UUID().uuidString,
          slotIdentifier: slotId,
          accountPartitionEpoch: epoch,
          recurringIntervalMs: nil,
          nextRecurringDueMs: nil,
          oneShotDueMs: dueMs,
          successorOneShotDueMs: nil,
          isTentative: !isSameActive,
          tentativePrior: tentativePrior
        )
      }
      try store.save(updated)
      if !isSameActive {
        var submittedSlot = false
        do {
          try submitSlotLocked(
            slotIdentifier: slotId, nowMs: now, allowingTentativeTaskId: request.taskId)
          submittedSlot = true
          try store.save(updated.confirmed())
          resubmitOldSlotIfChangedLocked(
            oldSlot: prior?.slotIdentifier, newSlot: slotId, nowMs: now)
        } catch {
          var restored = false
          if let prior {
            if (try? store.save(prior)) != nil { restored = true }
          } else {
            if (try? store.remove(taskId: request.taskId)) != nil { restored = true }
          }
          if !restored {
            lock.withLock { pendingRollbacks[request.taskId] = prior }
          }
          if submittedSlot {
            needsRetry = reconcileAfterFailedConfirmLocked(
              slotId: slotId, restored: restored, nowMs: now)
          }
          throw error
        }
      }
      reconcilePendingIfNeededLocked(nowMs: now)
      if !sameOwner {
        revokeHandlers = lock.withLock {
          activeWakes[request.taskId]?.context.detachCancelHandlers(.revoked) ?? []
        }
      }
    }
    for handler in revokeHandlers {
      handler(.revoked)
    }
  }

  /// Withdraws all demand for `taskId` and revokes any active invocation for it.
  @discardableResult
  public func unregisterSync(taskId: String) throws -> Bool {
    var revokeHandlers: [@Sendable (ExactBackgroundCancelReason) -> Void] = []
    defer {
      for handler in revokeHandlers {
        handler(.revoked)
      }
    }
    return try store.exclusive {
      try applyPendingStoreOpsLocked()
      let existing = try store.load(taskId: taskId)
      try store.remove(taskId: taskId)
      revokeHandlers = lock.withLock {
        activeWakes[taskId]?.context.detachCancelHandlers(.revoked) ?? []
      }
      guard let existing else {
        return false
      }
      let now = clockMs()
      let effectiveSlot =
        catalog.effectiveRegistration(existing)?.slotIdentifier ?? existing.slotIdentifier
      try submitSlotLocked(slotIdentifier: effectiveSlot, nowMs: now)
      if existing.slotIdentifier != effectiveSlot {
        try? submitSlotLocked(slotIdentifier: existing.slotIdentifier, nowMs: now)
      }
      reconcilePendingIfNeededLocked(nowMs: now)
      return true
    }
  }

  /// Sign-out fencing (`LLP 1209.003` D2, `LLP 1266.003`): increments durable and in-memory
  /// `accountPartitionEpoch`, marks the account fenced and pending durable bump if persistence
  /// fails, cancels touched slots on failure and marks them for reconciliation so healthy
  /// siblings are rearmed once storage recovers, and revokes active wakes outside locks.
  @discardableResult
  public func cancelSchedules(forAccount accountId: String) throws -> Int {
    var revokeHandlers: [@Sendable (ExactBackgroundCancelReason) -> Void] = []
    var firstError: (any Error)?
    var removedCount = 0
    var durableEpochFailed = false
    var loadAllFailed = false
    var needsRetry = false

    store.exclusive {
      _ = try? applyPendingStoreOpsLocked()
      let persistedBase = (try? store.loadAccountEpoch(accountId: accountId)) ?? 0
      let nextMemEpoch: UInt64 = lock.withLock {
        let base = max(persistedBase, inMemoryAccountEpochs[accountId] ?? 0)
        let bumped = base &+ 1
        inMemoryAccountEpochs[accountId] = bumped
        for active in activeWakes.values where active.accountId == accountId {
          revokeHandlers.append(contentsOf: active.context.detachCancelHandlers(.revoked))
        }
        return bumped
      }
      do {
        let persistedEpoch = try store.bumpAccountEpoch(accountId: accountId)
        lock.withLock {
          inMemoryAccountEpochs[accountId] = max(nextMemEpoch, persistedEpoch)
          _ = pendingEpochBumpAccounts.remove(accountId)
        }
      } catch {
        durableEpochFailed = true
        firstError = error
        lock.withLock {
          _ = failedSignOutAccounts.insert(accountId)
          _ = pendingEpochBumpAccounts.insert(accountId)
        }
      }

      let allRows: [ExactBackgroundRegistration]
      do {
        allRows = try store.loadAll()
      } catch {
        loadAllFailed = true
        firstError = firstError ?? error
        allRows = []
      }

      func recordSlots(_ reg: ExactBackgroundRegistration, into set: inout Set<String>) {
        set.insert(reg.slotIdentifier)
        if let rebound = catalog.effectiveRegistration(reg) { set.insert(rebound.slotIdentifier) }
        if let priorSlot = reg.tentativePrior?.slotIdentifier { set.insert(priorSlot) }
      }
      var touchedSlots: Set<String> = []
      var failedRemoveSlots: Set<String> = []
      for reg in allRows {
        if reg.isTentative {
          let accepted = reg.tentativePrior?.toRegistration()
          if let accepted, accepted.request.accountId != accountId {
            guard reg.request.accountId == accountId else { continue }
            recordSlots(reg, into: &touchedSlots)
            recordSlots(accepted, into: &touchedSlots)
            do {
              try store.save(accepted)
              lock.withLock { _ = pendingRollbacks.removeValue(forKey: reg.request.taskId) }
            } catch {
              recordSlots(reg, into: &failedRemoveSlots)
              recordSlots(accepted, into: &failedRemoveSlots)
              firstError = firstError ?? error
            }
            continue
          }
          guard accepted?.request.accountId == accountId || reg.request.accountId == accountId
          else { continue }
        } else if reg.request.accountId != accountId {
          continue
        }
        recordSlots(reg, into: &touchedSlots)
        do {
          try store.remove(taskId: reg.request.taskId)
          lock.withLock { _ = pendingRollbacks.removeValue(forKey: reg.request.taskId) }
          removedCount += 1
        } catch {
          recordSlots(reg, into: &failedRemoveSlots)
          firstError = firstError ?? error
        }
      }
      if loadAllFailed {
        let declaredSlots = catalog.allDeclaredSlots()
        let knownSlots: Set<String> = lock.withLock { registeredSlots.union(declaredSlots) }
        for slotId in knownSlots {
          scheduler.cancel(taskRequestWithIdentifier: slotId)
          markSlotPendingLocked(slotId)
        }
        lock.withLock { reconcileIncomplete = true }
        needsRetry = true
      }
      let now = clockMs()
      for slotId in touchedSlots {
        if durableEpochFailed || failedRemoveSlots.contains(slotId) {
          scheduler.cancel(taskRequestWithIdentifier: slotId)
          markSlotPendingLocked(slotId)
          lock.withLock { reconcileIncomplete = true }
          needsRetry = true
          continue
        }
        do {
          try submitSlotLocked(slotIdentifier: slotId, nowMs: now)
        } catch {
          scheduler.cancel(taskRequestWithIdentifier: slotId)
          markSlotPendingLocked(slotId)
          lock.withLock { reconcileIncomplete = true }
          needsRetry = true
          firstError = firstError ?? error
        }
      }
    }

    for handler in revokeHandlers {
      handler(.revoked)
    }
    if needsRetry {
      scheduleBoundedReconcileRetryIfNeeded()
    }
    if let firstError { throw firstError }
    return removedCount
  }

  /// Handles an OS `BGTask` wake on a physical slot using the due-aware persistent round-robin cursor.
  public func handleSystemWake(
    task: BGTask,
    handler: @escaping @Sendable (String) -> (any ExactBackgroundTaskHandler)?
  ) {
    handleWake(
      slotIdentifier: task.identifier,
      onExpiration: { hook in task.expirationHandler = hook },
      complete: { task.setTaskCompleted(success: $0) },
      handler: handler
    )
  }

  /// Handles an OS `BGTask` wake delegating directly to an `ExactBackgroundStoreOwnerWake`.
  /// Always retains the delivered physical `task.identifier` so a refresh wake can never admit
  /// a processing task; resolves a unique declared logical task mapped to `task.identifier`
  /// (or verifies an explicit `taskId` maps to `task.identifier`), failing closed otherwise.
  public func handleSystemWake(
    task: BGTask,
    taskId: String? = nil,
    storeOwner: ExactBackgroundStoreOwnerWake
  ) {
    guard
      let resolvedTaskId = catalog.resolveStoreOwnerTaskId(
        slotIdentifier: task.identifier, explicitTaskId: taskId)
    else {
      task.setTaskCompleted(success: false)
      return
    }
    handleStoreOwnerWake(
      slotIdentifier: task.identifier,
      onlyTaskId: resolvedTaskId,
      onExpiration: { hook in task.expirationHandler = hook },
      complete: { task.setTaskCompleted(success: $0) },
      storeOwner: storeOwner
    )
  }

  func handleWake(
    slotIdentifier: String,
    onlyTaskId: String? = nil,
    onExpiration: (@escaping @Sendable () -> Void) -> Void,
    complete: (Bool) -> Void,
    handler: @escaping @Sendable (String) -> (any ExactBackgroundTaskHandler)?
  ) {
    let gate = ExactBackgroundWakeGate()
    let wakeId = UUID()

    func finishOnce(_ success: Bool) {
      let shouldComplete: Bool = gate.lock.withLock {
        guard !gate.completed else { return false }
        gate.completed = true
        gate.active = false
        gate.context = nil
        return true
      }
      if shouldComplete {
        complete(success)
      }
    }

    let storeRef = store
    onExpiration {
      let pending: [@Sendable (ExactBackgroundCancelReason) -> Void] = storeRef.exclusive {
        let contextToExpire: ExactBackgroundWakeContext? = gate.lock.withLock {
          guard gate.active && !gate.expired else { return nil }
          gate.expired = true
          return gate.context
        }
        return contextToExpire?.detachCancelHandlers(.osExpiration) ?? []
      }
      for hook in pending {
        hook(.osExpiration)
      }
    }

    enum Selection {
      case idle(resubmit: Bool, success: Bool)
      case unreadable
      case ready(ExactBackgroundRegistration, ExactBackgroundWakeContext)
    }

    let now = clockMs()
    let selection: Selection = store.exclusive {
      _ = try? applyPendingStoreOpsLocked()
      guard let all = try? store.loadAll() else {
        lock.withLock { _ = pendingSlotSubmissions.insert(slotIdentifier) }
        submitSlotWithBackoff(slotIdentifier: slotIdentifier, delayMs: Self.defaultRetryBackoffMs)
        return .unreadable
      }
      var slotRegistrations: [ExactBackgroundRegistration] = []
      var hadBlockedForSlot = false
      for raw in all {
        switch normalizePersistedRegistrationLocked(raw, nowMs: now) {
        case .blocked:
          if raw.slotIdentifier == slotIdentifier
            || raw.tentativePrior?.slotIdentifier == slotIdentifier
          {
            hadBlockedForSlot = true
          }
        case .none:
          continue
        case .accepted(let reg):
          guard reg.slotIdentifier == slotIdentifier, reg.earliestDueMs != nil else { continue }
          do {
            guard try isAccountRegistrationCurrentLocked(reg) else { continue }
          } catch {
            lock.withLock { _ = pendingSlotSubmissions.insert(slotIdentifier) }
            submitSlotWithBackoff(
              slotIdentifier: slotIdentifier, delayMs: Self.defaultRetryBackoffMs)
            return .unreadable
          }
          slotRegistrations.append(reg)
        }
      }

      if slotRegistrations.isEmpty {
        if hadBlockedForSlot {
          lock.withLock { _ = pendingSlotSubmissions.insert(slotIdentifier) }
          submitSlotWithBackoff(slotIdentifier: slotIdentifier, delayMs: Self.defaultRetryBackoffMs)
          return .unreadable
        }
        return .idle(resubmit: false, success: true)
      }

      let dueCandidates =
        slotRegistrations
        .filter { ($0.earliestDueMs ?? Int64.max) <= now }
        .filter { reg in
          if let onlyTaskId, reg.request.taskId != onlyTaskId { return false }
          return lock.withLock { activeWakes[reg.request.taskId] == nil }
        }
        .sorted { $0.request.taskId < $1.request.taskId }

      guard !dueCandidates.isEmpty else {
        return .idle(resubmit: true, success: true)
      }

      let cursor = try? store.loadSlotCursor(slotIdentifier: slotIdentifier)
      let chosen: ExactBackgroundRegistration
      if let cursor, let next = dueCandidates.first(where: { $0.request.taskId > cursor }) {
        chosen = next
      } else {
        chosen = dueCandidates[0]
      }

      // Keep `oneShotDueMs` durable on disk until `settleAfterWake` clears it on success,
      // so a process kill mid-wake never loses requested one-shot demand.
      let authority = ExactBackgroundWakeAuthority(
        registration: chosen,
        store: store,
        live: { [weak self, weak gate] in
          guard let gate, let self else { return false }
          let gateLive = gate.lock.withLock { gate.active && !gate.expired }
          guard gateLive else { return false }
          return self.lock.withLock {
            guard !self.failedSignOutAccounts.contains(chosen.request.accountId) else {
              return false
            }
            let memEpoch = self.inMemoryAccountEpochs[chosen.request.accountId] ?? 0
            guard memEpoch <= chosen.accountPartitionEpoch else { return false }
            guard let active = self.activeWakes[chosen.request.taskId] else { return false }
            return active.wakeId == wakeId && !active.context.isExpired
          }
        }
      )
      let context = ExactBackgroundWakeContext(authority: authority)
      let alreadyExpired = gate.lock.withLock { () -> Bool in
        if gate.expired {
          gate.context = nil
          return true
        }
        gate.context = context
        return false
      }
      if alreadyExpired {
        return .idle(resubmit: true, success: false)
      }
      if onlyTaskId == nil {
        try? store.saveSlotCursor(slotIdentifier: slotIdentifier, taskId: chosen.request.taskId)
      }
      lock.withLock {
        activeWakes[chosen.request.taskId] = ExactBackgroundActiveWake(
          wakeId: wakeId,
          taskId: chosen.request.taskId,
          accountId: chosen.request.accountId,
          accountPartitionEpoch: chosen.accountPartitionEpoch,
          context: context
        )
      }
      return .ready(chosen, context)
    }

    switch selection {
    case .idle(let resubmit, let success):
      var finishOk = success
      if resubmit {
        store.exclusive {
          do {
            try submitSlotLocked(slotIdentifier: slotIdentifier, nowMs: clockMs())
          } catch {
            lock.withLock { _ = pendingSlotSubmissions.insert(slotIdentifier) }
            submitSlotWithBackoff(
              slotIdentifier: slotIdentifier, delayMs: Self.defaultRetryBackoffMs)
            finishOk = false
          }
        }
      }
      finishOnce(finishOk)
      return
    case .unreadable:
      // Backoff was already submitted inside `store.exclusive` when read failure was discovered.
      finishOnce(false)
      return
    case .ready(let registration, let context):
      guard let taskHandler = handler(registration.request.taskId) else {
        // Missing handler: advance this task past now (full interval for recurring, backoff
        // for one-shot) and re-submit the shared slot so healthy sibling tasks keep running.
        _ = settleAfterWake(
          registration: registration,
          wakeId: wakeId,
          outcome: nil,
          gate: gate,
          context: context,
          startedAtMs: now,
          finishedAtMs: clockMs()
        )
        finishOnce(false)
        return
      }
      let outcome = taskHandler.run(context: context)
      let completedOk = settleAfterWake(
        registration: registration,
        wakeId: wakeId,
        outcome: outcome,
        gate: gate,
        context: context,
        startedAtMs: now,
        finishedAtMs: clockMs()
      )
      finishOnce(completedOk)
    }
  }

  /// Store-owner wake entrypoint matching `ExactBackgroundStoreOwnerWake` (Notes outbox drain).
  func handleWake(
    taskId: String,
    onExpiration: (@escaping @Sendable () -> Void) -> Void,
    complete: (Bool) -> Void,
    storeOwner: ExactBackgroundStoreOwnerWake
  ) {
    let slotId = catalog.slotIdentifier(forTaskId: taskId)
    handleStoreOwnerWake(
      slotIdentifier: slotId,
      onlyTaskId: taskId,
      onExpiration: onExpiration,
      complete: complete,
      storeOwner: storeOwner
    )
  }

  private func handleStoreOwnerWake(
    slotIdentifier: String,
    onlyTaskId: String,
    onExpiration: (@escaping @Sendable () -> Void) -> Void,
    complete: (Bool) -> Void,
    storeOwner: ExactBackgroundStoreOwnerWake
  ) {
    handleWake(
      slotIdentifier: slotIdentifier,
      onlyTaskId: onlyTaskId,
      onExpiration: onExpiration,
      complete: complete,
      handler: { _ in ExactBackgroundStoreOwnerAdapter(storeOwner: storeOwner) }
    )
  }

  private enum WakeSettlement {
    case done
    case retryOrExpired
    case missingHandler
  }

  private func settleAfterWake(
    registration: ExactBackgroundRegistration,
    wakeId: UUID,
    outcome: ExactBackgroundHandlerOutcome?,
    gate: ExactBackgroundWakeGate,
    context: ExactBackgroundWakeContext,
    startedAtMs: Int64,
    finishedAtMs: Int64
  ) -> Bool {
    store.exclusive {
      _ = try? applyPendingStoreOpsLocked()
      let expired = gate.lock.withLock { gate.expired } || context.isExpired
      let activeMatches: Bool = lock.withLock {
        let matches =
          activeWakes[registration.request.taskId]?.wakeId == wakeId
          && !failedSignOutAccounts.contains(registration.request.accountId)
          && (inMemoryAccountEpochs[registration.request.accountId] ?? 0)
            <= registration.accountPartitionEpoch
        if activeWakes[registration.request.taskId]?.wakeId == wakeId {
          activeWakes.removeValue(forKey: registration.request.taskId)
        }
        return matches
      }
      gate.lock.withLock {
        gate.active = false
        gate.context = nil
      }
      context.markSettled()

      let rawCurrent: ExactBackgroundRegistration?
      do {
        rawCurrent = try store.load(taskId: registration.request.taskId)
      } catch {
        lock.withLock { _ = pendingSlotSubmissions.insert(registration.slotIdentifier) }
        submitSlotWithBackoff(
          slotIdentifier: registration.slotIdentifier, delayMs: Self.defaultRetryBackoffMs)
        return false
      }
      let pendingRollbackEntry: ExactBackgroundRegistration?? = lock.withLock {
        pendingRollbacks[registration.request.taskId]
      }
      let authoritativeRaw: ExactBackgroundRegistration?
      if let pendingRollbackEntry {
        authoritativeRaw = pendingRollbackEntry
      } else if let rawCurrent, rawCurrent.isTentative {
        authoritativeRaw = rawCurrent.tentativePrior?.toRegistration()
      } else {
        authoritativeRaw = rawCurrent
      }
      guard let authoritativeRaw,
        let current = catalog.effectiveRegistration(authoritativeRaw),
        current.request.accountId == registration.request.accountId,
        current.accountPartitionEpoch == registration.accountPartitionEpoch,
        current.token == registration.token,
        (try? isAccountRegistrationCurrentLocked(current)) == true
      else {
        do {
          try submitSlotLocked(slotIdentifier: registration.slotIdentifier, nowMs: finishedAtMs)
        } catch {
          lock.withLock { _ = pendingSlotSubmissions.insert(registration.slotIdentifier) }
          submitSlotWithBackoff(
            slotIdentifier: registration.slotIdentifier, delayMs: Self.defaultRetryBackoffMs)
        }
        return false
      }

      let settlement: WakeSettlement
      var completedOk: Bool
      if let outcome {
        if !expired && activeMatches && outcome == .done {
          settlement = .done
          completedOk = true
        } else {
          settlement = .retryOrExpired
          completedOk = false
        }
      } else {
        settlement = .missingHandler
        completedOk = false
      }

      let hadDueOneShot = current.oneShotDueMs.map { $0 <= startedAtMs } ?? false
      var nextOneShot = current.oneShotDueMs
      var nextRecurring = current.nextRecurringDueMs
      switch settlement {
      case .done:
        if hadDueOneShot {
          nextOneShot = nil
        }
        if let interval = current.recurringIntervalMs {
          nextRecurring = exactBgSaturatingAdd(finishedAtMs, interval)
        }
      case .retryOrExpired:
        let retryAt = exactBgSaturatingAdd(finishedAtMs, Self.defaultRetryBackoffMs)
        if hadDueOneShot || current.recurringIntervalMs == nil {
          nextOneShot = retryAt
        }
        if let interval = current.recurringIntervalMs {
          nextRecurring = exactBgSaturatingAdd(
            finishedAtMs, min(Self.defaultRetryBackoffMs, interval))
        }
      case .missingHandler:
        if hadDueOneShot {
          nextOneShot = exactBgSaturatingAdd(finishedAtMs, Self.defaultRetryBackoffMs)
        }
        if let interval = current.recurringIntervalMs {
          nextRecurring = exactBgSaturatingAdd(finishedAtMs, interval)
        }
      }
      if let successor = current.successorOneShotDueMs {
        nextOneShot = nextOneShot.map { min($0, successor) } ?? successor
      }

      do {
        if nextOneShot == nil && nextRecurring == nil {
          try store.remove(taskId: current.request.taskId)
        } else {
          let updated = current.updating(
            nextRecurringDueMs: .some(nextRecurring),
            oneShotDueMs: .some(nextOneShot),
            successorOneShotDueMs: .some(nil)
          )
          try store.save(updated)
        }
        lock.withLock {
          _ = pendingRollbacks.removeValue(forKey: current.request.taskId)
        }
      } catch {
        // Persistence failed: never acknowledge success or immediately resubmit the stale due row.
        markSlotPendingLocked(current.slotIdentifier)
        submitSlotWithBackoff(
          slotIdentifier: current.slotIdentifier, delayMs: Self.defaultRetryBackoffMs)
        return false
      }

      do {
        try submitSlotLocked(slotIdentifier: current.slotIdentifier, nowMs: finishedAtMs)
      } catch {
        markSlotPendingLocked(current.slotIdentifier)
        submitSlotWithBackoff(
          slotIdentifier: current.slotIdentifier, delayMs: Self.defaultRetryBackoffMs)
        completedOk = false
      }
      reconcilePendingIfNeededLocked(nowMs: finishedAtMs)
      return completedOk
    }
  }

  private func applyPendingStoreOpsLocked() throws {
    let rollbacks = lock.withLock { pendingRollbacks }
    for (taskId, prior) in rollbacks {
      if let current = try store.load(taskId: taskId), current.isTentative {
        let restored = prior ?? current.tentativePrior?.toRegistration()
        if let restored {
          try store.save(restored)
          markSlotPendingLocked(restored.slotIdentifier)
        } else {
          try store.remove(taskId: taskId)
          markSlotPendingLocked(current.slotIdentifier)
        }
      }
      lock.withLock { _ = pendingRollbacks.removeValue(forKey: taskId) }
    }
  }

  private func loadAcceptedRegistrationLocked(taskId: String) throws -> ExactBackgroundRegistration?
  {
    guard let raw = try store.load(taskId: taskId) else { return nil }
    guard raw.isTentative else { return raw }
    let restored = raw.tentativePrior?.toRegistration()
    if let restored {
      try store.save(restored)
      markSlotPendingLocked(restored.slotIdentifier)
      return restored
    }
    try store.remove(taskId: taskId)
    markSlotPendingLocked(raw.slotIdentifier)
    return nil
  }

  private func isSlotPermittedLocked(_ slotIdentifier: String) -> Bool {
    lock.withLock { !slotRegistrationAttempted || registeredSlots.contains(slotIdentifier) }
  }

  private func markSlotPendingLocked(_ slotIdentifier: String) {
    lock.withLock {
      if !slotRegistrationAttempted || registeredSlots.contains(slotIdentifier) {
        _ = pendingSlotSubmissions.insert(slotIdentifier)
      }
    }
  }

  private func ensureSlotPermittedLocked(_ slotIdentifier: String) throws {
    guard isSlotPermittedLocked(slotIdentifier) else {
      throw ModuleCallError.invalidArgument(
        field: "taskId",
        detail:
          "background slot \(slotIdentifier) was refused by BGTaskScheduler.register; check Info.plist BGTaskSchedulerPermittedIdentifiers"
      )
    }
  }

  /// Normalizes a persisted registration: reverts unconfirmed tentative records, removes retired
  /// IDs, folds orphaned mid-wake successors when not in-flight, and clamps backward drift.
  private func normalizePersistedRegistrationLocked(
    _ raw: ExactBackgroundRegistration,
    nowMs: Int64
  ) -> NormalizedRegistration {
    if lock.withLock({ pendingRollbacks[raw.request.taskId] != nil }) {
      return .blocked
    }
    let base: ExactBackgroundRegistration
    if raw.isTentative {
      if let reverted = raw.tentativePrior?.toRegistration() {
        guard (try? store.save(reverted)) != nil else { return .blocked }
        markSlotPendingLocked(reverted.slotIdentifier)
        base = reverted
      } else {
        guard (try? store.remove(taskId: raw.request.taskId)) != nil else { return .blocked }
        markSlotPendingLocked(raw.slotIdentifier)
        return .none
      }
    } else {
      base = raw
    }
    guard let rebound = catalog.effectiveRegistration(base) else {
      if catalog.strictDeclarations {
        try? store.remove(taskId: base.request.taskId)
      }
      return .none
    }
    var current = rebound
    var changed = current != base
    let isActive = lock.withLock { activeWakes[current.request.taskId] != nil }
    if !isActive, let orphanSuccessor = current.successorOneShotDueMs {
      let mergedOneShot = current.oneShotDueMs.map { min($0, orphanSuccessor) } ?? orphanSuccessor
      current = current.updating(
        oneShotDueMs: .some(mergedOneShot),
        successorOneShotDueMs: .some(nil)
      )
      changed = true
    }
    if let interval = current.recurringIntervalMs,
      let due = current.nextRecurringDueMs,
      due > exactBgSaturatingAdd(nowMs, interval)
    {
      current = current.updating(nextRecurringDueMs: .some(exactBgSaturatingAdd(nowMs, interval)))
      changed = true
    }
    if changed {
      try? store.save(current)
    }
    return .accepted(current)
  }

  private func resubmitOldSlotIfChangedLocked(oldSlot: String?, newSlot: String, nowMs: Int64) {
    guard let oldSlot, oldSlot != newSlot else { return }
    if (try? submitSlotLocked(slotIdentifier: oldSlot, nowMs: nowMs)) == nil {
      markSlotPendingLocked(oldSlot)
    }
  }

  private func reconcileAfterFailedConfirmLocked(slotId: String, restored: Bool, nowMs: Int64)
    -> Bool
  {
    if restored, (try? submitSlotLocked(slotIdentifier: slotId, nowMs: nowMs)) != nil {
      return false
    }
    markSlotPendingLocked(slotId)
    lock.withLock { reconcileIncomplete = true }
    if !restored && isSlotPermittedLocked(slotId) {
      submitSlotWithBackoff(slotIdentifier: slotId, delayMs: Self.defaultRetryBackoffMs)
    }
    return true
  }

  private func submitSlotWithBackoff(slotIdentifier: String, delayMs: Int64) {
    try? scheduler.submit(
      catalog.makeBackoffRequest(slotIdentifier: slotIdentifier, delayMs: delayMs))
  }

  private func syncAccountEpochBeforeWriteLocked(accountId: String) throws -> UInt64 {
    var persisted = try store.loadAccountEpoch(accountId: accountId)
    let (mem, needsBump) = lock.withLock {
      (inMemoryAccountEpochs[accountId] ?? 0, pendingEpochBumpAccounts.contains(accountId))
    }
    if needsBump {
      persisted = try store.bumpAccountEpoch(accountId: accountId)
      lock.withLock { _ = pendingEpochBumpAccounts.remove(accountId) }
    }
    while persisted < mem {
      persisted = try store.bumpAccountEpoch(accountId: accountId)
    }
    if lock.withLock({ failedSignOutAccounts.contains(accountId) }) {
      for reg in try store.loadAll() {
        let accepted = reg.isTentative ? reg.tentativePrior?.toRegistration() : reg
        if let accepted {
          if accepted.request.accountId == accountId && accepted.accountPartitionEpoch < persisted {
            try store.remove(taskId: reg.request.taskId)
          } else if reg.isTentative && reg.request.accountId == accountId {
            try store.save(accepted)
            markSlotPendingLocked(accepted.slotIdentifier)
          }
        } else if reg.request.accountId == accountId {
          try store.remove(taskId: reg.request.taskId)
        }
      }
      lock.withLock { _ = failedSignOutAccounts.remove(accountId) }
    }
    lock.withLock { inMemoryAccountEpochs[accountId] = persisted }
    return persisted
  }

  private func isAccountRegistrationCurrentLocked(
    _ reg: ExactBackgroundRegistration
  ) throws -> Bool {
    if lock.withLock({ failedSignOutAccounts.contains(reg.request.accountId) }) {
      return false
    }
    let epoch = try currentAccountEpochLocked(accountId: reg.request.accountId)
    return epoch == reg.accountPartitionEpoch
  }

  private func currentAccountEpochLocked(accountId: String) throws -> UInt64 {
    let persisted = try store.loadAccountEpoch(accountId: accountId)
    return lock.withLock {
      let current = max(persisted, inMemoryAccountEpochs[accountId] ?? 0)
      inMemoryAccountEpochs[accountId] = current
      return current
    }
  }

  private func submitSlotLocked(
    slotIdentifier: String,
    nowMs: Int64,
    allowingTentativeTaskId: String? = nil
  ) throws {
    guard isSlotPermittedLocked(slotIdentifier) else {
      scheduler.cancel(taskRequestWithIdentifier: slotIdentifier)
      return
    }
    var active: [ExactBackgroundRegistration] = []
    var hadBlocked = false
    for raw in try store.loadAll() {
      if let allowingTentativeTaskId,
        raw.request.taskId == allowingTentativeTaskId,
        raw.isTentative
      {
        guard let reg = catalog.effectiveRegistration(raw),
          reg.slotIdentifier == slotIdentifier,
          reg.earliestDueMs != nil
        else { continue }
        guard try isAccountRegistrationCurrentLocked(reg) else { continue }
        active.append(reg)
        continue
      }
      switch normalizePersistedRegistrationLocked(raw, nowMs: nowMs) {
      case .blocked:
        if raw.slotIdentifier == slotIdentifier
          || raw.tentativePrior?.slotIdentifier == slotIdentifier
        {
          hadBlocked = true
        }
      case .none:
        continue
      case .accepted(let reg):
        guard reg.slotIdentifier == slotIdentifier, reg.earliestDueMs != nil else { continue }
        guard try isAccountRegistrationCurrentLocked(reg) else { continue }
        active.append(reg)
      }
    }
    guard let earliest = active.compactMap(\.earliestDueMs).min(),
      let sample = active.first
    else {
      if hadBlocked {
        submitSlotWithBackoff(slotIdentifier: slotIdentifier, delayMs: Self.defaultRetryBackoffMs)
      } else {
        scheduler.cancel(taskRequestWithIdentifier: slotIdentifier)
        lock.withLock { _ = pendingSlotSubmissions.remove(slotIdentifier) }
      }
      return
    }
    let rawDelay = exactBgSaturatingDelayMs(earliest: earliest, now: nowMs)
    let delayMs = hadBlocked ? min(rawDelay, Self.defaultRetryBackoffMs) : rawDelay
    let opts = catalog.slotRequestOptions(slotIdentifier: slotIdentifier, sample: sample)
    try scheduler.submit(
      exactBgMakeTaskRequest(
        slotIdentifier: slotIdentifier,
        processing: opts.processing,
        requiresNetwork: opts.requiresNetwork,
        requiresExternalPower: opts.requiresExternalPower,
        delayMs: delayMs
      )
    )
    if !hadBlocked {
      lock.withLock { _ = pendingSlotSubmissions.remove(slotIdentifier) }
    }
  }
}

/// Thin scene-scoped call-lease adapter conforming to `ExactBackgroundSyncSlice`.
/// Delegates all scheduling state to the app-owned `ExactBackgroundCoordinator`.
/// Destroying a scene releases ONLY this scene's call lease and never cancels app-owned schedules.
public final class ExactBackgroundSession: ExactBackgroundSyncSlice, @unchecked Sendable {
  public let packageId = "@exact/background"
  public let sliceName = "sync"
  public static let minSyncIntervalMs: Int64 = 15_000

  private let lock = NSLock()
  private let sessionId: UInt64
  private let generation: UInt64
  private let defaultAccountId: String
  public let coordinator: ExactBackgroundCoordinator
  private var destroyed = false

  public init(
    sessionId: UInt64,
    generation: UInt64,
    coordinator: ExactBackgroundCoordinator,
    defaultAccountId: String = "default"
  ) {
    self.sessionId = sessionId
    self.generation = generation
    self.coordinator = coordinator
    self.defaultAccountId = defaultAccountId
  }

  private func checkLease(_ context: CallContext) throws {
    guard context.sessionId == sessionId, context.generation == generation else {
      throw ModuleCallError.staleLease(leaseId: context.requestId)
    }
    if lock.withLock({ destroyed }) {
      throw ModuleCallError.cancelled(requestId: context.requestId)
    }
  }

  public func queryAvailability(
    context: CallContext, args: ExactBackground_QueryAvailabilityArgs
  ) async throws -> BackgroundAvailability {
    try args.validate()
    try checkLease(context)
    return coordinator.queryAvailability()
  }

  public func requestSync(
    context: CallContext,
    args: ExactBackground_RequestSyncArgs
  ) async throws -> Bool {
    try args.validate()
    try checkLease(context)
    try coordinator.requestSync(
      ExactBackgroundOneShotRequest(
        taskId: args.taskId,
        accountId: defaultAccountId,
        minDelayMs: args.minDelayMs ?? 0
      )
    )
    return true
  }

  public func registerSync(
    context: CallContext,
    args: ExactBackground_RegisterSyncArgs
  ) async throws -> Bool {
    try args.validate()
    try checkLease(context)
    try coordinator.registerSync(
      ExactBackgroundSyncRequest(
        taskId: args.taskId,
        accountId: defaultAccountId,
        minIntervalMs: args.minIntervalMs
      )
    )
    return true
  }

  public func unregisterSync(
    context: CallContext,
    args: ExactBackground_UnregisterSyncArgs
  ) async throws -> Bool {
    try args.validate()
    try checkLease(context)
    return try coordinator.unregisterSync(taskId: args.taskId)
  }

  public func registerSync(
    _ request: ExactBackgroundSyncRequest,
    context: CallContext
  ) throws {
    try checkLease(context)
    try coordinator.registerSync(request)
  }

  public func requestSync(
    _ request: ExactBackgroundOneShotRequest,
    context: CallContext
  ) throws {
    try checkLease(context)
    try coordinator.requestSync(request)
  }

  public func unregisterSync(taskId: String, context: CallContext) throws -> Bool {
    try checkLease(context)
    return try coordinator.unregisterSync(taskId: taskId)
  }

  public func cancelSchedules(forAccount accountId: String) throws -> Int {
    if lock.withLock({ destroyed }) {
      throw ModuleCallError.cancelled(requestId: 0)
    }
    return try coordinator.cancelSchedules(forAccount: accountId)
  }

  public func handleSystemWake(task: BGTask, storeOwner: ExactBackgroundStoreOwnerWake) {
    coordinator.handleSystemWake(task: task, storeOwner: storeOwner)
  }

  func handleWake(
    taskId: String,
    onExpiration: (@escaping @Sendable () -> Void) -> Void,
    complete: (Bool) -> Void,
    storeOwner: ExactBackgroundStoreOwnerWake
  ) {
    coordinator.handleWake(
      taskId: taskId,
      onExpiration: onExpiration,
      complete: complete,
      storeOwner: storeOwner
    )
  }

  public func destroy(sessionId: UInt64) async {
    guard sessionId == self.sessionId else { return }
    destroy()
  }

  /// Releases only this scene handle's call lease; app-owned schedules remain intact.
  public func destroy() {
    lock.withLock { destroyed = true }
  }
}
