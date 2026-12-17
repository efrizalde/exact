import ObjectiveC
import UIKit

private final class ShadowHostAssocKey {
  static let token = ShadowHostAssocKey()
}

/// Opt-in UIKit multi-layer & `inset` `box-shadow` presenter (`P9` opt-in link unit,
/// `P12` session-scoped via associated object on `SessionView`, `LLP 1258.003` D2).
///
/// Decodes `Table::BoxShadow` via schema-generated `ShadowWire.decode(...)` and renders outer
/// layers onto dedicated sibling `CALayer` carriers placed directly behind the target view or
/// paint layer (unclipped by `masksToBounds`), plus inset layers inside the target using an
/// inverse rounded-rect shadow path clipped to the inner padding box.
@MainActor
final class BoxShadowHost {
  private struct Carriers {
    var outer: [CALayer] = []
    var inset: [CALayer] = []
  }

  private var entries: [UInt32: Carriers] = [:]

  private static func assocKey() -> UnsafeRawPointer {
    UnsafeRawPointer(Unmanaged.passUnretained(ShadowHostAssocKey.token).toOpaque())
  }

  static func attached(to view: SessionView) -> BoxShadowHost? {
    objc_getAssociatedObject(view, assocKey()) as? BoxShadowHost
  }

  static func ensure(on view: SessionView) -> BoxShadowHost {
    if let existing = attached(to: view) { return existing }
    let host = BoxShadowHost()
    objc_setAssociatedObject(view, assocKey(), host, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
    return host
  }

  static func detach(from view: SessionView) {
    guard let host = attached(to: view) else { return }
    for entry in host.entries.values {
      for l in entry.outer { l.removeFromSuperlayer() }
      for l in entry.inset { l.removeFromSuperlayer() }
    }
    host.entries.removeAll()
    objc_setAssociatedObject(view, assocKey(), nil, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
  }

  func sync(_ id: UInt32, on session: SessionView) {
    guard let snapshot = session.snapshot, let node = snapshot.node(id),
      snapshot.row(id, .boxshadow) as ExactSceneBoxShadow? != nil
    else {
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
      entry.outer.removeLast().removeFromSuperlayer()
    }
    while entry.outer.count < outerSpecs.count {
      let l = CALayer()
      suppressLayerActions(l)
      if let owner = session.layers[id] ?? session.views[id]?.layer {
        l.opacity = owner.opacity
        if let fade = owner.animation(forKey: "exact.opacity") {
          l.add(fade, forKey: "exact.opacity")
        }
      }
      entry.outer.append(l)
    }
    while entry.inset.count > insetSpecs.count {
      entry.inset.removeLast().removeFromSuperlayer()
    }
    while entry.inset.count < insetSpecs.count {
      let l = CALayer()
      suppressLayerActions(l)
      entry.inset.append(l)
    }

    let placement = session.placement(id)
    let frame = placement?.1 ?? node.frame
    let traits = (session.views[id] ?? placement?.0 ?? session).traitCollection
    let paint: ExactScenePaint? = snapshot.row(id, .paint)

    let targetHostLayer: CALayer? = session.layers[id] ?? session.views[id]?.layer
    let z = targetHostLayer?.zPosition ?? 0

    // Render outer layers in reverse authored order so layer 0 paints topmost behind the box.
    for (idx, spec) in outerSpecs.reversed().enumerated() {
      let layer = entry.outer[idx]
      suppressLayerActions(layer)
      session.frameLayer(layer, frame)
      if let targetTransform = targetHostLayer?.transform,
        !CATransform3DEqualToTransform(layer.transform, targetTransform)
      {
        layer.transform = targetTransform
      }
      if layer.zPosition != z { layer.zPosition = z }
      layer.backgroundColor = nil
      layer.masksToBounds = false
      let color = session.packedColour(spec.lightRgba, spec.darkRgba, in: traits)
      var alpha: CGFloat = 0
      color.getRed(nil, green: nil, blue: nil, alpha: &alpha)
      layer.shadowColor = color.withAlphaComponent(1).cgColor
      layer.shadowOpacity = Float(max(0, min(1, alpha)))
      layer.shadowOffset = CGSize(width: CGFloat(spec.offsetX), height: CGFloat(spec.offsetY))
      layer.shadowRadius = CGFloat(max(0, spec.blur)) * 0.5
      let spread = CGFloat(spec.spread)
      let shadowBounds = CGRect(origin: .zero, size: frame.size).insetBy(dx: -spread, dy: -spread)
      let corner = maxCornerRadius(paint, for: shadowBounds.size, spread: spread)
      layer.shadowPath = UIBezierPath(roundedRect: shadowBounds, cornerRadius: corner).cgPath
      if let paintLayer = session.layers[id], let parent = paintLayer.superlayer {
        session.placeLayer(layer, below: paintLayer, in: parent)
      } else if let view = session.views[id], let parent = view.layer.superlayer {
        session.placeLayer(layer, below: view.layer, in: parent)
      } else if let (target, _) = session.placement(id) {
        if layer.superlayer !== target.layer {
          target.layer.insertSublayer(layer, at: 0)
        }
      }
    }

    // Each new carrier is inserted behind the previous ones and below the children.
    // Keep them in authored order so the first inset paints on top, even after reuse.
    if let hostLayer = targetHostLayer, !insetSpecs.isEmpty {
      let localBounds = CGRect(origin: .zero, size: frame.size)
      let baseCorner = maxCornerRadius(paint, for: localBounds.size, spread: 0)
      for (layer, spec) in zip(entry.inset, insetSpecs) {
        layer.frame = localBounds
        layer.masksToBounds = true
        layer.cornerRadius = baseCorner
        layer.cornerCurve = .continuous
        let color = session.packedColour(spec.lightRgba, spec.darkRgba, in: traits)
        layer.shadowColor = color.withAlphaComponent(1).cgColor
        layer.shadowOpacity = Float(color.cgColor.alpha)
        let offset = CGSize(width: CGFloat(spec.offsetX), height: CGFloat(spec.offsetY))
        layer.shadowOffset = offset
        layer.shadowRadius = CGFloat(max(0, spec.blur)) * 0.5
        let spread = CGFloat(spec.spread)
        let pad = max(CGFloat(spec.blur) * 2 + abs(spread) + 16, 32)
        let outerRect = localBounds.insetBy(
          dx: -pad - abs(offset.width), dy: -pad - abs(offset.height))
        let cutoutRect = localBounds.insetBy(dx: spread, dy: spread)
        // Only cast the shadow. Painting its source would leave an opaque rim wherever
        // the spread enters the box. Core Animation uses nonzero winding for shadowPath.
        let path = UIBezierPath(rect: outerRect)
        if !cutoutRect.isEmpty {
          let corner = max(
            0, min(baseCorner - spread, min(cutoutRect.width, cutoutRect.height) * 0.5))
          path.append(UIBezierPath(roundedRect: cutoutRect, cornerRadius: corner).reversing())
        }
        layer.shadowPath = path.cgPath
        if layer.superlayer !== hostLayer {
          hostLayer.insertSublayer(layer, at: 0)
        }
      }
    } else {
      for l in entry.inset { l.removeFromSuperlayer() }
    }

    entries[id] = entry
  }

  func outerLayers(for id: UInt32) -> [CALayer] { entries[id]?.outer ?? [] }

  func syncTransform(_ transform: CATransform3D, for id: UInt32) {
    for layer in outerLayers(for: id) {
      layer.transform = transform
    }
  }

  func retire(_ id: UInt32) {
    guard let entry = entries.removeValue(forKey: id) else { return }
    for l in entry.outer { l.removeFromSuperlayer() }
    for l in entry.inset { l.removeFromSuperlayer() }
  }

  func refreshAppearance(on session: SessionView) {
    for id in Array(entries.keys) {
      sync(id, on: session)
    }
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

extension SessionView {
  func syncBoxShadow(_ id: UInt32) {
    if let snapshot, snapshot.row(id, .boxshadow) as ExactSceneBoxShadow? != nil {
      BoxShadowHost.ensure(on: self).sync(id, on: self)
    } else {
      BoxShadowHost.attached(to: self)?.retire(id)
    }
  }

  func retireBoxShadow(_ id: UInt32) {
    BoxShadowHost.attached(to: self)?.retire(id)
  }

  func refreshBoxShadowAppearance() {
    BoxShadowHost.attached(to: self)?.refreshAppearance(on: self)
  }

  func syncBoxShadowTransform(_ id: UInt32, _ transform: CATransform3D) {
    BoxShadowHost.attached(to: self)?.syncTransform(transform, for: id)
  }

  func detachBoxShadowHost() {
    BoxShadowHost.detach(from: self)
  }
}
