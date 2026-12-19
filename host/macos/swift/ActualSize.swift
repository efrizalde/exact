import AppKit

struct MacPageZoom {
  @inline(__always) var factor: CGFloat { 1 }
  @inline(__always) func insets(_ safe: NSEdgeInsets) -> NSEdgeInsets { safe }
}
@inline(__always) func macRasterScale(_ view: NSView, _ backing: CGFloat) -> CGFloat { backing }
@inline(__always) func applyMacPageZoom(_: NSView, _: UInt32, _: UInt32) {}
