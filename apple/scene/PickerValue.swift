import Foundation

/// Both pickers show local Gregorian days and anchor wall times in UTC.
struct PickerValue: Equatable {
  let calendar: Calendar
  let lower: Date?, upper: Date?, chosen: Date
  let valid: Bool, emptyRange: Bool

  private static func formatter(_ format: String, proleptic: Bool = false) -> DateFormatter {
    let f = DateFormatter()
    f.locale = Locale(identifier: "en_US_POSIX")
    f.calendar = Calendar(identifier: .gregorian)
    f.calendar.timeZone = .gmt
    f.timeZone = .gmt
    f.defaultDate = Date(timeIntervalSince1970: 0)
    f.dateFormat = format
    if proleptic { f.gregorianStartDate = .distantPast }
    return f
  }

  private static let clock = formatter("HH:mm")
  private static let day = formatter("yyyy-MM-dd")
  private static let scene = formatter("yyyy-MM-dd", proleptic: true)
  private static let utc: Calendar = day.calendar
  private static let cutover = Date(timeIntervalSince1970: -141_427 * 86_400)

  init(isTime: Bool, text: String, bounds: ExactSceneFormControl?) {
    let local = Calendar(identifier: .gregorian)
    calendar = isTime ? Self.utc : local
    let format = isTime ? Self.clock : Self.scene
    // Epoch days are proleptic. Native calendars switch from Julian October 4 to Gregorian 15.
    func native(_ date: Date, last: Bool = false) -> Date {
      guard !isTime else { return date }
      var day = date
      if date.timeIntervalSince(Self.cutover) < -10 * 86_400 {
        day = Self.day.date(from: format.string(from: date)) ?? date
      } else if date < Self.cutover {
        day = last ? Self.cutover.addingTimeInterval(-86_400) : Self.cutover
      }
      let parts = Self.utc.dateComponents([.year, .month, .day], from: day)
      let start = local.date(from: parts) ?? day
      // A time zone can skip a civil day. Round an upper bound back to the last local day.
      if last && local.component(.day, from: start) != parts.day {
        return local.startOfDay(for: start.addingTimeInterval(-1))
      }
      return start
    }
    func bound(_ bit: UInt32, _ raw: Float?) -> Date? {
      guard let raw, let bounds, bounds.flags & bit != 0 else { return nil }
      return native(
        Date(timeIntervalSince1970: Double(raw) * (isTime ? 60 : 86_400)), last: bit == 16)
    }
    lower = bound(8, bounds?.min)
    let end = bound(16, bounds?.max)
    let reversed = if let lower, let end { lower > end } else { false }
    emptyRange = reversed && bounds.map { $0.min <= $0.max } == true
    upper = emptyRange ? lower : (reversed ? nil : end)
    var value: Date
    let parsed = text.utf8.count == (isTime ? 5 : 10) ? format.date(from: text) : nil
    if let date = parsed, format.string(from: date) == text {
      value = native(date)
      valid = !emptyRange && Self.display(value, isTime: isTime) == text
    } else {
      valid = false
      let now = Date()
      let minutes = local.component(.hour, from: now) * 60 + local.component(.minute, from: now)
      value =
        isTime ? Date(timeIntervalSince1970: Double(minutes * 60)) : local.startOfDay(for: now)
    }
    if let lower { value = max(lower, value) }
    chosen = min(upper ?? value, value)
  }

  /// Include the entire upper day. Without limits the date syntax allows years 1 through 9999.
  var availableDays: DateInterval? {
    guard !emptyRange,
      let first = lower ?? calendar.date(from: DateComponents(year: 1, month: 1, day: 1)),
      let after = upper.flatMap({ calendar.date(byAdding: .day, value: 1, to: $0) })
        ?? calendar.date(from: DateComponents(year: 10000, month: 1, day: 1)), first < after
    else { return nil }
    return DateInterval(start: first, end: after.addingTimeInterval(-1))
  }

  func selectedDay(_ day: DateComponents) -> String? {
    guard let date = calendar.date(from: day), availableDays?.contains(date) == true,
      calendar.component(.day, from: date) == day.day
    else { return nil }
    return Self.display(date, isTime: false, zone: calendar.timeZone)
  }

  static func display(_ value: Date, isTime: Bool, zone: TimeZone = .current) -> String? {
    let wall = isTime ? value : value.addingTimeInterval(Double(zone.secondsFromGMT(for: value)))
    let text = (isTime ? clock : day).string(from: wall)
    guard text.utf8.count == (isTime ? 5 : 10) else { return nil }
    if text.hasSuffix("00-02-29"), utc.component(.year, from: wall) % 400 != 0 { return nil }
    return text
  }
}
