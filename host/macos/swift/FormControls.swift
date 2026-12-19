import AppKit

func postMacControlValue(
  host: SessionView?, nodeId: UInt32, value: String, emitChange: Bool = true
) {
  guard let host, let session = host.session, let snapshot = host.snapshot,
    let node = snapshot.node(nodeId)
  else { return }
  let target = ExactSceneTarget(
    revision: snapshot.header.revision, node: nodeId, generation: node.generation)
  _ = postAppNativeEvent(session, target, SceneNativeEvent.controlinput.rawValue, value, snapshot)
  if emitChange {
    _ = postAppNativeEvent(
      session, target, SceneNativeEvent.controlchange.rawValue, value, snapshot)
  }
  host.take()
}

@MainActor protocol MacFormControl: NSView {
  var nodeId: UInt32 { get }
  func resetForRecycle(newId: UInt32)
  func configure(
    _ host: SessionView, _ id: UInt32, _ snapshot: Snapshot, _ disabled: Bool, _ label: String,
    _ testId: String?
  )
}

class MacFormView: NSView, MacFormControl {
  private(set) var nodeId: UInt32
  private weak var host: SessionView?
  let control: NSControl
  private var syncing = false

  init(nodeId: UInt32, frame: NSRect, control: NSControl, action: Selector) {
    self.nodeId = nodeId
    self.control = control
    super.init(frame: frame)
    wantsLayer = true
    control.target = self
    control.action = action
    addSubview(control)
  }

  @available(*, unavailable)
  required init?(coder: NSCoder) {
    preconditionFailure("create form controls programmatically")
  }

  override var isFlipped: Bool { true }

  override func layout() {
    super.layout()
    control.frame = controlFrame
  }

  var controlFrame: NSRect { bounds }

  func resetForRecycle(newId: UInt32) {
    nodeId = newId
  }

  func configure(
    _ host: SessionView, _ id: UInt32, _ snapshot: Snapshot, _ disabled: Bool, _ label: String,
    _ testId: String?
  ) {
    self.host = host
    syncing = true
    defer { syncing = false }
    applyValue(snapshot, id)
    control.isEnabled = !disabled
    alphaValue = disabled ? 0.45 : 1.0
    control.setAccessibilityLabel(label)
    setAccessibilityIdentifier(testId ?? "")
    control.setAccessibilityIdentifier(testId ?? "")
  }

  private func applyValue(_ snapshot: Snapshot, _ id: UInt32) {
    if let select = self as? SceneSelectView {
      select.updateChoices(snapshot)
      return
    }
    let row: ExactSceneFormControl? = snapshot.row(id, .formcontrol)
    let flags = row?.flags ?? 0
    if let range = self as? SceneRangeView {
      range.updateBounds(flags & 4 != 0 ? row : nil)
      return
    }
    let authored: ExactSceneAuthored? = snapshot.row(id, .authored)
    let checked = flags & 1 != 0 || (authored?.state ?? 0) & macFormCheckedMask != 0
    if let box = self as? SceneCheckboxView {
      box.updateState(checked, mixed: flags & 2 != 0)
    } else if let view = self as? SceneSwitchView {
      view.toggle.state = checked ? .on : .off
    }
  }

  func send(_ value: String, commit: Bool = true) {
    guard !syncing else { return }
    postMacControlValue(host: host, nodeId: nodeId, value: value, emitChange: commit)
  }
}

final class SceneSelectView: MacFormView {
  let popup = NSPopUpButton(frame: .zero, pullsDown: false)
  private struct Choice: Equatable {
    let title: String
    let value: String
    let enabled: Bool
  }

  private var choices: [Choice] = []

  init(nodeId: UInt32, frame: NSRect = .zero) {
    popup.autoenablesItems = false
    super.init(nodeId: nodeId, frame: frame, control: popup, action: #selector(selectionChanged))
  }

  override func resetForRecycle(newId: UInt32) {
    super.resetForRecycle(newId: newId)
    choices.removeAll(keepingCapacity: true)
    popup.removeAllItems()
  }

  fileprivate func updateChoices(_ snapshot: Snapshot) {
    let options = snapshot.children(nodeId).compactMap { id -> Choice? in
      guard let node = snapshot.node(id) else { return nil }
      let title = snapshot.text(id)
      // An explicit value, including the empty string, occupies the option's label row.
      let explicit: ExactSceneLabel? = snapshot.row(id, .label)
      return Choice(
        title: title, value: explicit == nil ? title : snapshot.name(id),
        enabled: node.flags & SceneFlag.disabled == 0 && !snapshot.inert(id))
    }
    if options != choices {
      choices = options
      popup.removeAllItems()
      for choice in choices {
        // NSPopUpButton.addItem(withTitle:) merges equal titles, shifting later indices.
        let item = NSMenuItem(title: choice.title, action: nil, keyEquivalent: "")
        item.isEnabled = choice.enabled
        popup.menu?.addItem(item)
      }
    }
    let value = snapshot.text(nodeId)
    if let index = choices.firstIndex(where: { $0.value == value })
      ?? choices.firstIndex(where: { $0.enabled }) ?? choices.indices.first
    {
      popup.selectItem(at: index)
    }
  }

  func selectValueFromScript(_ value: String) -> Bool {
    guard popup.isEnabled,
      let index = choices.firstIndex(where: { $0.enabled && $0.value == value })
    else { return false }
    popup.selectItem(at: index)
    selectionChanged()
    return true
  }

  @objc private func selectionChanged() {
    let index = popup.indexOfSelectedItem
    guard popup.isEnabled, choices.indices.contains(index), choices[index].enabled else { return }
    send(choices[index].value)
  }
}

final class SceneCheckboxView: MacFormView {
  let button = NSButton(checkboxWithTitle: "", target: nil, action: nil)

