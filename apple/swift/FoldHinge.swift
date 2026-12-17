import UIKit

extension FoldHost {
  static func hingeInteraction(_ changed: @escaping (Bool?) -> Void) -> UIInteraction? {
    guard #available(iOS 27.1, *) else { return nil }
    return UIHingeInteraction { _, update in
      changed(update.hinge.map { $0.status == .partiallyOpen })
    }
  }

  static func divisions(of view: UIView) -> [(frame: CGRect, active: Bool)]? {
    guard #available(iOS 27.1, *) else { return nil }
    return view.reservedRegions(kind: .division, options: .includeInactive).map {
      ($0.frame, $0.isActive)
    }
  }

  static func verticalBarEdgeCode(of view: UIView) -> UInt16 {
    guard #available(iOS 27.1, *) else { return 0 }
    switch view.traitCollection.verticalBarEdge {
    case .unspecified: return 1
    case .leading: return 2
    case .trailing: return 3
    @unknown default: return 0
    }
  }

  static func observeBarEdge(_ view: UIView, changed: @escaping @MainActor () -> Void)
    -> (() -> Void)?
  {
    guard #available(iOS 27.1, *) else { return nil }
    let token = view.registerForTraitChanges(UITraitCollection.systemTraitsAffectingVerticalBarEdge)
    {
      (_: UIView, _: UITraitCollection) in changed()
    }
    return { [weak view] in view?.unregisterForTraitChanges(token) }
  }
}
