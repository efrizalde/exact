//! Runs the iOS adapter (`ExactBackground.swift`) and macOS native adapter
//! (`ExactBackgroundMac.swift`) live on macOS with zero sleeps and parallel seeded mutations
//! (`LLP 1266.003`, `TESTING.md`). Every seeded mutation MUST compile cleanly with
//! `-warnings-as-errors` and fail at runtime in the probe.

use crate::schema;
use exact_module_schema::codegen::generate_swift6;
use std::path::{Path, PathBuf};
use std::process::Command;

const ADAPTER_STORE: &str = include_str!("../swift/ExactBackgroundStore.swift");
const ADAPTER: &str = include_str!("../swift/ExactBackground.swift");
const MAC_ADAPTER: &str = include_str!("../swift/ExactBackgroundMac.swift");

/// Boundary double for `BackgroundTasks` types so the real Swift 6 iOS adapter runs natively on macOS.
const BACKGROUND_TASKS_DOUBLE: &str = r#"
import Foundation

open class BGTaskRequest: @unchecked Sendable {
  public let identifier: String
  public var earliestBeginDate: Date?
  public init(identifier: String) { self.identifier = identifier }
}

public final class BGAppRefreshTaskRequest: BGTaskRequest, @unchecked Sendable {}

public final class BGProcessingTaskRequest: BGTaskRequest, @unchecked Sendable {
  public var requiresNetworkConnectivity = false
  public var requiresExternalPower = false
}

open class BGTask: @unchecked Sendable {
  public let identifier: String
  public var expirationHandler: (() -> Void)?
  public init(identifier: String) { self.identifier = identifier }
  open func setTaskCompleted(success: Bool) {}
}

public final class BGTaskScheduler: @unchecked Sendable {
  public static let shared = BGTaskScheduler()
  public func register(
    forTaskWithIdentifier identifier: String,
    using queue: DispatchQueue?,
    launchHandler: @escaping (BGTask) -> Void
  ) -> Bool { true }
  public func submit(_ taskRequest: BGTaskRequest) throws {}
  public func cancel(taskRequestWithIdentifier identifier: String) {}
}
"#;

const IOS_PROBE: &str = r#"
import BackgroundTasks
import ExactModules
import Foundation

final class Box<T>: @unchecked Sendable {
  var value: T
  init(_ value: T) { self.value = value }
}

final class Scheduler: ExactBackgroundTaskScheduling, @unchecked Sendable {
  let lock = NSLock()
  var submitted: [BGTaskRequest] = []
  var canceled: [String] = []
  var failSubmit = false
  func submit(_ taskRequest: BGTaskRequest) throws {
    try lock.withLock {
      if failSubmit { throw CocoaError(.featureUnsupported) }
      submitted.append(taskRequest)
    }
  }
  func cancel(taskRequestWithIdentifier identifier: String) {
    lock.withLock { canceled.append(identifier) }
  }
}

final class FlakyStore: ExactBackgroundRegistrationStore, @unchecked Sendable {
  let inner: ExactBackgroundFileRegistrationStore
  var failRemove = false
  var failBump = false
  var failLoadAll = false
  var failSaveAfter = -1
  var failNextSaves = 0
  init(file: URL) { inner = ExactBackgroundFileRegistrationStore(file: file) }
  func exclusive<T>(_ body: () throws -> T) rethrows -> T { try inner.exclusive(body) }
  func load(taskId: String) throws -> ExactBackgroundRegistration? { try inner.load(taskId: taskId) }
  func loadAll() throws -> [ExactBackgroundRegistration] {
    if failLoadAll { throw CocoaError(.fileReadUnknown) }
    return try inner.loadAll()
  }
  func save(_ registration: ExactBackgroundRegistration) throws {
    if failNextSaves > 0 { failNextSaves -= 1; throw CocoaError(.fileWriteUnknown) }
    if failSaveAfter == 0 { throw CocoaError(.fileWriteUnknown) }
    if failSaveAfter > 0 { failSaveAfter -= 1 }
    try inner.save(registration)
  }
  func remove(taskId: String) throws {
    if failRemove { throw CocoaError(.fileWriteUnknown) }
    try inner.remove(taskId: taskId)
  }
  func loadSlotCursor(slotIdentifier: String) throws -> String? {
    try inner.loadSlotCursor(slotIdentifier: slotIdentifier)
  }
  func saveSlotCursor(slotIdentifier: String, taskId: String) throws {
    try inner.saveSlotCursor(slotIdentifier: slotIdentifier, taskId: taskId)
  }
  func loadAccountEpoch(accountId: String) throws -> UInt64 {
    try inner.loadAccountEpoch(accountId: accountId)
  }
  func bumpAccountEpoch(accountId: String) throws -> UInt64 {
    if failBump { throw CocoaError(.fileWriteUnknown) }
    return try inner.bumpAccountEpoch(accountId: accountId)
  }
}

final class ClosureHandler: ExactBackgroundTaskHandler, @unchecked Sendable {
  let body: @Sendable (ExactBackgroundWakeContext) -> ExactBackgroundHandlerOutcome
  init(_ body: @escaping @Sendable (ExactBackgroundWakeContext) -> ExactBackgroundHandlerOutcome) {
    self.body = body
  }
  func run(context: ExactBackgroundWakeContext) -> ExactBackgroundHandlerOutcome {
    body(context)
  }
}

final class RecordingStoreOwner: ExactBackgroundStoreOwnerWake, @unchecked Sendable {
  let lock = NSLock()
  var unknownReasons: [String] = []
  var beforeDrain: (@Sendable () -> Void)?
  func drainOutbox(
    wake: ExactBackgroundWakeAuthority,
    isExpired: @escaping @Sendable () -> Bool
  ) -> ExactWakeOutcome {
    let hook = lock.withLock { beforeDrain }
    hook?()
    return wake.isCurrent() && !isExpired() ? .drained : .unknown
  }
  func recordInterruptedUnknown(taskId: String, reason: String) {
    lock.withLock { unknownReasons.append(reason) }
  }
}

func check(_ ok: Bool, _ msg: String) {
  if !ok {
    fputs("FAIL: \(msg)\n", stderr)
    exit(1)
  }
}

func fails(_ body: () throws -> Void) -> Bool {
  do { try body(); return false } catch { return true }
}

func ctx(_ s: UInt64, _ r: UInt64) -> CallContext {
  CallContext(sessionId: s, generation: 1, owner: 1, requestId: r, origin: .app, userActivation: false, foreground: true)
}

