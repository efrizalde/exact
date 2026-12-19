// ExactBackgroundStore: Types, versioned atomic persistence with legacy migration,
// and foreground freshness tracking for the iOS `@exact/background` adapter (`LLP 1266.003`).

import BackgroundTasks
import ExactModules
import Foundation

public enum ExactBackgroundTaskKind: String, Sendable, Equatable, Codable {
  case refresh
  case processing
}

public enum ExactBackgroundNetworkConstraint: String, Sendable, Equatable, Codable {
  case any
  case connected
  case unmetered
}

public struct ExactBackgroundConstraints: Sendable, Equatable, Codable {
  public let network: ExactBackgroundNetworkConstraint
  public let charging: Bool
  public let requiresProcessing: Bool

  public var unmetered: Bool { network == .unmetered }

  public init(
    network: ExactBackgroundNetworkConstraint = .connected,
    charging: Bool = false,
    requiresProcessing: Bool = false
  ) {
    self.network = network
    self.charging = charging
    self.requiresProcessing = requiresProcessing || charging
  }
}

/// Manifest-level declaration for one logical background task (`app.json` `background_tasks[*]`).
public struct ExactBackgroundTaskDeclaration: Sendable, Equatable, Codable {
  public let id: String
  public let kind: ExactBackgroundTaskKind
  public let handler: String
  public let constraints: ExactBackgroundConstraints
  public let slotIdentifier: String?

  public init(
    id: String,
    kind: ExactBackgroundTaskKind,
    handler: String = "",
    constraints: ExactBackgroundConstraints = ExactBackgroundConstraints(),
    slotIdentifier: String? = nil
  ) {
    self.id = id
    self.kind = kind
    self.handler = handler
    self.constraints = constraints
    self.slotIdentifier = slotIdentifier
  }

  /// Resolves the deduplicated physical iOS `BGTaskScheduler` slot identifier (preferring the
  /// build-emitted `slotIdentifier` when provided).
  public func physicalSlotIdentifier(bundleId: String) -> String {
    if let explicit = slotIdentifier, !explicit.isEmpty {
      return explicit
    }
    guard kind == .processing else {
      return "\(bundleId).refresh"
    }
    let requiresNetwork = constraints.network != .any
    let requiresPower = constraints.charging
    switch (requiresNetwork, requiresPower) {
    case (false, false): return "\(bundleId).processing"
    case (true, false): return "\(bundleId).processing.network"
    case (false, true): return "\(bundleId).processing.power"
    case (true, true): return "\(bundleId).processing.network-power"
    }
  }
}

public struct ExactBackgroundSyncRequest: Sendable, Equatable, Codable {
  public let taskId: String
  public let accountId: String
  public let minIntervalMs: Int64
  public let constraints: ExactBackgroundConstraints

  public init(
    taskId: String,
    accountId: String,
    minIntervalMs: Int64,
    constraints: ExactBackgroundConstraints = ExactBackgroundConstraints()
  ) {
    self.taskId = taskId
    self.accountId = accountId
    self.minIntervalMs = minIntervalMs
    self.constraints = constraints
  }
}

public struct ExactBackgroundOneShotRequest: Sendable, Equatable, Codable {
  public let taskId: String
  public let accountId: String
  public let minDelayMs: Int64

  public init(taskId: String, accountId: String, minDelayMs: Int64 = 0) {
    self.taskId = taskId
    self.accountId = accountId
    self.minDelayMs = minDelayMs
  }
}

/// Non-recursive snapshot of the previously accepted registration stored inside a tentative
/// candidate so a restart after failed submission and failed rollback restores accepted state.
public struct ExactBackgroundPriorSnapshot: Sendable, Equatable, Codable {
  public let request: ExactBackgroundSyncRequest
  public let slotIdentifier: String
  public let accountPartitionEpoch: UInt64
  public let recurringIntervalMs: Int64?
  public let nextRecurringDueMs: Int64?
  public let oneShotDueMs: Int64?
  public let successorOneShotDueMs: Int64?
  public let token: String

