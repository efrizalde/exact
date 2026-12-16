import Foundation
import ObjectiveC

// A JS import can await the main actor. Keep the VM and its continuations on
// the app worker and return from every UI pump without waiting for a reply.
final class IbexCarrierHost: @unchecked Sendable {
  private final class Wake: @unchecked Sendable {
    weak var carrier: IbexCarrierHost?

    func schedule(_ refused: Bool) {
      DispatchQueue.main.async { [self] in
        guard let carrier, let owner = carrier.owner,
          IbexCarrierHost.attached(to: owner) === carrier
        else { return }
        // A save can dismiss its own editor. Let its imports run while take waits for UIKit.
        let pending = carrier.lock.withLock { () -> Bool? in
          guard carrier.wake === self else { return nil }
          guard !refused, owner.acknowledgement != nil, let session = owner.session else {
            return false
          }
          return exact_mac_calls_transfer(carrier.raw, session)
        }
        guard let pending else { return }
        if refused { return owner.refuse("Cannot run the bundled app bytecode") }
        if pending { owner.pumpAppModules() }
        owner.take()
      }
    }
  }

  private static let token = NSObject()
  private let lock = NSLock()
  private var raw: UnsafeMutableRawPointer?
  private var wake: Wake?
  private weak var owner: SessionView?

  private static func associationKey() -> UnsafeRawPointer {
    UnsafeRawPointer(Unmanaged.passUnretained(token).toOpaque())
  }

  static func attached(to owner: SessionView) -> IbexCarrierHost? {
    objc_getAssociatedObject(owner, associationKey()) as? IbexCarrierHost
  }

  static func attach(_ carrier: IbexCarrierHost?, to owner: SessionView) {
    if let old = attached(to: owner), old !== carrier { old.close() }
    carrier?.owner = owner
    objc_setAssociatedObject(owner, associationKey(), carrier, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
  }

  static func detach(from owner: SessionView) {
    attach(nil, to: owner)
  }

  init(plan: Data, ibc: Data) {
    reload(plan: plan, ibc: ibc)
  }

  static func loadBundled(plan: Data) -> IbexCarrierHost? {
    guard let url = Bundle.main.url(forResource: "app", withExtension: "ibc"),
      let ibc = try? Data(contentsOf: url)
    else { return nil }
    return IbexCarrierHost(plan: plan, ibc: ibc)
  }

  func reload(plan: Data, ibc: Data) {
    lock.withLock {
      if let raw { exact_mac_calls_close(raw) }
      let wake = Wake()
      wake.carrier = self
      self.wake = wake
      raw = plan.withUnsafeBytes { p in
        ibc.withUnsafeBytes { b in
          exact_mac_calls_start(
            p.bindMemory(to: UInt8.self).baseAddress, p.count,
            b.bindMemory(to: UInt8.self).baseAddress, b.count, nil,
            Unmanaged.passRetained(wake).toOpaque(),
            { context, refused in
              if let context {
                Unmanaged<Wake>.fromOpaque(context).takeUnretainedValue().schedule(refused)
              }
            },
            { context in
              if let context { Unmanaged<Wake>.fromOpaque(context).release() }
            })
        }
      }
    }
  }

  func pump(_ session: UnsafeMutableRawPointer) -> Bool {
    lock.withLock {
      guard let raw else { return false }
      return exact_mac_calls_pump(raw, session)
    }
  }

  func close() {
    lock.withLock {
      if let raw { exact_mac_calls_close(raw) }
      raw = nil
      wake = nil
    }
  }

  deinit { close() }
}
