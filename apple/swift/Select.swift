import UIKit

/// UIKit owns the pop-up indicator, selection and menu transition.
final class SceneSelect: UIButton {
  weak var host: SessionView?
  fileprivate var faceDirection: UIUserInterfaceLayoutDirection?

  func removeOptions() {
    changesSelectionAsPrimaryAction = false
    showsMenuAsPrimaryAction = false
    menu = nil
    configuration = nil
    faceDirection = nil
    setTitle(nil, for: .normal)
  }
}

extension SessionView {
  func resetRecycledSelect(_ view: UIView) {
    (view as? SceneSelect)?.removeOptions()
  }

  func syncSelectFace(_ id: UInt32) {
    guard let snapshot, let select = views[id] as? SceneSelect, let node = snapshot.node(id) else {
      return
    }
    let current = snapshot.text(id)
    var options: [(label: String, value: String, disabled: Bool)] = []
    for child in snapshot.children(id) {
      let (label, explicit) = (snapshot.text(child), snapshot.name(child))
      let value = explicit.isEmpty ? label : explicit
      if !value.isEmpty {
        let disabled = (snapshot.node(child)?.flags ?? 0) & SceneFlag.disabled != 0
        options.append((label.isEmpty ? value : label, value, disabled))
      }
    }
    select.isEnabled = node.flags & SceneFlag.disabled == 0
    let chosen =
      options.firstIndex { $0.value == current } ?? (current.isEmpty ? options.indices.first : nil)
    let actions = options.enumerated().map { index, option in
      UIAction(
        title: option.label, attributes: option.disabled ? .disabled : [],
        state: index == chosen ? .on : .off
      ) { [weak self] action in
        // A menu can finish dismissing after the control was reused.
        guard !option.disabled, let self, let button = self.views[id] as? SceneSelect,
          button.isEnabled, let menu = button.menu,
          menu.children.contains(where: { ($0 as? UIAction)?.identifier == action.identifier })
        else { return }
        self.deliverSelectValue(id, option.value)
      }
    }
    select.semanticContentAttribute =
      node.flags & SceneFlag.layoutRtl != 0 ? .forceRightToLeft : .unspecified
    let direction = select.effectiveUserInterfaceLayoutDirection
    let style: ExactSceneTextStyle? = snapshot.row(id, .textstyle)
    let alignment = style?.alignment ?? 0
    let position: NSTextAlignment = alignment == 0 ? .natural : textAlignment(alignment - 1)
    switch position {
    case .left: select.contentHorizontalAlignment = .left
    case .right: select.contentHorizontalAlignment = .right
    case .center: select.contentHorizontalAlignment = .center
    default: select.contentHorizontalAlignment = .leading
    }

    var face = UIButton.Configuration.plain()
    if !actions.isEmpty { face.indicator = .popup }
    let edges: ExactSceneFieldInsets = snapshot.row(id, .fieldinsets) ?? .init()
    let rtl = direction == .rightToLeft
    face.contentInsets = NSDirectionalEdgeInsets(
      top: CGFloat(edges.top), leading: CGFloat(rtl ? edges.right : edges.left),
      bottom: CGFloat(edges.bottom), trailing: CGFloat(rtl ? edges.left : edges.right))
    face.titleLineBreakMode = .byTruncatingTail
    face.title = chosen.map { options[$0].label } ?? current
    let ink: ExactSceneTextColour? = snapshot.row(id, .textcolour)
    face.baseForegroundColor = ink.map { packedControlColour($0.light, $0.dark) }
    if let size = snapshot.font(id) {
      let body = UIFont.preferredFont(forTextStyle: .body, compatibleWith: traitCollection)
      let font = body.withSize(CGFloat(size))
      face.titleTextAttributesTransformer = UIConfigurationTextAttributesTransformer { attributes in
        var result = attributes
        result.font = font
        return result
      }
    }
    // UIKit can retain the previous title and indicator positions across configuration updates.
    if select.faceDirection != direction
      || select.configuration?.contentInsets != face.contentInsets
    {
      select.configuration = nil
      select.faceDirection = direction
    }
    // UIKit requires a valid action while automatic selection is on.
    if chosen == nil {
      select.changesSelectionAsPrimaryAction = false
      select.setTitle(current, for: .normal)
    }
    select.configuration = face
    select.showsMenuAsPrimaryAction = !actions.isEmpty
    select.menu = actions.isEmpty ? nil : UIMenu(children: actions)
    select.changesSelectionAsPrimaryAction = chosen != nil
    select.titleLabel?.textAlignment = position
  }
}