  public init(_ registration: ExactBackgroundRegistration) {
    self.request = registration.request
    self.slotIdentifier = registration.slotIdentifier
    self.accountPartitionEpoch = registration.accountPartitionEpoch
    self.recurringIntervalMs = registration.recurringIntervalMs
    self.nextRecurringDueMs = registration.nextRecurringDueMs
    self.oneShotDueMs = registration.oneShotDueMs
    self.successorOneShotDueMs = registration.successorOneShotDueMs
    self.token = registration.token
  }

  public func toRegistration() -> ExactBackgroundRegistration {
    ExactBackgroundRegistration(
      request: request,
      token: token,
      slotIdentifier: slotIdentifier,
      accountPartitionEpoch: accountPartitionEpoch,
      recurringIntervalMs: recurringIntervalMs,
      nextRecurringDueMs: nextRecurringDueMs,
      oneShotDueMs: oneShotDueMs,
      successorOneShotDueMs: successorOneShotDueMs
    )
  }
}

/// Durable schedule record for one logical task persisted across launches.
public struct ExactBackgroundRegistration: Sendable, Equatable, Codable {
  public let request: ExactBackgroundSyncRequest
  public let slotIdentifier: String
  public let accountPartitionEpoch: UInt64
  public let recurringIntervalMs: Int64?
  public let nextRecurringDueMs: Int64?
  public let oneShotDueMs: Int64?
  public let successorOneShotDueMs: Int64?
  public let token: String
  public let isTentative: Bool
  public let tentativePrior: ExactBackgroundPriorSnapshot?

  public init(
    request: ExactBackgroundSyncRequest,
    token: String,
    slotIdentifier: String? = nil,
    accountPartitionEpoch: UInt64 = 0,
    recurringIntervalMs: Int64? = nil,
    nextRecurringDueMs: Int64? = nil,
    oneShotDueMs: Int64? = nil,
    successorOneShotDueMs: Int64? = nil,
    isTentative: Bool = false,
    tentativePrior: ExactBackgroundPriorSnapshot? = nil
  ) {
    self.request = request
    self.slotIdentifier = slotIdentifier ?? request.taskId
    self.accountPartitionEpoch = accountPartitionEpoch
    self.recurringIntervalMs = recurringIntervalMs
    self.nextRecurringDueMs = nextRecurringDueMs
    self.oneShotDueMs = oneShotDueMs
    self.successorOneShotDueMs = successorOneShotDueMs
    self.token = token
    self.isTentative = isTentative
    self.tentativePrior = tentativePrior
  }

  private enum CodingKeys: String, CodingKey {
    case request
    case slotIdentifier
    case accountPartitionEpoch
    case recurringIntervalMs
    case nextRecurringDueMs
    case oneShotDueMs
    case successorOneShotDueMs
    case token
    case isTentative
    case tentativePrior
  }

  public init(from decoder: Decoder) throws {
    let container = try decoder.container(keyedBy: CodingKeys.self)
    self.request = try container.decode(ExactBackgroundSyncRequest.self, forKey: .request)
    self.slotIdentifier = try container.decode(String.self, forKey: .slotIdentifier)
    self.accountPartitionEpoch = try container.decode(UInt64.self, forKey: .accountPartitionEpoch)
    self.recurringIntervalMs = try container.decodeIfPresent(
      Int64.self, forKey: .recurringIntervalMs)
    self.nextRecurringDueMs = try container.decodeIfPresent(Int64.self, forKey: .nextRecurringDueMs)
    self.oneShotDueMs = try container.decodeIfPresent(Int64.self, forKey: .oneShotDueMs)
    self.successorOneShotDueMs = try container.decodeIfPresent(
      Int64.self, forKey: .successorOneShotDueMs)
    self.token = try container.decode(String.self, forKey: .token)
    self.isTentative = try container.decodeIfPresent(Bool.self, forKey: .isTentative) ?? false
    self.tentativePrior = try container.decodeIfPresent(
      ExactBackgroundPriorSnapshot.self, forKey: .tentativePrior)
  }

