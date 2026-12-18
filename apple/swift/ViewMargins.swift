import ObjectiveC
import UIKit

// UIKit's getters include safe area and inherited clearance after attachment.
// Remember the original inputs on this view, even if a binding starts unset.
@MainActor private final class MarginState {
  private static let token = NSObject()
  private static let key = UnsafeRawPointer(Unmanaged.passUnretained(token).toOpaque())
  let original: NSDirectionalEdgeInsets
  let preserve: Bool
  let fromSafeArea: Bool
  var previous = ExactSceneViewMargins()

  init(_ view: UIView) {
    original = view.directionalLayoutMargins
    preserve = view.preservesSuperviewLayoutMargins
    fromSafeArea = view.insetsLayoutMarginsFromSafeArea
  }

  static func apply(_ row: ExactSceneViewMargins?, to view: UIView) {
    let old = objc_getAssociatedObject(view, key) as? MarginState
    guard row != nil || old != nil else { return }
    let state = old ?? MarginState(view)
    if old == nil || row == nil {
      objc_setAssociatedObject(
        view, key, row == nil ? nil : state, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
    }
    state.update(row ?? ExactSceneViewMargins(), on: view)
  }

  private func update(_ row: ExactSceneViewMargins, on view: UIView) {
    if row.preserve != previous.preserve {
      view.preservesSuperviewLayoutMargins = row.preserve == 0 ? preserve : row.preserve == 1
    }
    if row.from_safe_area != previous.from_safe_area {
      view.insetsLayoutMarginsFromSafeArea =
        row.from_safe_area == 0 ? fromSafeArea : row.from_safe_area == 1
    }
    if row.mode != previous.mode || row.top != previous.top || row.bottom != previous.bottom
      || row.right_or_leading != previous.right_or_leading
      || row.left_or_trailing != previous.left_or_trailing
    {
      let top = CGFloat(row.top)
      let bottom = CGFloat(row.bottom)
      let first = CGFloat(row.right_or_leading)
      let second = CGFloat(row.left_or_trailing)
      switch row.mode {
      case 1:
        view.layoutMargins = UIEdgeInsets(top: top, left: second, bottom: bottom, right: first)
      case 2:
        view.directionalLayoutMargins = NSDirectionalEdgeInsets(
          top: top, leading: first, bottom: bottom, trailing: second)
      default:
        view.directionalLayoutMargins = original
      }
    }
    previous = row
  }
}

@MainActor func applyViewMargins(_ host: SessionView, _ view: UIView, _ id: UInt32) {
  MarginState.apply(host.snapshot?.row(id, .viewmargins), to: view)
}

@MainActor func resetViewMargins(_ host: SessionView, _ view: UIView) {
  MarginState.apply(nil, to: view)
}
