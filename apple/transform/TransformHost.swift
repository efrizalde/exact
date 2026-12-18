import ObjectiveC
import UIKit

@inline(__always)
private func outerShadowLayers<T: UIView>(_: T, _: UInt32) -> [CALayer] { [] }

@MainActor private final class TransformHostAssocKey {
  static let token = TransformHostAssocKey()
}

/// Opt-in UIKit compositor presenter (`P9` opt-in link unit, `P12` session-scoped via
/// associated object on `SessionView`).
///
/// Applies translation, rotation and scale from the scene directly to `CALayer.transform`
/// inside a single batched `CATransaction.setDisableActions(true)` without touching `view.frame` or
/// triggering layout, and apps without these styles link zero symbols (`0 B` on `apps/hello`).
@MainActor
final class TransformHost {
  private var active: Set<UInt32> = []
  private var policies: [UInt32: PresentationPolicy] = [:]
  fileprivate func detachPaint(_ id: UInt32) { policies[id]?.background?.detach() }
  private func clear(_ id: UInt32) { policies.removeValue(forKey: id)?.clear() }
  func finish(in session: SessionView) {
    for policy in policies.values { policy.finish(in: session) }
  }

  private static func assocKey() -> UnsafeRawPointer {
    UnsafeRawPointer(Unmanaged.passUnretained(TransformHostAssocKey.token).toOpaque())
  }

  static func attached(to view: SessionView) -> TransformHost? {
    objc_getAssociatedObject(view, assocKey()) as? TransformHost
  }

