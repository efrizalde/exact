MainActor.assumeIsolated {
  NSApplication.shared.setActivationPolicy(.accessory)
  let frame = NSMakeRect(100, 100, 600, 400)
  let window = NSWindow(
    contentRect: frame, styleMask: [.titled, .resizable], backing: .buffered, defer: false)
  let workerView = SessionView(frame: frame)
  window.contentView = workerView
  workerView.openingCover = true
  workerView.ready = true
  workerView.needsLayout = true
  workerView.verify(1)
  precondition(workerView.openings == 1)
  let point = workerView.convert(NSPoint(x: 150, y: workerView.safeAreaInsets.top / 2), to: nil)
  precondition(point.y > window.contentLayoutRect.maxY)
  precondition(workerView.superview?.hitTest(point) === workerView, "title bar blocked the page")
  window.contentView = nil
  window.styleMask.remove(.fullSizeContentView)
  let firstView = SessionView(frame: frame)
  window.contentView = firstView
  window.setFrame(window.frameRect(forContentRect: frame), display: false)
  firstView.ready = true
  firstView.needsLayout = true
  firstView.layoutSubtreeIfNeeded()
  precondition(
    firstView.openings == 1 && firstView.samples.last?.top == Float(firstView.safeAreaInsets.top))
  precondition(firstView.safeAreaInsets.top > 0)
  window.contentView = nil
  window.styleMask.remove(.fullSizeContentView)
  let view = SessionView(frame: frame)
  window.contentView = view
  view.autoresizingMask = [.width, .height]
  window.setFrame(window.frameRect(forContentRect: frame), display: false)
  view.additionalSafeAreaInsets = NSEdgeInsets(top: 0, left: 4, bottom: 0, right: 0)
  view.ready = true
  view.refused = true
  view.needsLayout = true
  view.layoutSubtreeIfNeeded()
  precondition(view.openings == 0)
  view.refused = false
  view.needsLayout = true
  view.layoutSubtreeIfNeeded()
  precondition(view.openings == 1)
  precondition(view.samples.count == 3 && view.samples[2].top > 0)
  view.samples.removeFirst(2)
  view.verify(1)
  let first = view.safeAreaInsets.top
  precondition(first > 0)
  window.toolbar = NSToolbar(identifier: "toolbar")
  view.verify(2)
  precondition(view.bounds.size == frame.size && view.safeAreaInsets.top > first)
  window.toolbar = nil
  view.verify(3)
  precondition(view.safeAreaInsets.top == first)
  view.additionalSafeAreaInsets = NSEdgeInsets(top: 3, left: 7, bottom: 33, right: 17)
  view.verify(4)
  view.needsLayout = true
  view.verify(4)
  precondition(view.fitChanges == 1)
  view.viewport.applied(view, view.raw, Revision(viewports: [1]))
  precondition(view.fitChanges == 1, "unchanged fit resampled sheets")
  view.cover = false
  view.viewport.applied(view, view.raw, Revision(viewports: [1]))
  precondition(view.fitChanges == 2)
  view.verify(5)
  precondition(!window.titlebarAppearsTransparent)
  precondition(view.safeAreaInsets.top == 3)
  view.refused = true
  view.additionalSafeAreaInsets = NSEdgeInsets()
  precondition(view.viewport.resize(view, view.raw) == -1)
  view.refused = false
  precondition(view.viewport.resize(view, view.raw) == 1)
  view.verify(7)
  precondition(view.refreshes == 0)
  view.additionalSafeAreaInsets = NSEdgeInsets(top: 12, left: 0, bottom: 0, right: 0)
  view.result = -2
  precondition(view.viewport.resize(view, view.raw) == 0 && view.refreshes == 0)
  view.result = 0
  precondition(view.viewport.resize(view, view.raw) == 0 && view.refreshes == 1)
  precondition(view.viewport.resize(view, view.raw) == 0 && view.refreshes == 1)
  precondition(view.openings == 1)

  // A resize and a zoom can preserve every logical dimension in the same layout.
  view.ready = false
  view.additionalSafeAreaInsets = .init()
  _ = view.viewport.resize(view, view.raw)
  let size = view.bounds.size
  let bits = Double(1.25).bitPattern
  applyMacPageZoom(view, 74, UInt32(truncatingIfNeeded: bits))
  applyMacPageZoom(view, 75, UInt32(bits >> 32))
  window.setContentSize(NSSize(width: size.width * 1.25, height: size.height * 1.25))
  _ = view.viewport.resize(view, view.raw)
  precondition(view.bounds.size == size)
  precondition(view.textScale == 1.25, "unchanged logical size skipped the new text scale")
}
