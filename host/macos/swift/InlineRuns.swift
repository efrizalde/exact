import AppKit

typealias MacMarkdownSpan = (length: Int, font: NSFont, decoration: UInt32)

// Child views can still show the preceding revision. Resolve the runs once
// from the paragraph's snapshot and carry their ranges with its bitmap key.
struct MacInlineRuns: Hashable {
  static let enabled = true
  private struct Run: Hashable {
    var length = 0
    let font: NSFont
    let spacing: Float
    let decoration: UInt32
    let light, dark, link: UInt32?
  }

  private var runs: [Run] = []
  private(set) var joined: String?

  init() {}

  @MainActor init(
    _ host: SessionView, _ snapshot: Snapshot, _ id: UInt32, _ text: String,
    _ fonts: inout MacUpdateFonts
  ) {
    let standalone = !text.isEmpty
    let direct = standalone ? macMarkdownRuns(host, snapshot, id, text, &fonts) : []
    if standalone && direct.isEmpty { return }
    let children = standalone ? [id] : snapshot.children(id)
    guard !children.isEmpty else { return }
    var content = ""
    var separator: Int?
    var afterCR = false
    var atStart = true
    var stack: [(UInt32, UInt32?)] = children.reversed().map { ($0, nil) }
    while let (child, parentLink) = stack.popLast() {
      guard let node = snapshot.node(child), node.kind == SceneKind.text.rawValue else { continue }
      let link = snapshot.role(child) == .link ? child : parentLink
      let nested = standalone ? [] : snapshot.children(child)
      if !nested.isEmpty {
        for key in nested.reversed() { stack.append((key, link)) }
        continue
      }
      let source = standalone ? text : snapshot.text(child)
      guard !source.isEmpty else { continue }
      let row: ExactSceneTextStyle? = snapshot.row(child, .textstyle)
      let style = row.map(snapshotTextStyleExtra)
      let ink: ExactSceneTextColour? = snapshot.row(child, .textcolour)
      let spacing = style?.spacing ?? 0
      let markdown = standalone ? direct : macMarkdownRuns(host, snapshot, child, source, &fonts)
      var spans = markdown.makeIterator()
      var remaining = 0
      var current = runs.count
      let mode = style?.whitespace ?? 0
      let preserve = macWhitespaceIsPre(mode)
      let keepLines = preserve || macWhitespaceIsPreLine(mode)
      // Keep a collapsed space with the run that supplied it, even when
      // the next non-space character belongs to another run.
      for scalar in source.unicodeScalars {
        if remaining == 0 {
          let span = spans.next()
          remaining = span?.length ?? Int.max
          current = runs.count
          let font = span?.font ?? fonts.textFont(host, snapshot, child, row, style)
          runs.append(
            Run(
              font: font, spacing: spacing, decoration: span?.decoration ?? style?.decoration ?? 0,
              light: ink?.light ?? (link == nil ? nil : 0x0066_CCFF),
              dark: ink?.dark ?? (link == nil ? nil : 0x409C_FFFF), link: link))
        }
        remaining -= scalar.utf16.count
        let byte = scalar.value
        let pair = afterCR && byte == 10
        afterCR = byte == 13
        if pair { continue }
        if keepLines && (byte == 10 || byte == 13) {
          separator = nil
          content.append("\n")
          runs[current].length += 1
          atStart = true
          continue
        }
        if !preserve && (byte == 32 || byte == 9 || byte == 10 || byte == 12 || byte == 13) {
          if !atStart && separator == nil { separator = current }
          continue
        }
        if let prior = separator {
          content.append(" ")
          runs[prior].length += 1
          separator = nil
        }
        content.unicodeScalars.append(scalar)
        runs[current].length += scalar.utf16.count
        atStart = false
      }
    }
    joined = content
  }

  func attributed(_ style: NSParagraphStyle, _ fallback: Any, _ dark: Bool) -> NSAttributedString? {
    guard let joined else { return nil }
    let result = NSMutableAttributedString(string: joined)
    var start = 0
    for run in runs where run.length > 0 {
      var attrs = macTextDecoration(run.decoration)
      attrs[.paragraphStyle] = style
      attrs[.font] = run.font
      if run.spacing != 0 { attrs[.kern] = CGFloat(run.spacing) }
      attrs[.foregroundColor] = (dark ? run.dark : run.light).map(packedNSColor) ?? fallback
      if macosHasHrefs, let link = run.link { attrs[Self.linkKey] = link }
      result.setAttributes(attrs, range: NSRange(location: start, length: run.length))
      start += run.length
    }
    return result
  }

  var hasLinks: Bool { runs.contains { $0.link != nil } }
  static let linkKey = NSAttributedString.Key("MacInlineLink")
}
