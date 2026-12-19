import UIKit

// Dynamic Type supplies the body size. A weighted system heading can also
// carry a text style, so normalize only the body to a regular face.
func bodyTextFont(_: SessionView, _: UIFont, _ size: Float) -> UIFont {
  .systemFont(ofSize: CGFloat(size))
}

func textWeight(_ css: UInt32) -> UIFont.Weight {
  let w: [UIFont.Weight] = [
    .ultraLight, .thin, .light, .regular, .medium, .semibold, .bold, .heavy, .black,
  ]
  let p = min(8, max(0, CGFloat(css) / 100 - 1))
  let (lo, hi) = (Int(p), min(8, Int(p) + 1))
  return UIFont.Weight(
    rawValue: w[lo].rawValue + (w[hi].rawValue - w[lo].rawValue) * (p - CGFloat(lo)))
}
extension SessionView {
  func textStyle(_ id: UInt32) -> ExactSceneTextStyle? { snapshot?.row(id, .textstyle) }
  func styledFont(_ id: UInt32, _ font: UIFont) -> UIFont {
    let row = textStyle(id)
    let weight = row?.weight ?? 0
    #if TYPOGRAPHY
      return cachedTypographyFont(font, weight, row?.slant ?? 0, row?.numeric ?? 0)
    #else
      return weight == 0 ? font : .systemFont(ofSize: font.pointSize, weight: textWeight(weight))
    #endif
  }
  private func applyAlignment(_ label: UILabel, _ id: UInt32) {
    let a = textStyle(id)?.alignment ?? 0
    let next = a == 0 ? .natural : textAlignment(a - 1)
    if label.textAlignment != next {
      clearAttributedForTypography(self, label)
      label.textAlignment = next
    }
  }
  func applyLabel(_ label: UILabel, _ id: UInt32) {
    let font = platformFont(id)
    if label.font != font { label.font = font }
    if label.lineBreakStrategy != [] { label.lineBreakStrategy = [] }
    styleText(label, id, text: snapshot?.text(id) ?? "")
  }

  func styleText(_ label: UILabel, _ id: UInt32, text: String? = nil) {
    #if TYPOGRAPHY
      let content = text ?? label.text ?? ""
      applyAlignment(label, id)
      applyTypography(label, id, text: content)
    #else
      if let text, label.text != text { label.text = text }
      applyAlignment(label, id)
    #endif
  }
}
private func clearAttributedForTypography(_: some UIView, _: UILabel) {}