@main
struct IosProbe {
  static func main() async {
    let root = FileManager.default.temporaryDirectory
      .appendingPathComponent("exact-bg-ios-\(UUID().uuidString)")
    try? FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: root) }

    // Corrupt or partial state files recover cleanly; legacy bare-dictionary files migrate
    // in place without wiping schedules; future unsupported versions fail closed without wiping.
    let corruptFile = root.appendingPathComponent("corrupt.json")
    try! Data("{broken".utf8).write(to: corruptFile)
    let corruptStore = ExactBackgroundFileRegistrationStore(file: corruptFile)
    check((try? corruptStore.loadAll())?.isEmpty == true, "corrupt state file did not recover")
    try! Data("{}".utf8).write(to: corruptFile)
    check((try? corruptStore.loadAll())?.isEmpty == true, "legacy empty {} file did not recover")

    let legacyFile = root.appendingPathComponent("legacy.json")
    let legacyJson = """
    {"alpha":{"request":{"taskId":"alpha","accountId":"acct-legacy","minIntervalMs":60000,"constraints":{"unmetered":true,"charging":false,"requiresProcessing":false}},"token":"tok-legacy"}}
    """
    try! Data(legacyJson.utf8).write(to: legacyFile)
    let legacyStore = ExactBackgroundFileRegistrationStore(file: legacyFile)
    let migratedAlpha = (try? legacyStore.load(taskId: "alpha")) ?? nil
    check(
      migratedAlpha?.request.accountId == "acct-legacy"
        && migratedAlpha?.token == "tok-legacy"
        && migratedAlpha?.request.constraints.network == .unmetered
        && migratedAlpha?.recurringIntervalMs == 60_000,
      "legacy bare-dictionary store was wiped or mis-migrated: \(String(describing: migratedAlpha))"
    )
    let futureFile = root.appendingPathComponent("future.json")
    let futureBytes = Data("{\"version\":99,\"registrations\":{},\"slotCursors\":{},\"accountEpochs\":{}}".utf8)
    try! futureBytes.write(to: futureFile)
    let futureStore = ExactBackgroundFileRegistrationStore(file: futureFile)
    check(fails { _ = try futureStore.loadAll() }, "unsupported future schema version did not throw")
    check((try? Data(contentsOf: futureFile)) == futureBytes, "unsupported future schema file was wiped")
    let zeroVerFile = root.appendingPathComponent("zero_ver.json")
    let zeroVerBytes = Data("{\"version\":0,\"registrations\":{},\"slotCursors\":{},\"accountEpochs\":{}}".utf8)
    try! zeroVerBytes.write(to: zeroVerFile)
    check(fails { _ = try ExactBackgroundFileRegistrationStore(file: zeroVerFile).loadAll() }, "version 0 did not throw")
    check((try? Data(contentsOf: zeroVerFile)) == zeroVerBytes, "version 0 file was wiped")

    // Throwing fileProvider fails closed without silently substituting a temporary store.
    let brokenStore = ExactBackgroundFileRegistrationStore(fileProvider: {
      throw ExactBackgroundStoreError.storeUnavailable("unavailable")
    })
    check(fails { _ = try brokenStore.loadAll() }, "unavailable store did not throw")
    let brokenCoord = ExactBackgroundCoordinator(
      store: brokenStore,
      scheduler: Scheduler(),
      bundleId: "com.example.broken",
      declarations: []
    )
    check(fails { _ = try brokenCoord.cancelSchedules(forAccount: "acct-a") }, "sign-out on unavailable store did not throw")

    // Strict empty declarations refuse any task registration.
    let strictEmptyCoord = ExactBackgroundCoordinator(
      store: ExactBackgroundFileRegistrationStore(file: root.appendingPathComponent("strict.json")),
      scheduler: Scheduler(),
      bundleId: "com.example.empty",
      declarations: [],
      strictDeclarations: true
    )
    check(
      fails { try strictEmptyCoord.registerSync(ExactBackgroundSyncRequest(taskId: "alpha", accountId: "a", minIntervalMs: 60_000)) },
      "strictDeclarations with empty table accepted a task"
    )

    let nowBox = Box<Int64>(10_000)
    let declarations = [
      ExactBackgroundTaskDeclaration(id: "alpha", kind: .refresh, handler: "hAlpha"),
      ExactBackgroundTaskDeclaration(id: "beta", kind: .refresh, handler: "hBeta"),
      ExactBackgroundTaskDeclaration(id: "gamma", kind: .refresh, handler: "hGamma"),
      ExactBackgroundTaskDeclaration(id: "daily", kind: .refresh, handler: "hDaily"),
      ExactBackgroundTaskDeclaration(
        id: "outbox",
        kind: .processing,
        handler: "hOutbox",
        constraints: ExactBackgroundConstraints(network: .connected, charging: true, requiresProcessing: true)
      ),
    ]
    let file = root.appendingPathComponent("state.json")
    let store = ExactBackgroundFileRegistrationStore(file: file)
    let scheduler = Scheduler()
    let coordinator = ExactBackgroundCoordinator(
      store: store,
      scheduler: scheduler,
      bundleId: "com.example.app",
      declarations: declarations,
      clockMs: { nowBox.value }
    )

    // 1. queryAvailability reports iOS system-relaunch and discretionary recurring interval (nil).
    let av = coordinator.queryAvailability()
    check(av.supported && av.lifetime == .systemRelaunch && av.minRecurringIntervalMs == nil,
          "wrong iOS availability: \(av)")

    // Oversized Int64.max arguments are rejected without overflowing.
    check(fails { try coordinator.registerSync(ExactBackgroundSyncRequest(taskId: "alpha", accountId: "a", minIntervalMs: Int64.max)) },
          "Int64.max minIntervalMs was accepted")
    check(fails { try coordinator.requestSync(ExactBackgroundOneShotRequest(taskId: "outbox", accountId: "a", minDelayMs: Int64.max)) },
          "Int64.max minDelayMs was accepted")

    // 3. Atomic once-only physical slot registration (2 deduplicated slots for 5 logical tasks).
    let registeredSlots = Box<[String]>([])
    let okReg = coordinator.registerDeclaredSlots(
      using: { id, _ in
        registeredSlots.value.append(id)
        return true
      },
      handler: { _ in nil }
    )
    check(okReg && registeredSlots.value == ["com.example.app.processing.network-power", "com.example.app.refresh"],
          "physical slots were not deduplicated: \(registeredSlots.value)")
    check(!coordinator.registerPhysicalSlot("com.example.app.refresh", using: { _, _ in true }, handler: { _ in nil }),
          "duplicate physical slot registration was accepted")

    // 4. Undeclared task rejected; failed submit restores prior record.
    check(fails { try coordinator.registerSync(ExactBackgroundSyncRequest(taskId: "unknown", accountId: "a", minIntervalMs: 60_000)) },
          "undeclared task accepted")

    let scene1 = ExactBackgroundSession(sessionId: 1, generation: 1, coordinator: coordinator, defaultAccountId: "acct-a")
    let scene2 = ExactBackgroundSession(sessionId: 2, generation: 1, coordinator: coordinator, defaultAccountId: "acct-a")

    try! scene1.registerSync(ExactBackgroundSyncRequest(taskId: "alpha", accountId: "acct-a", minIntervalMs: 60_000), context: ctx(1, 1))
    try! scene1.registerSync(ExactBackgroundSyncRequest(taskId: "beta", accountId: "acct-a", minIntervalMs: 60_000), context: ctx(1, 2))
    try! scene1.registerSync(ExactBackgroundSyncRequest(taskId: "gamma", accountId: "acct-a", minIntervalMs: 60_000), context: ctx(1, 3))
    try! scene1.registerSync(ExactBackgroundSyncRequest(taskId: "daily", accountId: "acct-a", minIntervalMs: 86_400_000), context: ctx(1, 4))

    // Idempotent repeat registration at later time must NOT postpone nextRecurringDueMs.
    let firstAlphaDue = (try? store.load(taskId: "alpha"))??.nextRecurringDueMs
    nowBox.value = 35_000
    let submitCountBeforeRepeat = scheduler.submitted.count
    try! scene1.registerSync(ExactBackgroundSyncRequest(taskId: "alpha", accountId: "acct-a", minIntervalMs: 60_000), context: ctx(1, 5))
    check((try? store.load(taskId: "alpha"))??.nextRecurringDueMs == firstAlphaDue,
          "repeated registerSync postponed eligibility")
    check(scheduler.submitted.count == submitCountBeforeRepeat,
          "idempotent registerSync needlessly resubmitted")

    // Failed replacement submit restores prior registration cleanly.
    scheduler.failSubmit = true
    check(fails { try scene1.registerSync(ExactBackgroundSyncRequest(taskId: "alpha", accountId: "acct-b", minIntervalMs: 60_000), context: ctx(1, 6)) },
          "failed submit did not throw")
    scheduler.failSubmit = false
    check((try? store.load(taskId: "alpha"))??.request.accountId == "acct-a",
          "failed submit corrupted prior registration")

    // 5. Scene teardown releases ONLY scene1's call lease (throwing on later calls including cancelSchedules)
    // and NEVER cancels app-owned schedules!
    scene1.destroy()
    check(fails { try scene1.registerSync(ExactBackgroundSyncRequest(taskId: "alpha", accountId: "acct-a", minIntervalMs: 60_000), context: ctx(1, 7)) },
          "destroyed scene accepted registerSync")
    check(fails { _ = try scene1.cancelSchedules(forAccount: "acct-a") },
          "destroyed scene did not throw on cancelSchedules")
    check((try? store.load(taskId: "alpha")) != nil && scheduler.canceled.isEmpty,
          "scene teardown canceled app-owned schedules")
    check((try? scene2.unregisterSync(taskId: "nonexistent", context: ctx(2, 1))) == false,
          "sibling scene could not use coordinator after scene1 destroy")

    // Due-aware persistent round-robin fairness on `.refresh` slot:
    // daily (24h) must NOT run at 80_000; alpha -> beta -> gamma -> alpha after restart!
    let served = Box<[String]>([])
    nowBox.value = 80_000
    coordinator.handleWake(
      slotIdentifier: "com.example.app.refresh",
      onExpiration: { _ in },
      complete: { check($0, "wake 1 failed") },
      handler: { id in ClosureHandler { _ in served.value.append(id); return .done } }
    )
    // Simulate process restart and launch-time reconciliation:
    let restarted = ExactBackgroundCoordinator(
      store: ExactBackgroundFileRegistrationStore(file: file),
      scheduler: scheduler,
      bundleId: "com.example.app",
      declarations: declarations,
      clockMs: { nowBox.value }
    )
    let beforeReconcile = scheduler.submitted.count
    restarted.reconcilePendingSlots()
    check(scheduler.submitted.count > beforeReconcile, "launch reconcilePendingSlots did not resubmit stored slot")

    nowBox.value = 81_000
    restarted.handleWake(
      slotIdentifier: "com.example.app.refresh",
      onExpiration: { _ in },
      complete: { check($0, "wake 2 failed") },
      handler: { id in ClosureHandler { _ in served.value.append(id); return .done } }
    )
    nowBox.value = 82_000
    restarted.handleWake(
      slotIdentifier: "com.example.app.refresh",
      onExpiration: { _ in },
      complete: { check($0, "wake 3 failed") },
      handler: { id in ClosureHandler { _ in served.value.append(id); return .done } }
    )
    // At 100_000, alpha/beta/gamma aren't due yet and daily is due at 86_410_000 -> nothing runs!
    nowBox.value = 100_000
    restarted.handleWake(
      slotIdentifier: "com.example.app.refresh",
      onExpiration: { _ in },
      complete: { check($0, "not-due wake should complete true") },
      handler: { id in ClosureHandler { _ in served.value.append(id); return .done } }
    )
    check(served.value == ["alpha", "beta", "gamma"], "daily ran early or round-robin broken: \(served.value)")

    // At 150_000, alpha, beta, gamma are ALL due (cursor is "gamma" -> picks "alpha").
    // Same-account interval change during wake preserves running wake authorization.
    nowBox.value = 150_000
    let stayedAuthAfterIntervalUpdate = Box(false)
    restarted.handleWake(
      slotIdentifier: "com.example.app.refresh",
      onExpiration: { _ in },
      complete: { check($0, "wake 4 failed") },
      handler: { id in
        ClosureHandler { ctx in
          served.value.append(id)
          try! restarted.registerSync(ExactBackgroundSyncRequest(taskId: id, accountId: "acct-a", minIntervalMs: 65_000))
          stayedAuthAfterIntervalUpdate.value = ctx.isAuthorized
          return .done
        }
      }
    )
    // At 250_000, alpha (due 215_000), beta (due 141_000), and gamma (due 142_000) are ALL due,
    // and cursor is "alpha" -> round-robin MUST pick "beta" (never starving back to "alpha")!
    nowBox.value = 250_000
    restarted.handleWake(
      slotIdentifier: "com.example.app.refresh",
      onExpiration: { _ in },
      complete: { check($0, "wake 5 failed") },
      handler: { id in ClosureHandler { _ in served.value.append(id); return .done } }
    )
    check(served.value == ["alpha", "beta", "gamma", "alpha", "beta"], "round-robin fairness broken: \(served.value)")
    check(stayedAuthAfterIntervalUpdate.value, "same-account interval update revoked running wake")

    // One-shot requestSync runs once, removes the record, cancels the slot, completes true,
    // keeps oneShotDueMs durable until settle, and preserves in-flight successor demand.
    nowBox.value = 200_000
    try! restarted.requestSync(ExactBackgroundOneShotRequest(taskId: "outbox", accountId: "acct-a", minDelayMs: 0))
    let durableDuringWake = Box<Int64?>(nil)
    restarted.handleWake(
      slotIdentifier: "com.example.app.processing.network-power",
      onExpiration: { _ in },
      complete: { check($0, "one-shot wake 1 must complete true") },
      handler: { _ in
        ClosureHandler { _ in
          durableDuringWake.value = (try? ExactBackgroundFileRegistrationStore(file: file).load(taskId: "outbox"))??.oneShotDueMs
          try! restarted.requestSync(ExactBackgroundOneShotRequest(taskId: "outbox", accountId: "acct-a", minDelayMs: 5_000))
          return .done
        }
      }
    )
    check(durableDuringWake.value == 200_000, "oneShotDueMs was cleared before settle (lost on mid-wake crash)")
    let successor = (try? ExactBackgroundFileRegistrationStore(file: file).load(taskId: "outbox")) ?? nil
    check(successor?.oneShotDueMs == 205_000 && successor?.recurringIntervalMs == nil,
          "one-shot turned recurring or dropped successor: \(String(describing: successor))")

    // Run the follow-up one-shot at 205_000 -> MUST complete true, remove record, and cancel slot!
    nowBox.value = 205_000
    let cancelCountBefore = scheduler.canceled.count
    let followUpDone = Box(false)
    restarted.handleWake(
      slotIdentifier: "com.example.app.processing.network-power",
      onExpiration: { _ in },
      complete: { followUpDone.value = $0 },
      handler: { _ in ClosureHandler { _ in .done } }
    )
    check(followUpDone.value, "terminal one-shot reported complete(false)")
    check((try? ExactBackgroundFileRegistrationStore(file: file).load(taskId: "outbox")) == .some(nil),
          "terminal one-shot did not remove record")
    check(scheduler.canceled.count == cancelCountBefore + 1, "terminal one-shot did not cancel slot")

    // 8. Expiration fires `onExpire` outside locks, revokes admission, and completes once as false.
    nowBox.value = 210_000
    try! restarted.requestSync(ExactBackgroundOneShotRequest(taskId: "outbox", accountId: "acct-a", minDelayMs: 0))
    let expireFired = Box(false)
    let commitAfterExpire = Box(true)
    let completeCount = Box(0)
    let completeSuccess = Box(true)
    let expireHook = Box<(@Sendable () -> Void)?>(nil)
    restarted.handleWake(
      slotIdentifier: "com.example.app.processing.network-power",
      onExpiration: { expireHook.value = $0 },
      complete: { ok in completeCount.value += 1; completeSuccess.value = ok },
      handler: { _ in
        ClosureHandler { ctx in
          ctx.onExpire { expireFired.value = true }
          expireHook.value?()
          commitAfterExpire.value = (ctx.admit { true } != nil)
          return .done
        }
      }
    )
    check(expireFired.value && !commitAfterExpire.value && completeCount.value == 1 && !completeSuccess.value,
          "expiration did not revoke admission or complete once as false")

    // Repeated OS expiration signals StoreOwnerAdapter once, completes false, and keeps registration usable.
    nowBox.value = 250_000
    let expiredOwner = RecordingStoreOwner()
    let expiredHook = Box<(@Sendable () -> Void)?>(nil)
    let expiredCompleteCount = Box(0)
    let expiredCompleteOk = Box(true)
    expiredOwner.beforeDrain = {
      expiredHook.value?()
      expiredHook.value?()
    }
    restarted.handleWake(
      taskId: "outbox",
      onExpiration: { expiredHook.value = $0 },
      complete: { ok in expiredCompleteCount.value += 1; expiredCompleteOk.value = ok },
      storeOwner: expiredOwner
    )
    check(
      expiredOwner.unknownReasons == ["os-expiration"]
        && expiredCompleteCount.value == 1
        && !expiredCompleteOk.value
        && ((try? ExactBackgroundFileRegistrationStore(file: file).load(taskId: "outbox")) ?? nil) != nil,
      "repeated OS expiration did not signal once, complete false, and keep registration usable"
    )
    // Verify the registration stays usable by a fresh wake after expiration backoff.
    nowBox.value = 285_000
    let freshWakeOk = Box(false)
    restarted.handleWake(
      taskId: "outbox",
      onExpiration: { _ in },
      complete: { freshWakeOk.value = $0 },
      storeOwner: RecordingStoreOwner()
    )
    check(freshWakeOk.value, "registration was not usable by a fresh wake after expiration")

    // 9. Sign-out with failed disk delete AND failed epoch write in a fresh process STILL fences
    // the account, cancels touched slots, and does not write os-expiration on sign-out.
    let flakyFile = root.appendingPathComponent("flaky.json")
    let flaky = FlakyStore(file: flakyFile)
    let flakySched = Scheduler()
    let flakyCoord = ExactBackgroundCoordinator(
      store: flaky,
      scheduler: flakySched,
      bundleId: "com.example.app",
      declarations: declarations,
      clockMs: { nowBox.value }
    )
    try! flakyCoord.registerSync(ExactBackgroundSyncRequest(taskId: "alpha", accountId: "acct-z", minIntervalMs: 60_000))
    nowBox.value = 350_000
    let storeOwner = RecordingStoreOwner()
    storeOwner.beforeDrain = {
      flaky.failRemove = true
      _ = try? flakyCoord.cancelSchedules(forAccount: "acct-z")
    }
    flakyCoord.handleWake(
      taskId: "alpha",
      onExpiration: { _ in },
      complete: { check(!$0, "signed-out wake must not complete true") },
      storeOwner: storeOwner
    )
    check(storeOwner.unknownReasons.isEmpty, "sign-out wrote os-expiration record: \(storeOwner.unknownReasons)")
    check((try? flaky.loadAccountEpoch(accountId: "acct-z")) == 1, "accountPartitionEpoch did not persist")

    // Simulate process restart while unremoved epoch-0 registration is still on disk and past due.
    flaky.failRemove = false
    nowBox.value = 420_000
    let restartedFlaky = ExactBackgroundCoordinator(
      store: flaky,
      scheduler: flakySched,
      bundleId: "com.example.app",
      declarations: declarations,
      clockMs: { nowBox.value }
    )
    let zombieRan = Box(false)
    restartedFlaky.handleWake(
      slotIdentifier: "com.example.app.refresh",
      onExpiration: { _ in },
      complete: { _ in },
      handler: { _ in ClosureHandler { _ in zombieRan.value = true; return .done } }
    )
    check(!zombieRan.value, "stale epoch-0 registration ran after process restart")

    // Fresh process where BOTH bumpAccountEpoch and remove fail -> still fences in-process & cancels slot!
    // Advance clock past due (420_000 + 60_000 = 480_000) so the check genuinely tests fencing.
    try! restartedFlaky.registerSync(ExactBackgroundSyncRequest(taskId: "alpha", accountId: "acct-z", minIntervalMs: 60_000))
    nowBox.value = 490_000
    let failBothCoord = ExactBackgroundCoordinator(
      store: flaky,
      scheduler: flakySched,
      bundleId: "com.example.app",
      declarations: declarations,
      clockMs: { nowBox.value }
    )
    flaky.failBump = true
    flaky.failRemove = true
    let submitsBeforeFailSignOut = flakySched.submitted.count
    check(fails { _ = try failBothCoord.cancelSchedules(forAccount: "acct-z") }, "failed signOut must throw")
    check(flakySched.submitted.count == submitsBeforeFailSignOut, "failed signOut resubmitted slot")
    let fencedRan = Box(false)
    failBothCoord.handleWake(
      slotIdentifier: "com.example.app.refresh",
      onExpiration: { _ in },
      complete: { _ in },
      handler: { _ in ClosureHandler { _ in fencedRan.value = true; return .done } }
    )
    check(!fencedRan.value, "wake ran after failed durable sign-out")

    // Unreadable-store sign-out with nonzero durable epoch (5) must bump to 6 on recovery and purge epoch-5 work.
    let nzStore = FlakyStore(file: root.appendingPathComponent("nonzero.json"))
    for _ in 0..<5 { _ = try! nzStore.bumpAccountEpoch(accountId: "acct-nz") }
    let nzSched = Scheduler()
    let nzCoord = ExactBackgroundCoordinator(
      store: nzStore,
      scheduler: nzSched,
      bundleId: "com.example.app",
      declarations: declarations,
      clockMs: { nowBox.value }
    )
    try! nzCoord.registerSync(ExactBackgroundSyncRequest(taskId: "alpha", accountId: "acct-nz", minIntervalMs: 60_000))
    nzStore.failBump = true
    nzStore.failLoadAll = true
    check(fails { _ = try nzCoord.cancelSchedules(forAccount: "acct-nz") }, "unreadable sign-out did not throw")
    nzStore.failBump = false
    nzStore.failLoadAll = false
    try! nzCoord.registerSync(ExactBackgroundSyncRequest(taskId: "beta", accountId: "acct-nz", minIntervalMs: 60_000))
    check((try? nzStore.loadAccountEpoch(accountId: "acct-nz")) == 6, "nonzero epoch did not advance to 6 after sign-out recovery")
    check((try? nzStore.load(taskId: "alpha")) == .some(nil), "epoch-5 stale task was not purged on recovery")

    // Missing handler on a shared slot and unreadable store both resubmit the slot.
    let r2File = root.appendingPathComponent("r2.json")
    let r2Store = FlakyStore(file: r2File)
    let r2Sched = Scheduler()
    let r2Coord = ExactBackgroundCoordinator(
      store: r2Store,
      scheduler: r2Sched,
      bundleId: "com.example.app",
      declarations: declarations,
      clockMs: { nowBox.value }
    )
    nowBox.value = 500_000
    try! r2Coord.registerSync(ExactBackgroundSyncRequest(taskId: "alpha", accountId: "acct-r2", minIntervalMs: 60_000))
    try! r2Coord.registerSync(ExactBackgroundSyncRequest(taskId: "beta", accountId: "acct-r2", minIntervalMs: 60_000))
    nowBox.value = 600_000
    // Wake 1 runs alpha; wake 2 selects beta whose handler is nil -> slot MUST still be resubmitted!
    r2Coord.handleWake(
      slotIdentifier: "com.example.app.refresh",
      onExpiration: { _ in },
      complete: { check($0, "alpha wake failed") },
      handler: { id in id == "alpha" ? ClosureHandler { _ in .done } : nil }
    )
    let submitsBeforeMissing = r2Sched.submitted.count
    r2Coord.handleWake(
      slotIdentifier: "com.example.app.refresh",
      onExpiration: { _ in },
      complete: { check(!$0, "missing handler must complete false") },
      handler: { id in id == "alpha" ? ClosureHandler { _ in .done } : nil }
    )
    check(r2Sched.submitted.count == submitsBeforeMissing + 1, "missing handler stopped shared slot")

    // Unreadable store wake must resubmit the slot with backoff instead of stopping it.
    r2Store.failLoadAll = true
    let submitsBeforeUnreadable = r2Sched.submitted.count
    r2Coord.handleWake(
      slotIdentifier: "com.example.app.refresh",
      onExpiration: { _ in },
      complete: { check(!$0, "unreadable wake must complete false") },
      handler: { _ in ClosureHandler { _ in .done } }
    )
    check(r2Sched.submitted.count == submitsBeforeUnreadable + 1, "unreadable store stopped slot")
    r2Store.failLoadAll = false

    // Retried one-shot and recurring+one-shot wakes replace past oneShotDueMs with now + backoff.
    nowBox.value = 700_000
    try! r2Coord.requestSync(ExactBackgroundOneShotRequest(taskId: "outbox", accountId: "acct-r2", minDelayMs: 0))
    nowBox.value = 705_000
    r2Coord.handleWake(
      slotIdentifier: "com.example.app.processing.network-power",
      onExpiration: { _ in },
      complete: { check(!$0, "retry wake should complete false") },
      handler: { _ in ClosureHandler { _ in .retry } }
    )
    let retryReg = (try? r2Store.load(taskId: "outbox")) ?? nil
    check(retryReg?.oneShotDueMs == 735_000, "retry did not apply 30s backoff: \(String(describing: retryReg?.oneShotDueMs))")

    // Recurring task with a due one-shot returning .retry must also move oneShotDueMs forward to now + 30s!
    nowBox.value = 800_000
    try! r2Coord.requestSync(ExactBackgroundOneShotRequest(taskId: "alpha", accountId: "acct-r2", minDelayMs: 0))
    nowBox.value = 801_000
    r2Coord.handleWake(
      slotIdentifier: "com.example.app.refresh",
      onExpiration: { _ in },
      complete: { check(!$0, "recurring+oneshot retry should complete false") },
      handler: { _ in ClosureHandler { _ in .retry } }
    )
    let recRetryReg = (try? r2Store.load(taskId: "alpha")) ?? nil
    check(recRetryReg?.oneShotDueMs == 831_000, "recurring+oneshot retry kept stale oneShotDueMs: \(String(describing: recRetryReg?.oneShotDueMs))")

    // OS expiration on a due one-shot must also move oneShotDueMs forward by 30s backoff (J).
    nowBox.value = 840_000
    try! r2Coord.requestSync(ExactBackgroundOneShotRequest(taskId: "outbox", accountId: "acct-r2", minDelayMs: 0))
    nowBox.value = 845_000
    let expireTrigger = Box<(@Sendable () -> Void)?>(nil)
    r2Coord.handleWake(
      slotIdentifier: "com.example.app.processing.network-power",
      onExpiration: { fireExpire in expireTrigger.value = fireExpire },
      complete: { check(!$0, "expired one-shot wake should complete false") },
      handler: { _ in
        ClosureHandler { _ in
          expireTrigger.value?()
          return .done
        }
      }
    )
    let expReg = (try? r2Store.load(taskId: "outbox")) ?? nil
    check(expReg?.oneShotDueMs == 875_000, "expired one-shot did not apply 30s backoff: \(String(describing: expReg?.oneShotDueMs))")

    // requestSync arriving inside `complete` sees activeWakes already cleared and submits the slot (W).
    nowBox.value = 900_000
    let beforeW = r2Sched.submitted.count
    r2Coord.handleWake(
      slotIdentifier: "com.example.app.processing.network-power",
      onExpiration: { _ in },
      complete: { ok in
        check(ok, "completed one-shot wake should report true")
        try! r2Coord.requestSync(
          ExactBackgroundOneShotRequest(taskId: "outbox", accountId: "acct-r2", minDelayMs: 5_000)
        )
      },
      handler: { _ in ClosureHandler { _ in .done } }
    )
    let afterWReg = (try? r2Store.load(taskId: "outbox")) ?? nil
    check(
      afterWReg?.oneShotDueMs == 905_000
        && r2Sched.submitted.count > beforeW
        && r2Sched.submitted.last?.identifier == "com.example.app.processing.network-power",
      "requestSync inside complete did not submit slot (W)"
    )

    // 12. Store-commit revision invalidation defers suspended scenes, catches concurrent commits,
    // and rejects reads finishing after suspension or superseded by newer reads.
    let rev = ExactBackgroundStoreRevision()
    let cursor = ExactBackgroundSceneCursor(active: false)
    rev.recordCommit()
    check(!cursor.shouldReconcile(storeRevision: rev.current), "suspended scene did not defer presentation")
    let fgRead = cursor.enterForeground(storeRevision: rev.current) { () -> (snapshot: String, revision: UInt64) in
      let seen = rev.current
      rev.recordCommit()
      return ("v1", seen)
    }
    check(fgRead?.snapshot == "v1" && fgRead?.revision == 1 && cursor.shouldReconcile(storeRevision: rev.current),
          "concurrent commit during scene foreground read was missed")
    let suspendedDuringRead = cursor.reconcileIfStale(storeRevision: rev.current) { () -> (snapshot: String, revision: UInt64) in
      cursor.suspend()
      return ("stale-after-suspend", rev.current)
    }
    check(suspendedDuringRead == nil && cursor.lastSeenRevision == 1,
          "read completing after suspend advanced cursor")

    // 13. Middle-slot registration refusal still registers remaining slots; unregisterSync on absent
    // task does not cancel scheduler; handleWake(taskId:storeOwner:) never runs unrelated sibling.
    let partialSched = Scheduler()
    let partialCoord = ExactBackgroundCoordinator(
      store: ExactBackgroundFileRegistrationStore(file: root.appendingPathComponent("partial.json")),
      scheduler: partialSched,
      bundleId: "com.example.partial",
      declarations: declarations,
      clockMs: { nowBox.value }
    )
    let attemptedSlots = Box<[String]>([])
    let partialOk = partialCoord.registerDeclaredSlots(
      using: { slot, _ in
        attemptedSlots.value.append(slot)
        return slot == "com.example.partial.refresh"
      },
      handler: { _ in nil }
    )
    check(!partialOk && attemptedSlots.value.count == 2,
          "registerDeclaredSlots stopped early after first refused slot: \(attemptedSlots.value)")
    check((try? partialCoord.unregisterSync(taskId: "never-registered")) == false && partialSched.canceled.isEmpty,
          "unregisterSync on absent task canceled scheduler")

    // Declaration rebinding & retired task skipping across app update + backward clock drift clamp on reconcile.
    nowBox.value = 1_000_000
    try! partialCoord.registerSync(ExactBackgroundSyncRequest(taskId: "alpha", accountId: "acct-p", minIntervalMs: 60_000))
    try! partialCoord.registerSync(ExactBackgroundSyncRequest(taskId: "beta", accountId: "acct-p", minIntervalMs: 60_000))
    let updatedDecls = [ExactBackgroundTaskDeclaration(
      id: "alpha", kind: .processing, handler: "hAlpha",
      constraints: ExactBackgroundConstraints(network: .connected, charging: true, requiresProcessing: true)
    )]
    func makeCoord(
      _ store: ExactBackgroundRegistrationStore,
      _ scheduler: Scheduler = Scheduler(),
      _ bundleId: String,
      decls: [ExactBackgroundTaskDeclaration] = declarations,
      retry: (@Sendable (TimeInterval, @escaping @Sendable () -> Void) -> Void)? = nil
    ) -> ExactBackgroundCoordinator {
      if let retry {
        return ExactBackgroundCoordinator(
          store: store, scheduler: scheduler, bundleId: bundleId,
          declarations: decls, clockMs: { nowBox.value }, reconcileRetry: retry
        )
      }
      return ExactBackgroundCoordinator(
        store: store, scheduler: scheduler, bundleId: bundleId,
        declarations: decls, clockMs: { nowBox.value }
      )
    }

    let updatedCoord = makeCoord(
      ExactBackgroundFileRegistrationStore(file: root.appendingPathComponent("partial.json")),
      partialSched, "com.example.partial", decls: updatedDecls
    )
    nowBox.value = 500_000
    updatedCoord.reconcilePendingSlots()
    let clampedAlpha = (try? ExactBackgroundFileRegistrationStore(file: root.appendingPathComponent("partial.json")).load(taskId: "alpha")) ?? nil
    check(clampedAlpha?.nextRecurringDueMs == 560_000, "reconcilePendingSlots did not clamp backward clock jump")
    nowBox.value = 600_000
    let reboundServed = Box<[String]>([])
    updatedCoord.handleWake(
      slotIdentifier: "com.example.partial.processing.network-power", onExpiration: { _ in },
      complete: { check($0, "rebound alpha wake failed") },
      handler: { id in ClosureHandler { _ in reboundServed.value.append(id); return .done } }
    )
    updatedCoord.handleWake(
      slotIdentifier: "com.example.partial.refresh", onExpiration: { _ in }, complete: { _ in },
      handler: { id in ClosureHandler { _ in reboundServed.value.append(id); return .done } }
    )
    check(reboundServed.value == ["alpha"], "declaration rebinding or retired task skipping failed: \(reboundServed.value)")

    // Weak-reference deallocation check: wake context must not leak via retain cycle.
    let weakCtxBox = Box<WeakContextRef?>(nil)
    nowBox.value = 700_000
    updatedCoord.handleWake(
      slotIdentifier: "com.example.partial.processing.network-power", onExpiration: { _ in },
      complete: { check($0, "weak-ref wake failed") },
      handler: { _ in ClosureHandler { ctx in weakCtxBox.value = WeakContextRef(ctx); return .done } }
    )
    check(weakCtxBox.value?.ref == nil, "ExactBackgroundWakeContext leaked via retain cycle")

    // Middle-slot refusal stays enforced on reconcile, never wedges reconcileIncomplete on failed sign-out, and blocks scheduling.
    let refusedSched = Scheduler()
    let refusedFile = root.appendingPathComponent("refused_reconcile.json")
    let refusedSeedCoord = makeCoord(ExactBackgroundFileRegistrationStore(file: refusedFile), Scheduler(), "com.example.refused")
    try! refusedSeedCoord.registerSync(ExactBackgroundSyncRequest(taskId: "alpha", accountId: "acct-r", minIntervalMs: 60_000))
    try! refusedSeedCoord.requestSync(ExactBackgroundOneShotRequest(taskId: "outbox", accountId: "acct-r", minDelayMs: 5_000))
    let refusedStore = FlakyStore(file: refusedFile)
    let refusedCoord = makeCoord(refusedStore, refusedSched, "com.example.refused") { _, _ in }
    _ = refusedCoord.registerDeclaredSlots(
      using: { slot, _ in slot == "com.example.refused.refresh" }, reconcile: false, handler: { _ in nil }
    )
    check(refusedCoord.reconcilePendingSlots() && refusedSched.submitted.map(\.identifier) == ["com.example.refused.refresh"],
          "unfiltered reconcilePendingSlots submitted refused slot: \(refusedSched.submitted.map(\.identifier))")
    check(fails { try refusedCoord.registerSync(ExactBackgroundSyncRequest(taskId: "outbox", accountId: "acct-r", minIntervalMs: 60_000)) },
          "registerSync succeeded on an OS-refused slot")
    check(fails { try refusedCoord.requestSync(ExactBackgroundOneShotRequest(taskId: "outbox", accountId: "acct-r", minDelayMs: 0)) },
          "requestSync succeeded on an OS-refused slot")
    refusedStore.failLoadAll = true
    check(fails { _ = try refusedCoord.cancelSchedules(forAccount: "acct-other") }, "failed sign-out did not throw")
    refusedStore.failLoadAll = false
    check(refusedCoord.reconcilePendingSlots(), "refused slot wedged reconcileIncomplete after failed sign-out")
    let subsBeforeIdemp = refusedSched.submitted.count
    try! refusedCoord.registerSync(ExactBackgroundSyncRequest(taskId: "alpha", accountId: "acct-r", minIntervalMs: 60_000))
    check(refusedSched.submitted.count == subsBeforeIdemp, "wedged reconcileIncomplete broke idempotent registerSync")

    // handleSystemWake(task:taskId:storeOwner:) retains delivered physical identifier and refuses
    // processing task on a refresh wake (even with explicit mismatched taskId or colliding ID).
    let collideDecls = [
      ExactBackgroundTaskDeclaration(id: "com.example.col.refresh", kind: .processing, handler: "hProc"),
      ExactBackgroundTaskDeclaration(id: "actual-refresh", kind: .refresh, handler: "hRef"),
    ]
    let collideStore = ExactBackgroundFileRegistrationStore(file: root.appendingPathComponent("collide.json"))
    let collideCoord = makeCoord(collideStore, Scheduler(), "com.example.col", decls: collideDecls)
    nowBox.value = 1_100_000
    try! collideCoord.requestSync(ExactBackgroundOneShotRequest(taskId: "com.example.col.refresh", accountId: "acct-c", minDelayMs: 0))
    collideCoord.handleSystemWake(task: BGTask(identifier: "com.example.col.refresh"), taskId: "com.example.col.refresh", storeOwner: RecordingStoreOwner())
    check((try? collideStore.load(taskId: "com.example.col.refresh"))??.oneShotDueMs == 1_100_000,
          "refresh wake admitted processing task with colliding logical ID")

    // Retired task ID is pruned from disk on reconcile so reusing the ID never resurrects old work.
    check((try? ExactBackgroundFileRegistrationStore(file: root.appendingPathComponent("partial.json")).load(taskId: "beta")) == .some(nil),
          "retired task beta was not pruned from disk during reconcilePendingSlots")

    // Failed terminal store.remove on .done returns complete(false) and applies backoff; handleSystemWake resolves single logical task.
    let failSettleStore = FlakyStore(file: root.appendingPathComponent("fail_settle.json"))
    let failSettleCoord = makeCoord(failSettleStore, Scheduler(), "com.example.settle")
    nowBox.value = 1_200_000
    try! failSettleCoord.requestSync(ExactBackgroundOneShotRequest(taskId: "outbox", accountId: "acct-fs", minDelayMs: 0))
    failSettleStore.failRemove = true
    var failSettleOk = true
    failSettleCoord.handleWake(
      slotIdentifier: "com.example.settle.processing.network-power", onExpiration: { _ in },
      complete: { failSettleOk = $0 }, handler: { _ in ClosureHandler { _ in .done } }
    )
    check(!failSettleOk, "failed terminal settlement remove acknowledged success")
    failSettleStore.failRemove = false
    nowBox.value = 1_250_000
    failSettleCoord.handleSystemWake(task: BGTask(identifier: "com.example.settle.processing.network-power"), storeOwner: RecordingStoreOwner())
    check((try? failSettleStore.load(taskId: "outbox")) == .some(nil),
          "handleSystemWake(task:storeOwner:) did not resolve logical task outbox on physical slot")

    // handleWake(taskId:storeOwner:) only serves the requested task and does NOT advance slotCursors.
    let sibStore = ExactBackgroundFileRegistrationStore(file: root.appendingPathComponent("sib.json"))
    let sibCoord = makeCoord(sibStore, Scheduler(), "com.example.sib")
    nowBox.value = 10_000
    try! sibCoord.registerSync(ExactBackgroundSyncRequest(taskId: "alpha", accountId: "acct-s", minIntervalMs: 60_000))
    nowBox.value = 90_000
    let sibOwner = RecordingStoreOwner()
    var sibCompleted = false
    sibCoord.handleWake(taskId: "beta", onExpiration: { _ in }, complete: { sibCompleted = $0 }, storeOwner: sibOwner)
    check(sibCompleted && (try? sibStore.load(taskId: "alpha"))??.nextRecurringDueMs == 70_000,
          "handleWake(taskId:storeOwner:) consumed unrelated due sibling alpha")
    sibCoord.handleWake(taskId: "alpha", onExpiration: { _ in }, complete: { _ in }, storeOwner: sibOwner)
    check((try? sibStore.loadSlotCursor(slotIdentifier: "com.example.sib.refresh")) == .some(nil),
          "onlyTaskId wake unexpectedly mutated shared slotCursors")

    // Double failure (submit + rollback) on one-shot update reverts on restart; only due sibling runs.
    let dblFile = root.appendingPathComponent("dbl.json")
    let dblStore = FlakyStore(file: dblFile)
    let dblSched = Scheduler()
    let dblRetries = Box<[@Sendable () -> Void]>([])
    let dblCoord = makeCoord(dblStore, dblSched, "com.example.dbl") { _, w in dblRetries.value.append(w) }
    nowBox.value = 1_000_000
    try! dblCoord.requestSync(ExactBackgroundOneShotRequest(taskId: "alpha", accountId: "acct-d", minDelayMs: 0))
    try! dblCoord.requestSync(ExactBackgroundOneShotRequest(taskId: "beta", accountId: "acct-d", minDelayMs: 86_400_000))
    dblSched.failSubmit = true
    dblStore.failSaveAfter = 1
    check(fails { try dblCoord.requestSync(ExactBackgroundOneShotRequest(taskId: "beta", accountId: "acct-d", minDelayMs: 0)) },
          "double-failure requestSync did not throw")
    dblSched.failSubmit = false
    dblStore.failSaveAfter = -1
    let freshCoord = makeCoord(ExactBackgroundFileRegistrationStore(file: dblFile), Scheduler(), "com.example.dbl")
    let ranFresh = Box<[String]>([])
    freshCoord.handleWake(
      slotIdentifier: "com.example.dbl.refresh", onExpiration: { _ in }, complete: { _ in },
      handler: { id in ClosureHandler { _ in ranFresh.value.append(id); return .done } }
    )
    check(ranFresh.value == ["alpha"] && (try? ExactBackgroundFileRegistrationStore(file: dblFile).load(taskId: "beta"))??.oneShotDueMs == 87_400_000,
          "restart after submit+rollback failure executed rejected candidate: \(ranFresh.value)")
    // Failed confirm + rollback throws & queues bounded retry; first retry with writes still failing
    // MUST NOT cancel the OS recovery wake; deferred sign-out of tentative B preserves A.
    dblStore.failSaveAfter = 1
    check(fails { try dblCoord.requestSync(ExactBackgroundOneShotRequest(taskId: "beta", accountId: "acct-b", minDelayMs: 0)) },
          "failed confirm save reported success")
    check(!dblRetries.value.isEmpty, "failed confirm+rollback did not queue bounded retry")
    let cancelsBeforeRetry = dblSched.canceled.count
    dblStore.failSaveAfter = 0
    dblRetries.value.removeFirst()()
    check(dblSched.canceled.count == cancelsBeforeRetry, "blocked retry canceled OS recovery wake")
    dblStore.failSaveAfter = -1
    let tentStore = FlakyStore(file: dblFile)
    let tentRetries = Box<[@Sendable () -> Void]>([])
    let signOutTentCoord = makeCoord(tentStore, Scheduler(), "com.example.dbl") { _, w in tentRetries.value.append(w) }
    tentStore.failBump = true
    tentStore.failLoadAll = true
    check(fails { _ = try signOutTentCoord.cancelSchedules(forAccount: "acct-b") }, "deferred sign-out did not throw")
    tentStore.failBump = false
    tentStore.failLoadAll = false
    tentRetries.value.removeFirst()()
    let afterTentB = (try? ExactBackgroundFileRegistrationStore(file: dblFile).load(taskId: "beta")) ?? nil
    check(afterTentB?.request.accountId == "acct-d" && afterTentB?.oneShotDueMs == 87_400_000 && afterTentB?.isTentative == false,
          "deferred sign-out of tentative B deleted accepted A: \(String(describing: afterTentB))")
    if !dblRetries.value.isEmpty { dblRetries.value.removeFirst()() }

    // Live settlement during failed interval-change + failed rollback keeps original 60s interval.
    let liveStore = FlakyStore(file: root.appendingPathComponent("live_int.json"))
    let liveSched = Scheduler()
    let liveCoord = makeCoord(liveStore, liveSched, "com.example.live")
    nowBox.value = 2_000_000
    try! liveCoord.registerSync(ExactBackgroundSyncRequest(taskId: "alpha", accountId: "acct-l", minIntervalMs: 60_000))
    nowBox.value = 2_060_000
    liveCoord.handleWake(
      slotIdentifier: "com.example.live.refresh", onExpiration: { _ in }, complete: { _ in },
      handler: { _ in ClosureHandler { _ in
        liveSched.failSubmit = true
        liveStore.failSaveAfter = 1
        _ = try? liveCoord.registerSync(ExactBackgroundSyncRequest(taskId: "alpha", accountId: "acct-l", minIntervalMs: 15_000))
        liveSched.failSubmit = false
        liveStore.failSaveAfter = -1
        nowBox.value = 2_065_000
        liveStore.failNextSaves = 1
        return .done
      } }
    )
    let settledLive = (try? liveStore.load(taskId: "alpha")) ?? nil
    check(settledLive?.recurringIntervalMs == 60_000 && settledLive?.nextRecurringDueMs == 2_125_000,
          "live settlement used rejected 15s interval: \(String(describing: settledLive))")

    // Bounded retry recovers one-shot-only slot after transient launch read failure AND rearms healthy sibling after failed sign-out.
    let retryStore = FlakyStore(file: root.appendingPathComponent("retry_slot.json"))
    let retrySeedCoord = makeCoord(retryStore, Scheduler(), "com.example.rt")
    nowBox.value = 3_000_000
    try! retrySeedCoord.requestSync(ExactBackgroundOneShotRequest(taskId: "outbox", accountId: "acct-rt", minDelayMs: 60_000))
    let queuedRetries = Box<[@Sendable () -> Void]>([])
    let retrySched = Scheduler()
    let retryCoord = makeCoord(retryStore, retrySched, "com.example.rt") { _, work in queuedRetries.value.append(work) }
    retryStore.failLoadAll = true
    check(!retryCoord.reconcilePendingSlots() && retrySched.submitted.isEmpty && queuedRetries.value.count == 1,
          "failed launch reconcile did not schedule bounded retry")
    retryStore.failLoadAll = false
    queuedRetries.value.removeFirst()()
    check(retrySched.submitted.map(\.identifier) == ["com.example.rt.processing.network-power"],
          "bounded retry did not submit one-shot-only slot: \(retrySched.submitted.map(\.identifier))")
    try! retryCoord.registerSync(ExactBackgroundSyncRequest(taskId: "alpha", accountId: "acct-a", minIntervalMs: 60_000))
    try! retryCoord.registerSync(ExactBackgroundSyncRequest(taskId: "beta", accountId: "acct-b", minIntervalMs: 60_000))
    retrySched.submitted.removeAll()
    retryStore.failBump = true
    check(fails { _ = try retryCoord.cancelSchedules(forAccount: "acct-a") }, "failed sign-out did not throw")
    check(retrySched.canceled.contains("com.example.rt.refresh") && !queuedRetries.value.isEmpty,
          "failed sign-out did not cancel shared slot and queue repair")
    retryStore.failBump = false
    queuedRetries.value.removeFirst()()
    check(retrySched.submitted.map(\.identifier).contains("com.example.rt.refresh"),
          "retry did not rearm healthy sibling after failed sign-out")
    nowBox.value = 3_100_000
    let ranAfterSignOut = Box<[String]>([])
    retryCoord.handleWake(
      slotIdentifier: "com.example.rt.refresh", onExpiration: { _ in }, complete: { _ in },
      handler: { id in ClosureHandler { _ in ranAfterSignOut.value.append(id); return .done } }
    )
    check(ranAfterSignOut.value == ["beta"], "healthy sibling beta did not run alone: \(ranAfterSignOut.value)")

    print("IOS_PROBE_OK")
  }
}

