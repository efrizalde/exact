@MainActor func macMarkdownRuns(
  _ host: SessionView, _ snapshot: Snapshot, _ id: UInt32, _ text: String,
  _ fonts: inout MacUpdateFonts
) -> [MacMarkdownSpan] {
  var result: [MacMarkdownSpan] = []
  let valid = readMarkdownRuns(snapshot, id, text, host.presentRefusal) { range, span in
    let size = CGFloat(span.size)
    let font =
      resolveMacCustomFont(host, span.family, size, span.weight, span.slant, span.numeric)
      ?? fonts.resolve(
        size: size, weight: span.weight, slant: span.slant, numeric: span.numeric,
        family: span.family)
    result.append((range.length, font, span.decoration))
  }
  return valid ? result : []
}
