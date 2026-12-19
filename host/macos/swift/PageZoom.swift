import AppKit

struct MacPageZoom {
  var low: UInt32 = 0
  var factor: CGFloat = 1
  func logical(_ size: CGSize) -> CGSize {
    CGSize(width: size.width / factor, height: size.height / factor)
  }
  func points(_ size: CGSize) -> CGSize {
    CGSize(width: size.width * factor, height: size.height * factor)
  }
  // AppKit reports the title bar in window points even on a scaled content view.
  func insets(_ safe: NSEdgeInsets) -> NSEdgeInsets {
    NSEdgeInsets(
      top: safe.top / factor, left: safe.left / factor,
      bottom: safe.bottom / factor, right: safe.right / factor)
  }
}

@MainActor func applyMacPageZoom(_ host: SessionView, _ kind: UInt32, _ word: UInt32) {
  if kind == 74 {
    host.pageZoom.low = word
    return
  }
  let next = CGFloat(Double(bitPattern: UInt64(word) << 32 | UInt64(host.pageZoom.low)))
  guard next.isFinite && next > 0 else {
    host.presentRefusal("Page zoom requires a positive finite factor")
    return
  }
  guard next != host.pageZoom.factor else { return }
  host.pageZoom.factor = next
  // Keep scroll offsets and native child frames in document coordinates.
  host.setBoundsSize(host.pageZoom.logical(host.frame.size))
  zoomMacPresentations(host)
  for view in host.views.values where view.window === host.window {
    view.needsDisplay = true
    view.needsLayout = true
    (view as? SceneLinkTextView)?.textView.needsDisplay = true
  }
  host.needsLayout = true
}

@MainActor func macRasterScale(_ view: NSView, _ backing: CGFloat) -> CGFloat {
  guard view.window != nil else { return backing }
  let unit = view.convert(NSSize(width: 1, height: 0), to: nil)
  return backing * hypot(unit.width, unit.height)
}
