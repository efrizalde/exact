import Foundation

// A control that also fires on setDate catches feedback from scene application.
struct UIAction {
  let run: (UIAction) -> Void
  init(_ run: @escaping (UIAction) -> Void) { self.run = run }
}
class UIDatePicker {
  enum Mode { case time }
  enum Style { case compact }
  enum Event { case valueChanged }
  var datePickerMode: Mode?
  var preferredDatePickerStyle: Style?
  var calendar = Calendar.current
  var timeZone: TimeZone?
  var minimumDate: Date?
  var maximumDate: Date?
  var date = Date()
  var isEnabled = true
  var accessibilityLabel: String?
  var accessibilityValue: String?
  var tag = 7
  var actions = [UIAction]()
  func addAction(_ action: UIAction, for event: Event) { actions.append(action) }
  func setDate(_ day: Date, animated: Bool) {
    date = day
    for action in actions { action.run(action) }
  }
}

enum Table { case formcontrol }
struct ExactSceneFormControl {
  let flags: UInt32
  let min: Float
  let max: Float
}
struct Input {
  struct Target { let generation: UInt32 = 42 }
  let target = Target()
}
final class Snapshot {
  var day = "2024-02-29"
  var blocked = false
  var limits: ExactSceneFormControl?
  func row(_ id: UInt32, _ table: Table) -> ExactSceneFormControl? { limits }
  func inert(_ id: UInt32) -> Bool { blocked }
  func text(_ id: UInt32) -> String { day }
  func name(_ id: UInt32) -> String { "Sample date" }
  func nativeTarget(_ id: UInt32) -> Input? { id == 7 ? Input() : nil }
  func acceptsTarget(_ id: UInt32, generation: UInt32) -> Bool { generation == 42 }
}

final class SessionView {
  enum Kind { case controlinput, controlchange }
  var snapshot: Snapshot?
  var views = [UInt32: UIDatePicker]()
  var events = [String]()
  @discardableResult func nativeInput(_ input: Input, _ kind: Kind, value: String) -> Bool {
    events.append("\(kind) \(value)")
    return true
  }
}

let local = Date.ISO8601FormatStyle(timeZone: .current).year().month().day()
let year = ExactSceneFormControl(flags: 24, min: 19723, max: 20088)
let leap = PickerValue(isTime: false, text: "2024-02-29", bounds: year)
precondition(leap.calendar.identifier == .gregorian && leap.calendar.timeZone == .current)
let instant = ISO8601DateFormatter().date(from: "2026-12-17T17:43:00Z")!
precondition(leap.calendar.startOfDay(for: instant) == Calendar.current.startOfDay(for: instant))
precondition(leap.valid && local.format(leap.chosen) == "2024-02-29")
precondition(local.format(leap.lower!) == "2024-01-01")
precondition(local.format(leap.upper!) == "2024-12-31")
for (value, expected) in [("2023-12-31", "2024-01-01"), ("2025-01-01", "2024-12-31")] {
  let day = PickerValue(isTime: false, text: value, bounds: year)
  precondition(day.valid && local.format(day.chosen) == expected)
}
for value in ["2024-03-10", "2024-11-03", "2018-11-04", "1969-12-31", "2019-12-30"] {
  let day = PickerValue(isTime: false, text: value, bounds: nil)
  precondition(day.valid && local.format(day.chosen) == value)
  precondition(PickerValue.display(day.chosen, isTime: false) == value)
}
for bad in ["2023-02-29", "2024-1-2", "0000-01-01", "2024-03-10T00:00:00Z", ""] {
  let before = Date()
  let day = PickerValue(isTime: false, text: bad, bounds: nil)
  precondition(!day.valid && day.lower == nil && day.upper == nil)
  precondition([before, Date()].contains { local.format($0) == local.format(day.chosen) })
  precondition(day.chosen == day.calendar.startOfDay(for: day.chosen))
}

let view = SessionView()
let scene = Snapshot()
view.snapshot = scene
let picker = SceneTimePicker()
view.views[7] = picker
scene.limits = ExactSceneFormControl(flags: 24, min: 0, max: 1439)
for (value, minutes) in [("12:30", 750), ("00:00", 0), ("23:59", 1439), ("02:30", 150)] {
  scene.day = value
  picker.apply(view, 7)
  precondition(picker.calendar.timeZone == .gmt && picker.timeZone == .gmt)
  precondition(picker.datePickerMode == .time && picker.accessibilityValue == value)
  precondition(picker.date.timeIntervalSince1970 == Double(minutes * 60))
}
precondition(picker.minimumDate?.timeIntervalSince1970 == 0)
precondition(picker.maximumDate?.timeIntervalSince1970 == 86340)
for invalid in ["", "1:00", "24:00", "00:60", "12:30:20", "11.30"] {
  scene.day = invalid
  picker.apply(view, 7)
  precondition(picker.accessibilityValue == nil)
}
scene.limits = ExactSceneFormControl(flags: 24, min: 60, max: 90)
scene.day = "09:30"
picker.apply(view, 7)
precondition(picker.accessibilityValue == "01:30" && view.events.isEmpty)
picker.setDate(Date(timeIntervalSince1970: 3660), animated: false)
precondition(view.events == ["controlinput 01:01", "controlchange 01:01"])
precondition(picker.preferredDatePickerStyle == .compact && picker.actions.count == 1)
precondition(picker.accessibilityLabel == "Sample date")
scene.limits = nil
scene.blocked = true
picker.setDate(Date(), animated: false)
scene.blocked = false
picker.isEnabled = false
picker.apply(view, 7)
precondition(!picker.isEnabled && picker.minimumDate == nil && picker.maximumDate == nil)
picker.setDate(Date(), animated: false)
picker.isEnabled = true
picker.apply(view, 7)
precondition(picker.isEnabled)
view.views.removeAll()
picker.setDate(Date(), animated: false)
precondition(view.events.count == 2)

// Epoch days use the Gregorian leap rule even before Apple's calendar cutover.
let historical = ExactSceneFormControl(flags: 24, min: -171664, max: -171664)
let clamped = PickerValue(isTime: false, text: "1499-12-31", bounds: historical)
precondition(PickerValue.display(clamped.chosen, isTime: false) == "1500-01-01")
precondition(!PickerValue(isTime: false, text: "1500-02-29", bounds: nil).valid)
precondition(PickerValue(isTime: false, text: "1200-02-29", bounds: nil).valid)

let first = PickerValue(isTime: false, text: "0001-01-01", bounds: nil)
precondition(first.valid && first.chosen == first.calendar.startOfDay(for: first.chosen))
if TimeZone.current.identifier == "Pacific/Apia" {
  let gap = ExactSceneFormControl(flags: 24, min: 15338, max: 15338)
  precondition(PickerValue(isTime: false, text: "2011-12-30", bounds: gap).emptyRange)
}

let skipped = ExactSceneFormControl(flags: 24, min: -141437, max: -141428)
let gap = PickerValue(isTime: false, text: "1582-10-10", bounds: skipped)
precondition(gap.emptyRange && gap.lower == gap.chosen && gap.upper == gap.chosen)
let cutover = PickerValue(isTime: false, text: "1582-10-10", bounds: nil)
precondition(!cutover.valid && PickerValue.display(cutover.chosen, isTime: false) == "1582-10-15")
