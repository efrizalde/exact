import AppKit

extension NSEvent {
  // Offscreen windows can receive events with only a window number.
  func belongs(to receiver: NSWindow) -> Bool {
    window === receiver || (window == nil && windowNumber == receiver.windowNumber)
  }
}

extension NSView {
  fileprivate func windowHit(at point: NSPoint) -> NSView? {
    guard let window, var root = window.contentView else { return nil }
    // AppKit updates the layout rect before the newly attached toolbar can take hits.
    if window.toolbar?.isVisible == true, !window.contentLayoutRect.contains(point) { return nil }
    // hitTest takes a point in the receiver's parent, here the window.
    while let parent = root.superview { root = parent }
    return root.hitTest(point)
  }
}

extension SessionView {
  func contentHit(at point: NSPoint) -> NSView? {
    let root = pointerRoot
    guard root.bounds.contains(root.convert(point, from: nil)), let hit = root.windowHit(at: point),
      hit.isDescendant(of: root)
    else { return nil }
    return hit
  }
}

extension SceneBoxView {
  func acceptsPointerPress(at point: NSPoint) -> Bool {
    guard !isDisabled, !pointerEventsNone else { return false }
    var hit = windowHit(at: point)
    // An inline link owns the paragraph fragments that hit it, even with an empty frame.
    if hit === self && bounds.isEmpty { return true }
    guard expandedHitBounds.contains(convert(point, from: nil)) else { return false }
    while let child = hit, child !== self {
      if child is SceneControlView || child is NSControl { return false }
      hit = child.superview
    }
    return hit === self
  }
}
