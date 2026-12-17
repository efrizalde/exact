import UIKit

@MainActor
func paragraphOwner(_ host: SessionView, _ id: UInt32) -> Bool {
  guard let snapshot = host.snapshot else { return false }
  return !paragraphChildren(snapshot, id).isEmpty
}

@MainActor
private func paragraphChildren(_ snapshot: Snapshot, _ id: UInt32) -> [UInt32] {
  guard snapshot.node(id)?.kind == SceneKind.text.rawValue else { return [] }
  let children = snapshot.children(id)
  if !children.isEmpty && snapshot.node(snapshot.parent(id))?.kind == SceneKind.text.rawValue {
    // A nested link has its own accessible control and title.
    #if HREFS
      if snapshot.row(id, .href) as ExactSceneHref? != nil { return children }
    #endif
    return []
  }
  return children
}

@MainActor
func spokenByParagraph(_ host: SessionView, _ id: UInt32, _ automation: Bool) -> Bool {
  guard let snapshot = host.snapshot, host.views[id] is UILabel,
    snapshot.role(id) == .text, !(automation && host.testIdentifier(id) != nil)
  else { return false }
  var parent = snapshot.parent(id)
  while let at = UInt32(exactly: parent), snapshot.node(at)?.kind == SceneKind.text.rawValue {
    let next = snapshot.parent(at)
    let role = snapshot.role(at)
    if (role != .none && role != .text) || snapshot.node(next)?.kind != SceneKind.text.rawValue {
      return host.views[at]?.isAccessibilityElement == true
    }
    parent = next
  }
  return false
}

// Read the committed scene. Sibling labels can still hold the preceding revision.
@MainActor
func inlineParagraph(
  _ host: SessionView, _ id: UInt32, _ label: UILabel, _ height: CGFloat?,
  _ direction: NSWritingDirection, _ hyphenate: Bool, _ white: UInt32
) -> NSAttributedString? {
  guard let snapshot = host.snapshot else { return nil }
  let children = paragraphChildren(snapshot, id)
  guard !children.isEmpty else { return nil }
  func isLink(_ node: UInt32) -> Bool {
    #if HREFS
      return snapshot.row(node, .href) as ExactSceneHref? != nil
    #else
      return false
    #endif
  }
  func ink(_ child: UInt32, _ linked: Bool) -> UIColor {
    #if HREFS
      if linked {
        let run: ExactSceneTextColour? = snapshot.row(child, .textcolour)
        return run.map { host.packedControlColour($0.light, $0.dark) } ?? .link
      }
    #endif
    #if APPEARANCE
      return host.labelInk(snapshot.row(child, .textcolour))
    #else
      return .label
    #endif
  }
  let content = NSMutableAttributedString(string: "")
  var spoken: String?
  let ownerIsLink = isLink(id)
  var stack = children.reversed().map { ($0, true, ownerIsLink) }
  while let (child, include, parentIsLink) = stack.popLast() {
    guard let node = snapshot.node(child), node.kind == SceneKind.text.rawValue else { continue }
    let linked = parentIsLink || isLink(child)
    var speak = include
    if speak {
      var hidden = node.flags & SceneFlag.authoredInert != 0
      #if ACCESSIBILITY
        hidden = hidden || host.accessState(child) & SceneState.hidden != 0
      #endif
      if hidden || exact_snapshot_row(snapshot.raw, SceneTable.label.rawValue, UInt64(child)) != nil
      {
        // Copy the prefix only when the accessible text diverges from the visible runs.
        if spoken == nil { spoken = content.string }
        if !hidden { spoken?.append(snapshot.name(child)) }
        speak = false
      }
    }
    let nested = snapshot.children(child)
    if !nested.isEmpty {
      for run in nested.reversed() { stack.append((run, speak, linked)) }
      continue
    }
    let text = snapshot.text(child)
    if speak { spoken?.append(text) }
    if text.isEmpty { continue }
    let run = host.textStyle(child)
    var attributes = lineAttributes(
      host.platformFont(child), height, label.textAlignment, label.lineBreakMode,
      CGFloat(run?.spacing ?? 0), direction, hyphenate: hyphenate)
    attributes.merge(textDecoration(run?.decoration ?? 0)) { _, new in new }
    attributes[.foregroundColor] = ink(child, linked)
    #if APPEARANCE
      if let paint: ExactScenePaint = snapshot.row(child, .paint) {
        attributes[.backgroundColor] =
          host.packedColour(paint.background_light, paint.background_dark)
      }
    #endif
    content.append(NSAttributedString(string: text, attributes: attributes))
  }
  let final = paragraphText(content, white)
  if let owner = host.views[id], snapshot.role(id) != .none,
    exact_snapshot_row(snapshot.raw, SceneTable.label.rawValue, UInt64(id)) == nil
  {
    host.accessCustom.insert(id)
    owner.accessibilityLabel =
      spoken.map {
        paragraphText(NSAttributedString(string: $0), white).string
      } ?? final.string
  }
  return final
}
