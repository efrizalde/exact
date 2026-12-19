import UIKit

struct ExactSceneTextStyle {
  var weight: UInt32 = 0
  var slant: UInt32 = 0
  var numeric: UInt32 = 0
  var family: UInt32 = 0
  var alignment: UInt32 = 0
}

struct Snapshot {
  enum Table { case textstyle }
  var size: Float?
  var style: ExactSceneTextStyle?
  func font(_ id: UInt32) -> Float? { size }
  func row(_ id: UInt32, _ table: Table) -> ExactSceneTextStyle? { style }
}

@main
enum SearchFontProbe {
  @MainActor static func check() -> String? {
    let plain = Snapshot()
    let normal = UITextField()
    guard !preserveSearchFont(normal, plain, 1) else { return "ordinary field" }
    let first = UISearchBar()
    let second = UISearchBar()
    let field = first.searchTextField
    let next = second.searchTextField
    let original = field.font
    let scales = field.adjustsFontForContentSizeCategory
    let other = UIFont.monospacedSystemFont(ofSize: 21, weight: .medium)
    next.font = other
    next.adjustsFontForContentSizeCategory = false
    guard preserveSearchFont(field, plain, 1) else { return "native default" }
    guard preserveSearchFont(field, Snapshot(style: .init(alignment: 2)), 1) else {
      return "alignment alone"
    }
    let face = UIFont.boldSystemFont(ofSize: 26)
    for scene in [
      Snapshot(size: 19), Snapshot(style: .init(weight: 600)), Snapshot(style: .init(slant: 1)),
      Snapshot(style: .init(numeric: 1)), Snapshot(style: .init(family: 3)),
    ] {
      guard !preserveSearchFont(field, scene, 1) else { return "authored face" }
      field.font = face
      field.adjustsFontForContentSizeCategory = !scales
    }
    guard !preserveSearchFont(next, Snapshot(size: 20), 1) else { return "replacement" }
    next.font = face
    next.adjustsFontForContentSizeCategory = true
    guard preserveSearchFont(field, plain, 1), field.font == original,
      field.adjustsFontForContentSizeCategory == scales
    else { return "restore first" }
    guard preserveSearchFont(next, plain, 1), next.font == other,
      !next.adjustsFontForContentSizeCategory
    else { return "restore replacement" }
    field.font = other
    guard preserveSearchFont(field, plain, 1), field.font == other else { return "live change" }
    for scalesDuringOverride in [false, true] {
      let bar = UISearchBar()
      let editor = bar.searchTextField
      editor.traitOverrides.preferredContentSizeCategory = .large
      editor.updateTraitsIfNeeded()
      editor.font = .preferredFont(forTextStyle: .body, compatibleWith: editor.traitCollection)
      editor.adjustsFontForContentSizeCategory = true
      let styled = scalesDuringOverride ? Snapshot(style: .init(weight: 600)) : Snapshot(size: 19)
      guard !preserveSearchFont(editor, styled, 1) else { return "override" }
      editor.adjustsFontForContentSizeCategory = scalesDuringOverride
      editor.font = face
      editor.traitOverrides.preferredContentSizeCategory = .extraExtraLarge
      editor.updateTraitsIfNeeded()
      let current = UIFont.preferredFont(
        forTextStyle: .body, compatibleWith: editor.traitCollection)
      guard preserveSearchFont(editor, plain, 1), editor.font == current else {
        return "restore current size"
      }
    }
    return nil
  }

  @MainActor static func main() {
    if let error = check() {
      fputs("FAIL: \(error)\n", stderr)
      exit(2)
    }
    print("Search fonts passed")
  }
}