  public var earliestDueMs: Int64? {
    switch (oneShotDueMs, nextRecurringDueMs) {
    case (let a?, let b?): return min(a, b)
    case (let a?, nil): return a
    case (nil, let b?): return b
    case (nil, nil): return nil
    }
  }

  func confirmed() -> ExactBackgroundRegistration {
    ExactBackgroundRegistration(
      request: request,
      token: token,
      slotIdentifier: slotIdentifier,
      accountPartitionEpoch: accountPartitionEpoch,
      recurringIntervalMs: recurringIntervalMs,
      nextRecurringDueMs: nextRecurringDueMs,
      oneShotDueMs: oneShotDueMs,
      successorOneShotDueMs: successorOneShotDueMs
    )
  }

  func updating(
    request: ExactBackgroundSyncRequest? = nil,
    slotIdentifier: String? = nil,
    nextRecurringDueMs: Int64?? = nil,
    oneShotDueMs: Int64?? = nil,
    successorOneShotDueMs: Int64?? = nil
  ) -> ExactBackgroundRegistration {
    ExactBackgroundRegistration(
      request: request ?? self.request,
      token: token,
      slotIdentifier: slotIdentifier ?? self.slotIdentifier,
      accountPartitionEpoch: accountPartitionEpoch,
      recurringIntervalMs: recurringIntervalMs,
      nextRecurringDueMs: nextRecurringDueMs ?? self.nextRecurringDueMs,
      oneShotDueMs: oneShotDueMs ?? self.oneShotDueMs,
      successorOneShotDueMs: successorOneShotDueMs ?? self.successorOneShotDueMs
    )
  }
}

func exactBgSaturatingAdd(_ lhs: Int64, _ rhs: Int64) -> Int64 {
  let (sum, overflow) = lhs.addingReportingOverflow(rhs)
  if overflow {
    return rhs >= 0 ? Int64.max : Int64.min
  }
  return sum
}

func exactBgSaturatingDelayMs(earliest: Int64, now: Int64) -> Int64 {
  if earliest <= now { return 0 }
  let (diff, overflow) = earliest.subtractingReportingOverflow(now)
  return overflow ? Int64.max : diff
}

func exactBgMakeTaskRequest(
  slotIdentifier: String,
  processing: Bool,
  requiresNetwork: Bool,
  requiresExternalPower: Bool,
  delayMs: Int64
) -> BGTaskRequest {
  let bgRequest: BGTaskRequest
  if processing {
    let proc = BGProcessingTaskRequest(identifier: slotIdentifier)
    proc.requiresNetworkConnectivity = requiresNetwork
    proc.requiresExternalPower = requiresExternalPower
    bgRequest = proc
  } else {
    bgRequest = BGAppRefreshTaskRequest(identifier: slotIdentifier)
  }
  bgRequest.earliestBeginDate = Date(timeIntervalSinceNow: Double(max(0, delayMs)) / 1000.0)
  return bgRequest
}

struct ExactBackgroundSlotCatalog: Sendable {
  let bundleId: String
  let declarations: [String: ExactBackgroundTaskDeclaration]
  let strictDeclarations: Bool

  init(
    bundleId: String,
    declarations: [ExactBackgroundTaskDeclaration],
    strictDeclarations: Bool?
  ) {
    self.bundleId = bundleId
    self.declarations = Dictionary(uniqueKeysWithValues: declarations.map { ($0.id, $0) })
    self.strictDeclarations = strictDeclarations ?? !declarations.isEmpty
  }

  func allDeclaredSlots() -> [String] {
    Set(declarations.values.map { $0.physicalSlotIdentifier(bundleId: bundleId) }).sorted()
  }

  func validate(taskId: String, accountId: String, maxTaskIdBytes: Int) throws {
    let trimmedTask = taskId.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !trimmedTask.isEmpty, taskId.utf8.count <= maxTaskIdBytes else {
      throw ModuleCallError.invalidArgument(
        field: "taskId",
        detail: "taskId must be 1...\(maxTaskIdBytes) UTF-8 bytes"
      )
    }
    guard !accountId.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else {
      throw ModuleCallError.invalidArgument(
        field: "accountId", detail: "accountId must be non-empty")
    }
  }

