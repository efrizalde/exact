let macosHasTypography = false
let macCoreOffMain = true
func macWhitespaceIsNowrap(_ w: UInt32) -> Bool { w == 1 }
func macWhitespaceWraps(_ w: UInt32) -> Bool { w == 0 || w == 3 }
func macWhitespaceIsPre(_ w: UInt32) -> Bool { w == 2 }
func macWhitespaceIsPreLine(_ w: UInt32) -> Bool { w == 3 }
func macTextDecoration(_ d: UInt32) -> [NSAttributedString.Key: Any] { [:] }
func resolveMacCustomFont(
  _ s: UnsafeMutableRawPointer?, _ f: UInt32, _ sz: CGFloat, _ w: UInt32, _ sl: UInt32, _ n: UInt32
) -> NSFont? { nil }

struct MacBackground {
  mutating func reset() {}
  func painted(_ layer: CALayer) {}
}
struct MacInlineRuns: Hashable {
  var joined: String? { nil }
  func attributed(_ style: NSParagraphStyle, _ color: Any, _ dark: Bool) -> NSAttributedString? {
    nil
  }
}
struct MacInlineHits {
  func link(in view: SceneTextView, at point: NSPoint) -> SceneLinkTextView? { nil }
}
enum MacParagraph {
  static func reader(_ view: SceneTextView) -> NSTextView? { nil }
  static func display(_ reader: NSTextView, _ text: NSAttributedString) {}
}
class SceneControlView: SceneLayerNode {
  func resetForRecycle(newId: UInt32) {}
}

final class SceneScrollView: NSScrollView {
  var deferredDisplays: NSHashTable<NSView>?
  var preparedBand = CGRect.null
  var rowImages: MacRowImages?
  var isLiveScrolling = false {
    didSet { rowImages?.active = isLiveScrolling }
  }
}

extension MacRowImages {
  fileprivate var pendingTrim: Timer? { trim }
}

