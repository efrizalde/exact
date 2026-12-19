import UIKit

@MainActor protocol PaddedField: UITextField {
  var contentInsets: UIEdgeInsets { get set }
}

func insetContentBounds(_ bounds: CGRect, _ insets: UIEdgeInsets) -> CGRect {
  CGRect(
    x: bounds.minX + insets.left, y: bounds.minY + insets.top,
    width: max(0, bounds.width - insets.left - insets.right),
    height: max(0, bounds.height - insets.top - insets.bottom))
}

final class InsetTextField: UITextField, PaddedField {
  var contentInsets = UIEdgeInsets.zero

  // UIKit positions its placeholder through textRect(forBounds:).
  override func textRect(forBounds bounds: CGRect) -> CGRect {
    super.textRect(forBounds: insetContentBounds(bounds, contentInsets))
  }

  override func editingRect(forBounds bounds: CGRect) -> CGRect {
    super.editingRect(forBounds: insetContentBounds(bounds, contentInsets))
  }
}

extension SessionView {
  typealias PlatformTextField = InsetTextField

  func applyFieldInsets(_ field: UITextField, _ id: UInt32) {
    guard let field = field as? PaddedField else { return }
    let insets = fieldContentInsets(id)
    guard field.contentInsets != insets else { return }
    field.contentInsets = insets
    field.setNeedsLayout()
    field.setNeedsDisplay()
  }

  func fieldContentInsets(_ id: UInt32) -> UIEdgeInsets {
    let edges: ExactSceneFieldInsets? = snapshot?.row(id, .fieldinsets)
    return edges.map {
      UIEdgeInsets(
        top: CGFloat($0.top), left: CGFloat($0.left),
        bottom: CGFloat($0.bottom), right: CGFloat($0.right))
    } ?? .zero
  }
}
