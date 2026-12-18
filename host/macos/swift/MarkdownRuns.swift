@MainActor func macMarkdownRuns(
  _ host: SessionView, _ snapshot: Snapshot, _ id: UInt32, _ text: String,
  _ fonts: inout MacUpdateFonts
) -> [MacMarkdownSpan] {
  let wire = stringBytes {
    exact_snapshot_side_text(snapshot.raw, SceneTable.markdownruns.rawValue, UInt64(id), $0)
  }
  guard !wire.isEmpty else { return [] }
  let width = MemoryLayout<ExactSceneMarkdownRun>.stride
  guard let data = Data(base64Encoded: wire), data.count.isMultiple(of: width) else {
    host.presentRefusal("Invalid Markdown run data")
    return []
  }
  var result: [MacMarkdownSpan] = []
  var remaining = text.utf16.count
  for offset in stride(from: 0, to: data.count, by: width) {
    let span = data.withUnsafeBytes {
      $0.loadUnaligned(fromByteOffset: offset, as: ExactSceneMarkdownRun.self)
    }
    let size = CGFloat(span.size)
    let length = Int(span.length)
    guard length > 0, length <= remaining, size.isFinite, size >= 1 else {
      host.presentRefusal("Invalid Markdown run length or font size")
      return []
    }
    let font =
      resolveMacCustomFont(host, span.family, size, span.weight, span.slant, span.numeric)
      ?? fonts.resolve(
        size: size, weight: span.weight, slant: span.slant, numeric: span.numeric,
        family: span.family)
    result.append((length, font, span.decoration))
    remaining -= length
  }
  guard remaining == 0 else {
    host.presentRefusal("Markdown runs do not cover the displayed text")
    return []
  }
  return result
}
