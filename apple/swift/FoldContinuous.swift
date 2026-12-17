import UIKit

extension FoldHost {
  static func hingeInteraction(_ changed: @escaping (Bool?) -> Void) -> UIInteraction? { nil }
  static func divisions(of view: UIView) -> [(frame: CGRect, active: Bool)]? { nil }
  static func verticalBarEdgeCode(of view: UIView) -> UInt16 { 0 }
  static func observeBarEdge(_ view: UIView, changed: @escaping @MainActor () -> Void)
    -> (() -> Void)?
  { nil }
}
