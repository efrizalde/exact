import AppKit
import Foundation

/// Opt-in native AppKit form controls (`Select`, `Checkbox`, `Switch`, `Range`, `LLP 1258.001` D1).
/// Compiled and linked strictly when a plan declares one of these controls (`P9`: `+0 B` on `apps/hello`).

private let macNativeEventControlInput: UInt32 = 19
private let macNativeEventControlChange: UInt32 = 20

private func postMacControlValue(
  host: SessionView?, nodeId: UInt32, value: String, emitInput: Bool, emitChange: Bool
) {
  guard let host, let session = host.session, let snapshot = host.snapshot,
    let node = snapshot.node(nodeId)
  else { return }
  let target = ExactSceneTarget(
    revision: snapshot.header.revision, node: nodeId, generation: node.generation)
  if emitInput {
    _ = postAppNativeEvent(session, target, macNativeEventControlInput, value, snapshot)
  }
  if emitChange {
    _ = postAppNativeEvent(session, target, macNativeEventControlChange, value, snapshot)
  }
  host.take()
}

/// Native macOS `<select>` backed by `NSPopUpButton` (`Kind::Select`, `LLP 1258.001` D1).
@MainActor
final class SceneSelectView: NSView {
  var nodeId: UInt32
  weak var host: SessionView?
  let popup = NSPopUpButton(frame: .zero, pullsDown: false)
  private struct Choice: Equatable {
    let title: String
    let value: String
    let enabled: Bool
  }

  private var choices: [Choice] = []
  private var syncing = false

  init(nodeId: UInt32, frame: NSRect) {
    self.nodeId = nodeId
    super.init(frame: frame)
    wantsLayer = true
    popup.autoenablesItems = false
    popup.target = self
    popup.action = #selector(selectionChanged(_:))
    addSubview(popup)
  }

  required init?(coder: NSCoder) {
    preconditionFailure("create SceneSelectView programmatically")
  }

  override var isFlipped: Bool { true }

  override func layout() {
    super.layout()
    popup.frame = bounds
  }

  func resetForRecycle(newId: UInt32) {
    nodeId = newId
    choices.removeAll(keepingCapacity: true)
    popup.removeAllItems()
  }

  func configure(
    snapshot: Snapshot, disabled: Bool, label: String, testId: String?
  ) {
    syncing = true
    defer { syncing = false }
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
    popup.isEnabled = !disabled
    alphaValue = disabled ? 0.45 : 1.0
    popup.setAccessibilityLabel(label)
    setAccessibilityIdentifier(testId ?? "")
    popup.setAccessibilityIdentifier(testId ?? "")
  }

  func selectValueFromScript(_ value: String) -> Bool {
    guard popup.isEnabled,
      let index = choices.firstIndex(where: { $0.enabled && $0.value == value })
    else { return false }
    popup.selectItem(at: index)
    selectionChanged(popup)
    return true
  }

  @objc private func selectionChanged(_ sender: NSPopUpButton) {
    let index = sender.indexOfSelectedItem
    guard !syncing, sender.isEnabled, choices.indices.contains(index), choices[index].enabled else {
      return
    }
    postMacControlValue(
      host: host, nodeId: nodeId, value: choices[index].value, emitInput: true, emitChange: true)
  }
}

/// Native macOS `<input type="checkbox">` backed by `NSButton(checkboxWithTitle:)` (`Kind::Checkbox`).
@MainActor
final class SceneCheckboxView: NSView {
  var nodeId: UInt32
  weak var host: SessionView?
  let button = NSButton(checkboxWithTitle: "", target: nil, action: nil)
  private var syncing = false

  init(nodeId: UInt32, frame: NSRect) {
    self.nodeId = nodeId
    super.init(frame: frame)
    wantsLayer = true
    button.target = self
    button.action = #selector(toggled(_:))
    addSubview(button)
  }

  required init?(coder: NSCoder) {
    preconditionFailure("create SceneCheckboxView programmatically")
  }

  override var isFlipped: Bool { true }

  override func layout() {
    super.layout()
    button.frame = bounds
  }

  func resetForRecycle(newId: UInt32) {
    nodeId = newId
    button.state = .off
  }

  func configure(
    checked: Bool,
    indeterminate: Bool,
    disabled: Bool,
    label: String,
    testId: String?
  ) {
    syncing = true
    defer { syncing = false }
    button.title = ""
    // AppKit otherwise cycles from off to mixed on the first click.
    button.allowsMixedState = indeterminate
    button.state = indeterminate ? .mixed : (checked ? .on : .off)
    button.isEnabled = !disabled
    alphaValue = disabled ? 0.45 : 1.0
    button.setAccessibilityLabel(label)
    setAccessibilityIdentifier(testId ?? "")
    button.setAccessibilityIdentifier(testId ?? "")
  }

  func toggleFromScript() {
    let next = button.state != .on
    button.state = next ? .on : .off
    postMacControlValue(
      host: host, nodeId: nodeId, value: next ? "true" : "false", emitInput: true, emitChange: true)
  }

