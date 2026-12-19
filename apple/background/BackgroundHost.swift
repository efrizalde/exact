import BackgroundTasks
import ExactBackgroundAdapter
import ExactModules
import Foundation
import ObjectiveC
import UIKit

@MainActor private let backgroundHostKey = unsafeBitCast(
  ExactBackgroundAppHost.self, to: UnsafeRawPointer.self
)

/// App-owned background task host attached to `AppDelegate` (`LLP 1266.003`, `P12`).
/// Never owned by a UI scene; zero process-wide mutable state.
final class ExactBackgroundAppHost: Sendable {
  let coordinator: ExactBackgroundCoordinator
  private let declarations: [String: ExactBackgroundTaskDeclaration]
  private let invokeHandler:
    @Sendable (String, ExactBackgroundWakeContext) -> ExactBackgroundHandlerOutcome

  init(
    coordinator: ExactBackgroundCoordinator,
    declarations: [ExactBackgroundTaskDeclaration],
    invokeHandler:
      @escaping @Sendable (String, ExactBackgroundWakeContext) -> ExactBackgroundHandlerOutcome
  ) {
    self.coordinator = coordinator
    self.declarations = Dictionary(uniqueKeysWithValues: declarations.map { ($0.id, $0) })
    self.invokeHandler = invokeHandler
  }

  func handler(for taskId: String) -> (any ExactBackgroundTaskHandler)? {
    guard let decl = declarations[taskId] else { return nil }
    return ExactBundledBackgroundHandler(
      handlerName: decl.handler,
      invokeHandler: invokeHandler
    )
  }
}

private struct ExactBundledBackgroundHandler: ExactBackgroundTaskHandler {
  let handlerName: String
  let invokeHandler: @Sendable (String, ExactBackgroundWakeContext) -> ExactBackgroundHandlerOutcome

  func run(context: ExactBackgroundWakeContext) -> ExactBackgroundHandlerOutcome {
    guard context.isAuthorized else { return .retry }
    return invokeHandler(handlerName, context)
  }
}

private func exactRegisterBGTaskSlot(
  _ slotId: String,
  launch: @escaping @Sendable (BGTask) -> Void
) -> Bool {
  let accepted = BGTaskScheduler.shared.register(
    forTaskWithIdentifier: slotId,
    using: nil,
    launchHandler: launch
  )
  if !accepted {
    NSLog(
      "Exact background slot %@ was refused. Rebuild the app so Info.plist lists it under BGTaskSchedulerPermittedIdentifiers.",
      slotId
    )
  }
  return accepted
}

@MainActor
func exactBackgroundHost(for app: AppDelegate) -> ExactBackgroundAppHost? {
  objc_getAssociatedObject(app, backgroundHostKey) as? ExactBackgroundAppHost
}

/// Attaches the single app-owned `ExactBackgroundCoordinator` to `app`, registers every
/// declared physical `BGTaskScheduler` slot synchronously before scenes connect, and
/// dispatches pending-slot reconciliation off `@MainActor` (`LLP 1266.003` D2/D4).
@MainActor
@discardableResult
func exactStartBackgroundHost(
  _ app: AppDelegate,
  tasks: [(
    id: String, handler: String, slotIdentifier: String, processing: Bool,
    requiresNetwork: Bool, requiresExternalPower: Bool
  )],
  invokeHandler:
    @escaping @Sendable (String, ExactBackgroundWakeContext) -> ExactBackgroundHandlerOutcome
) -> ExactBackgroundAppHost {
  if let existing = exactBackgroundHost(for: app) {
    return existing
  }
  let declarations = tasks.map { task in
    ExactBackgroundTaskDeclaration(
      id: task.id,
      kind: task.processing ? .processing : .refresh,
      handler: task.handler,
      constraints: ExactBackgroundConstraints(
        network: task.requiresNetwork ? .connected : .any,
        charging: task.requiresExternalPower,
        requiresProcessing: task.processing
      ),
      slotIdentifier: task.slotIdentifier
    )
  }
  let store = ExactBackgroundFileRegistrationStore.canonicalApplicationSupport()
  let bundleId = Bundle.main.bundleIdentifier ?? "exact.app"
  let coordinator = ExactBackgroundCoordinator(
    store: store,
    scheduler: BGTaskScheduler.shared,
    bundleId: bundleId,
    declarations: declarations,
    strictDeclarations: true
  )
  let host = ExactBackgroundAppHost(
    coordinator: coordinator,
    declarations: declarations,
    invokeHandler: invokeHandler
  )
  objc_setAssociatedObject(app, backgroundHostKey, host, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
  _ = coordinator.registerDeclaredSlots(
    using: exactRegisterBGTaskSlot,
    reconcile: false,
    handler: { taskId in host.handler(for: taskId) }
  )
  DispatchQueue.global(qos: .utility).async {
    coordinator.reconcilePendingSlots()
  }
  return host
}

/// Strictly decodes a canonical `exact_plan::Value` reply (`unit`, `bool`, or `string`)
/// returned by a bundled JS background handler. Fails closed to `.retry` for empty,
/// truncated, trailing-byte, unknown-tag, or non-matching replies.
func exactDecodeBackgroundReply(_ data: Data) -> ExactBackgroundHandlerOutcome {
  let bytes = [UInt8](data)
  guard !bytes.isEmpty else { return .retry }
  switch bytes[0] {
  case 3:
    return bytes.count == 1 ? .done : .retry
  case 1:
    guard bytes.count == 2 else { return .retry }
    return bytes[1] == 1 ? .done : .retry
  case 2:
    guard bytes.count >= 5 else { return .retry }
    let len =
      Int(bytes[1])
      | (Int(bytes[2]) << 8)
      | (Int(bytes[3]) << 16)
      | (Int(bytes[4]) << 24)
    guard len >= 0, bytes.count == 5 + len else { return .retry }
    guard let text = String(bytes: bytes[5..<(5 + len)], encoding: .utf8) else { return .retry }
    return text == "done" ? .done : .retry
  default:
    return .retry
  }
}