final class WeakContextRef: @unchecked Sendable {
  weak var ref: ExactBackgroundWakeContext?
  init(_ ref: ExactBackgroundWakeContext) { self.ref = ref }
}
"#;

const MAC_PROBE: &str = r#"
import Foundation

final class Box<T>: @unchecked Sendable {
  var value: T
  init(_ value: T) { self.value = value }
}

final class FakeMacXpcRegistry: @unchecked Sendable {
  let lock = NSLock()
  var activeById: [String: FakeMacActivity] = [:]
  func register(_ act: FakeMacActivity) { lock.withLock { activeById[act.identifier] = act } }
  func unregister(_ id: String) { lock.withLock { _ = activeById.removeValue(forKey: id) } }
  func isScheduled(_ act: FakeMacActivity) -> Bool { lock.withLock { activeById[act.identifier] === act } }
}

final class FakeMacActivity: ExactMacBackgroundActivity, @unchecked Sendable {
  let identifier: String
  let registry: FakeMacXpcRegistry
  var repeats = false
  var interval: TimeInterval = 0
  var tolerance: TimeInterval = 0
  let lock = NSLock()
  var deferFlag = false
  var invalidated = false
  var scheduledBlock: (@Sendable (@escaping @Sendable (ExactMacActivityResult) -> Void) -> Void)?

