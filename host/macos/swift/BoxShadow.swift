import AppKit
import Foundation
import QuartzCore

/// Non-interactive layer-backed AppKit carrier for one outer `box-shadow` layer (`LLP 1258.003` D2).
/// Hosted as a sibling `NSView` directly behind its target view so both AppKit's live compositor
/// and `cacheDisplay` snapshots render multi-layer outer shadows unclipped by `overflow="hidden"`.
@MainActor
private final class MacOuterShadowView: NSView {
  var shadowColor: CGColor?
  var shadowOpacity: CGFloat = 0
  var shadowOffset: CGSize = .zero
  var shadowRadius: CGFloat = 0
  var shadowRect: CGRect = .zero
  var shadowCorner: CGFloat = 0

  override init(frame: NSRect) {
    super.init(frame: frame)
    wantsLayer = true
    layer?.masksToBounds = false
  }

  required init?(coder: NSCoder) {
    preconditionFailure("create MacOuterShadowView programmatically")
  }

  override var isFlipped: Bool { true }
  override func hitTest(_ point: NSPoint) -> NSView? { nil }

  override func draw(_ dirtyRect: NSRect) {
    guard shadowOpacity > 0, let color = shadowColor,
      let ctx = NSGraphicsContext.current?.cgContext,
      shadowRect.width > 0, shadowRect.height > 0
    else { return }
    ctx.saveGState()
    let drawColor = color.copy(alpha: shadowOpacity) ?? color
    // In a flipped AppKit `NSGraphicsContext`, `CGContext.setShadow` offset Y is in
    // default user-space (+Y upward), so `-shadowOffset.height` shifts downward cleanly.
    ctx.setShadow(
      offset: CGSize(width: shadowOffset.width, height: -shadowOffset.height),
      blur: shadowRadius * 2.0,
      color: drawColor)
    let path = CGPath(
      roundedRect: shadowRect, cornerWidth: shadowCorner, cornerHeight: shadowCorner,
      transform: nil)
    // Fill with an opaque caster inside `shadowRect` while clipping strictly OUTSIDE the box
    // (`outerClip` with even-odd rule) so CoreGraphics casts the full `shadowOpacity` outer shadow
    // (instead of multiplying `alpha * alpha`), and never paints over translucent targets.
    let outerClip = CGMutablePath()
    outerClip.addRect(bounds)
    outerClip.addPath(path)
    ctx.addPath(outerClip)
    ctx.clip(using: .evenOdd)
    ctx.addPath(path)
    ctx.setFillColor(color)
    ctx.fillPath()
    ctx.restoreGState()
  }
}

/// Opt-in macOS multi-layer & `inset` `box-shadow` presenter (`LLP 1258.003` D2, `P9`, `P12`).
///
/// Decodes `Table::BoxShadow` via schema-generated `ShadowWire.decode(...)`:
/// - Outer layers render as sibling `MacOuterShadowView`s placed directly behind the target view
///   inside its superview (so `masksToBounds` / corner-clip masks on the target never clip outer
///   shadows, and AppKit `cacheDisplay` captures them identically to live rendering), in reverse
///   authored order so layer 0 is topmost.
/// - Inset layers render inside the target view's layer above its background fill and below
///   borders/children, masked to the inner rounded rect via an even-odd inverse `CAShapeLayer`.
@MainActor
final class MacBoxShadowHost {
  private struct Carriers {
    var outer: [MacOuterShadowView] = []
    var inset: [CALayer] = []
  }

  private var entries: [UInt32: Carriers] = [:]

  /// Returns the ordered outer shadow carrier views owned by `id`, if any (`Applier` z-ordering).
  func outerCarriers(for id: UInt32) -> [NSView] {
    entries[id]?.outer ?? []
  }

