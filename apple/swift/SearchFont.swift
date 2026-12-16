import ObjectiveC
import UIKit

// The controller can exchange editors as it moves out of the toolbar. Each
// editor owns the face to restore when the last font override goes away.
@MainActor
private final class SearchFont {
  static let key = unsafeBitCast(SearchFont.self, to: UnsafeRawPointer.self)
  let font: UIFont?
  let scales: Bool

  init(_ field: UISearchTextField) {
    font = field.font
    scales = field.adjustsFontForContentSizeCategory
  }
}

@MainActor
func preserveSearchFont(_ field: UITextField, _ scene: Snapshot, _ id: UInt32) -> Bool {
  guard let editor = field as? UISearchTextField else { return false }
  let face: ExactSceneTextStyle? = scene.row(id, .textstyle)
  let styled =
    face.map { $0.weight != 0 || $0.slant != 0 || $0.numeric != 0 || $0.family != 0 } ?? false
  let previous = objc_getAssociatedObject(editor, SearchFont.key) as? SearchFont
  if scene.font(id) != nil || styled {
    if previous == nil {
      objc_setAssociatedObject(
        editor, SearchFont.key, SearchFont(editor), .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
    }
    return false
  }
  if let previous {
    // Re-enable scaling after restoring the font so UIKit applies the current category.
    editor.adjustsFontForContentSizeCategory = false
    editor.font = previous.font
    editor.adjustsFontForContentSizeCategory = previous.scales
    objc_setAssociatedObject(editor, SearchFont.key, nil, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
  }
  return true
}