  init(identifier: String, registry: FakeMacXpcRegistry) {
    self.identifier = identifier
    self.registry = registry
  }

  var shouldDefer: Bool { lock.withLock { deferFlag } }

  func schedule(
    _ block: @escaping @Sendable (@escaping @Sendable (ExactMacActivityResult) -> Void) -> Void
  ) {
    lock.withLock { scheduledBlock = block }
    registry.register(self)
  }

  func invalidate() {
    lock.withLock { invalidated = true }
    // Model XPC identifier-keyed unregister: invalidating ANY instance for `identifier`
    // unregisters whatever is currently registered under `identifier`!
    registry.unregister(identifier)
  }

  func trigger(onComplete: (@Sendable (ExactMacActivityResult) -> Void)? = nil) -> ExactMacActivityResult? {
    let block = lock.withLock { scheduledBlock }
    let out = Box<ExactMacActivityResult?>(nil)
    block? { res in
      out.value = res
      onComplete?(res)
    }
    return out.value
  }
}

func check(_ ok: Bool, _ msg: String) {
  if !ok {
    fputs("FAIL: \(msg)\n", stderr)
    exit(1)
  }
}

@main
struct MacProbe {
  static func main() {
    // 1. Real Foundation NSBackgroundActivityScheduler instantiates and invalidates cleanly on macOS.
    let live = ExactNSBackgroundActivity(identifier: "com.example.mac.live")
    live.repeats = true
    live.interval = 72.0
    live.tolerance = 12.0
    live.invalidate()

    // Deterministic zero-sleep checks for two-activity macOS scheduling invariants.
    let nowBox = Box<Int64>(10_000)
    let xpc = FakeMacXpcRegistry()
    let created = Box<[FakeMacActivity]>([])
    let runs = Box<[String]>([])
    let nextOutcome = Box<ExactMacHandlerOutcome>(.done)
    let coordBox = Box<ExactMacBackgroundCoordinator?>(nil)
    let onRunHook = Box<(@Sendable (ExactMacWakeContext) -> Void)?>(nil)

    let coord = ExactMacBackgroundCoordinator(
      bundleId: "com.example.mac",
      declaredTaskIds: ["vehicle", "outbox"],
      clockMs: { nowBox.value },
      activityFactory: { id in
        let act = FakeMacActivity(identifier: id, registry: xpc)
        created.value.append(act)
        return act
      },
      handlerForTask: { id in
        { ctx in
          guard ctx.isAuthorized else { return .retry }
          runs.value.append(id)
          let hook = onRunHook.value
          onRunHook.value = nil
          hook?(ctx)
          return nextOutcome.value
        }
      }
    )
    coordBox.value = coord

    let av = coord.queryAvailability()
    check(av.supported && av.lifetime == "while-running" && av.minRecurringIntervalMs == 60_000,
          "wrong macOS availability: \(av)")

    // Set interval = wanted + tolerance (60s + 12s = 72s) so earliest tolerance fire is 60s.
    let changed1 = try! coord.registerSync(taskId: "vehicle", accountId: "acct-a", minIntervalMs: 15_000)
    check(changed1 && created.value.count == 1
          && created.value[0].repeats
          && created.value[0].tolerance == 12.0
          && created.value[0].interval == 72.0,
          "recurring interval != wanted + tolerance")

    // Idempotent repeat does NOT recreate activity.
    check(!(try! coord.registerSync(taskId: "vehicle", accountId: "acct-a", minIntervalMs: 15_000))
          && created.value.count == 1,
          "idempotent registerSync recreated activity")

    // requestSync(0) on a recurring task arms a separate non-repeating oneshot activity
    // and leaves the repeating activity untouched.
    let recurringAct = created.value[0]
    try! coord.requestSync(taskId: "vehicle", accountId: "acct-a", minDelayMs: 0)
    check(created.value.count == 2 && !recurringAct.invalidated, "requestSync disturbed recurring activity")
    let oneShotAct = created.value[1]
    check(!oneShotAct.repeats && oneShotAct.identifier != recurringAct.identifier,
          "oneshot activity shares id or repeats")
    check(oneShotAct.trigger() == .finished && runs.value == ["vehicle"], "oneshot did not run")

    // requestSync(0) followed by registerSync(1h) keeps the pending oneshot activity alive.
    try! coord.requestSync(taskId: "outbox", accountId: "acct-a", minDelayMs: 0)
    let outboxOneShot = created.value.last!
    try! coord.registerSync(taskId: "outbox", accountId: "acct-a", minIntervalMs: 3_600_000)
    check(!outboxOneShot.invalidated, "registerSync invalidated pending oneshot activity")
    check(outboxOneShot.trigger() == .finished && runs.value == ["vehicle", "outbox"],
          "pending oneshot did not fire after registerSync")

    // registerSync with a new interval during an active wake preserves inFlightId (no concurrent run).
    let concurrentEntered = Box(false)
    let stayedAuthorized = Box(false)
    onRunHook.value = { ctx in
      try! coordBox.value?.registerSync(taskId: "vehicle", accountId: "acct-a", minIntervalMs: 120_000)
      stayedAuthorized.value = ctx.isAuthorized
      let replacement = created.value.last!
      let before = runs.value.count
      check(replacement.trigger() == .deferred, "replacement activity did not defer while in-flight")
      concurrentEntered.value = (runs.value.count != before)
    }
    check(recurringAct.trigger() == .finished && !concurrentEntered.value && stayedAuthorized.value,
          "concurrent run or lost authorization on interval change")
    // Verify the replacement activity is STILL registered in the identifier-keyed XPC table
    // (old.invalidate() ran BEFORE new.schedule(), never unregistering the replacement!).
    let activeRecurring = created.value.last!
    check(xpc.isScheduled(activeRecurring),
          "interval replacement was unregistered by late old.invalidate() on same XPC identifier")

    // Concurrent requestSync(1h) inside completion(.finished) MUST NOT overwrite an earlier 5s successor!
    try! coord.requestSync(taskId: "outbox", accountId: "acct-a", minDelayMs: 0)
    let firstOutboxAct = created.value.last!
    onRunHook.value = { _ in
      try! coordBox.value?.requestSync(taskId: "outbox", accountId: "acct-a", minDelayMs: 5_000)
    }
    check(
      firstOutboxAct.trigger(onComplete: { _ in
        try! coordBox.value?.requestSync(taskId: "outbox", accountId: "acct-a", minDelayMs: 3_600_000)
      }) == .finished,
      "outbox completion test failed"
    )
    let followUpAct = created.value.last!
    check(xpc.isScheduled(followUpAct) && followUpAct.interval < 10.0,
          "1h requestSync during completion clobbered earlier 5s successor (interval=\(followUpAct.interval))")

    // .retry on a recurring task arms a one-shot retry backoff activity.
    let countBeforeRetry = created.value.count
    nextOutcome.value = .retry
    check(activeRecurring.trigger() == .finished, "retry fire failed")
    check(created.value.count == countBeforeRetry + 1 && !created.value.last!.repeats,
          "recurring .retry did not arm one-shot retry backoff")
    nextOutcome.value = .done

    // shouldDefer == true returns .deferred without running handler.
    let runsBeforeDefer = runs.value.count
    activeRecurring.lock.withLock { activeRecurring.deferFlag = true }
    check(activeRecurring.trigger() == .deferred && runs.value.count == runsBeforeDefer,
          "shouldDefer did not defer")

    // M6: Handler returning .done while shouldDefer flips true at the end must NOT arm a retry.
    let countBeforeM6 = created.value.count
    onRunHook.value = { _ in
      activeRecurring.lock.withLock { activeRecurring.deferFlag = true }
    }
    activeRecurring.lock.withLock { activeRecurring.deferFlag = false }
    nextOutcome.value = .done
    check(activeRecurring.trigger() == .finished && created.value.count == countBeforeM6,
          "M6 failed: .done handler armed unnecessary retry when shouldDefer flipped")

    // Mid-handler deferFlag + .retry returns .deferred with ZERO duplicate oneshot allocations.
    let countBeforeDeferRetry = created.value.count
    onRunHook.value = { _ in
      activeRecurring.lock.withLock { activeRecurring.deferFlag = true }
    }
    activeRecurring.lock.withLock { activeRecurring.deferFlag = false }
    nextOutcome.value = .retry
    check(activeRecurring.trigger() == .deferred && created.value.count == countBeforeDeferRetry,
          "cooperative defer returned .finished or allocated duplicate oneshot")
    nextOutcome.value = .done

    // M7: Task with no handler: recurring must NOT arm retries, one-shot MUST retry with backoff.
    let missingXpc = FakeMacXpcRegistry()
    let missingCreated = Box<[FakeMacActivity]>([])
    let missingCoord = ExactMacBackgroundCoordinator(
      bundleId: "com.example.mac",
      declaredTaskIds: ["ghost", "ghost-once"],
      clockMs: { nowBox.value },
      activityFactory: { id in
        let act = FakeMacActivity(identifier: id, registry: missingXpc)
        missingCreated.value.append(act)
        return act
      },
      handlerForTask: { _ in nil }
    )
    try! missingCoord.registerSync(taskId: "ghost", accountId: "acct-a", minIntervalMs: 60_000)
    check(missingCreated.value.count == 1, "ghost task did not create activity")
    check(missingCreated.value[0].trigger() == .finished && missingCreated.value.count == 1,
          "M7 failed: missing recurring handler armed 30s retry")
    try! missingCoord.requestSync(taskId: "ghost-once", accountId: "acct-a", minDelayMs: 0)
    let onceBeforeMissing = missingCreated.value.count
    check(missingCreated.value.last!.trigger() == .finished && missingCreated.value.count == onceBeforeMissing + 1,
          "missing one-shot handler dropped demand instead of scheduling backoff retry")

    // Mid-handler signOut returns .finished (never .deferred) and invalidates active one-shot activity.
    try! coord.requestSync(taskId: "vehicle", accountId: "acct-a", minDelayMs: 0)
    let midSignOutOneShot = created.value.last!
    onRunHook.value = { _ in
      midSignOutOneShot.lock.withLock { midSignOutOneShot.deferFlag = true }
      _ = coordBox.value?.signOut(accountId: "acct-a")
    }
    nextOutcome.value = .retry
    check(midSignOutOneShot.trigger() == .finished && midSignOutOneShot.invalidated,
          "mid-handler signOut returned .deferred or failed to invalidate active one-shot")
    nextOutcome.value = .done

    // Sign-out already invalidated all acct-a activities (including activeRecurring).
    // A late callback arriving after signOut with shouldDefer == true MUST return .finished, never .deferred.
    activeRecurring.lock.withLock { activeRecurring.deferFlag = true }
    check(activeRecurring.trigger() == .finished,
          "late callback after signOut with shouldDefer returned .deferred instead of .finished")
    check(activeRecurring.invalidated && coord.signOut(accountId: "acct-a") == 0,
          "macOS signOut did not invalidate activities")

    // Strict empty declarations refuse tasks and 129-byte UTF-8 taskId is rejected.
    let strictMac = ExactMacBackgroundCoordinator(
      bundleId: "com.example.strict",
      declaredTaskIds: [],
      strictDeclarations: true,
      clockMs: { nowBox.value },
      activityFactory: { FakeMacActivity(identifier: $0, registry: FakeMacXpcRegistry()) },
      handlerForTask: { _ in nil }
    )
    var threwStrict = false
    do { try strictMac.requestSync(taskId: "x", accountId: "a", minDelayMs: 0) } catch { threwStrict = true }
    check(threwStrict, "strictDeclarations with empty table accepted task on macOS")
    var threwLong = false
    do { try coord.requestSync(taskId: String(repeating: "a", count: 129), accountId: "a", minDelayMs: 0) } catch { threwLong = true }
    check(threwLong, "129-byte taskId was accepted on macOS")

    print("MAC_PROBE_OK")
  }
}
"#;