  func resolve(
    taskId: String,
    fallback: ExactBackgroundConstraints
  ) throws -> (slotId: String, constraints: ExactBackgroundConstraints) {
    if let decl = declarations[taskId] {
      return (decl.physicalSlotIdentifier(bundleId: bundleId), decl.constraints)
    }
    if strictDeclarations {
      throw ModuleCallError.invalidArgument(
        field: "taskId", detail: "undeclared background task \(taskId)")
    }
    return (taskId, fallback)
  }

  func slotIdentifier(forTaskId taskId: String) -> String {
    declarations[taskId]?.physicalSlotIdentifier(bundleId: bundleId) ?? taskId
  }

  func resolveStoreOwnerTaskId(slotIdentifier: String, explicitTaskId: String?) -> String? {
    guard strictDeclarations else {
      return explicitTaskId ?? slotIdentifier
    }
    let slotTasks = declarations.values.filter {
      $0.physicalSlotIdentifier(bundleId: bundleId) == slotIdentifier
    }
    if let explicitTaskId {
      return slotTasks.contains(where: { $0.id == explicitTaskId }) ? explicitTaskId : nil
    }
    return slotTasks.count == 1 ? slotTasks[0].id : nil
  }

  func effectiveRegistration(
    _ reg: ExactBackgroundRegistration
  ) -> ExactBackgroundRegistration? {
    guard strictDeclarations else { return reg }
    guard let decl = declarations[reg.request.taskId] else { return nil }
    let slotId = decl.physicalSlotIdentifier(bundleId: bundleId)
    if reg.slotIdentifier == slotId && reg.request.constraints == decl.constraints {
      return reg
    }
    let reboundReq = ExactBackgroundSyncRequest(
      taskId: reg.request.taskId,
      accountId: reg.request.accountId,
      minIntervalMs: reg.request.minIntervalMs,
      constraints: decl.constraints
    )
    return reg.updating(request: reboundReq, slotIdentifier: slotId)
  }

  func slotRequestOptions(
    slotIdentifier: String,
    sample: ExactBackgroundRegistration?
  ) -> (processing: Bool, requiresNetwork: Bool, requiresExternalPower: Bool) {
    if let decl = declarations.values.first(where: {
      $0.physicalSlotIdentifier(bundleId: bundleId) == slotIdentifier
    }) {
      return (
        decl.kind == .processing,
        decl.constraints.network != .any,
        decl.kind == .processing && decl.constraints.charging
      )
    }
    if let sample {
      let processing =
        sample.request.constraints.requiresProcessing || sample.request.constraints.charging
      return (
        processing,
        sample.request.constraints.network != .any,
        processing && sample.request.constraints.charging
      )
    }
    if slotIdentifier.hasSuffix(".processing.network-power") { return (true, true, true) }
    if slotIdentifier.hasSuffix(".processing.network") { return (true, true, false) }
    if slotIdentifier.hasSuffix(".processing.power") { return (true, false, true) }
    if slotIdentifier.hasSuffix(".processing") { return (true, false, false) }
    return (false, false, false)
  }

  func makeBackoffRequest(slotIdentifier: String, delayMs: Int64) -> BGTaskRequest {
    let opts = slotRequestOptions(slotIdentifier: slotIdentifier, sample: nil)
    return exactBgMakeTaskRequest(
      slotIdentifier: slotIdentifier,
      processing: opts.processing,
      requiresNetwork: opts.requiresNetwork,
      requiresExternalPower: opts.requiresExternalPower,
      delayMs: delayMs
    )
  }
}

public enum ExactBackgroundStoreError: Error, Equatable, Sendable {
  case unsupportedVersion(Int)
  case storeUnavailable(String)
}

