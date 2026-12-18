import UIKit

final class SceneDatePicker: UIDatePicker {
  private var acceptsEdits = false
  private weak var host: SessionView?

  func apply(_ view: SessionView, _ id: UInt32, _ snapshot: Snapshot) {
    acceptsEdits = false
    let isTime = snapshot.node(id)?.kind == SceneKind.time.rawValue
    let mode: UIDatePicker.Mode = isTime ? .time : .date
    if host == nil {
      host = view
      preferredDatePickerStyle = .compact
      addAction(UIAction { [weak self] _ in self?.changed() }, for: .valueChanged)
    }

    accessibilityLabel = snapshot.name(id)
    let value = PickerValue(
      isTime: isTime, text: snapshot.text(id), bounds: snapshot.row(id, .formcontrol))
    let changed = datePickerMode != mode || timeZone != value.calendar.timeZone
    if changed || minimumDate != value.lower || maximumDate != value.upper {
      minimumDate = nil
      maximumDate = nil
      if changed {
        datePickerMode = mode
        calendar = value.calendar
        timeZone = value.calendar.timeZone
      }
      maximumDate = value.upper
      minimumDate = value.lower
    }
    if date != value.chosen { setDate(value.chosen, animated: false) }
    accessibilityValue = value.valid ? PickerValue.display(value.chosen, isTime: isTime) : nil
    acceptsEdits = !value.emptyRange
  }

  private func changed() {
    guard acceptsEdits, isEnabled, let host, let id = UInt32(exactly: tag),
      host.views[id] === self, let snapshot = host.snapshot, !snapshot.inert(id),
      let input = snapshot.nativeTarget(id),
      snapshot.acceptsTarget(id, generation: input.target.generation),
      let value = PickerValue.display(
        date, isTime: datePickerMode == .time, zone: timeZone ?? .current)
    else { return }
    accessibilityValue = value
    guard host.nativeInput(input, .controlinput, value: value) else { return }
    host.nativeInput(input, .controlchange, value: value)
  }
}

extension SessionView {
  func syncDatePicker(_ id: UInt32) {
    guard let picker = views[id] as? SceneDatePicker, let snapshot else { return }
    picker.apply(self, id, snapshot)
  }
}
