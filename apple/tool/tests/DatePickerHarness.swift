import Foundation

// A control that also fires on setDate catches feedback from scene application.
struct UIAction {
  let run: (UIAction) -> Void
  init(_ run: @escaping (UIAction) -> Void) { self.run = run }
}
class UIDatePicker {
  enum Mode { case date, time }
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
enum SceneKind: UInt32 { case date, time }
final class Snapshot {
  var kind = SceneKind.date.rawValue
  func node(_ id: UInt32) -> Snapshot? { self }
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

let view = SessionView()
let scene = Snapshot()
view.snapshot = scene
let picker = SceneDatePicker()
view.views[7] = picker
scene.limits = ExactSceneFormControl(flags: 24, min: 19723, max: 20088)
view.syncDatePicker(7)
let local = Date.ISO8601FormatStyle(timeZone: .current).year().month().day()
func checkLocalCalendar() {
  precondition(picker.calendar.identifier == .gregorian)
  precondition(picker.timeZone == .current && picker.calendar.timeZone == .current)
  let instant = ISO8601DateFormatter().date(from: "2026-12-17T17:43:00Z")!
  precondition(
    picker.calendar.startOfDay(for: instant) == Calendar.current.startOfDay(for: instant))
}
checkLocalCalendar()
precondition(picker.preferredDatePickerStyle == .compact && picker.datePickerMode == .date)
precondition(picker.accessibilityLabel == "Sample date" && picker.accessibilityValue == scene.day)
precondition(local.format(picker.date) == "2024-02-29")
precondition(local.format(picker.minimumDate!) == "2024-01-01")
precondition(local.format(picker.maximumDate!) == "2024-12-31")
for (value, expected) in [("2023-12-31", "2024-01-01"), ("2025-01-01", "2024-12-31")] {
  scene.day = value
  view.syncDatePicker(7)
  precondition(local.format(picker.date) == expected && picker.accessibilityValue == expected)
}
scene.limits = nil
for value in ["2024-03-10", "2024-11-03", "2018-11-04", "1969-12-31"] {
  scene.day = value
  view.syncDatePicker(7)
  precondition(local.format(picker.date) == value && picker.accessibilityValue == value)
}
for bad in ["2023-02-29", "2024-1-2", "0000-01-01", "2024-03-10T00:00:00Z", ""] {
  let before = Date()
  scene.day = bad
  view.syncDatePicker(7)
  precondition(picker.accessibilityValue == nil)
  precondition([before, Date()].contains { local.format($0) == local.format(picker.date) })
  precondition(picker.date == picker.calendar.startOfDay(for: picker.date))
}
scene.day = "2019-12-30"
view.syncDatePicker(7)
precondition(picker.minimumDate == nil && picker.maximumDate == nil)
precondition(local.format(picker.date) == scene.day && view.events.isEmpty)
picker.setDate(try! local.parse("2024-03-10"), animated: false)
precondition(view.events == ["controlinput 2024-03-10", "controlchange 2024-03-10"])
scene.blocked = true
picker.setDate(Date(), animated: false)
scene.blocked = false
picker.isEnabled = false
view.syncDatePicker(7)
precondition(!picker.isEnabled)
picker.setDate(Date(), animated: false)
picker.isEnabled = true
view.syncDatePicker(7)
precondition(picker.isEnabled)
view.views.removeAll()
picker.setDate(Date(), animated: false)
precondition(view.events.count == 2)

view.views[7] = picker
view.events.removeAll()
scene.kind = SceneKind.time.rawValue
scene.limits = ExactSceneFormControl(flags: 24, min: 0, max: 1439)
for (value, minutes) in [("12:30", 750), ("00:00", 0), ("23:59", 1439), ("02:30", 150)] {
  scene.day = value
  view.syncDatePicker(7)
  precondition(picker.calendar.timeZone == .gmt && picker.timeZone == .gmt)
  precondition(picker.datePickerMode == .time && picker.accessibilityValue == value)
  precondition(picker.date.timeIntervalSince1970 == Double(minutes * 60))
}
precondition(picker.minimumDate?.timeIntervalSince1970 == 0)
precondition(picker.maximumDate?.timeIntervalSince1970 == 86340)
for invalid in ["", "1:00", "24:00", "00:60", "12:30:20", "11.30"] {
  scene.day = invalid
  view.syncDatePicker(7)
  precondition(picker.accessibilityValue == nil)
}
scene.limits = ExactSceneFormControl(flags: 24, min: 60, max: 90)
scene.day = "09:30"
view.syncDatePicker(7)
precondition(picker.accessibilityValue == "01:30" && view.events.isEmpty)
picker.setDate(Date(timeIntervalSince1970: 3660), animated: false)
precondition(view.events == ["controlinput 01:01", "controlchange 01:01"])
scene.kind = SceneKind.date.rawValue
scene.limits = nil
scene.day = "2024-02-29"
view.syncDatePicker(7)
precondition(picker.datePickerMode == .date && picker.accessibilityValue == scene.day)
precondition(picker.actions.count == 1 && view.events.count == 2)
checkLocalCalendar()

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

// A range containing only skipped days cannot send an edit, even on a stray action.
scene.limits = ExactSceneFormControl(flags: 24, min: -141437, max: -141428)
scene.day = "1582-10-10"
view.events.removeAll()
view.syncDatePicker(7)
precondition(picker.minimumDate == picker.date && picker.maximumDate == picker.date)
picker.setDate(picker.date, animated: false)
precondition(view.events.isEmpty)
scene.limits = nil
view.syncDatePicker(7)
precondition(PickerValue.display(picker.date, isTime: false) == "1582-10-15")
picker.setDate(picker.date, animated: false)
precondition(view.events == ["controlinput 1582-10-15", "controlchange 1582-10-15"])