/// Versioned atomic persisted snapshot holding registrations, per-slot round-robin cursors,
/// and durable per-account `accountPartitionEpoch` counters.
public struct ExactBackgroundPersistedState: Sendable, Equatable, Codable {
  public static let currentVersion = 1

  public var version: Int
  public var registrations: [String: ExactBackgroundRegistration]
  public var slotCursors: [String: String]
  public var accountEpochs: [String: UInt64]

  public init(
    version: Int = ExactBackgroundPersistedState.currentVersion,
    registrations: [String: ExactBackgroundRegistration] = [:],
    slotCursors: [String: String] = [:],
    accountEpochs: [String: UInt64] = [:]
  ) {
    self.version = version
    self.registrations = registrations
    self.slotCursors = slotCursors
    self.accountEpochs = accountEpochs
  }

  private enum CodingKeys: String, CodingKey {
    case version
    case registrations
    case slotCursors
    case accountEpochs
  }

  public init(from decoder: Decoder) throws {
    let container = try decoder.container(keyedBy: CodingKeys.self)
    self.version = try container.decodeIfPresent(Int.self, forKey: .version) ?? Self.currentVersion
    self.registrations = try container.decode(
      [String: ExactBackgroundRegistration].self, forKey: .registrations)
    self.slotCursors = try container.decode([String: String].self, forKey: .slotCursors)
    self.accountEpochs = try container.decode([String: UInt64].self, forKey: .accountEpochs)
  }
}

/// Durable registration store shared across the app process. `exclusive` serializes durable
/// state changes together with scheduler calls so sign-out, unregister, and wake admission
/// never interleave.
public protocol ExactBackgroundRegistrationStore: AnyObject, Sendable {
  func exclusive<T>(_ body: () throws -> T) rethrows -> T
  func load(taskId: String) throws -> ExactBackgroundRegistration?
  func loadAll() throws -> [ExactBackgroundRegistration]
  func save(_ registration: ExactBackgroundRegistration) throws
  func remove(taskId: String) throws
  func loadSlotCursor(slotIdentifier: String) throws -> String?
  func saveSlotCursor(slotIdentifier: String, taskId: String) throws
  func loadAccountEpoch(accountId: String) throws -> UInt64
  func bumpAccountEpoch(accountId: String) throws -> UInt64
}

