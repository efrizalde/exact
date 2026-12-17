import UIKit

@MainActor func scrollPolicyHook(_ view: SessionView, _ id: UInt32) -> ViewportScrollInsets.Policy?
{
  guard let row: ExactSceneScrollPolicy = view.snapshot?.row(id, .scrollpolicy) else { return nil }
  let mode: UIScrollView.ContentInsetAdjustmentBehavior?
  switch row.mode {
  case 1: mode = .automatic
  case 2: mode = .scrollableAxes
  case 3: mode = .always
  case 4: mode = .never
  default: mode = nil
  }
  func edges(_ top: Float, _ right: Float, _ bottom: Float, _ left: Float) -> UIEdgeInsets {
    UIEdgeInsets(
      top: CGFloat(top), left: CGFloat(left), bottom: CGFloat(bottom), right: CGFloat(right))
  }
  return ViewportScrollInsets.Policy(
    mode: mode,
    automaticIndicators: row.indicators != 2,
    content: edges(row.content_top, row.content_right, row.content_bottom, row.content_left),
    vertical: edges(row.vertical_top, row.vertical_right, row.vertical_bottom, row.vertical_left),
    horizontal: edges(
      row.horizontal_top, row.horizontal_right, row.horizontal_bottom, row.horizontal_left))
}
