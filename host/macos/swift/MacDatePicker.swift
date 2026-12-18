import AppKit

@MainActor
final class MacDatePicker: NSDatePicker {
  private(set) var nodeId: UInt32 = 0
  private var generation: UInt32 = 0
  private weak var host: SessionView?
  private var applying = false

  func resetForRecycle(newId: UInt32) {
    host = nil
    nodeId = newId
  }

  func configure(
    _ view: SessionView, _ id: UInt32, _ snapshot: Snapshot, _ disabled: Bool, _ label: String,
    _ testId: String?
  ) {
    guard let node = snapshot.node(id) else { return }
    applying = true
    defer { applying = false }
    let isTime = node.kind == SceneKind.time.rawValue
    let elements: NSDatePicker.ElementFlags = isTime ? .hourMinute : .yearMonthDay
    let value = PickerValue(
      isTime: isTime, text: snapshot.text(id), bounds: snapshot.row(id, .formcontrol))
    if host == nil || datePickerElements != elements || timeZone != value.calendar.timeZone {
      minDate = nil
      maxDate = nil
      datePickerStyle = .textFieldAndStepper
      datePickerElements = elements
      presentsCalendarOverlay = !isTime
      calendar = value.calendar
      timeZone = value.calendar.timeZone
      target = self
      action = #selector(changed)
    }
    host = view
    nodeId = id
    generation = node.generation
    setAccessibilityLabel(label)
    setAccessibilityIdentifier(testId ?? "")
    isEnabled = !disabled && !value.emptyRange
    if minDate != value.lower || maxDate != value.upper {
      minDate = nil
      maxDate = value.upper
      minDate = value.lower
    }
    if dateValue != value.chosen { dateValue = value.chosen }
  }

  @objc private func changed() {
    guard !applying, isEnabled, let host, host.views[nodeId] === self,
      let snapshot = host.snapshot, !snapshot.inert(nodeId),
      snapshot.acceptsTarget(nodeId, generation: generation),
      let value = PickerValue.display(
        dateValue, isTime: datePickerElements == .hourMinute, zone: timeZone ?? .current)
    else { return }
    postMacControlValue(
      host: host, nodeId: nodeId, value: value, emitInput: true, emitChange: true)
  }
}