/// Atomic JSON file-backed registration store. Migrates legacy bare-dictionary state files
/// in place, refuses future unsupported schema versions without wiping, and resets only
/// genuinely corrupt or truncated JSON.
public final class ExactBackgroundFileRegistrationStore: ExactBackgroundRegistrationStore,
  @unchecked Sendable
{
  private struct EnvelopeVersionProbe: Decodable {
    let version: Int
  }

  private struct LegacyConstraints: Decodable {
    let unmetered: Bool
    let charging: Bool
    let requiresProcessing: Bool
  }

  private struct LegacySyncRequest: Decodable {
    let taskId: String
    let accountId: String
    let minIntervalMs: Int64
    let constraints: LegacyConstraints
  }

  private struct LegacyRegistration: Decodable {
    let request: LegacySyncRequest
    let token: String
  }

  private let lock = NSRecursiveLock()
  private let fileProvider: @Sendable () throws -> URL

  public init(file: URL) {
    self.fileProvider = { file }
  }

  public init(fileProvider: @escaping @Sendable () throws -> URL) {
    self.fileProvider = fileProvider
  }

  /// Resolves the canonical Application Support file lazily on each operation so a transient
  /// lookup failure fails closed without silently substituting a second temporary store.
  public static func canonicalApplicationSupport() -> ExactBackgroundFileRegistrationStore {
    ExactBackgroundFileRegistrationStore {
      do {
        let directory = try FileManager.default.url(
          for: .applicationSupportDirectory,
          in: .userDomainMask,
          appropriateFor: nil,
          create: false
        )
        return directory.appendingPathComponent("exact.background.registrations.json")
      } catch {
        throw ExactBackgroundStoreError.storeUnavailable(error.localizedDescription)
      }
    }
  }

  public static func applicationSupport() throws -> ExactBackgroundFileRegistrationStore {
    let directory = try FileManager.default.url(
      for: .applicationSupportDirectory,
      in: .userDomainMask,
      appropriateFor: nil,
      create: true
    )
    return ExactBackgroundFileRegistrationStore(
      file: directory.appendingPathComponent("exact.background.registrations.json")
    )
  }

  public func exclusive<T>(_ body: () throws -> T) rethrows -> T {
    try lock.withLock(body)
  }

  private func mutateState<T>(
    _ mutate: (inout ExactBackgroundPersistedState) -> (write: Bool, value: T)
  ) throws -> T {
    try lock.withLock {
      var state = try readState()
      let result = mutate(&state)
      if result.write {
        try writeState(state)
      }
      return result.value
    }
  }

  public func load(taskId: String) throws -> ExactBackgroundRegistration? {
    try lock.withLock { try readState().registrations[taskId] }
  }

  public func loadAll() throws -> [ExactBackgroundRegistration] {
    try lock.withLock { Array(try readState().registrations.values) }
  }

  public func save(_ registration: ExactBackgroundRegistration) throws {
    try mutateState { state in
      state.registrations[registration.request.taskId] = registration
      return (true, ())
    }
  }

  public func remove(taskId: String) throws {
    try mutateState { state in
      (state.registrations.removeValue(forKey: taskId) != nil, ())
    }
  }

  public func loadSlotCursor(slotIdentifier: String) throws -> String? {
    try lock.withLock { try readState().slotCursors[slotIdentifier] }
  }

  public func saveSlotCursor(slotIdentifier: String, taskId: String) throws {
    try mutateState { state in
      state.slotCursors[slotIdentifier] = taskId
      return (true, ())
    }
  }

  public func loadAccountEpoch(accountId: String) throws -> UInt64 {
    try lock.withLock { try readState().accountEpochs[accountId] ?? 0 }
  }

  public func bumpAccountEpoch(accountId: String) throws -> UInt64 {
    try mutateState { state in
      let next = (state.accountEpochs[accountId] ?? 0) &+ 1
      state.accountEpochs[accountId] = next
      return (true, next)
    }
  }

  private func readState() throws -> ExactBackgroundPersistedState {
    let file = try fileProvider()
    let data: Data
    do {
      data = try Data(contentsOf: file)
    } catch let error as CocoaError where error.code == .fileReadNoSuchFile {
      return ExactBackgroundPersistedState()
    } catch let error as POSIXError where error.code == .ENOENT {
      return ExactBackgroundPersistedState()
    }
    let decoder = JSONDecoder()
    if let probe = try? decoder.decode(EnvelopeVersionProbe.self, from: data),
      probe.version != ExactBackgroundPersistedState.currentVersion
    {
      throw ExactBackgroundStoreError.unsupportedVersion(probe.version)
    }
    if let decoded = try? decoder.decode(ExactBackgroundPersistedState.self, from: data) {
      return decoded
    }
    if let legacy = try? decoder.decode([String: LegacyRegistration].self, from: data) {
      var migrated: [String: ExactBackgroundRegistration] = [:]
      for (key, record) in legacy {
        let constraints = ExactBackgroundConstraints(
          network: record.request.constraints.unmetered ? .unmetered : .connected,
          charging: record.request.constraints.charging,
          requiresProcessing: record.request.constraints.requiresProcessing
        )
        let req = ExactBackgroundSyncRequest(
          taskId: record.request.taskId,
          accountId: record.request.accountId,
          minIntervalMs: record.request.minIntervalMs,
          constraints: constraints
        )
        migrated[key] = ExactBackgroundRegistration(
          request: req,
          token: record.token,
          slotIdentifier: req.taskId,
          accountPartitionEpoch: 0,
          recurringIntervalMs: req.minIntervalMs,
          nextRecurringDueMs: 0,
          oneShotDueMs: nil,
          successorOneShotDueMs: nil
        )
      }
      let state = ExactBackgroundPersistedState(registrations: migrated)
      try? writeState(state)
      return state
    }
    // Truncated or corrupt state file: reset cleanly so the API recovers on next write.
    let empty = ExactBackgroundPersistedState()
    try? writeState(empty)
    return empty
  }

  private func writeState(_ state: ExactBackgroundPersistedState) throws {
    let file = try fileProvider()
    let data = try JSONEncoder().encode(state)
    try FileManager.default.createDirectory(
      at: file.deletingLastPathComponent(),
      withIntermediateDirectories: true
    )
    try data.write(to: file, options: [.atomic])
  }
}

