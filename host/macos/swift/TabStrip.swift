import AppKit

// AppKit manages segment identifiers only when the control owns its child
// lookup. Stop traversal at the hidden cell before AppKit flattens its children.
private final class MacTabCell: NSSegmentedCell {
  override func accessibilityChildren() -> [Any]? {
    isAccessibilityElement() ? super.accessibilityChildren() : []
  }
}

/// A plain, single-selection tab or radio row owns one focus stop. Its scene buttons
/// remain the action targets and take over again if the row changes shape.
final class MacTabStrip: NSSegmentedControl {
  private var buttons: [SceneControlView] = []
  private var selection = -1
  private var identifiers: [String] = []

  var selectedNode: UInt32? {
    buttons.indices.contains(selection) ? buttons[selection].nodeId : nil
  }

  static func inGroup(_ view: NSView?) -> MacTabStrip? {
    guard let group = view as? SceneBoxView else { return nil }
    return group.subviews.first { $0 is MacTabStrip } as? MacTabStrip
  }

  static func sync(_ host: SessionView, _ snapshot: Snapshot, _ ids: [UInt32]) {
    var groups = Set<UInt32>()
    for id in ids {
      if macTabContainer(snapshot, id) || inGroup(host.views[id]) != nil {
        groups.insert(id)
      }
      if let parent = UInt32(exactly: snapshot.parent(id)), macTabContainer(snapshot, parent) {
        groups.insert(parent)
      }
    }
    for id in groups {
      guard let group = host.views[id] as? SceneBoxView else { continue }
      let existing = inGroup(group)
      let hidden = snapshot.isAccessibilityHidden(id)
      guard let (tabs, selection) = tabs(in: group, host, snapshot, hidden) else {
        if let existing {
          group.axHidden = hidden
          existing.restoreButtons(in: group)
          host.keyViewLoopDirty = true
        }
        continue
      }
      let strip = existing ?? MacTabStrip(frame: .zero)
      if existing == nil {
        strip.cell = MacTabCell()
        strip.trackingMode = .selectOne
        strip.segmentStyle = .rounded
        strip.target = strip
        strip.action = #selector(choose)
        group.addSubview(strip)
        host.keyViewLoopDirty = true
      }
      group.axHidden = true
      let enabled = strip.isEnabled
      strip.configure(group, tabs, selection, hidden)
      if enabled != strip.isEnabled { host.keyViewLoopDirty = true }
    }
  }

  private func restoreButtons(in group: SceneBoxView) {
    let restored = buttons.filter { $0.superview === group }
    for button in restored { button.isHidden = false }
    if let window, window.firstResponder === self {
      let eligible = restored.filter { $0.acceptsFirstResponder && !$0.isHiddenOrHasHiddenAncestor }
      let target = eligible.first { $0.choiceSelected } ?? eligible.first
      window.makeFirstResponder(target)
    }
    removeFromSuperview()
  }

  private static func tabs(
    in group: SceneBoxView, _ host: SessionView, _ snapshot: Snapshot, _ hidden: Bool
  )
    -> ([SceneControlView], Int)?
  {
    let id = group.nodeId
    guard macTabContainer(snapshot, id), !group.hasAuthoredPaint, !group.isPressable,
      !group.pointerEventsNone
    else { return nil }
    let radio = snapshot.role(id) == .radiogroup
    let itemRole: SceneRole = radio ? .radio : .tab
    let mask = radio ? macCheckedMask : macSelectedMask
    let children = snapshot.children(id)
    guard children.count >= 2 else { return nil }
    var tabs: [SceneControlView] = []
    var selected: Int?
    for child in children {
      guard let button = host.views[child] as? SceneControlView, button.superview === group,
        button.isPressable, !button.hasAuthoredPaint, !button.pointerEventsNone,
        !button.listensKey, !button.listensHover, snapshot.role(child) == itemRole,
        button.axHidden == hidden,
        button.frame.width > 0, button.frame.height > 0,
        let node = snapshot.node(child), node.kind == SceneKind.button.rawValue,
        let authored: ExactSceneAuthored = snapshot.row(child, .authored)
      else { return nil }
      let labels = snapshot.children(child)
      guard labels.count == 1, let label = snapshot.node(labels[0]),
        label.kind == SceneKind.text.rawValue, label.width == 0,
        !button.axLabel.isEmpty, button.axLabel == snapshot.text(labels[0])
      else { return nil }
      if let previous = tabs.last?.frame,
        abs(previous.maxX - button.frame.minX) > 1 || previous.minY != button.frame.minY
          || previous.height != button.frame.height
      {
        return nil
      }
      if authored.state & mask != 0 {
        guard selected == nil else { return nil }
        selected = tabs.count
      }
      tabs.append(button)
    }
    return selected.map { (tabs, $0) }
  }

