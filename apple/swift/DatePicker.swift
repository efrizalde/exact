import UIKit

final class SceneDatePicker: UIDatePicker {
  private var iso: Date.ISO8601FormatStyle {
    .init(timeZone: calendar.timeZone).year().month().day()
  }
  private var applying = false
  private weak var host: SessionView?

  func apply(_ view: SessionView, _ id: UInt32, _ snapshot: Snapshot) {
    applying = true
    defer { applying = false }
    let isTime = snapshot.node(id)?.kind == SceneKind.time.rawValue
    let zone: TimeZone = isTime ? .gmt : .current
    if host == nil || (datePickerMode == .time) != isTime || timeZone != zone {
      minimumDate = nil
      maximumDate = nil
      datePickerMode = isTime ? .time : .date
      var gregorian = Calendar(identifier: .gregorian)
      gregorian.timeZone = zone
      calendar = gregorian
      timeZone = zone
    }
    if host == nil {
      host = view
      preferredDatePickerStyle = .compact
      addAction(UIAction { [weak self] _ in self?.changed() }, for: .valueChanged)
    }

    // ColourScopes applies accent-color to tintColor, including inherited and dynamic colours.
    accessibilityLabel = snapshot.name(id)
    let bounds: ExactSceneFormControl? = snapshot.row(id, .formcontrol)
    func bound(_ bit: UInt32, _ raw: Float?) -> Date? {
      guard let raw, let bounds, bounds.flags & bit != 0 else { return nil }
      if isTime { return Date(timeIntervalSince1970: Double(raw) * 60) }
      let day = Date(timeIntervalSince1970: Double(raw) * 86_400)
      var utc = Calendar(identifier: .gregorian)
      utc.timeZone = .gmt
      return calendar.date(from: utc.dateComponents([.year, .month, .day], from: day))
    }
    let lower = bound(8, bounds?.min)
    var upper = bound(16, bounds?.max)
    if let lower, let end = upper, end < lower { upper = nil }
    if minimumDate != lower || maximumDate != upper {
      minimumDate = nil
      maximumDate = upper
      minimumDate = lower
    }

    let value = snapshot.text(id)
    let valid = parse(value).flatMap { display($0) == value ? $0 : nil }
    func localNow() -> Date {
      let now = Date()
      guard isTime else { return calendar.startOfDay(for: now) }
      let local = Calendar.current
      return clock(local.component(.hour, from: now), local.component(.minute, from: now))
    }
    var chosen = valid ?? localNow()
    if let lower { chosen = max(chosen, lower) }
    if let upper { chosen = min(chosen, upper) }
    if date != chosen { setDate(chosen, animated: false) }
    accessibilityValue = valid == nil ? nil : display(chosen)
  }

  // Anchor wall times and their bounds on the same UTC day, even across DST transitions.
  private func clock(_ hour: Int, _ minute: Int) -> Date {
    Date(timeIntervalSince1970: Double(hour * 60 + minute) * 60)
  }

  private func parse(_ value: String) -> Date? {
    if datePickerMode == .date {
      guard value.utf8.count == 10, !value.hasPrefix("0000") else { return nil }
      return try? iso.parse(value)
    }
    guard value.utf8.count == 5, let h = Int(value.prefix(2)), let m = Int(value.suffix(2)),
      (0..<24).contains(h), (0..<60).contains(m)
    else { return nil }
    return clock(h, m)
  }

  private func display(_ value: Date) -> String {
    guard datePickerMode == .time else { return iso.format(value) }
    return String(
      format: "%02d:%02d", calendar.component(.hour, from: value),
      calendar.component(.minute, from: value))
  }

  private func changed() {
    guard !applying, isEnabled, let host, let id = UInt32(exactly: tag),
      host.views[id] === self, let snapshot = host.snapshot, !snapshot.inert(id),
      let input = snapshot.nativeTarget(id),
      snapshot.acceptsTarget(id, generation: input.target.generation)
    else { return }
    let value = display(date)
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