  static func ensure(on view: SessionView) -> TransformHost {
    if let existing = attached(to: view) { return existing }
    let host = TransformHost()
    objc_setAssociatedObject(view, assocKey(), host, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
    return host
  }

  static func detach(from view: SessionView) {
    guard let host = attached(to: view) else { return }
    CATransaction.begin()
    CATransaction.setDisableActions(true)
    for id in host.active {
      host.applyMatrix(CATransform3DIdentity, to: id, on: view)
    }
    CATransaction.commit()
    host.active.removeAll()
    for policy in host.policies.values { policy.clear() }
    objc_setAssociatedObject(view, assocKey(), nil, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
  }

  private func applyMatrix(_ matrix: CATransform3D, to id: UInt32, on session: SessionView) {
    if let view = session.views[id] {
      view.layer.transform = matrix
    }
    #if APPEARANCE
      if !session.layers.isEmpty, let paintLayer = session.layers[id] {
        paintLayer.transform = matrix
      }
    #endif
    syncBoxShadowTransformHook(session, id, matrix)
  }

  /// One model transform for the view, its paint and its shadows.
  private func applyPixelOnlyDelta(
    _ upserts: UnsafeBufferPointer<ExactSceneTransform>,
    on session: SessionView
  ) {
    let views = session.views
    #if APPEARANCE
      let hasPaintLayers = !session.layers.isEmpty
    #else
      let hasPaintLayers = false
    #endif
    CATransaction.begin()
    CATransaction.setDisableActions(true)
    for row in upserts {
      let id = row.node
      let view = views[id]
      if !hasPaintLayers && view == nil { continue }
      let dx = CGFloat(row.tx)
      let dy = CGFloat(row.ty)
      let dz = CGFloat(row.tz)
      let matrix: CATransform3D
      if dx == 0 && dy == 0 && dz == 0 {
        matrix = CATransform3DIdentity
        active.remove(id)
      } else {
        matrix = CATransform3DMakeTranslation(dx, dy, dz)
        if !active.contains(id) { active.insert(id) }
      }
      view?.layer.transform = matrix
      #if APPEARANCE
        if hasPaintLayers { session.layers[id]?.transform = matrix }
      #endif
      syncBoxShadowTransformHook(session, id, matrix)
    }
    CATransaction.commit()
  }

  private func applyRow(_ row: ExactSceneTransform, on session: SessionView) {
    let id = row.node
    let dx: CGFloat
    let dy: CGFloat
    if row.tx_pct == 0 && row.ty_pct == 0 {
      dx = CGFloat(row.tx)
      dy = CGFloat(row.ty)
    } else {
      let bounds: CGSize
      if let view = session.views[id] {
        bounds = view.bounds.size
      } else if let n = session.snapshot?.node(id) {
        bounds = CGSize(width: CGFloat(n.width), height: CGFloat(n.height))
      } else {
        bounds = .zero
      }
      dx = CGFloat(row.tx) + CGFloat(row.tx_pct) * 0.01 * bounds.width
      dy = CGFloat(row.ty) + CGFloat(row.ty_pct) * 0.01 * bounds.height
    }
    let dz = CGFloat(row.tz)
    if row.continuous != 0 || row.touch_action != 0 || row.transitions != 0 {
      let policy = policies[id] ?? PresentationPolicy(row)
      policies[id] = policy
      policy.sync(row, in: session)
    } else {
      clear(id)
    }
    let scale = CGFloat(row.scale)
    var matrix = CATransform3DMakeTranslation(dx, dy, dz)
    if row.angle != 0 {
      matrix = CATransform3DRotate(
        matrix, CGFloat(row.angle) * .pi / 180, CGFloat(row.axis_x), CGFloat(row.axis_y),
        CGFloat(row.axis_z))
    }
    matrix = CATransform3DScale(matrix, scale, scale, 1)
    if CATransform3DIsIdentity(matrix) {
      active.remove(id)
    } else {
      active.insert(id)
    }
    applyMatrix(matrix, to: id, on: session)
    // The first frame must commit the model and its transform animations together.
    if row.transitions & (5 | 128) != 0 { policies[id]?.finish(in: session, transformsOnly: true) }
  }

  func sync(_ id: UInt32, on session: SessionView) {
    guard let snapshot = session.snapshot,
      let row: ExactSceneTransform = snapshot.row(id, .transform)
    else {
      retire(id, on: session)
      return
    }
    CATransaction.begin()
    CATransaction.setDisableActions(true)
    applyRow(row, on: session)
    CATransaction.commit()
  }

  func applyDelta(_ revision: SceneRevision, on session: SessionView) {
    let upserts = revision.transforms
    var removedIds: [UInt32] = []
    for r in revision.removals where r.table == SceneTable.transform.rawValue {
      removedIds.append(UInt32(truncatingIfNeeded: r.key))
    }
    guard !upserts.isEmpty || !removedIds.isEmpty else { return }
    if removedIds.isEmpty {
      var allPixel = true
      for row in upserts {
        if row.tx_pct != 0 || row.ty_pct != 0 || row.scale != 1 || row.angle != 0
          || row.continuous != 0
          || row.touch_action != 0 || row.transitions != 0 || policies[row.node] != nil
        {
          allPixel = false
          break
        }
      }
      if allPixel {
        applyPixelOnlyDelta(upserts, on: session)
        return
      }
    }
    CATransaction.begin()
    CATransaction.setDisableActions(true)
    for id in removedIds where release(id) {
      applyMatrix(CATransform3DIdentity, to: id, on: session)
    }
    for row in upserts {
      applyRow(row, on: session)
    }
    CATransaction.commit()
  }

  /// A gesture can take the layer before the old transform row is removed.
  @discardableResult
  func release(_ id: UInt32) -> Bool {
    clear(id)
    return active.remove(id) != nil
  }

  func retire(_ id: UInt32, on session: SessionView) {
    if release(id) {
      CATransaction.begin()
      CATransaction.setDisableActions(true)
      applyMatrix(CATransform3DIdentity, to: id, on: session)
      CATransaction.commit()
    }
  }

  func resetRecycled(_ id: UInt32, _ view: UIView) {
    release(id)
    if !CATransform3DIsIdentity(view.layer.transform) {
      CATransaction.begin()
      CATransaction.setDisableActions(true)
      view.layer.transform = CATransform3DIdentity
      CATransaction.commit()
    }
  }
}

extension SessionView {
  func tryApplyTransformOnly(_ revision: SceneRevision, tables: UInt64, whole: Bool) -> Bool {
    guard !whole,
      tables == (UInt64(1) << UInt64(SceneTable.transform.rawValue))
    else {
      return false
    }
    for row in revision.transforms {
      if views[row.node] == nil { return false }
    }
    for r in revision.removals where r.table == SceneTable.transform.rawValue {
      let id = UInt32(truncatingIfNeeded: r.key)
      if views[id] == nil { return false }
      if let n = snapshot?.node(id), snapshot?.tier(n) != .view { return false }
    }
    TransformHost.ensure(on: self).applyDelta(revision, on: self)
    TransformHost.attached(to: self)?.finish(in: self)
    reapplyMotionTransformsHook(self, revision)
    return true
  }

  func applyTransformDelta(_ revision: SceneRevision) {
    if !revision.transforms.isEmpty
      || revision.removals.contains(where: { $0.table == SceneTable.transform.rawValue })
    {
      TransformHost.ensure(on: self).applyDelta(revision, on: self)
    }
    TransformHost.attached(to: self)?.finish(in: self)
  }

  func syncTransform(_ id: UInt32) {
    if let snapshot, snapshot.row(id, .transform) as ExactSceneTransform? != nil {
      TransformHost.ensure(on: self).sync(id, on: self)
    } else {
      TransformHost.attached(to: self)?.retire(id, on: self)
    }
  }

  func retireTransform(_ id: UInt32) {
    TransformHost.attached(to: self)?.retire(id, on: self)
  }

  func resetRecycledTransformView(_ id: UInt32, _ view: UIView) {
    TransformHost.attached(to: self)?.resetRecycled(id, view)
  }

  func detachTransformHost() {
    TransformHost.detach(from: self)
  }
}

// A pan must fail before the nearest scroller starts on a permitted axis.
// Taps, custom gestures and controls are independent of scroll arbitration.
@MainActor
class ScrollPolicyPan: UIPanGestureRecognizer, UIGestureRecognizerDelegate {
  var policy: UInt32 = 0

  func accepts(_ direction: CGPoint) -> Bool {
    switch policy & 3 {
    case 2: return abs(direction.y) > abs(direction.x)
    case 3: return abs(direction.x) > abs(direction.y)
    default: return policy & 3 == 1
    }
  }

  func retire() {}

  override func canPrevent(_ other: UIGestureRecognizer) -> Bool {
    guard let scroll = other.view as? UIScrollView else { return false }
    return scroll.panGestureRecognizer === other || scroll.pinchGestureRecognizer === other
  }

  func gestureRecognizer(
    _ gestureRecognizer: UIGestureRecognizer, shouldBeRequiredToFailBy other: UIGestureRecognizer
  ) -> Bool { canPrevent(other) }

  func gestureRecognizerShouldBegin(_ gestureRecognizer: UIGestureRecognizer) -> Bool {
    let v = velocity(in: nil)
    return accepts(v == .zero ? translation(in: nil) : v)
  }

  func gestureRecognizer(
    _ gestureRecognizer: UIGestureRecognizer,
    shouldRecognizeSimultaneouslyWith other: UIGestureRecognizer
  ) -> Bool { !canPrevent(other) }
}

@MainActor
private final class PresentationPolicy {
  weak var view: UIView?
  var pan: ScrollPolicyPan?
  private var panGeneration: UInt32?
  var row: ExactSceneTransform
  var background: BackgroundTransition?
  private var previous: [ObjectIdentifier: [String: CGFloat]] = [:]
  private var layers: [CALayer] = []
  private var fadingShadows: [CALayer] = []
  private let keys = [
    "transform.scale.x", "transform.scale.y", "opacity", "transform.translation.x",
    "transform.translation.y", "bounds.size.height", "position.y", "bounds.size.width",
    "position.x", "transform.rotation.z",
  ]
  init(_ row: ExactSceneTransform) { self.row = row }

  func clear() {
    if let pan {
      pan.retire()
      view?.removeGestureRecognizer(pan)
    }
    pan = nil
    panGeneration = nil
    clearAnimations()
  }

  private func clearAnimations() {
    background?.cancel()
    background = nil
    for layer in layers {
      if row.continuous != 0 { layer.cornerCurve = .circular }
      for key in keys { layer.removeAnimation(forKey: "exact." + key) }
    }
    for layer in fadingShadows { layer.removeAnimation(forKey: "exact.opacity") }
    fadingShadows.removeAll()
    layers.removeAll()
    previous.removeAll()
  }

  func sync(_ next: ExactSceneTransform, in host: SessionView) {
    let target = host.views[next.node]
    let generation = next.touch_action & 4 != 0 ? host.snapshot?.node(next.node)?.generation : nil
    if target !== view || row.touch_action != next.touch_action || generation != panGeneration {
      clear()
    } else if row.continuous != next.continuous || row.transitions != next.transitions {
      // A pan handler can turn easing off during the drag without losing its contact.
      clearAnimations()
    }
    row = next
    if row.transitions & 64 != 0 {
      if background == nil { background = BackgroundTransition() }
      background?.configure(row.background_timing)
    }
    view = target
    if let target, row.touch_action != 0, pan == nil {
      let gate = makePolicyPan(row.touch_action, in: host, node: row.node)
      gate.delegate = gate
      gate.policy = row.touch_action
      gate.cancelsTouchesInView = row.touch_action & 4 != 0
      target.addGestureRecognizer(gate)
      pan = gate
      panGeneration = generation
    }
  }

  // Commit model values first. Only changes to an existing model value animate.
  // A replacement takes its starting point from the displayed presentation.
  func finish(in host: SessionView, transformsOnly: Bool = false) {
    var next: [CALayer] = []
    if let view { next.append(view.layer) }
    #if APPEARANCE
      if let paint = host.layers[row.node] { next.append(paint) }
    #endif
    if layers != next {
      previous.removeAll()
      layers = next
    }
    if !transformsOnly, let background, let target = layers.last {
      background.painted(target, reduced: UIAccessibility.isReduceMotionEnabled)
    }
    if row.transitions == 64 && row.continuous == 0 { return }
    if !transformsOnly && row.transitions & 2 != 0 {
      fadingShadows = outerShadowLayers(host, row.node)
    }
    for layer in layers {
      if row.continuous != 0 { layer.cornerCurve = .continuous }
      guard row.transitions != 0 else { continue }
      let id = ObjectIdentifier(layer)
      var values = previous[id] ?? [:]
      let now = layer.convertTime(CACurrentMediaTime(), from: nil)
      func update(
        _ key: String, _ value: CGFloat, _ timing: ExactSceneTransitionTiming, layout: Bool = false
      ) {
        let old = values.updateValue(value, forKey: key)
        let name = "exact." + key
        // Only the face owns the fade, including its starting point on reversal.
        let mirrors = key == "opacity" && layer === layers.last ? fadingShadows : []
        func cancel() {
          layer.removeAnimation(forKey: name)
          for shadow in mirrors { shadow.removeAnimation(forKey: name) }
        }
        if UIAccessibility.isReduceMotionEnabled || timing.disabled { return cancel() }
        if !layout && old == value { return }
        if timing.duration + timing.delay <= 0 { return cancel() }
        guard let old, old != value else { return }
        // With no transition in flight, presentation can already mirror the new
        // model. Sample it only when interrupting our previous animation.
        let previous = layer.animation(forKey: name) as? CABasicAnimation
        let from: Any =
          previous == nil ? old : (layer.presentation()?.value(forKeyPath: key) ?? old)
        // Reversing during the delay can return to the value still on screen.
        if !layout && timing.curve != 5 && (from as? CGFloat) == value { return cancel() }
        let animation = timing.animation(
          key, from: from, to: value, now: now, replacing: layout ? nil : previous)
        layer.add(animation, forKey: name)
        for shadow in mirrors { shadow.add(animation, forKey: name) }
      }
      if transformsOnly {
        if row.transitions & 32 != 0 {
          // Translation is the scale pivot correction. A resized box with the same
          // scale takes its new offset immediately, without moving the pivot.
          let changingScale = values[keys[0]] != CGFloat(row.scale)
          let timing =
            changingScale || row.scale_timing.disabled
            ? row.scale_timing : ExactSceneTransitionTiming()
          update(keys[3], layer.transform.m41, timing)
          update(keys[4], layer.transform.m42, timing)
        }
        if row.transitions & 1 != 0 {
          update(keys[0], CGFloat(row.scale), row.scale_timing)
          update(keys[1], CGFloat(row.scale), row.scale_timing)
        }
        if row.transitions & 128 != 0 {
          let degrees = row.axis_z < 0 ? -row.angle : row.angle
          update(keys[9], CGFloat(degrees) * .pi / 180, row.rotate_timing)
        }
        if row.transitions & 4 != 0 {
          update(keys[3], layer.transform.m41, row.translate_timing)
          update(keys[4], layer.transform.m42, row.translate_timing)
        }
      } else {
        if row.transitions & 2 != 0 { update(keys[2], CGFloat(layer.opacity), row.opacity_timing) }
        if row.transitions & 16 != 0 {
          cancelFoldAnimations(host, layer, verticalOnly: false)
          update(keys[5], layer.bounds.height, row.layout_timing, layout: true)
          update(keys[6], layer.position.y, row.layout_timing, layout: true)
          update(keys[7], layer.bounds.width, row.layout_timing, layout: true)
          update(keys[8], layer.position.x, row.layout_timing, layout: true)
        } else if row.transitions & 8 != 0 {
          cancelFoldAnimations(host, layer, verticalOnly: true)
          update(keys[5], layer.bounds.height, row.height_timing)
          update(keys[6], layer.position.y, row.height_timing)
        }
      }
      previous[id] = values
    }
  }
}

@MainActor @inline(__always)
private func cancelFoldAnimations<T: UIView>(_: T, _: CALayer, verticalOnly: Bool) {}

@MainActor func detachBackgroundPaint(_ host: SessionView, _ id: UInt32) {
  TransformHost.attached(to: host)?.detachPaint(id)
}