/// The `BGTaskScheduler` operations the coordinator performs.
public protocol ExactBackgroundTaskScheduling: AnyObject {
  func submit(_ taskRequest: BGTaskRequest) throws
  func cancel(taskRequestWithIdentifier identifier: String)
}

extension BGTaskScheduler: ExactBackgroundTaskScheduling {}

public enum ExactWakeOutcome: String, Sendable, Equatable {
  case drained
  case unknown
  case budgetExhausted
}

/// Handler result matching the `@exact/background` handler contract (`'done' | 'retry'`).
public enum ExactBackgroundHandlerOutcome: String, Sendable, Equatable {
  case done
  case retry
}

/// Reason an active wake context was canceled.
public enum ExactBackgroundCancelReason: String, Sendable, Equatable {
  case osExpiration
  case revoked
}

public protocol ExactBackgroundStoreOwnerWake: Sendable {
  func drainOutbox(
    wake: ExactBackgroundWakeAuthority,
    isExpired: @escaping @Sendable () -> Bool
  ) -> ExactWakeOutcome
  func recordInterruptedUnknown(taskId: String, reason: String)
}

public protocol ExactBackgroundTaskHandler: Sendable {
  func run(context: ExactBackgroundWakeContext) -> ExactBackgroundHandlerOutcome
}

struct ExactBackgroundActiveWake {
  let wakeId: UUID
  let taskId: String
  let accountId: String
  let accountPartitionEpoch: UInt64
  let context: ExactBackgroundWakeContext
}

final class ExactBackgroundWakeGate: @unchecked Sendable {
  let lock = NSLock()
  var active = true
  var expired = false
  var completed = false
  var context: ExactBackgroundWakeContext?
}

struct ExactBackgroundStoreOwnerAdapter: ExactBackgroundTaskHandler {
  let storeOwner: ExactBackgroundStoreOwnerWake

  func run(context: ExactBackgroundWakeContext) -> ExactBackgroundHandlerOutcome {
    let taskId = context.taskId
    context.onCancel { reason in
      if reason == .osExpiration {
        storeOwner.recordInterruptedUnknown(taskId: taskId, reason: "os-expiration")
      }
    }
    guard context.isAuthorized else { return .retry }
    let outcome = storeOwner.drainOutbox(wake: context.authority) { context.isExpired }
    return outcome == .drained ? .done : .retry
  }
}

/// Cancellable wake context passed to background handlers (`LLP 1266.003`).
/// `onExpire` hooks always execute outside internal locks so async HTTP/IO cancellation never deadlocks.
public final class ExactBackgroundWakeContext: @unchecked Sendable {
  public let taskId: String
  public let accountId: String
  public let accountPartitionEpoch: UInt64
  public let registrationToken: String
  public let authority: ExactBackgroundWakeAuthority
  private let lock = NSLock()
  private var cancelReason: ExactBackgroundCancelReason?
  private var settled = false
  private var expireHandlers: [@Sendable (ExactBackgroundCancelReason) -> Void] = []

  init(authority: ExactBackgroundWakeAuthority) {
    self.taskId = authority.taskId
    self.accountId = authority.accountId
    self.accountPartitionEpoch = authority.accountPartitionEpoch
    self.registrationToken = authority.registrationToken
    self.authority = authority
  }

  public var isExpired: Bool {
    lock.withLock { cancelReason != nil }
  }

  public var cancellationReason: ExactBackgroundCancelReason? {
    lock.withLock { cancelReason }
  }