  func sync(_ view: NSView, _ id: UInt32, _ snapshot: Snapshot, _ host: SessionView) {
    guard snapshot.row(id, .boxshadow) as ExactSceneBoxShadow? != nil else {
      retire(id)
      return
    }
    let wire = stringBytes {
      exact_snapshot_side_text(snapshot.raw, SceneTable.boxshadow.rawValue, UInt64(id), $0)
    }
    guard let parsed = ShadowWire.decode(wire), !parsed.isEmpty else {
      retire(id)
      return
    }
    let outerSpecs = parsed.filter { !$0.inset }
    let insetSpecs = parsed.filter { $0.inset }

    var entry = entries[id] ?? Carriers()
    while entry.outer.count > outerSpecs.count {
      entry.outer.removeLast().removeFromSuperview()
    }
    while entry.outer.count < outerSpecs.count {
      entry.outer.append(MacOuterShadowView(frame: .zero))
    }
    while entry.inset.count > insetSpecs.count {
      entry.inset.removeLast().removeFromSuperlayer()
    }
    while entry.inset.count < insetSpecs.count {
      let l = CAShapeLayer()
      l.actions = macNoAnimActions
      entry.inset.append(l)
    }

    let paint: ExactScenePaint? = snapshot.row(id, .paint)
    let isDark = host.isDarkAppearance
    let targetLayer = view.layer
    let parentView = view.superview

    // Outer shadow carriers live as sibling `NSView`s directly behind `view` inside `parentView`
    // so `overflow="hidden"` (`masksToBounds = true`) on `view` never clips outer shadows.
    if let targetLayer, let parentView, !outerSpecs.isEmpty {
      let frame = view.frame
      for (idx, spec) in outerSpecs.reversed().enumerated() {
        let carrier = entry.outer[idx]
        if carrier.alphaValue != view.alphaValue { carrier.alphaValue = view.alphaValue }
        let spread = CGFloat(spec.spread)
        let blur = CGFloat(max(0, spec.blur))
        let ox = CGFloat(spec.offsetX)
        let oy = CGFloat(spec.offsetY)
        let pad = ceil(blur * 2.0 + max(0, spread) + max(abs(ox), abs(oy)) + 4.0)
        carrier.frame = frame.insetBy(dx: -pad, dy: -pad)
        let shadowRect = CGRect(x: pad, y: pad, width: frame.width, height: frame.height)
          .insetBy(dx: -spread, dy: -spread)
        let corner = maxCornerRadius(paint, for: shadowRect.size, spread: spread)
        let packed = isDark ? spec.darkRgba : spec.lightRgba
        let rgba = macPackedRGBA(packed)
        carrier.shadowColor = CGColor(srgbRed: rgba.r, green: rgba.g, blue: rgba.b, alpha: 1.0)
        carrier.shadowOpacity = rgba.a
        carrier.shadowOffset = CGSize(width: ox, height: oy)
        carrier.shadowRadius = blur * 0.5
        carrier.shadowRect = shadowRect
        carrier.shadowCorner = corner
        if let layer = carrier.layer {
          layer.actions = macNoAnimActions
          layer.zPosition = targetLayer.zPosition
          layer.backgroundColor = nil
          layer.masksToBounds = false
          layer.shadowOpacity = 0
          layer.shadowPath = nil
        }
        carrier.needsDisplay = true
        if carrier.superview !== parentView {
          parentView.addSubview(carrier, positioned: .below, relativeTo: view)
          // A shadow can join a fade already in flight.
          if let fade = targetLayer.animation(forKey: "exact.opacity") {
            carrier.layer?.add(fade, forKey: "exact.opacity")
          }
        } else if let targetIdx = parentView.subviews.firstIndex(where: { $0 === view }),
          let curIdx = parentView.subviews.firstIndex(where: { $0 === carrier }),
          curIdx > targetIdx
        {
          carrier.removeFromSuperview()
          parentView.addSubview(carrier, positioned: .below, relativeTo: view)
        }
      }
    } else {
      for v in entry.outer { v.removeFromSuperview() }
    }

    // Inset shadow carriers live inside `view.layer`, clipped to the inner rounded rect via an
    // even-odd inverse `CGPath` so shadow casts inward without spilling outside the box.
    if let targetLayer, !insetSpecs.isEmpty {
      let localBounds = CGRect(origin: .zero, size: view.bounds.size)
      let baseCorner = maxCornerRadius(paint, for: localBounds.size, spread: 0)
      for (idx, spec) in insetSpecs.reversed().enumerated() {
        let layer = entry.inset[idx]
        // Even-odd inverse shadow path: `CAShapeLayer` fills the outer frame minus the rounded
        // cutout (`fillRule = .evenOdd`) and casts a shadow inward onto the box, clipped by
        // `layer.masksToBounds = true` + `layer.cornerRadius = baseCorner`.
        // Apply `rgba.a` directly to `fillColor` when `spread > 0` so inner solid spread matches
        // CSS inset spread alpha, and keep `shadowOpacity = Float(rgba.a)` for the blurred edge.
        let shape: CAShapeLayer
        if let existing = layer as? CAShapeLayer {
          shape = existing
        } else {
          let created = CAShapeLayer()
          created.actions = macNoAnimActions
          layer.removeFromSuperlayer()
          entry.inset[idx] = created
          shape = created
        }
        shape.frame = localBounds
        shape.backgroundColor = nil
        shape.masksToBounds = true
        shape.cornerRadius = baseCorner
        shape.cornerCurve = .continuous
        let packed = isDark ? spec.darkRgba : spec.lightRgba
        let rgba = macPackedRGBA(packed)
        let opaqueColor = CGColor(srgbRed: rgba.r, green: rgba.g, blue: rgba.b, alpha: 1.0)
        shape.fillRule = .evenOdd
        shape.fillColor = opaqueColor
        shape.shadowColor = opaqueColor
        shape.shadowOpacity = Float(rgba.a)
        shape.shadowOffset = CGSize(
          width: CGFloat(spec.offsetX), height: -CGFloat(spec.offsetY))
        shape.shadowRadius = CGFloat(max(0, spec.blur)) * 0.5
        let spread = CGFloat(spec.spread)
        // Offset the cutout slightly outward when `spread == 0` so only the blurred/offset shadow
        // appears inside the box bounds while `fillColor` stays strictly outside `masksToBounds`.
        let pad = max(CGFloat(spec.blur) * 2 + abs(spread) + 16, 32)
        let outerRect = localBounds.insetBy(dx: -pad, dy: -pad)
        let cutoutRect = localBounds.insetBy(dx: spread, dy: spread)
        let cutoutCorner = max(
          0, min(baseCorner - spread, min(cutoutRect.width, cutoutRect.height) * 0.5))
        let path = CGMutablePath()
        path.addRect(outerRect)
        if cutoutRect.width > 0 && cutoutRect.height > 0 {
          path.addRoundedRect(
            in: cutoutRect, cornerWidth: cutoutCorner, cornerHeight: cutoutCorner)
        }
        shape.path = path
        shape.shadowPath = nil
        if shape.superlayer !== targetLayer {
          // Place above fill sublayer (if any) and below borders/children.
          let insertAt: UInt32 = (view is SceneBoxView) ? 1 : 0
          let count = UInt32(targetLayer.sublayers?.count ?? 0)
          targetLayer.insertSublayer(shape, at: min(insertAt, count))
        }
      }
    } else {
      for l in entry.inset { l.removeFromSuperlayer() }
    }

    entries[id] = entry
  }

