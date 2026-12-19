import AppKit
import Foundation
import QuartzCore

/// Sibling layer-backed outer box-shadow carrier, unclipped by target masks (`LLP 1258.003` D2).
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
    layerContentsRedrawPolicy = .onSetNeedsDisplay
    layer?.actions = macNoAnimActions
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
    // Flipped AppKit contexts still use +Y upward for CGContext.setShadow.
    ctx.setShadow(
      offset: CGSize(width: shadowOffset.width, height: -shadowOffset.height),
      blur: shadowRadius * 2.0,
      color: drawColor)
    let path = CGPath(
      roundedRect: shadowRect, cornerWidth: shadowCorner, cornerHeight: shadowCorner,
      transform: nil)
    // Clip outside the box so an opaque caster applies shadowOpacity once.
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

/// Opt-in macOS multi-layer and `inset` `box-shadow` presenter (`LLP 1258.003` D2, `P9`, `P12`).
@MainActor
final class MacBoxShadowHost {
  private struct Carriers {
    var outer: [MacOuterShadowView] = []
    var inset: [CAShapeLayer] = []
  }

  private var entries: [UInt32: Carriers] = [:]

  /// Returns the ordered outer shadow carrier views owned by `id`, if any (`Applier` z-ordering).
  func outerCarriers(for id: UInt32) -> [NSView] { entries[id]?.outer ?? [] }

  func sync(_ view: NSView, _ id: UInt32, _ snapshot: Snapshot, _ host: SessionView) {
    guard snapshot.row(id, .boxshadow) as ExactSceneBoxShadow? != nil else { return retire(id) }
    let wire = stringBytes {
      exact_snapshot_side_text(snapshot.raw, SceneTable.boxshadow.rawValue, UInt64(id), $0)
    }
    guard let parsed = ShadowWire.decode(wire), !parsed.isEmpty else { return retire(id) }
    let outerSpecs = view.isHidden ? [] : parsed.filter { !$0.inset }
    let insetSpecs = parsed.filter { $0.inset }

    var entry = entries[id] ?? Carriers()
    while entry.outer.count > outerSpecs.count { entry.outer.removeLast().removeFromSuperview() }
    while entry.outer.count < outerSpecs.count {
      entry.outer.append(MacOuterShadowView(frame: .zero))
    }
    while entry.inset.count > insetSpecs.count { entry.inset.removeLast().removeFromSuperlayer() }
    while entry.inset.count < insetSpecs.count {
      let l = CAShapeLayer()
      l.actions = macNoAnimActions
      l.masksToBounds = true
      l.cornerCurve = .continuous
      l.fillRule = .evenOdd
      entry.inset.append(l)
    }

    let paint: ExactScenePaint? = snapshot.row(id, .paint)
    let isDark = host.isDarkAppearance
    let targetLayer = view.layer
    let parentView = view.superview

    // Sibling outer shadow views sit behind `view` so `masksToBounds` does not clip them.
    if let targetLayer, let parentView, !outerSpecs.isEmpty {
      let frame = view.frame
      for (idx, spec) in outerSpecs.reversed().enumerated() {
        let carrier = entry.outer[idx]
        if carrier.alphaValue != view.alphaValue { carrier.alphaValue = view.alphaValue }
        let spread = CGFloat(spec.spread)
        let blur = CGFloat(max(0, spec.blur))
        let offset = CGSize(width: CGFloat(spec.offsetX), height: CGFloat(spec.offsetY))
        let pad = ceil(
          blur * 2.0 + max(0, spread) + max(abs(offset.width), abs(offset.height)) + 4.0)
        carrier.frame = frame.insetBy(dx: -pad, dy: -pad)
        let shadowRect = CGRect(x: pad, y: pad, width: frame.width, height: frame.height)
          .insetBy(dx: -spread, dy: -spread)
        (carrier.shadowColor, carrier.shadowOpacity) = shadowInk(
          isDark ? spec.darkRgba : spec.lightRgba)
        carrier.shadowOffset = offset
        carrier.shadowRadius = blur * 0.5
        carrier.shadowRect = shadowRect
        carrier.shadowCorner = cornerRadius(paint, for: shadowRect.size, spread: spread)
        carrier.layer?.zPosition = targetLayer.zPosition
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

    // Inset shadow carriers live inside `view.layer`, clipped to the inner rounded rect.
    if let targetLayer, !insetSpecs.isEmpty {
      let localBounds = CGRect(origin: .zero, size: view.bounds.size)
      let baseCorner = cornerRadius(paint, for: localBounds.size, spread: 0)
      for (idx, spec) in insetSpecs.reversed().enumerated() {
        let shape = entry.inset[idx]
        shape.frame = localBounds
        shape.cornerRadius = baseCorner
        let (opaqueColor, opacity) = shadowInk(isDark ? spec.darkRgba : spec.lightRgba)
        shape.fillColor = opaqueColor
        shape.shadowColor = opaqueColor
        shape.shadowOpacity = Float(opacity)
        shape.shadowOffset = CGSize(
          width: CGFloat(spec.offsetX), height: -CGFloat(spec.offsetY))
        shape.shadowRadius = CGFloat(max(0, spec.blur)) * 0.5
        let spread = CGFloat(spec.spread)
        let pad = max(CGFloat(spec.blur) * 2 + abs(spread) + 16, 32)
        let cutoutRect = localBounds.insetBy(dx: spread, dy: spread)
        let cutoutCorner = max(
          0, min(baseCorner - spread, min(cutoutRect.width, cutoutRect.height) * 0.5))
        let path = CGMutablePath()
        path.addRect(localBounds.insetBy(dx: -pad, dy: -pad))
        if cutoutRect.width > 0 && cutoutRect.height > 0 {
          path.addRoundedRect(
            in: cutoutRect, cornerWidth: cutoutCorner, cornerHeight: cutoutCorner)
        }
        shape.path = path
        if shape.superlayer !== targetLayer {
          let insertAt: UInt32 = (view is SceneBoxView) ? 1 : 0
          targetLayer.insertSublayer(
            shape, at: min(insertAt, UInt32(targetLayer.sublayers?.count ?? 0)))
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

  private func cornerRadius(_ p: ExactScenePaint?, for size: CGSize, spread: CGFloat) -> CGFloat {
    guard let p else { return 0 }
    let base = CGFloat(max(0, p.top_left_x, p.top_right_x, p.bottom_right_x, p.bottom_left_x))
    return base <= 0 ? 0 : min(max(0, base + spread), min(size.width, size.height) * 0.5)
  }
}

private let macNoAnimActions: [String: CAAction] = [
  "position": NSNull(), "bounds": NSNull(), "frame": NSNull(),
  "shadowPath": NSNull(), "shadowColor": NSNull(), "shadowOpacity": NSNull(),
  "shadowRadius": NSNull(), "shadowOffset": NSNull(), "cornerRadius": NSNull(),
  "zPosition": NSNull(),
]

// The caster stays opaque so the shadow applies the authored alpha only once.
private func shadowInk(_ rgba: UInt32) -> (CGColor, CGFloat) {
  (packedCGColor(rgba | 255), CGFloat(rgba & 255) / 255)
}
