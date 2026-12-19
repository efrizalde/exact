extension ScrollPositionWrites {
  @MainActor func apply(_ host: SessionView, _ revision: Revision, _ touched: Set<UInt32>) {
    guard let snapshot = host.snapshot else { return }
    for row in writes {
      guard let scroll = host.views[row.node] as? SceneScrollView,
        let generation = snapshot.node(row.node)?.generation
      else { continue }
      let pending = host.deferredWrites[scroll]
      let held = pending.flatMap { $0.generation == generation ? $0.axes : nil }
      let axes = row.axes | (held ?? 0)
      if scroll.isLiveScrolling || snapshot.inert(row.node) {
        host.deferredWrites.hold(scroll, generation: generation, axes: axes)
      } else {
        if pending != nil { host.deferredWrites.remove(scroll) }
        Self.move(scroll, axes)
        if held != nil { scroll.reportResumedClip() }
      }
    }
    // A split can uncover an unchanged scroller without placing it again.
    guard let pending = host.deferredWrites.views, pending.count > 0 else { return }
    let entriesChanged = revision.header.tables & (1 << SceneTable.entry.rawValue) != 0
    for case let scroll as SceneScrollView in pending.keyEnumerator().allObjects
    where entriesChanged || revision.header.whole != 0 || touched.contains(scroll.nodeId) {
      host.deferredWrites.resume(scroll)
    }
  }

  @MainActor static func move(_ scroll: SceneScrollView, _ axes: UInt32) {
    guard let host = scroll.host,
      var row: ExactSceneScrollPosition = host.snapshot?.row(scroll.nodeId, .scrollposition)
    else { return }
    row.axes &= axes
    if row.axes & 1 != 0 { scroll.stripReader.cancel() }
    let clip = scroll.contentView
    let range = clip.scrollRange
    var next = row.target(from: clip.bounds.origin, in: range)
    if row.axes & 2 != 0 {
      // A new top supersedes the saved row even when the whole inspector fits.
      scroll.inspectorReader = MacInspectorReader()
      let scale =
        scroll.window.map { macRasterScale(scroll, $0.backingScaleFactor) } ?? host.textScale
      next.y = scroll.requestedTop(next.y, in: range, scale: scale)
    }
    guard next != clip.bounds.origin else { return }
    scroll.moveClip(to: next)
    host.scrollReports.needsFlushAfterDrain = true
  }
}
