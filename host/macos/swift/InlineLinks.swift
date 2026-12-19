import AppKit

// Recycled labels can share a bitmap. Keep link geometry with the receiving view.
struct MacInlineHits {
  private var size = CGSize.zero
  private var fragments: [(CGRect, UInt32)] = []

  @MainActor mutating func layout(_ view: SceneTextView) -> [(CGRect, UInt32)] {
    guard size != view.bounds.size else { return fragments }
    size = view.bounds.size
    fragments.removeAll(keepingCapacity: true)
    guard let label = view.label, label.runs.hasLinks else { return [] }
    let (lines, origins) = view.textLines(label, view.readerText(label))
    for (line, origin) in zip(lines, origins) {
      for run in CTLineGetGlyphRuns(line) as! [CTRun] where CTRunGetGlyphCount(run) > 0 {
        let attrs = CTRunGetAttributes(run) as NSDictionary
        guard let id = attrs[MacInlineRuns.linkKey] as? UInt32 else { continue }
        var start = CGPoint.zero
        CTRunGetPositions(run, CFRange(location: 0, length: 1), &start)
        var ascent: CGFloat = 0
        var descent: CGFloat = 0
        let width = CTRunGetTypographicBounds(run, CFRange(), &ascent, &descent, nil)
        let rect = CGRect(
          x: origin.x + start.x, y: origin.y - ascent, width: width, height: ascent + descent)
        fragments.append((rect.intersection(view.bounds), id))
      }
    }
    return fragments
  }

  @MainActor mutating func link(in view: SceneTextView, at point: NSPoint) -> SceneLinkTextView? {
    guard view.label?.runs.joined != nil, !view.isHidden, view.frame.contains(point)
    else { return nil }
    let local = view.convert(point, from: view.superview)
    guard let (_, id) = layout(view).first(where: { $0.0.contains(local) }) else { return nil }
    var stack = view.subviews
    while let child = stack.popLast() {
      if let link = child as? SceneLinkTextView, link.nodeId == id {
        return link.isDisabled || link.pointerEventsNone || link.isHiddenOrHasHiddenAncestor
          ? nil : link
      }
      stack.append(contentsOf: child.subviews)
    }
    return nil
  }
}

extension SceneLinkTextView {
  override func accessibilityFrame() -> NSRect {
    guard bounds.isEmpty, let window, !isHiddenOrHasHiddenAncestor else {
      return super.accessibilityFrame()
    }
    var parent = superview
    while let view = parent as? SceneTextView {
      let rect = view.inlineHits.layout(view).reduce(CGRect.null) { frame, run in
        run.1 == nodeId ? frame.union(run.0) : frame
      }
      if !rect.isNull { return window.convertToScreen(view.convert(rect, to: nil)) }
      parent = view.superview
    }
    return super.accessibilityFrame()
  }
}

extension SceneTextView {
  override func accessibilityChildrenInNavigationOrder() -> [NSAccessibilityElementProtocol]? {
    // Sorting by frame moves zero-size text siblings ahead of their link.
    guard label?.runs.hasLinks == true else {
      return super.accessibilityChildrenInNavigationOrder()
    }
    return accessibilityChildren() as? [NSAccessibilityElementProtocol]
  }
}
