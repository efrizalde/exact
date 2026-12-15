import Foundation

// One acknowledged command owns the whole edit. Discard an unfinished batch.
struct TextReplacement {
  let node: UInt32
  private var start: Int?
  private var end: Int?
  private(set) var text = ""
  private var mode: UInt32 = 0

  @discardableResult static func consume(
    _ pending: inout Self?, _ kind: UInt32, _ argument: UInt32,
    apply: (Self) -> Void
  ) -> Bool {
    switch kind {
    case 61:
      pending = Self(node: argument)
    case 62 where pending?.start == nil && pending?.text.isEmpty == true:
      pending?.start = Int(argument)
    case 63 where pending?.start != nil && pending?.end == nil:
      pending?.end = Int(argument)
    case 64 where (pending?.start == nil) == (pending?.end == nil):
      guard let scalar = Unicode.Scalar(argument) else {
        pending = nil
        return true
      }
      pending?.text.unicodeScalars.append(scalar)
    case 65:
      defer { pending = nil }
      guard var edit = pending, argument < 4, (edit.start == nil) == (edit.end == nil) else {
        return true
      }
      edit.mode = argument
      apply(edit)
    default:
      pending = nil
      return (61...65).contains(kind)
    }
    return true
  }

  // Source and editor offsets count UTF-16 units. Never split a surrogate pair.
  func ranges(in source: String, selected: NSRange) -> (target: NSRange, selection: NSRange)? {
    let value = source as NSString
    guard selected.location <= value.length, selected.length <= value.length - selected.location
    else { return nil }
    let lower = min(start ?? selected.location, value.length)
    let upper = min(end ?? NSMaxRange(selected), value.length)
    func boundary(_ offset: Int) -> Bool {
      offset == value.length || !(0xDC00...0xDFFF).contains(value.character(at: offset))
    }
    guard lower <= upper, boundary(lower), boundary(upper) else { return nil }
    let target = NSRange(location: lower, length: upper - lower)
    let after = lower + text.utf16.count
    let next: NSRange
    switch mode {
    case 1: next = NSRange(location: lower, length: after - lower)
    case 2: next = NSRange(location: lower, length: 0)
    case 3: next = NSRange(location: after, length: 0)
    default:
      func move(_ index: Int, inside: Int) -> Int {
        if index > upper { return index + after - upper }
        return index > lower ? inside : index
      }
      let first = move(selected.location, inside: lower)
      let last = move(NSMaxRange(selected), inside: after)
      next = NSRange(location: first, length: last - first)
    }
    return (target, next)
  }
}
