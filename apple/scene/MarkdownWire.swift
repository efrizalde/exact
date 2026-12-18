import Foundation

@MainActor
func readMarkdownRuns(
  _ snapshot: Snapshot, _ id: UInt32, _ text: String, _ refuse: (String) -> Void,
  _ visit: (NSRange, ExactSceneMarkdownRun) -> Void
) -> Bool {
  let wire = stringBytes {
    exact_snapshot_side_text(snapshot.raw, SceneTable.markdownruns.rawValue, UInt64(id), $0)
  }
  guard !wire.isEmpty else { return false }
  let width = MemoryLayout<ExactSceneMarkdownRun>.stride
  guard let data = Data(base64Encoded: wire), data.count.isMultiple(of: width) else {
    refuse("Invalid Markdown run data")
    return false
  }
  let count = text.utf16.count
  var start = 0
  for offset in stride(from: 0, to: data.count, by: width) {
    let span = data.withUnsafeBytes {
      $0.loadUnaligned(fromByteOffset: offset, as: ExactSceneMarkdownRun.self)
    }
    let length = Int(span.length)
    guard length > 0, length <= count - start, span.size.isFinite, span.size >= 1 else {
      refuse("Invalid Markdown run length or font size")
      return false
    }
    visit(NSRange(location: start, length: length), span)
    start += length
  }
  guard start == count else {
    refuse("Markdown runs do not cover the displayed text")
    return false
  }
  return true
}