  @objc private func toggled(_ sender: NSButton) {
    guard !syncing else { return }
    let next = sender.state == .on
    postMacControlValue(
      host: host, nodeId: nodeId, value: next ? "true" : "false", emitInput: true, emitChange: true)
  }
}

/// Native macOS `<switch>` backed by `NSSwitch` (`Kind::Switch`).
@MainActor
final class SceneSwitchView: NSView {
  var nodeId: UInt32
  weak var host: SessionView?
  let toggle = NSSwitch(frame: .zero)
  private var syncing = false

  init(nodeId: UInt32, frame: NSRect) {
    self.nodeId = nodeId
    super.init(frame: frame)
    wantsLayer = true
    toggle.target = self
    toggle.action = #selector(toggled(_:))
    addSubview(toggle)
  }

  required init?(coder: NSCoder) {
    preconditionFailure("create SceneSwitchView programmatically")
  }

  override var isFlipped: Bool { true }

  override func layout() {
    super.layout()
    let sz = toggle.intrinsicContentSize
    let x = max(0, (bounds.width - sz.width) * 0.5)
    let y = max(0, (bounds.height - sz.height) * 0.5)
    toggle.frame = NSRect(x: x, y: y, width: sz.width, height: sz.height)
  }

  func resetForRecycle(newId: UInt32) {
    nodeId = newId
    toggle.state = .off
  }

  func configure(checked: Bool, disabled: Bool, label: String, testId: String?) {
    syncing = true
    defer { syncing = false }
    toggle.state = checked ? .on : .off
    toggle.isEnabled = !disabled
    alphaValue = disabled ? 0.45 : 1.0
    toggle.setAccessibilityLabel(label)
    setAccessibilityIdentifier(testId ?? "")
    toggle.setAccessibilityIdentifier(testId ?? "")
  }

  func toggleFromScript() {
    let next = toggle.state != .on
    toggle.state = next ? .on : .off
    postMacControlValue(
      host: host, nodeId: nodeId, value: next ? "true" : "false", emitInput: true, emitChange: true)
  }

  @objc private func toggled(_ sender: NSSwitch) {
    guard !syncing else { return }
    let next = sender.state == .on
    postMacControlValue(
      host: host, nodeId: nodeId, value: next ? "true" : "false", emitInput: true, emitChange: true)
  }
}

/// Native macOS `<input type="range">` backed by `NSSlider` (`Kind::Range`).
@MainActor
final class SceneRangeView: NSView {
  var nodeId: UInt32
  weak var host: SessionView?
  let slider = NSSlider(frame: .zero)

  // Ignoring the cell alone promotes its value indicator into the parent.
  override func accessibilityChildren() -> [Any]? {
    slider.cell?.isAccessibilityElement() == false ? [] : super.accessibilityChildren()
  }
  private var syncing = false

  init(nodeId: UInt32, frame: NSRect) {
    self.nodeId = nodeId
    super.init(frame: frame)
    wantsLayer = true
    slider.isContinuous = true
    slider.target = self
    slider.action = #selector(sliderChanged(_:))
    addSubview(slider)
  }

  required init?(coder: NSCoder) {
    preconditionFailure("create SceneRangeView programmatically")
  }

  override var isFlipped: Bool { true }

  override func layout() {
    super.layout()
    slider.frame = bounds
  }

  func resetForRecycle(newId: UInt32) {
    nodeId = newId
    slider.minValue = 0
    slider.maxValue = 100
    slider.doubleValue = 50
  }

  func configure(
    value: Double,
    min: Double,
    max: Double,
    disabled: Bool,
    label: String,
    testId: String?
  ) {
    syncing = true
    defer { syncing = false }
    slider.minValue = min
    slider.maxValue = Swift.max(min, max)
    slider.doubleValue = Swift.min(slider.maxValue, Swift.max(min, value))
    slider.isEnabled = !disabled
    alphaValue = disabled ? 0.45 : 1.0
    slider.setAccessibilityLabel(label)
    setAccessibilityIdentifier(testId ?? "")
    slider.setAccessibilityIdentifier(testId ?? "")
  }

  // Let the engine snap both inputs using the authored step. The scene narrows it to Float.
  func setValueFromScript(_ raw: String) -> Bool {
    guard let parsed = Double(raw.trimmingCharacters(in: .whitespaces)), parsed.isFinite else {
      return false
    }
    postMacControlValue(
      host: host, nodeId: nodeId, value: String(parsed), emitInput: true, emitChange: true)
    return true
  }

  @objc private func sliderChanged(_ sender: NSSlider) {
    guard !syncing else { return }
    let eventType = NSApp.currentEvent?.type
    let isCommit = eventType == .leftMouseUp || eventType == .keyDown || eventType == nil
    postMacControlValue(
      host: host, nodeId: nodeId, value: String(sender.doubleValue), emitInput: true,
      emitChange: isCommit)
  }
}
