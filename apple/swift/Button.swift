import UIKit

final class SceneButton: SceneButtonBase {
  weak var host: SessionView?
  var slop = UIEdgeInsets.zero
  override func tintColorDidChange() {
    super.tintColorDidChange()
    if configurationUpdateHandler != nil { setNeedsUpdateConfiguration() }
  }
  override func point(inside point: CGPoint, with event: UIEvent?) -> Bool {
    bounds.inset(by: slop).contains(point)
  }
}
extension SessionView {
  func resetRecycledButton(_ view: UIView) {
    guard let button = view as? SceneButton else { return }
    button.slop = .zero
    button.tintAdjustmentMode = .automatic
    button.adjustsImageWhenDisabled = true
    if button.image(for: .normal) != nil {
      button.setImage(nil, for: .normal)
      button.setPreferredSymbolConfiguration(nil, forImageIn: .normal)
    }
    if button.configuration != nil { button.configuration = nil }
    if let label = button.titleLabel {
      clearAttributedForTypography(self, label)
      button.setTitle(nil, for: .normal)
      label.textAlignment = .natural
      label.numberOfLines = 1
      label.lineBreakMode = .byTruncatingMiddle
    }
  }
  func buttonFace(
    _ id: UInt32, symbolSource: ((Snapshot, inout [UInt32]) -> (UInt32, UIImage)?)? = nil
  ) {
    guard let snapshot = snapshot, let button = views[id] as? SceneButton else { return }
    var ids = snapshot.subtree([id])
    // Resolve the symbol before the title so the two fonts stay independent.
    if let symbolSource {
      if let (node, image) = symbolSource(snapshot, &ids) {
        button.setImage(image, for: .normal)
        button.setPreferredSymbolConfiguration(
          UIImage.SymbolConfiguration(font: platformFont(node)), forImageIn: .normal)
      } else if button.image(for: .normal) != nil {
        button.setImage(nil, for: .normal)
        button.setPreferredSymbolConfiguration(nil, forImageIn: .normal)
      }
    }
    let slop: ExactSceneSlop? = snapshot.row(id, .slop)
    button.slop =
      slop.map {
        UIEdgeInsets(
          top: -CGFloat($0.top), left: -CGFloat($0.left), bottom: -CGFloat($0.bottom),
          right: -CGFloat($0.right))
      } ?? .zero
    // A configured button owns its title label. Clearing its attributed
    // text here can erase the foreground that UIKit chose for the fill.
    guard button.configuration == nil && !usesButtonMaterialStyle(self, id) else { return }
    if let label = button.titleLabel { clearAttributedForTypography(self, label) }
    let caption = snapshot.buttonCaption(ids)
    button.setTitle(caption.title, for: .normal)
    let titleNode = caption.first ?? id
    let size = snapshot.font(titleNode)
    let body = UIFont.preferredFont(forTextStyle: .body, compatibleWith: traitCollection)
    button.titleLabel?.adjustsFontForContentSizeCategory = size == nil
    button.titleLabel?.font = size.map { body.withSize(CGFloat($0)) } ?? body
    #if TEXT_STYLES
      if textStyle(titleNode) != nil {
        button.titleLabel?.font = platformFont(titleNode)
        if let label = button.titleLabel { styleText(label, titleNode) }
      }
    #endif
    let ink = snapshot.buttonTitleInk(caption.first, button: id)
    button.setTitleColor(ink.map { packedControlColour($0.light, $0.dark) }, for: .normal)
  }
}
@inline(__always)
private func clearAttributedForTypography<T: UIView>(_: T, _: UILabel) {}
@MainActor @inline(__always)
private func usesButtonMaterialStyle<T: UIView>(_: T, _: UInt32) -> Bool { false }
