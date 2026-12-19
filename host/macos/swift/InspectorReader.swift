// A sheet can be sized to the whole window before the split gets its column.
// Keep only travel that AppKit removed from the named inspector list.
struct MacInspectorReader {
  private var held:
    (route: UInt32, visit: UInt64, generation: UInt32, distance: CGFloat, expected: CGFloat)?

  // The clip can lose travel at either edge without a change in pane size.
  @MainActor mutating func beforeInsetChange(
    _ scroll: SceneScrollView, to inset: NSEdgeInsets? = nil
  ) {
    guard held == nil, !scroll.isLiveScrolling else { return }
    let clip = scroll.contentView
    let current = clip.contentInsets
    guard current.top > 0 || current.bottom > 0 else { return }
    let next = inset ?? scroll.safeAreaInsets
    let loss = (current.top + current.bottom) - (next.top + next.bottom)
    if loss > 0, clip.scrollPosition.y + loss >= clip.scrollRange.height {
      _ = beforeResize(scroll)
    }
  }

  @MainActor mutating func beforeResize(_ scroll: SceneScrollView, leaving: Bool = false)
    -> CGFloat?
  {
    let prior = held
    held = nil
    let clip = scroll.contentView
    let distance = clip.scrollPosition.y
    guard !scroll.isLiveScrolling, prior != nil || distance > 0,
      let snapshot = scroll.host?.snapshot,
      let entry = snapshot.entries.first(where: { entry in
        guard entry.presentation == ScenePresentation.inspector.rawValue || entry.modal_group != 0,
          let chrome: ExactSceneChrome = snapshot.row(entry.node, .chrome)
        else { return false }
        return chrome.scroll == scroll.nodeId
      }),
      let generation = snapshot.node(scroll.nodeId)?.generation
    else { return nil }
    let limit = clip.scrollRange.height
    let saved = prior.flatMap { reader in
      reader.visit == entry.visit && reader.generation == generation
        && abs(distance - min(reader.expected, limit)) < 0.5 ? reader.distance : nil
    }
    guard leaving || entry.presentation == ScenePresentation.inspector.rawValue else {
      return saved
    }
    let y = saved ?? min(distance, limit)
    guard y > 0 else { return saved }
    held = (entry.node, entry.visit, generation, y, min(distance, limit))
    // Placement can still count both native clearance and new padding.
    // Keep the current row until navigation supplies the final range.
    return saved == nil ? nil : distance
  }

  @MainActor mutating func afterResize(_ clip: NSClipView, shift: CGFloat) -> CGFloat? {
    held?.distance += shift
    guard let held else { return nil }
    let y = clip.scrollPosition.y
    if held.distance <= clip.scrollRange.height + 0.5 && abs(y - held.distance) < 0.5 {
      self.held = nil
      return nil
    }
    self.held?.expected = y
    return y
  }

  // An inset can expose travel without a width change. AppKit can keep the
  // old origin or constrain it to the new end. Any other position is a move.
  @MainActor mutating func recover(_ scroll: SceneScrollView, from previous: CGFloat? = nil)
    -> CGFloat?
  {
    guard let held else { return nil }
    let clip = scroll.contentView
    let limit = clip.scrollRange.height
    let next = min(limit, held.distance)
    guard previous != nil || next != held.expected else { return nil }
    let y = previous ?? clip.scrollPosition.y
    guard abs(y - held.expected) < 0.5 || abs(y - limit) < 0.5 else {
      self.held = nil
      return nil
    }
    // A larger bottom inset can arrive before the pane sheds its old
    // top inset. The extra travel between those samples is temporary.
    if next > held.expected, scroll.host?.routeOwners.topInsetChanged(held.route) == true {
      return held.expected
    }
    self.held?.expected = next
    return next
  }
}

// Removing the pane can withdraw its safe area before the sheet gets a width.
@MainActor func saveMacInspectorReader(_ host: SessionView, _ id: ExactContentOwnerId) {
  guard let snapshot = host.snapshot, snapshot.node(id.node)?.generation == id.generation,
    let chrome: ExactSceneChrome = snapshot.row(id.node, .chrome),
    let scroll = host.views[chrome.scroll] as? SceneScrollView
  else { return }
  _ = scroll.inspectorReader.beforeResize(scroll, leaving: true)
}