  private func configure(
    _ group: SceneBoxView, _ tabs: [SceneControlView], _ selected: Int, _ hidden: Bool
  ) {
    selection = selected
    if !buttons.elementsEqual(tabs, by: ===) {
      for old in buttons where old.superview === group { old.isHidden = false }
    }
    buttons = tabs
    if segmentCount != tabs.count { segmentCount = tabs.count }
    // AppKit exposes the cell as the group in the window's accessibility tree.
    if let cell, cell.isAccessibilityElement() == hidden {
      cell.setAccessibilityElement(!hidden)
    }
    cell?.setAccessibilityLabel(group.axLabel)
    cell?.setAccessibilityIdentifier(group.axIdentifier)
    setAccessibilityLabel(group.axLabel)
    setAccessibilityIdentifier(group.axIdentifier)
    let row = tabs.first!.frame.union(tabs.last!.frame)
    // Intrinsic button widths can exceed the row after a pane shrinks.
    let width = min(row.width, max(0, group.bounds.maxX - row.minX))
    let scale = width / row.width
    for (i, button) in tabs.enumerated() {
      if label(forSegment: i) != button.axLabel { setLabel(button.axLabel, forSegment: i) }
      if toolTip(forSegment: i) != button.toolTip {
        setToolTip(button.toolTip, forSegment: i)
      }
      setEnabled(!button.isDisabled, forSegment: i)
      setWidth(button.frame.width * scale, forSegment: i)
    }
    isEnabled = !group.isDisabled && tabs.contains { !$0.isDisabled }
    if selectedSegment != selection { selectedSegment = selection }
    let height = min(row.height, intrinsicContentSize.height)
    frame = NSRect(x: row.minX, y: floor(row.midY - height / 2), width: width, height: height)
    syncIdentifiers()
    // AppKit clears the responder when its view is hidden or removed.
    if isEnabled, let window, let focused = window.firstResponder as? SceneControlView,
      tabs.contains(where: { $0 === focused })
    {
      window.makeFirstResponder(self)
    }
    for button in tabs where !button.isHidden { button.isHidden = true }
  }

  // AppKit keeps a segment's identifier by index even when the item changes.
  private func syncIdentifiers() {
    guard !identifiers.isEmpty || buttons.contains(where: { !$0.axIdentifier.isEmpty }),
      !identifiers.elementsEqual(buttons, by: { $0.utf8.elementsEqual($1.axIdentifier.utf8) }),
      let items = cell?.accessibilityChildren() as? [NSAccessibilityProtocol],
      items.count == buttons.count
    else { return }
    for (i, item) in items.enumerated() {
      let next = buttons[i].axIdentifier
      if identifiers.count != items.count || !identifiers[i].utf8.elementsEqual(next.utf8) {
        item.setAccessibilityIdentifier(next)
      }
    }
    identifiers = buttons.map(\.axIdentifier)
  }

  override var acceptsFirstResponder: Bool { isEnabled }

  override func keyDown(with event: NSEvent) {
    guard isEnabled, buttons.indices.contains(selection),
      event.modifierFlags.intersection([.command, .option, .control, .shift]).isEmpty,
      event.keyCode == 123 || event.keyCode == 124
    else {
      super.keyDown(with: event)
      return
    }
    let step = event.keyCode == 123 ? -1 : 1
    var next = selection
    for _ in 1..<segmentCount {
      next = (next + step + segmentCount) % segmentCount
      if isEnabled(forSegment: next) {
        selectedSegment = next
        choose()
        return
      }
    }
  }

  @objc private func choose() {
    let index = selectedSegment
    guard let group = superview as? SceneBoxView, let host = group.enclosingSessionView(),
      isEnabled, buttons.indices.contains(index), isEnabled(forSegment: index),
      buttons[index].superview === group
    else {
      selectedSegment = selection
      return
    }
    _ = host.performAccessiblePress(buttons[index].nodeId)
    // The app can decline or defer a change. Only a published selection sticks.
    if selectedSegment != selection { selectedSegment = selection }
  }
}
