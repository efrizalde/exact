import ObjectiveC
import UIKit

/// Keep outgoing edges through an interactive pop. Reset authored overrides
/// when the row retires or the host reuses a view (LLP 1172.002 E7).
@MainActor
final class ScrollEdgeHost {
  private var active: Set<UInt32> = []

  private static let token = NSObject()
  private static let key = UnsafeRawPointer(Unmanaged.passUnretained(token).toOpaque())

  static func attached(to view: SessionView) -> ScrollEdgeHost? {
    objc_getAssociatedObject(view, key) as? ScrollEdgeHost
  }

  static func ensure(on view: SessionView) -> ScrollEdgeHost {
    if let existing = attached(to: view) { return existing }
    let host = ScrollEdgeHost()
    objc_setAssociatedObject(view, key, host, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
    return host
  }

  static func detach(from view: SessionView) {
    guard let host = attached(to: view) else { return }
    for id in host.active { resetEffects(on: view.views[id]) }
    host.active.removeAll()
    objc_setAssociatedObject(view, key, nil, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
  }

  private static func scrollView(for view: UIView?) -> UIScrollView? {
    guard let scroll = view as? UIScrollView, !(scroll is UITextView) else { return nil }
    return scroll
  }

  private static func applyEffect(_ row: ExactSceneScrollEdge?, to scroll: UIScrollView) {
    guard #available(iOS 26.0, *) else { return }
    let rtl = scroll.effectiveUserInterfaceLayoutDirection == .rightToLeft
    let uniform = row?.effect ?? 0
    let soft = row?.soft ?? 0
    let hard = row?.hard ?? 0
    let hidden = row?.hidden ?? 0
    func set(_ edge: UIScrollEdgeEffect, _ physical: UInt32, _ logical: UInt32 = 0) {
      // A direction-relative style takes precedence over the physical side.
      let bit = (soft | hard) & logical == 0 ? physical : logical
      let style: UIScrollEdgeEffect.Style
      if hard & bit != 0 || uniform == 2 {
        style = .hard
      } else if soft & bit != 0 || uniform == 1 {
        style = .soft
      } else {
        style = .automatic
      }
      let hide = uniform == 3 || hidden & (physical | logical) != 0
      if edge.style != style { edge.style = style }
      if edge.isHidden != hide { edge.isHidden = hide }
    }
    set(scroll.topEdgeEffect, 1)
    set(scroll.rightEdgeEffect, 2, rtl ? 16 : 32)
    set(scroll.bottomEdgeEffect, 4)
    set(scroll.leftEdgeEffect, 8, rtl ? 32 : 16)
  }

  private static func resetEffects(on view: UIView?) {
    guard let scroll = scrollView(for: view) else { return }
    applyEffect(nil, to: scroll)
  }

  func isTracking(_ id: UInt32) -> Bool {
    active.contains(id)
  }

  static func sync(_ id: UInt32, on session: SessionView) {
    guard let scroll = scrollView(for: session.views[id]) else {
      attached(to: session)?.active.remove(id)
      return
    }
    if let row: ExactSceneScrollEdge = session.snapshot?.row(id, .scrolledge) {
      ensure(on: session).active.insert(id)
      applyEffect(row, to: scroll)
    } else if attached(to: session)?.active.remove(id) != nil {
      applyEffect(nil, to: scroll)
    }
  }

  func retire(_ id: UInt32, _ view: UIView?, keepingDisplay: Bool) {
    if active.remove(id) != nil, !keepingDisplay {
      Self.resetEffects(on: view)
    }
  }

  func resetRecycled(_ id: UInt32, _ view: UIView) {
    active.remove(id)
    Self.resetEffects(on: view)
  }
}