  init(nodeId: UInt32, frame: NSRect = .zero) {
    super.init(nodeId: nodeId, frame: frame, control: button, action: #selector(toggled))
  }

  override func resetForRecycle(newId: UInt32) {
    super.resetForRecycle(newId: newId)
    button.state = .off
  }

  func updateState(_ checked: Bool, mixed: Bool) {
    button.title = ""
    // AppKit otherwise cycles from off to mixed on the first click.
    button.allowsMixedState = mixed
    button.state = mixed ? .mixed : (checked ? .on : .off)
  }

  @objc func toggled() {
    send(String(button.state == .on))
  }
}

final class SceneSwitchView: MacFormView {
  let toggle = NSSwitch(frame: .zero)

  init(nodeId: UInt32, frame: NSRect = .zero) {
    super.init(nodeId: nodeId, frame: frame, control: toggle, action: #selector(toggled))
  }

  override var controlFrame: NSRect {
    let size = toggle.intrinsicContentSize
    let x = max(0, (bounds.width - size.width) * 0.5)
    let y = max(0, (bounds.height - size.height) * 0.5)
    return NSRect(origin: NSPoint(x: x, y: y), size: size)
  }

  override func resetForRecycle(newId: UInt32) {
    super.resetForRecycle(newId: newId)
    toggle.state = .off
  }

  @objc func toggled() {
    send(String(toggle.state == .on))
  }
}

final class SceneRangeView: MacFormView {
  let slider = NSSlider(frame: .zero)

  init(nodeId: UInt32, frame: NSRect = .zero) {
    slider.isContinuous = true
    super.init(nodeId: nodeId, frame: frame, control: slider, action: #selector(sliderChanged))
  }

  // Ignoring the cell alone promotes its value indicator into the parent.
  override func accessibilityChildren() -> [Any]? {
    slider.cell?.isAccessibilityElement() == false ? [] : super.accessibilityChildren()
  }

  override func resetForRecycle(newId: UInt32) {
    super.resetForRecycle(newId: newId)
    updateBounds(nil)
  }

  fileprivate func updateBounds(_ row: ExactSceneFormControl?) {
    let lower = Double(row?.min ?? 0)
    let upper = max(lower, Double(row?.max ?? 100))
    slider.minValue = lower
    slider.maxValue = upper
    // AppKit uses this increment for accessibility and arrow keys. Zero selects its default.
    let step = Double(row?.step ?? 0)
    slider.altIncrementValue = step.isFinite && step > 0 ? step : 0
    slider.doubleValue = min(upper, max(lower, Double(row?.value ?? 50)))
  }

  // Let the engine snap the original value to the authored step before narrowing to Float.
  func setValueFromScript(_ value: String) -> Bool {
    guard let parsed = Double(value.trimmingCharacters(in: .whitespaces)), parsed.isFinite
    else { return false }
    send(String(parsed))
    return true
  }

  @objc private func sliderChanged() {
    let event = NSApp.currentEvent?.type
    let commit = event == .leftMouseUp || event == .keyDown || event == nil
    send(String(slider.doubleValue), commit: commit)
  }
}

@MainActor func macFormControlNodeId(_ view: NSView) -> UInt32? {
  (view as? MacFormControl)?.nodeId
}

@MainActor func macFocusTargetView(_ view: NSView) -> NSView {
  (view as? MacFormView)?.control ?? (view as? NSScrollView)?.documentView ?? view
}

@MainActor func resetRecycledMacFormControl(_ view: NSView, newId: UInt32) {
  (view as? MacFormControl)?.resetForRecycle(newId: newId)
}

@MainActor func scriptMacSelectControl(_ view: NSView, _ value: String) -> Bool {
  (view as? SceneSelectView)?.selectValueFromScript(value) ?? false
}

@MainActor func scriptMacToggleControl(_ view: NSView) -> Bool {
  if let box = view as? SceneCheckboxView {
    box.button.state = box.button.state == .on ? .off : .on
    box.toggled()
  } else if let view = view as? SceneSwitchView {
    view.toggle.state = view.toggle.state == .on ? .off : .on
    view.toggled()
  } else {
    return false
  }
  return true
}

@MainActor func scriptMacRangeControl(_ view: NSView, _ value: String) -> Bool {
  (view as? SceneRangeView)?.setValueFromScript(value) ?? false
}

@MainActor func configureMacFormControlView(
  _ view: NSView, _ id: UInt32, _ node: ExactSceneNode, _ snapshot: Snapshot, _ host: SessionView,
  _ disabled: Bool, _ inert: Bool, _ testId: String?
) -> Bool {
  guard isFormControlSceneKind(node.kind), let form = view as? MacFormControl else { return false }
  let off = disabled || inert
  if let control = macFocusTargetView(view) as? NSControl, control.isEnabled == off {
    host.keyViewLoopDirty = true
  }
  form.configure(host, id, snapshot, off, snapshot.name(id), testId)
  return true
}
