/// One window may present several independent sessions. Each contributes only its
/// newest committed result. A conflicting pair leaves the window at its base policy.
struct OrientationPolicy {
  struct Delivery {
    let incarnation: UInt64
    let revision: UInt64
    let mask: UInt8
  }

  private let base: UInt8
  private var latest: [UInt64: Delivery] = [:]
  private(set) var mask: UInt8

  init(base: UInt8) {
    self.base = base
    mask = base
  }

  /// Return a mask only when UIKit needs to change policy. Advancing the stamp
  /// matters even when skipped revisions bring the mask back to its previous value.
  mutating func receive(_ session: UInt64, _ next: Delivery?) -> UInt8? {
    if let next, let old = latest[session] {
      guard (next.incarnation, next.revision) > (old.incarnation, old.revision) else { return nil }
    }
    latest[session] = next
    let shared = latest.values.reduce(base) { $0 & $1.mask }
    let desired = shared == 0 ? base : shared
    guard desired != mask else { return nil }
    mask = desired
    return mask
  }
}
