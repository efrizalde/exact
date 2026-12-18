import UIKit

final class SceneTimePicker: UIDatePicker {
  private var acceptsEdits = false
  private weak var host: SessionView?

  func apply(_ view: SessionView, _ id: UInt32) {
    guard let snapshot = view.snapshot else { return }
    acceptsEdits = false
    let value = PickerValue(
      isTime: true, text: snapshot.text(id), bounds: snapshot.row(id, .formcontrol))
    if host == nil {
      host = view
      preferredDatePickerStyle = .compact
      datePickerMode = .time
      calendar = value.calendar
      timeZone = value.calendar.timeZone
      addAction(UIAction { [weak self] _ in self?.changed() }, for: .valueChanged)
    }
    accessibilityLabel = snapshot.name(id)
    if minimumDate != value.lower || maximumDate != value.upper {
      minimumDate = nil
      maximumDate = value.upper
      minimumDate = value.lower
    }
    if date != value.chosen { setDate(value.chosen, animated: false) }
    accessibilityValue = value.valid ? PickerValue.display(value.chosen, isTime: true) : nil
    acceptsEdits = !value.emptyRange
  }

  private func changed() {
    guard acceptsEdits, isEnabled, let host, let id = UInt32(exactly: tag),
      host.views[id] === self, let snapshot = host.snapshot, !snapshot.inert(id),
      let input = snapshot.nativeTarget(id),
      snapshot.acceptsTarget(id, generation: input.target.generation),
      let value = PickerValue.display(date, isTime: true)
    else { return }
    accessibilityValue = value
    guard host.nativeInput(input, .controlinput, value: value) else { return }
    host.nativeInput(input, .controlchange, value: value)
  }
}
