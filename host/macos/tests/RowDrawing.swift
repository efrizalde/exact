import AppKit

protocol MacAccessibilityLeaf: AnyObject {
  var axHidden: Bool { get set }
}

private final class DrawingWindow: NSWindow {
  var scale: CGFloat = 1
  override var backingScaleFactor: CGFloat { scale }
}

final class SessionView: NSView {
  let font = NSFont.systemFont(ofSize: 14)
  var session: UnsafeMutableRawPointer? { Unmanaged.passUnretained(font).toOpaque() }
}

final class SceneBoxView: NSView {
  let isPressable = false
  let isDisabled = false
}

func macTier2FontRef(_ session: UnsafeMutableRawPointer, _: UInt32, _: UInt32) -> UnsafeRawPointer?
{
  UnsafeRawPointer(session)
}

extension MacVectorStore {
  func installIcon() {
    let path = CGPath(ellipseIn: CGRect(x: 2, y: 3, width: 11, height: 8), transform: nil)
    var shape = VectorShape(path: path, fill: .row(0))
    shape.stroke = .color(0x2345_67ff, 0xabcd_efbb)
    let icon = VectorRecord(
      viewBox: CGRect(x: 0, y: 0, width: 16, height: 16), align: (1, 1), slice: false,
      nodes: [VectorNode(opacity: 1, shape: shape)], rows: [(1, 0)])
    records[1] = (1, icon)
    records[2] = records[1]
  }
}

private func pixels(_ view: NSView, scale: CGFloat) -> Data {
  let w = Int(view.bounds.width * scale)
  let h = Int(view.bounds.height * scale)
  let ctx = CGContext(
    data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4,
    space: CGColorSpaceCreateDeviceRGB(),
    bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
  ctx.translateBy(x: 0, y: CGFloat(h))
  ctx.scaleBy(x: scale, y: -scale)
  if let glyph = view as? MacGlyphTextView {
    NSGraphicsContext.saveGraphicsState()
    NSGraphicsContext.current = NSGraphicsContext(cgContext: ctx, flipped: true)
    view.effectiveAppearance.performAsCurrentDrawingAppearance { glyph.draw(view.bounds) }
    NSGraphicsContext.restoreGraphicsState()
  } else {
    view.layer!.render(in: ctx)
  }
  let result = Data(bytes: ctx.data!, count: h * w * 4)
  precondition(result.contains { $0 != 0 })
  return result
}

private func glyphWire(_ font: CTFont) -> String {
  var letter = UniChar(65)
  var glyph = CGGlyph()
  precondition(CTFontGetGlyphsForCharacters(font, &letter, &glyph, 1))
  var data = Data("EXGL".utf8)
  func put<T>(_ value: T) { withUnsafeBytes(of: value) { data.append(contentsOf: $0) } }
  put(UInt16(2))
  put(UInt16(0))
  put(UInt32(1))
  put(UInt32(1))
  put(UInt8(letter))
  for value: Float in [0, 0, 16, 10, 22] { put(value) }
  put(UInt32(1))
  put(UInt32(0))
  put(Float(14))
  put(UInt32(1))
  put(glyph)
  for value: Float in [1.25, 16, 10] { put(value) }
  put(UInt32(0))
  put(UInt32(1))
  return data.base64EncodedString()
}

private func checkDrawing() {
  _ = NSApplication.shared
  let frame = NSMakeRect(0, 0, 24, 24)
  let window = DrawingWindow(
    contentRect: frame, styleMask: .borderless, backing: .buffered, defer: false)
  let host = SessionView(frame: frame)
  window.contentView = host
  let store = MacVectorStore()
  store.installIcon()
  let a = SceneVectorView(nodeId: 1, frame: frame)
  let b = SceneVectorView(nodeId: 2, frame: frame)
  let live = SceneVectorView(nodeId: 3, frame: frame)
  let glyph = MacGlyphTextView(frame: frame)
  let wire = glyphWire(host.font)
  for v in [a, b, live, glyph] { host.addSubview(v) }
  func configure(_ v: SceneVectorView, _ color: UInt32?, dark: UInt32 = 0xfedc_baff) {
    v.configure(
      site: v === b ? 2 : 1, store: store, currentLight: 0, currentDark: 0,
      hasCurrent: v !== live, label: "Circle"
    ) { _, _, _ in color.map { ($0, dark) } }
  }
  func apply(_ v: MacGlyphTextView) {
    v.apply(wire: wire, lightInk: 0x1122_33ff, darkInk: 0xeeee_eeff, hasInk: true, host: host)
  }
  func image(_ v: SceneVectorView) -> CGImage {
    v.layer!.contents as! CGImage
  }
  for scale: CGFloat in [1, 2] {
    window.scale = scale
    for v in [a, b, live, glyph] { v.viewDidChangeBackingProperties() }
    for name: NSAppearance.Name in [.aqua, .darkAqua] {
      host.appearance = NSAppearance(named: name)
      for v in [a, b, live] { configure(v, 0x9988_77ff) }
      let shared = image(a)
      precondition(shared === image(b) && shared.width == Int(24 * scale))
      a.isHidden = true
      precondition(a.layer!.contents == nil && a.layer!.sublayers?.isEmpty != false)
      a.isHidden = false
      precondition(image(a) === shared, "revealed icon missed the shared image")
      let original = pixels(live, scale: scale)
      precondition(original == pixels(b, scale: scale))
      configure(b, 0xabcd_efff)
      configure(live, 0xabcd_efff)
      precondition(pixels(live, scale: scale) == pixels(b, scale: scale))
      precondition((shared === image(b)) == (name == .darkAqua))
      configure(live, 0, dark: 0)
      let clear = pixels(live, scale: scale)
      configure(live, nil)
      let shape = live.layer!.sublayers!.first!.sublayers!.first as! CAShapeLayer
      precondition(
        shape.fillColor == macLabelInk(host.appearance!), "an inherited row uses label ink")
      precondition(pixels(live, scale: scale) != clear, "transparent paint stays clear")
      apply(glyph)
      let text = pixels(glyph, scale: scale)
      glyph.displayIfNeeded()
      glyph.resetForRecycle(keeping: wire)
      apply(glyph)
      precondition(!glyph.layer!.needsDisplay() && text == pixels(glyph, scale: scale))
      glyph.selectAll(nil)
      precondition(glyph.layer!.needsDisplay() && text != pixels(glyph, scale: scale))
      glyph.displayIfNeeded()
      glyph.resetForRecycle(keeping: wire)
      precondition(glyph.selectedRange == nil && glyph.layer!.needsDisplay())
      precondition(text == pixels(glyph, scale: scale))
      glyph.resetForRecycle(keeping: "")
      precondition(glyph.decodedLines.isEmpty)
    }
  }
  host.appearance = NSAppearance(named: .aqua)
  for i: UInt32 in 1...80 { configure(b, (i << 24) | 255) }
  MainActor.assumeIsolated { precondition(store.images.count <= 32) }
  configure(a, 0x9988_77ff)
  let held = image(a)
  configure(a, 0x9988_77ff)
  precondition(image(a) === held)
  window.scale = 1
  configure(a, 0x9988_77ff)
  precondition(image(a).width == 24)
  host.setBoundsSize(NSSize(width: 16, height: 16))
  a.needsDisplay = false
  a.layout()
  precondition(a.needsDisplay, "a zoomed vector needs a new raster at the same logical size")
  a.updateLayer()
  precondition(a.bounds.size == frame.size && image(a).width == 36)
  a.resetForRecycle(newId: 4)
  precondition(a.layer!.contents == nil)
}
checkDrawing()
