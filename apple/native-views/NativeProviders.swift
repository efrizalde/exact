import Foundation
import ObjectiveC

#if os(macOS)
  import AppKit
#endif

private final class AppModuleHostAssocKey {
  static let token = AppModuleHostAssocKey()
}

@MainActor
protocol ModuleServiceLifetime: AnyObject {
  func retire(_ ticket: UInt64)
  func close()
}

@MainActor
final class AppModuleHost {
  private weak var owner: AnyObject?
  var services: ModuleServiceLifetime?
  private var modules: [ObjectIdentifier: ExactModule] = [:]
  private var closed = false
  var requests: [UInt64: Task<Void, Never>] = [:]
  var commands: [(ticket: UInt64, apply: () -> Bool)] = []
  private struct Address: Hashable {
    let tag: String
    let id: String
  }
  private var targets: [Address: [Target]] = [:]
  var awaitingViews: [(Bool) -> Void] = []
  #if os(macOS)
    var queuedViewTurns = 0
  #endif

  func applied(_ accepted: Bool) {
    let pending = awaitingViews
    awaitingViews.removeAll()
    for finish in pending { finish(accepted) }
  }

  private final class Target {
    weak var instance: ExactNativeInstance?
    init(_ instance: ExactNativeInstance) { self.instance = instance }
  }

  func bind(_ instance: ExactNativeInstance, tag: String, id: String) -> () -> Void {
    let key = Address(tag: tag, id: id)
    let target = Target(instance)
    targets[key, default: []].append(target)
    return { [weak self, weak target] in
      guard let self, let target else { return }
      self.targets[key]?.removeAll { $0 === target }
      if self.targets[key]?.isEmpty == true { self.targets.removeValue(forKey: key) }
    }
  }

  private func unique(_ key: Address) -> Target? {
    guard let group = targets[key], group.count == 1 else { return nil }
    return group[0]
  }

  // Both the issuing and the accepted scene must identify the same unique mount.
  func capture(tag: String, id: String, command: String, args: [String: Any]) -> () -> Bool {
    let key = Address(tag: tag, id: id)
    guard let target = unique(key) else { return { false } }
    return { [weak self, weak target] in
      guard let target, self?.unique(key) === target, let instance = target.instance
      else { return false }
      do {
        try instance.command(command, args: args)
        return true
      } catch {
        return false
      }
    }
  }

  static func owned(by owner: AnyObject) -> AppModuleHost {
    if let existing = attached(to: owner) { return existing }
    let host = AppModuleHost()
    host.owner = owner
    objc_setAssociatedObject(owner, assocKey(), host, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
    return host
  }

  private static func assocKey() -> UnsafeRawPointer {
    UnsafeRawPointer(Unmanaged.passUnretained(AppModuleHostAssocKey.token).toOpaque())
  }

  static func attached(to owner: AnyObject) -> AppModuleHost? {
    objc_getAssociatedObject(owner, assocKey()) as? AppModuleHost
  }

  static func detach(from owner: AnyObject) {
    guard let host = attached(to: owner) else { return }
    host.close()
    objc_setAssociatedObject(owner, assocKey(), nil, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
  }

  func module(_ type: ExactModule.Type) -> ExactModule? {
    guard !closed else { return nil }
    let id = ObjectIdentifier(type)
    if let instance = modules[id] { return instance }
    let context = ExactModuleContext()
    #if os(macOS)
      context.displayView = owner as? NSView
    #endif
    let instance = type.init(context: context)
    modules[id] = instance
    return instance
  }

  private func close() {
    guard !closed else { return }
    closed = true
    services?.close()
    services = nil
    for request in requests.values { request.cancel() }
    requests.removeAll()
    commands.removeAll()
    applied(false)
    targets.removeAll()
    for module in modules.values {
      module.context.close()
      module.destroy()
    }
    modules.removeAll()
  }
}