fn run_cmd(mut cmd: Command) -> Result<String, String> {
    let out = cmd.output().map_err(|e| format!("spawn failed: {e}"))?;
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    if out.status.success() {
        Ok(stdout)
    } else {
        Err(format!(
            "exit {:?}\nstdout:\n{stdout}\nstderr:\n{stderr}",
            out.status.code()
        ))
    }
}

fn build_ios_support(dir: &Path) -> Result<(PathBuf, PathBuf), String> {
    let bg_src = dir.join("BackgroundTasks.swift");
    std::fs::write(&bg_src, BACKGROUND_TASKS_DOUBLE).map_err(|e| e.to_string())?;
    let bg_lib = dir.join("libBackgroundTasks.dylib");
    let mut c1 = Command::new("swiftc");
    c1.args([
        "-swift-version",
        "6",
        "-emit-library",
        "-emit-module",
        "-module-name",
        "BackgroundTasks",
        "-emit-module-path",
    ])
    .arg(dir.join("BackgroundTasks.swiftmodule"))
    .arg("-o")
    .arg(&bg_lib)
    .arg(&bg_src);
    run_cmd(c1)?;

    let runtime_src =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apple-runtime/ExactModules.swift");
    let generated = generate_swift6(&schema(), "sync", "ExactModules")?;
    let gen_src = dir.join("ExactBackground_sync.swift");
    std::fs::write(&gen_src, &generated.content).map_err(|e| e.to_string())?;
    let mod_lib = dir.join("libExactModules.dylib");
    let mut c2 = Command::new("swiftc");
    c2.args([
        "-swift-version",
        "6",
        "-emit-library",
        "-emit-module",
        "-module-name",
        "ExactModules",
        "-emit-module-path",
    ])
    .arg(dir.join("ExactModules.swiftmodule"))
    .arg("-o")
    .arg(&mod_lib)
    .arg(&runtime_src)
    .arg(&gen_src);
    run_cmd(c2)?;

    Ok((bg_lib, mod_lib))
}