  func retire(_ id: UInt32) {
    guard let entry = entries.removeValue(forKey: id) else { return }
    for v in entry.outer { v.removeFromSuperview() }
    for l in entry.inset { l.removeFromSuperlayer() }
  }

  private func maxCornerRadius(_ p: ExactScenePaint?, for size: CGSize, spread: CGFloat) -> CGFloat
  {
    guard let p else { return 0 }
    let base = max(
      CGFloat(max(0, p.top_left_x)),
      CGFloat(max(0, p.top_right_x)),
      CGFloat(max(0, p.bottom_right_x)),
      CGFloat(max(0, p.bottom_left_x))
    )
    if base <= 0 { return 0 }
    return min(max(0, base + spread), min(size.width, size.height) * 0.5)
  }
}

private let macNoAnimActions: [String: CAAction] = [
  "position": NSNull(),
  "bounds": NSNull(),
  "frame": NSNull(),
  "shadowPath": NSNull(),
  "shadowColor": NSNull(),
  "shadowOpacity": NSNull(),
  "shadowRadius": NSNull(),
  "shadowOffset": NSNull(),
  "cornerRadius": NSNull(),
  "zPosition": NSNull(),
]

private func macPackedRGBA(_ packed: UInt32) -> (r: CGFloat, g: CGFloat, b: CGFloat, a: CGFloat) {
  let r = CGFloat((packed >> 24) & 0xff) / 255.0
  let g = CGFloat((packed >> 16) & 0xff) / 255.0
  let b = CGFloat((packed >> 8) & 0xff) / 255.0
  let a = CGFloat(packed & 0xff) / 255.0
  return (r, g, b, a)
}
