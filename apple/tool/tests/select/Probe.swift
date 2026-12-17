import UIKit

final class Snapshot {
  var select = ExactSceneNode()
  var style = ExactSceneTextStyle()
  var insets: ExactSceneFieldInsets?
  var ink: ExactSceneTextColour?
  var size: Float?
  var value = "p"
  var options: [UInt32] = [2, 3]
  func children(_ id: UInt32) -> [UInt32] { options }
  func text(_ id: UInt32) -> String { id == 1 ? value : id == 2 ? "Landscape" : "Portrait" }
  func name(_ id: UInt32) -> String { id == 2 ? "l" : "p" }
  func font(_ id: UInt32) -> Float? { size }
  func node(_ id: UInt32) -> ExactSceneNode? {
    if id == 1 { return select }
    var option = ExactSceneNode()
    if id == 2 { option.flags = SceneFlag.disabled }
    return option
  }
  func row<T>(_ id: UInt32, _ table: SceneTable) -> T? {
    if table == .fieldinsets { return insets as? T }
    if table == .textstyle { return style as? T }
    return table == .textcolour ? ink as? T : nil
  }
}

final class SessionView: UIView {
  var views: [UInt32: UIView] = [:]
  var snapshot: Snapshot?
  var choices: [String] = []
  func deliverSelectValue(_ id: UInt32, _ value: String) {
    precondition(id == 1)
    choices.append(value)
  }
  func packedControlColour(_ light: UInt32, _ dark: UInt32) -> UIColor { .purple }
}

@main @MainActor
struct Probe {
  static func main() {
    let host = SessionView()
    let scene = Snapshot()
    let button = SceneSelect(type: .system)
    host.snapshot = scene
    host.views[1] = button
    host.addSubview(button)
    button.frame = CGRect(x: 0, y: 0, width: 200, height: 50)
    func sync() {
      host.syncSelectFace(1)
      button.layoutIfNeeded()
    }
    scene.style.alignment = SceneKernelTextAlign.right.rawValue + 1
    sync()
    precondition(button.currentTitle == "Portrait")
    precondition(button.configuration?.indicator == .popup, "use UIKit's pop-up indicator")
    precondition(button.configuration?.baseForegroundColor == nil)
    precondition(button.showsMenuAsPrimaryAction && button.changesSelectionAsPrimaryAction)
    let items = button.menu!.children.compactMap { $0 as? UIAction }
    precondition(items.count == 2 && items[0].attributes.contains(.disabled))
    precondition(items[1].state == .on && host.choices.isEmpty)
    button.sendAction(items[0])
    precondition(host.choices.isEmpty, "a disabled option cannot deliver a value")
    button.sendAction(items[1])
    precondition(host.choices == ["p"])
    precondition(button.titleLabel!.frame.minX > button.bounds.midX)
    precondition(button.titleLabel!.textAlignment == .right)
    let initialX = button.titleLabel!.frame.maxX
    scene.insets = ExactSceneFieldInsets(node: 1, top: 3, right: 7, bottom: 5, left: 19)
    sync()
    precondition(abs(initialX - button.titleLabel!.frame.maxX - 7) <= 1)
    precondition(
      button.configuration?.contentInsets
        == NSDirectionalEdgeInsets(top: 3, leading: 19, bottom: 5, trailing: 7))
    // Accessibility can apply the direction before the face is updated.
    button.semanticContentAttribute = .forceRightToLeft
    scene.select.flags = SceneFlag.layoutRtl
    scene.style.alignment = SceneKernelTextAlign.left.rawValue + 1
    sync()
    precondition(button.effectiveUserInterfaceLayoutDirection == .rightToLeft)
    precondition(button.titleLabel!.frame.maxX < button.bounds.midX)
    precondition(button.titleLabel!.textAlignment == .left)
    precondition(
      button.configuration?.contentInsets
        == NSDirectionalEdgeInsets(top: 3, leading: 7, bottom: 5, trailing: 19))
    scene.insets = nil
    scene.select.flags = SceneFlag.disabled
    scene.style.alignment = SceneKernelTextAlign.center.rawValue + 1
    scene.size = 23
    scene.ink = ExactSceneTextColour()
    sync()
    precondition(button.configuration?.contentInsets == .zero)
    precondition(!button.isEnabled && button.contentHorizontalAlignment == .center)
    precondition(button.titleLabel!.textAlignment == .center)
    precondition(button.configuration?.baseForegroundColor == .purple)
    precondition(button.titleLabel!.font.pointSize == 23)
    scene.value = "other"
    sync()
    precondition(button.currentTitle == "other")
    scene.options = [2]
    scene.value = "l"
    sync()
    precondition(button.currentTitle == "Landscape")
    precondition((button.menu?.children.first as? UIAction)?.attributes.contains(.disabled) == true)
    scene.options = []
    sync()
    precondition(button.currentTitle == "l", "the bound value outlives its options")
    scene.value = ""
    sync()
    precondition(button.menu == nil && !button.showsMenuAsPrimaryAction)
    precondition(!button.changesSelectionAsPrimaryAction)
    scene.select.flags = 0
    scene.style.alignment = 0
    scene.options = [3]
    scene.size = nil
    scene.ink = nil
    sync()
    precondition(button.isEnabled && button.currentTitle == "Portrait")
    precondition(button.contentHorizontalAlignment == .leading)
    precondition(button.configuration?.baseForegroundColor == nil)
    button.traitOverrides.preferredContentSizeCategory = .accessibilityExtraLarge
    button.bounds.size.width = 65
    sync()
    let expected = UIFont.preferredFont(forTextStyle: .body, compatibleWith: button.traitCollection)
    precondition(button.titleLabel!.font.pointSize == expected.pointSize)
    scene.size = 42
    sync()
    precondition(button.titleLabel!.font.pointSize == 42)
    precondition(button.titleLabel!.frame.maxX <= button.bounds.maxX)
    precondition(button.configuration?.titleLineBreakMode == .byTruncatingTail)
    button.sendAction(items[1])
    precondition(host.choices == ["p"], "ignore callbacks from the replaced menu")
    let retained = button.menu!.children.first as! UIAction
    host.resetRecycledSelect(button)
    button.sendAction(retained)
    precondition(button.menu == nil && !button.changesSelectionAsPrimaryAction)
    precondition(button.configuration == nil && button.currentTitle == nil)
    precondition(host.choices == ["p"])
  }
}
