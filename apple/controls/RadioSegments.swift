import UIKit

@MainActor func applyRadioGroups(
  _ host: SessionView, _ scene: Snapshot, _ whole: Bool, _ removed: [UInt32], _ changed: Set<UInt32>
) {
  host.radioGroups.apply(host, scene, whole, removed, changed)
}

@MainActor func refreshRadioGroups(_ host: SessionView) {
  host.radioGroups.refresh()
}

// The group can be viewless. Keep the control beside the buttons in their
// mounted coordinate space and leave their accessibility elements in place.
@MainActor final class RadioGroups {
  private var groups: [UInt32: RadioSegments] = [:]

  func apply(
    _ host: SessionView, _ scene: Snapshot, _ whole: Bool, _ removed: [UInt32],
    _ changed: Set<UInt32>
  ) {
    var dirty = whole ? Set(groups.keys) : Set<UInt32>()
    for id in removed where groups[id] != nil { dirty.insert(id) }
    for id in changed {
      if groups[id] != nil || scene.role(id) == .radiogroup { dirty.insert(id) }
      if let parent = UInt32(exactly: scene.parent(id)), scene.role(parent) == .radiogroup {
        dirty.insert(parent)
      }
    }
    for id in dirty {
      let items = buttons(host, scene, id)
      if let old = groups[id], !old.matches(items) {
        groups[id] = nil
        if !host.keepsDepartingAttachment(old.layer) { old.detach() }
      }
      guard let last = items.last, let owner = last.superview else { continue }
      let control = groups[id] ?? RadioSegments(items, group: id)
      groups[id] = control
      control.update()
      owner.insertSubview(control, aboveSubview: last)
    }
  }

  private func buttons(_ host: SessionView, _ scene: Snapshot, _ id: UInt32) -> [SceneButton] {
    func plain(_ id: UInt32) -> Bool {
      guard let n = scene.node(id),
        n.flags
          & (SceneFlag.nativeHover | SceneFlag.nativeContextMenu | SceneFlag.fieldKey
            | SceneFlag.keyCapture) == 0
      else { return false }
      return scene.row(id, .paint) as ExactScenePaint? == nil
        && scene.row(id, .cliprect) as ExactSceneClipRect? == nil
    }
    guard scene.role(id) == .radiogroup, plain(id),
      host.accessState(id) & (SceneState.customRadioGroup | SceneState.vertical) == 0
    else { return [] }

    var items: [SceneButton] = []
    var hasSelection = false
    for child in scene.children(id) {
      // An absolute decorative divider can share the row without taking a segment.
      if let node = scene.node(child), node.kind == SceneKind.box.rawValue,
        node.flags & (SceneFlag.pressable | SceneFlag.focusable) == 0,
        scene.childCount(child) == 0, scene.role(child) == .none, scene.name(child).isEmpty,
        host.views[child]?.isUserInteractionEnabled != true
      {
        continue
      }
      guard scene.role(child) == .radio, plain(child),
        let button = host.views[child] as? SceneButton, button.superview != nil,
        !button.isHidden, !button.bounds.isEmpty, button.configuration == nil,
        button.currentImage == nil, button.transform.isIdentity, button.alpha == 1,
        let title = button.currentTitle, !title.isEmpty,
        let label = scene.firstChild(child, only: true),
        scene.node(label)?.kind == SceneKind.text.rawValue, scene.childCount(label) == 0
      else { return [] }
      if button.isSelected {
        guard !hasSelection else { return [] }
        hasSelection = true
      }
      if let previous = items.last {
        let a = previous.frame
        let b = button.frame
        guard previous.superview === button.superview, a.minY == b.minY, a.height == b.height,
          min(abs(a.maxX - b.minX), abs(b.maxX - a.minX)) < 1,
          items.count == 1 || (items[0].frame.minX < a.minX) == (a.minX < b.minX)
        else { return [] }
      }
      items.append(button)
    }
    return items.count >= 2 ? items : []
  }

  func refresh() {
    for control in groups.values { control.update() }
  }

  func dispose() {
    for control in groups.values { control.detach() }
    groups.removeAll()
  }
}

final class RadioSegments: UISegmentedControl {
  private let group: UInt32
  private let buttons: [SceneButton]
  private let ids: [Int]
  private let masks: [CALayer]

  init(_ items: [SceneButton], group: UInt32) {
    self.group = group
    buttons = items
    ids = items.map(\.tag)
    masks = items.map { _ in CALayer() }
    super.init(frame: .zero)
    for (index, button) in items.enumerated() {
      insertSegment(withTitle: button.currentTitle, at: index, animated: false)
    }
    accessibilityElementsHidden = true
    isAccessibilityElement = false
    addTarget(self, action: #selector(choose), for: .valueChanged)
  }
  required init?(coder: NSCoder) { fatalError("built in code") }

  func matches(_ items: [SceneButton]) -> Bool {
    buttons.elementsEqual(items, by: ===) && ids.elementsEqual(items.lazy.map(\.tag))
  }

  func detach() {
    removeTarget(self, action: #selector(choose), for: .valueChanged)
    if isTracking { cancelTracking(with: nil) }
    for (button, mask) in zip(buttons, masks) where button.layer.mask === mask {
      button.layer.mask = nil
    }
    removeFromSuperview()
  }

  private func restoreSelection() {
    let selection = buttons.firstIndex(where: { $0.isSelected }) ?? UISegmentedControl.noSegment
    if selectedSegmentIndex != selection { selectedSegmentIndex = selection }
  }

  @objc private func choose() {
    let index = selectedSegmentIndex
    restoreSelection()
    guard superview != nil, buttons.indices.contains(index), isEnabledForSegment(at: index) else {
      return
    }
    let button = buttons[index]
    guard button.tag == ids[index], let host = button.host, let scene = host.snapshot,
      button.superview === superview,
      button.isEnabled, button.isUserInteractionEnabled, let id = UInt32(exactly: button.tag),
      host.views[id] === button, scene.parent(id) == Int64(group),
      scene.role(group) == .radiogroup, scene.role(id) == .radio
    else { return }
    button.sendActions(for: .touchUpInside)
  }

  func update() {
    guard let first = buttons.first, let last = buttons.last else { return }
    let row = first.frame.union(last.frame)
    semanticContentAttribute =
      first.frame.minX > last.frame.minX ? .forceRightToLeft : .forceLeftToRight
    layer.zPosition = last.layer.zPosition
    for (i, button) in buttons.enumerated() {
      if button.layer.mask !== masks[i] { button.layer.mask = masks[i] }
      if titleForSegment(at: i) != button.currentTitle {
        setTitle(button.currentTitle, forSegmentAt: i)
      }
      if widthForSegment(at: i) != button.frame.width {
        setWidth(button.frame.width, forSegmentAt: i)
      }
      let enabled = button.isEnabled && button.isUserInteractionEnabled
      if isEnabledForSegment(at: i) != enabled { setEnabled(enabled, forSegmentAt: i) }
    }
    restoreSelection()
    let height = intrinsicContentSize.height
    frame = CGRect(x: row.minX, y: row.midY - height / 2, width: row.width, height: height)
  }
}