private func imageBytes(_ img: CGImage) -> Data {
  let w = img.width
  let h = img.height
  let ctx = CGContext(
    data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4,
    space: CGColorSpaceCreateDeviceRGB(),
    bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
  ctx.draw(img, in: CGRect(x: 0, y: 0, width: w, height: h))
  return Data(bytes: ctx.data!, count: w * h * 4)
}

@MainActor private func runChecks() {
  _ = NSApplication.shared
  let space = CGColorSpaceCreateDeviceRGB()
  let ink = NSColor.black.cgColor
  let labelView = SceneTextView(frame: NSRect(x: 0, y: 0, width: 120, height: 24))

  func makeLabel(_ text: String) -> MacLabel {
    labelView.configure(
      text: text, font: .systemFont(ofSize: 13), lightInk: 0, darkInk: 0, hasInk: false,
      alignment: .left, decoration: 0, spacing: 0, lineHeight: nil, clamp: 1, ellipsis: false,
      whitespace: 0)
    return labelView.label!
  }

  func drawBitmap(_ rows: Int) -> CGImage? {
    CGContext(
      data: nil, width: 64, height: rows, bitsPerComponent: 8, bytesPerRow: 512, space: space,
      bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)?.makeImage()
  }

  let cache = MacRowImages(active: true)
  let label = makeLabel("row")
  var draws = 0
  func lookup(_ images: MacRowImages) -> CGImage? {
    images.image(label, ink, CGSize(width: 64, height: 64), 2, space) {
      draws += 1
      return drawBitmap(64)
    }
  }
  let first = lookup(cache)
  precondition(first != nil && cache.bytes == 64 * 512 && cache.pendingTrim == nil)
  precondition(lookup(cache) === first && draws == 1)
  cache.active = false
  let cancelled = cache.pendingTrim!
  cache.active = true
  precondition(!cancelled.isValid && cache.pendingTrim == nil)
  cancelled.fire()
  precondition(lookup(cache) === first && draws == 1)

  cache.active = false
  let trim = cache.pendingTrim!
  trim.fireDate = .distantPast
  precondition(lookup(cache) === first && cache.pendingTrim === trim)
  precondition(trim.fireDate > Date.distantPast, "a hit must postpone eviction")
  trim.fire()
  precondition(cache.bytes == 0 && cache.pendingTrim == nil && !trim.isValid)
  precondition(lookup(cache) !== first && draws == 2)
  cache.pendingTrim!.fire()
  precondition(cache.bytes == 0)

  var ephemeral: MacRowImages? = MacRowImages()
  _ = lookup(ephemeral!)
  let pending = ephemeral!.pendingTrim!
  ephemeral = nil
  precondition(!pending.isValid, "the timer must not retain its cache")

  let window = DrawingWindow(
    contentRect: NSRect(x: 0, y: 0, width: 200, height: 80),
    styleMask: .borderless, backing: .buffered, defer: false)
  let scroll = SceneScrollView(frame: NSRect(x: 0, y: 0, width: 200, height: 80))
  let doc = NSView(frame: NSRect(x: 0, y: 0, width: 200, height: 80))
  scroll.documentView = doc
  window.contentView = scroll
  window.appearance = NSAppearance(named: .aqua)
  window.scale = 1

  let text = SceneTextView(frame: NSRect(x: 0, y: 0, width: 140, height: 28))
  func configureText(_ paint: ExactScenePaint? = nil) {
    text.configure(
      text: "Exact Idle RAM", font: .systemFont(ofSize: 14),
      lightInk: 0x1122_33ff, darkInk: 0xeeee_eeff, hasInk: true,
      alignment: .left, decoration: 0, spacing: 0, lineHeight: nil, clamp: 1, ellipsis: false,
      whitespace: 0, paint: paint)
    text.updateLayer()
  }
  scroll.isLiveScrolling = true
  doc.addSubview(text)
  configureText()
  precondition(scroll.rowImages?.active == true && scroll.rowImages?.pendingTrim == nil)
  scroll.isLiveScrolling = false
  let img1x = text.layer!.contents as! CGImage
  let pixels1x = imageBytes(img1x)
  precondition(pixels1x.contains { $0 != 0 }, "1x text must render visible glyphs")

  scroll.rowImages!.pendingTrim!.fire()
  precondition(scroll.rowImages!.bytes == 0)
  // Evicting the shared cache must leave the mounted image intact.
  text.updateLayer()
  precondition(text.layer!.contents as AnyObject? === img1x, "unchanged text re-rendered")

  // A snapshot must draw a deferred row even after the shared image has gone.
  text.setFrameOrigin(NSPoint(x: 0, y: 1000))
  text.viewDidChangeEffectiveAppearance()
  text.updateLayer()
  precondition(text.layer?.contents == nil, "deferred label kept its previous pixels")
  text.updateLayer(allowDefer: false)
  precondition(imageBytes(text.layer!.contents as! CGImage) == pixels1x)
  text.setFrameOrigin(.zero)

  // Box paint color change preserves the existing glyph CGImage.
  var paint = ExactScenePaint()
  paint.bottom = 1
  paint.bottom_light = 0xff00_00ff
  paint.bottom_dark = 0xff00_00ff
  configureText(paint)
  let paintedGlyphs = text.layer!.contents as! CGImage
  paint.bottom_light = 0x00ff_00ff
  configureText(paint)
  precondition(
    text.layer!.contents as AnyObject? === paintedGlyphs, "paint-only update replaced glyphs")

  // Backing scale change 1x -> 2x produces a 2x-wide CGImage.
  configureText()
  let light1x = text.layer!.contents as! CGImage
  window.scale = 2
  text.viewDidChangeBackingProperties()
  text.updateLayer()
  let light2x = text.layer!.contents as! CGImage
  precondition(light2x.width >= light1x.width * 2 - 2 && light2x.height == light1x.height * 2)

  // Appearance change aqua -> darkAqua updates glyph pixels.
  let lightPixels = imageBytes(light2x)
  window.appearance = NSAppearance(named: .darkAqua)
  text.viewDidChangeEffectiveAppearance()
  text.updateLayer()
  let dark2x = text.layer!.contents as! CGImage
  precondition(imageBytes(dark2x) != lightPixels, "dark appearance did not redraw ink")

  // Reattaching after eviction must draw identical pixels.
  let darkPixels = imageBytes(dark2x)
  scroll.rowImages!.pendingTrim!.fire()
  text.removeFromSuperview()
  precondition(text.layer?.contents == nil, "detached SceneTextView retained layer.contents")
  doc.addSubview(text)
  text.updateLayer()
  let reattached = text.layer!.contents as! CGImage
  precondition(imageBytes(reattached) == darkPixels, "reattached text pixels differed")

  text.resetForRecycle()
  precondition(text.layer?.contents == nil)

  let images = scroll.rowImages!
  precondition(images.bytes > 0)
  scroll.isLiveScrolling = true
  precondition(images.pendingTrim == nil)
  scroll.isLiveScrolling = false
  images.pendingTrim!.fire()
  precondition(images.bytes == 0)
}

MainActor.assumeIsolated { runChecks() }