fn compile_ios(
    dir: &Path,
    tag: &str,
    store_src: &str,
    adapter_src: &str,
) -> Result<PathBuf, String> {
    let work = dir.join(tag);
    std::fs::create_dir_all(&work).map_err(|e| e.to_string())?;
    let store_path = work.join("ExactBackgroundStore.swift");
    let adapter_path = work.join("ExactBackground.swift");
    let probe_path = work.join("Probe.swift");
    let bin_path = work.join("probe");
    std::fs::write(&store_path, store_src).map_err(|e| e.to_string())?;
    std::fs::write(&adapter_path, adapter_src).map_err(|e| e.to_string())?;
    std::fs::write(&probe_path, IOS_PROBE).map_err(|e| e.to_string())?;

    let mut c = Command::new("swiftc");
    c.args(["-swift-version", "6", "-warnings-as-errors", "-I"])
        .arg(dir)
        .arg("-L")
        .arg(dir)
        .args([
            "-lBackgroundTasks",
            "-lExactModules",
            "-Xlinker",
            "-rpath",
            "-Xlinker",
        ])
        .arg(dir)
        .arg("-o")
        .arg(&bin_path)
        .arg(&store_path)
        .arg(&adapter_path)
        .arg(&probe_path);
    run_cmd(c)?;
    Ok(bin_path)
}

