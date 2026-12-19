import AppKit
import Foundation

/// The worker retains the wake target until its last post. The queued closure checks that
/// this window still owns the same worker before borrowing a session.
private final class CallWake: @unchecked Sendable {
  weak var host: SessionView?
  weak var owner: MacCalls?

  func schedule(refused: Bool) {
    DispatchQueue.main.async { [self] in
      guard let host, let owner, host.callsStorage === owner else { return }
      if refused && host.isPrimaryWindow { macDeliveryRefused() }
      host.take()
    }
  }
}

final class MacCalls {
  let raw: UnsafeMutableRawPointer
  var reviewing = false
  private var awaitingComposition = false

  private init(_ raw: UnsafeMutableRawPointer) { self.raw = raw }

  static func start(_ host: SessionView, plan: Data, bytes: Data, library: String?) -> Bool {
    let wake = CallWake()
    wake.host = host
    let handle = withDecodedPlanBytes(plan) { p in
      bytes.withUnsafeBytes { b in
        exact_mac_calls_start(
          p.baseAddress, p.count,
          b.bindMemory(to: UInt8.self).baseAddress, b.count, library,
          Unmanaged.passRetained(wake).toOpaque(),
          { context, refused in
            if let context {
              Unmanaged<CallWake>.fromOpaque(context).takeUnretainedValue().schedule(
                refused: refused)
            }
          },
          { context in
            if let context { Unmanaged<CallWake>.fromOpaque(context).release() }
          })
      }
    }
    guard let handle else {
      host.presentRefusal("Cannot start the app worker. Check the bundled plan and app data.")
      return false
    }
    let worker = MacCalls(handle)
    wake.owner = worker
    host.callsStorage = worker
    return true
  }

  func pump(_ host: SessionView) {
    guard !reviewing else { return }
    // Keep the original revision until marked text commits or is cancelled. A live
    // refresh during composition could otherwise stamp stale text with a new revision.
    if macWorkspaceComposing(host) {
      if !awaitingComposition {
        awaitingComposition = true
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.1) { [weak self, weak host] in
          guard let self, let host, host.callsStorage === self else { return }
          self.awaitingComposition = false
          host.take()
        }
      }
      return
    }
    if let session = host.session, !pumpMacSessionCalls(raw, session) {
      host.presentRefusal("The app worker stopped. Reopen this window.")
    }
  }

  deinit { exact_mac_calls_close(raw) }
}
