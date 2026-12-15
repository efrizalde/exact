// One decoder per acknowledged batch. Never join a partial range to a later turn.
struct FieldRangeCommands {
  private var target: UInt32?
  private var start: Int?

  @MainActor mutating func consume(_ host: SessionView, _ kind: UInt32, _ word: UInt32) -> Bool {
    if kind == 66 {
      target = word
      start = nil
      return true
    }
    if kind == 67, target != nil, start == nil {
      start = Int(word)
      return true
    }
    defer {
      target = nil
      start = nil
    }
    if kind == 68, let target, let start {
      let end = Int(word)
      host.applyEditorRange(target, min(start, end)..<end)
    }
    return kind == 67 || kind == 68
  }
}