#[test]
#[ignore = "compiles iOS Swift 6 adapter and parallel seeded variants with swiftc; run via pkg-background-swift"]
fn ios_background_coordinator_and_parallel_seeded_mutations_run_on_macos() {
    let root = std::env::temp_dir().join(format!("exact-bg-swift-tests-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();

    build_ios_support(&root).expect("compile Swift support modules");

    // Baseline iOS probe must compile with -warnings-as-errors and pass.
    let bin = compile_ios(&root, "baseline", ADAPTER_STORE, ADAPTER)
        .expect("baseline iOS probe must compile");
    let baseline = run_cmd(Command::new(&bin)).expect("baseline iOS probe must pass");
    assert!(baseline.contains("IOS_PROBE_OK"), "{baseline}");

    // Seeded mutations run in parallel via std::thread::scope (TESTING.md).
    // Every seed MUST compile cleanly with -warnings-as-errors and FAIL when executed!
    let seeds: &[(&str, &str, &str)] = &[
        (
            "drop-round-robin-cursor",
            "if let cursor, let next = dueCandidates.first(where: { $0.request.taskId > cursor }) {",
            "if false, let cursor, let next = dueCandidates.first(where: { $0.request.taskId > cursor }) {",
        ),
        (
            "drop-idempotent-register",
            "if !slotNeedsRepair,\n        let prior,\n        prior.request.accountId == resolvedRequest.accountId,",
            "if false, !slotNeedsRepair,\n        let prior,\n        prior.request.accountId == resolvedRequest.accountId,",
        ),
        (
            "drop-submit-rollback",
            "if let prior {\n          if (try? store.save(prior)) != nil { restored = true }",
            "if false, let prior {\n          if (try? store.save(prior)) != nil { restored = true }",
        ),
        (
            "drop-epoch-fence",
            "return epoch == reg.accountPartitionEpoch",
            "return epoch == reg.accountPartitionEpoch || epoch != reg.accountPartitionEpoch",
        ),
        (
            "drop-one-shot-nil-recurring",
            "self.recurringIntervalMs = recurringIntervalMs",
            "self.recurringIntervalMs = recurringIntervalMs ?? request.minIntervalMs",
        ),
        (
            "drop-successor-promotion",
            "if let successor = current.successorOneShotDueMs {",
            "if false, let successor = current.successorOneShotDueMs {",
        ),
        (
            "drop-suspended-scene-deferral",
            "lock.withLock { active && storeRevision > seenRevision }",
            "lock.withLock { storeRevision > seenRevision }",
        ),
        (
            "drop-missing-handler-resubmit",
            "        _ = settleAfterWake(\n          registration: registration,\n          wakeId: wakeId,\n          outcome: nil,\n          gate: gate,\n          context: context,\n          startedAtMs: now,\n          finishedAtMs: clockMs()\n        )\n",
            "",
        ),
        (
            "drop-unreadable-resubmit",
            "      guard let all = try? store.loadAll() else {\n        lock.withLock { _ = pendingSlotSubmissions.insert(slotIdentifier) }\n        submitSlotWithBackoff(slotIdentifier: slotIdentifier, delayMs: Self.defaultRetryBackoffMs)\n        return .unreadable\n      }",
            "      guard let all = try? store.loadAll() else {\n        return .unreadable\n      }",
        ),
        (
            "drop-retry-backoff-replace",
            "        if hadDueOneShot || current.recurringIntervalMs == nil {\n          nextOneShot = retryAt\n        }",
            "        if current.recurringIntervalMs == nil {\n          nextOneShot = nextOneShot.map { min($0, retryAt) } ?? retryAt\n        }",
        ),
        (
            "drop-os-expiration-signal",
            "    let taskId = context.taskId\n    context.onCancel { reason in\n      if reason == .osExpiration {\n        storeOwner.recordInterruptedUnknown(taskId: taskId, reason: \"os-expiration\")\n      }\n    }\n",
            "",
        ),
    ];

    std::thread::scope(|s| {
        let handles: Vec<_> = seeds
            .iter()
            .map(|&(tag, find, replace)| {
                let root_ref = &root;
                s.spawn(move || {
                    let (mutated_store, mutated_adapter) = if ADAPTER.contains(find) {
                        (
                            ADAPTER_STORE.to_string(),
                            ADAPTER.replacen(find, replace, 1),
                        )
                    } else if ADAPTER_STORE.contains(find) {
                        (
                            ADAPTER_STORE.replacen(find, replace, 1),
                            ADAPTER.to_string(),
                        )
                    } else {
                        panic!("seed `{tag}` anchor not found in ExactBackground Swift files");
                    };
                    let bin = compile_ios(root_ref, tag, &mutated_store, &mutated_adapter)
                        .unwrap_or_else(|err| panic!("seed `{tag}` must compile cleanly:\n{err}"));
                    let run = run_cmd(Command::new(&bin));
                    assert!(
                        run.is_err(),
                        "seeded mutation `{tag}` compiled and unexpectedly passed: {run:?}"
                    );
                })
            })
            .collect();
        for h in handles {
            h.join().unwrap();
        }
    });

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
#[ignore = "compiles macOS NSBackgroundActivityScheduler adapter with swiftc; run via pkg-background-swift"]
fn macos_nsbackground_activity_adapter_runs_on_macos() {
    let root =
        std::env::temp_dir().join(format!("exact-bg-mac-swift-tests-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();

    let adapter_path = root.join("ExactBackgroundMac.swift");
    let probe_path = root.join("MacProbe.swift");
    let bin_path = root.join("mac_probe");
    std::fs::write(&adapter_path, MAC_ADAPTER).unwrap();
    std::fs::write(&probe_path, MAC_PROBE).unwrap();

    let mut c = Command::new("swiftc");
    c.args(["-swift-version", "6", "-warnings-as-errors", "-o"])
        .arg(&bin_path)
        .arg(&adapter_path)
        .arg(&probe_path);
    run_cmd(c).expect("compile ExactBackgroundMac.swift with -warnings-as-errors");
    let out = run_cmd(Command::new(&bin_path)).expect("run macOS probe");
    assert!(out.contains("MAC_PROBE_OK"), "{out}");

    let _ = std::fs::remove_dir_all(&root);
}