  public var isAuthorized: Bool {
    !isExpired && authority.isCurrent()
  }

  /// Registers a cancellation hook fired outside locks on OS expiration or revocation.
  public func onExpire(_ handler: @escaping @Sendable () -> Void) {
    onCancel { _ in handler() }
  }

  /// Registers a reason-aware cancellation hook fired outside locks.
  public func onCancel(_ handler: @escaping @Sendable (ExactBackgroundCancelReason) -> Void) {
    let existingReason: ExactBackgroundCancelReason? = lock.withLock {
      if let reason = cancelReason { return reason }
      if settled { return nil }
      expireHandlers.append(handler)
      return nil
    }
    if let existingReason {
      handler(existingReason)
    }
  }

  /// Runs `work` inside the implicit owner admission boundary; returns nil if revoked/expired.
  public func admit<T>(_ work: () throws -> T) rethrows -> T? {
    guard !isExpired else { return nil }
    return try authority.claim(work)
  }

  /// Transitions the context to a terminal cancel state and detaches pending hooks to run outside locks.
  func detachCancelHandlers(
    _ reason: ExactBackgroundCancelReason
  ) -> [@Sendable (ExactBackgroundCancelReason) -> Void] {
    lock.withLock {
      guard cancelReason == nil, !settled else { return [] }
      cancelReason = reason
      let pending = expireHandlers
      expireHandlers.removeAll()
      return pending
    }
  }

  /// Marks this context settled so future cancel attempts are ignored and closures are released.
  func markSettled() {
    lock.withLock {
      settled = true
      expireHandlers.removeAll()
    }
  }

  func triggerCancel(_ reason: ExactBackgroundCancelReason) {
    for handler in detachCancelHandlers(reason) {
      handler(reason)
    }
  }
}

/// Monotonic store-commit revision tracker driving foreground freshness (`LLP 1266.003`).
public final class ExactBackgroundStoreRevision: @unchecked Sendable {
  private let lock = NSLock()
  private var revision: UInt64 = 0

  public init() {}

  public var current: UInt64 {
    lock.withLock { revision }
  }

  @discardableResult
  public func recordCommit() -> UInt64 {
    lock.withLock {
      revision &+= 1
      return revision
    }
  }
}

/// Per-scene foreground freshness cursor. Suspended scenes defer presentation until
/// `enterForeground`, and monotonic foreground generations reject stale concurrent reads
/// or reads completing after suspension.
public final class ExactBackgroundSceneCursor: @unchecked Sendable {
  private let lock = NSLock()
  private var active: Bool
  private var generation: UInt64 = 0
  private var seenRevision: UInt64 = 0

  public init(active: Bool = false) {
    self.active = active
  }

  public var lastSeenRevision: UInt64 {
    lock.withLock { seenRevision }
  }

  public func suspend() {
    lock.withLock {
      active = false
      generation &+= 1
    }
  }

  public func shouldReconcile(storeRevision: UInt64) -> Bool {
    lock.withLock { active && storeRevision > seenRevision }
  }

  public func enterForeground<T>(
    storeRevision: UInt64,
    readAtomic: () -> (snapshot: T, revision: UInt64)
  ) -> (snapshot: T, revision: UInt64)? {
    lock.withLock {
      active = true
      generation &+= 1
    }
    return reconcileIfStale(storeRevision: storeRevision, readAtomic: readAtomic)
  }

  public func reconcileIfStale<T>(
    storeRevision: UInt64,
    readAtomic: () -> (snapshot: T, revision: UInt64)
  ) -> (snapshot: T, revision: UInt64)? {
    let startGen: UInt64? = lock.withLock {
      guard active && storeRevision > seenRevision else { return nil }
      return generation
    }
    guard let startGen else { return nil }
    let result = readAtomic()
    let accepted: Bool = lock.withLock {
      guard active, generation == startGen, result.revision > seenRevision else {
        return false
      }
      seenRevision = result.revision
      return true
    }
    return accepted ? result : nil
  }
}
