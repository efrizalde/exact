import ObjectiveC
import UIKit

@MainActor private final class MotionHostAssocKey {
  static let token = MotionHostAssocKey()
}

private let pressDuration: CFTimeInterval = 0.12
private let maxGhostPixels: CGFloat = 2048.0

@inline(__always)
private func outerShadowLayers<T: UIView>(_: T, _: UInt32) -> [CALayer] { [] }

@inline(__always)
private func drawExitShadows<T: UIView>(
  _: T, over _: CALayer?, from _: CALayer?, bounds _: CGRect, in _: CGContext
) -> Bool { false }

/// Opt-in native iOS tactile press feedback (`Table::PressFeedback`, `LLP 1061` D1/D7) and
/// Core Animation CSS keyframe / exit animation presenter (`Table::KeyframeAnim`, `LLP 1055` D5,
/// `LLP 1063`). Session-scoped via associated object on `SessionView` (`P12`), `0 B` on apps
/// without press feedback or animations (`P9`).
@MainActor
final class MotionHost: NSObject {
  private struct PressState {
    var row: ExactScenePressFeedback
    weak var control: UIControl?
    var isPressed: Bool = false
  }

  private struct AnimState {
    var generation: UInt32
    var parentId: Int64
    var runToken: UInt64
    var attachedAt: CFTimeInterval
    var enterSpecs: [MotionAnimSpec]
    var exitSpecs: [MotionAnimSpec]
    var keys: [String]
    var completedSpecs: Set<Int>
    var pendingDelayedSpecs: Set<Int>
    var specStartTimes: [Int: CFTimeInterval]
    var pausedTimes: [Int: Double]
    var committedPose: MotionPose
    var superseded: Set<PoseChannel> = []
    var hasPercentTranslate: Bool
    var hasBackgroundTrack: Bool
    var lastSize: CGSize
    var lastViewLayerId: ObjectIdentifier?
    var lastPaintLayerId: ObjectIdentifier?
    var lastRestingEffect: Float?
    var lastRestingBg: (UInt32, UInt32)?
    var lastRestingTransform: MotionRestTransform
    var isDark: Bool
    var reducedMotion: Bool
  }

  private enum PoseChannel: CaseIterable {
    case opacity
    case translate
    case scale
    case rotate
    case background
  }

  private weak var session: SessionView?
  private var pressStates: [UInt32: PressState] = [:]
  private var animStates: [UInt32: AnimState] = [:]
  private struct ExitLayer {
    let layer: CALayer
    weak var predecessor: CALayer?

    // UIKit may reinsert a surviving view above the snapshot during the same apply.
    // Repair only that inversion so newly presented overlays stay in front.
    func restoreOrder() {
      guard let parent = layer.superlayer, let predecessor, predecessor.superlayer === parent,
        predecessor.zPosition == layer.zPosition, let children = parent.sublayers,
        let index = children.firstIndex(of: layer), children[index...].contains(predecessor)
      else { return }
      parent.insertSublayer(layer, above: predecessor)
    }
  }
  private var activeGhosts: [UInt64: ExitLayer] = [:]
  private var nextGhostId: UInt64 = 1
  private var nextRunToken: UInt64 = 1
  var reduceMotionOverride: Bool?

  var activeGhostCount: Int { activeGhosts.count }

  private var isReduceMotionEnabled: Bool {
    reduceMotionOverride ?? UIAccessibility.isReduceMotionEnabled
  }

  private static func assocKey() -> UnsafeRawPointer {
    UnsafeRawPointer(Unmanaged.passUnretained(MotionHostAssocKey.token).toOpaque())
  }

  static func attached(to view: SessionView) -> MotionHost? {
    objc_getAssociatedObject(view, assocKey()) as? MotionHost
  }

  static func ensure(on view: SessionView) -> MotionHost {
    if let existing = attached(to: view) {
      existing.session = view
      return existing
    }
    let host = MotionHost()
    host.session = view
    objc_setAssociatedObject(view, assocKey(), host, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
    return host
  }

  static func detach(from view: SessionView) {
    guard let host = attached(to: view) else { return }
    CATransaction.begin()
    CATransaction.setDisableActions(true)
    for id in Array(host.pressStates.keys) {
      host.retirePress(id, departing: false, on: view)
    }
    for id in Array(host.animStates.keys) {
      host.retireKeyframes(id, departing: false, on: view)
    }
    for ghost in host.activeGhosts.values {
      ghost.layer.removeAllAnimations()
      ghost.layer.removeFromSuperlayer()
    }
    CATransaction.commit()
    host.activeGhosts.removeAll()
    host.pressStates.removeAll()
    host.animStates.removeAll()
    host.session = nil
    objc_setAssociatedObject(view, assocKey(), nil, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
  }

  // MARK: - Sync Lifecycle

  func restoreExitOrder() {
    for ghost in activeGhosts.values {
      ghost.restoreOrder()
    }
  }

  func syncTouched(_ touched: Set<UInt32>, on session: SessionView) {
    self.session = session
    restoreExitOrder()
    for id in touched {
      syncKeyframes(id, on: session)
      syncPress(id, on: session)
    }
  }

  func reapplyTransforms(_ revision: SceneRevision, on session: SessionView) {
    self.session = session
    var ids = Set<UInt32>()
    for row in revision.transforms {
      ids.insert(row.node)
    }
    // A gesture can give up a rotated pose without a replacement box row.
    for r in revision.removals
    where r.table == SceneTable.transform.rawValue || r.table == SceneTable.gesture.rawValue {
      ids.insert(UInt32(truncatingIfNeeded: r.key))
    }
    guard !ids.isEmpty else { return }
    for id in ids {
      flushElapsedEnterSpecs(for: id, on: session, reapplyPress: false)
      if var anim = animStates[id] {
        let hadTransform = anim.committedPose.hasTransform
        let size = targetBoundsSize(for: id, view: session.views[id], on: session)
        let rest = authoredTransform(for: id, size: size, on: session)
        updateRestingTransform(rest, in: &anim)
        animStates[id] = anim
        if anim.committedPose.hasTransform {
          applyPoseTransform(anim.committedPose, for: id, on: session)
        } else if hadTransform {
          let base = baseTransform(for: id, on: session)
          CATransaction.begin()
          CATransaction.setDisableActions(true)
          session.views[id]?.layer.transform = base
          paintLayerFor(id, on: session)?.transform = base
          syncBoxShadowTransformHook(session, id, base)
          CATransaction.commit()
        }
      }
      guard let press = pressStates[id] else { continue }
      if press.isPressed {
        applyPressVisual(id, row: press.row, pressed: true, animated: false, on: session)
      } else if let layer = press.control?.layer {
        if press.row.flags & MotionPressFlag.hasScale != 0 {
          cancelStalePressTransform(id, layer: layer, target: layer.transform, on: session)
        }
        if press.row.flags & MotionPressFlag.hasOpacity != 0 {
          cancelStalePressOpacity(id, layer: layer, target: layer.opacity, on: session)
        }
      }
    }
  }

  func refreshAppearance(on session: SessionView) {
    self.session = session
    for id in Array(animStates.keys) {
      syncKeyframes(id, on: session)
    }
    for (id, state) in pressStates where state.isPressed {
      applyPressVisual(id, row: state.row, pressed: true, animated: false, on: session)
    }
  }

  private func isDeparting(_ id: UInt32, on session: SessionView) -> Bool {
    #if NAVIGATION || ALERTS
      guard !session.departingLayers.isEmpty else { return false }
      func matches(_ layer: CALayer) -> Bool {
        sequence(first: layer, next: \.superlayer).contains {
          session.departingLayers.contains($0)
        }
      }
      if let view = session.views[id], matches(view.layer) { return true }
      if let paintLayer = paintLayerFor(id, on: session), matches(paintLayer) { return true }
      return false
    #else
      return false
    #endif
  }

  func prepareExit(_ id: UInt32, on session: SessionView) {
    guard let state = animStates[id], !state.exitSpecs.isEmpty else { return }
    guard !isDeparting(id, on: session) else { return }
    if let live = session.snapshot?.node(id), live.generation == state.generation {
      return
    }
    if isReduceMotionEnabled { return }
    let view = session.views[id]
    let paintLayer = paintLayerFor(id, on: session)
    if let view {
      guard view.window != nil else { return }
    } else {
      guard session.window != nil else { return }
    }
    if let snapshot = session.snapshot {
      var ancestor = state.parentId
      while ancestor >= 0 {
        let aid = UInt32(ancestor)
        if snapshot.node(aid) == nil { return }
        ancestor = snapshot.parent(aid)
      }
      if let superview = view?.superview, superview !== session, superview.tag > 0 {
        let svId = UInt32(bitPattern: Int32(truncatingIfNeeded: superview.tag))
        if snapshot.node(svId) == nil { return }
      }
    }
    guard let parentLayer = view?.layer.superlayer ?? paintLayer?.superlayer else { return }
    let sourceLayer = view?.layer ?? paintLayer!
    let styleLayer = paintLayer ?? sourceLayer

    var maxEnd: Double = 0
    for spec in state.exitSpecs where !spec.paused && (!spec.infinite || spec.durationMs == 0) {
      let active =
        (spec.durationMs == 0 || (!spec.infinite && spec.iterations == 0))
        ? 0.0 : Double(spec.durationMs) * Double(spec.iterations)
      let end = Double(spec.delayMs) + active
      if end > maxEnd { maxEnd = end }
    }
    if maxEnd <= 0 { return }

    let bounds = sourceLayer.bounds
    let presented = sourceLayer.presentation()
    let liveTransform = presented?.transform ?? sourceLayer.transform
    let liveOpacity = presented?.opacity ?? sourceLayer.opacity
    let exitHasBg = state.exitSpecs.contains { spec in
      spec.stops.contains { $0.background != nil }
    }

    let ghost = CALayer()
    suppressLayerActions(ghost)
    ghost.bounds = bounds
    ghost.position = sourceLayer.position
    ghost.anchorPoint = sourceLayer.anchorPoint
    ghost.zPosition = sourceLayer.zPosition
    ghost.transform = liveTransform
    ghost.opacity = liveOpacity
    ghost.cornerRadius = styleLayer.cornerRadius
    ghost.cornerCurve = styleLayer.cornerCurve
    ghost.maskedCorners = styleLayer.maskedCorners
    ghost.masksToBounds = styleLayer.masksToBounds || styleLayer.cornerRadius > 0

    let scale = displayScale(for: view, on: session)
    let maxDim = max(bounds.width, bounds.height)
    let renderScale = maxDim > 0 ? min(scale, maxGhostPixels / maxDim) : scale
    ghost.contentsScale = max(renderScale, 0.001)
    let savedBg = styleLayer.backgroundColor

    if bounds.width > 0 && bounds.height > 0 && bounds.width * renderScale >= 1
      && bounds.height * renderScale >= 1
    {
      let savedViewOp = view?.layer.opacity
      let savedPaintOp = paintLayer?.opacity
      CATransaction.begin()
      CATransaction.setDisableActions(true)
      view?.layer.opacity = 1
      paintLayer?.opacity = 1
      if exitHasBg { styleLayer.backgroundColor = nil }
      CATransaction.commit()

      let format = UIGraphicsImageRendererFormat()
      format.scale = renderScale
      format.opaque = false
      let renderer = UIGraphicsImageRenderer(size: bounds.size, format: format)
      let image = renderer.image { ctx in
        if let view, liveOpacity == 1, savedViewOp == 1, !exitHasBg,
          drawExitShadows(
            view, over: paintLayer, from: presented, bounds: bounds, in: ctx.cgContext)
        {
          return
        }
        paintLayer?.render(in: ctx.cgContext)
        view?.layer.render(in: ctx.cgContext)
      }
      ghost.contents = image.cgImage

      CATransaction.begin()
      CATransaction.setDisableActions(true)
      if let savedViewOp { view?.layer.opacity = savedViewOp }
      if let savedPaintOp { paintLayer?.opacity = savedPaintOp }
      if exitHasBg { styleLayer.backgroundColor = savedBg }
      CATransaction.commit()
    }
    if exitHasBg {
      ghost.backgroundColor = savedBg
    }
    parentLayer.insertSublayer(ghost, above: sourceLayer)

    let ghostId = nextGhostId
    nextGhostId &+= 1
    let predecessor = parentLayer.sublayers?.prefix(while: { $0 !== sourceLayer })
      .last(where: { $0 !== paintLayer })
    activeGhosts[ghostId] = ExitLayer(layer: ghost, predecessor: predecessor)
    let isDark = isDarkScheme(for: view, on: session)
    let restAlpha = CGFloat(liveOpacity)
    var exitRestTransform = restingTransform(for: id, size: bounds.size, on: session)
    exitRestTransform.offset = CGPoint(x: liveTransform.m41, y: liveTransform.m42)
    exitRestTransform.depth = liveTransform.m43
    if CATransform3DIsAffine(liveTransform) {
      exitRestTransform.scale = hypot(liveTransform.m11, liveTransform.m12)
      exitRestTransform.angle = atan2(liveTransform.m12, liveTransform.m11) * 180 / .pi
      exitRestTransform.axisX = 0
      exitRestTransform.axisY = 0
      exitRestTransform.axisZ = 1
    }
    let exitRestBgPair = restingBackgroundPair(for: id, on: session)

    CATransaction.begin()
    CATransaction.setCompletionBlock { [weak self, weak ghost] in
      let finish: () -> Void = {
        MainActor.assumeIsolated {
          self?.activeGhosts.removeValue(forKey: ghostId)
          ghost?.removeAllAnimations()
          ghost?.removeFromSuperlayer()
        }
      }
      if Thread.isMainThread {
        finish()
      } else {
        DispatchQueue.main.async(execute: finish)
      }
    }
    var initialExitPose = MotionPose()
    for (idx, spec) in state.exitSpecs.enumerated()
    where !spec.paused && !(spec.infinite && spec.durationMs > 0) {
      let exitDelayDelegate = makeExitDelayDelegate(
        spec,
        index: idx,
        ghost: ghost,
        size: bounds.size,
        restingAlpha: restAlpha,
        restingTransform: liveTransform,
        restTransform: exitRestTransform,
        restingBg: savedBg,
        restingBgPair: exitRestBgPair,
        isDark: isDark
      )
      let outcome = attachSingleKeyframeSpec(
        spec,
        index: idx,
        initialLocalTime: 0.0,
        nodeId: id,
        runToken: 0,
        layers: [ghost],
        bgLayer: ghost,
        size: bounds.size,
        restingAlpha: restAlpha,
        restTransform: exitRestTransform,
        restingBg: savedBg,
        isDark: isDark,
        isExit: true,
        exitDelayDelegate: exitDelayDelegate
      )
      switch outcome {
      case .delayedZeroActive:
        if spec.fillMode == 2 || spec.fillMode == 3 {
          let forwards = (spec.direction == 0 || spec.direction == 2)
          let p = forwards ? 0.0 : 1.0
          initialExitPose.merge(
            sampleSpec(
              spec,
              atProgress: p,
              size: bounds.size,
              restingAlpha: restAlpha,
              restTransform: exitRestTransform,
              restingBgPair: exitRestBgPair
            )
          )
        }
      case .completedImmediately:
        if spec.fillMode == 1 || spec.fillMode == 3 {
          Self.pruneGhostKeys(ghost, before: idx, keyPaths: Self.animatedKeyPaths(of: spec))
          let p = Self.finalDirectedProgress(
            direction: spec.direction, iterations: spec.iterations, infinite: spec.infinite
          )
          initialExitPose.merge(
            sampleSpec(
              spec,
              atProgress: p,
              size: bounds.size,
              restingAlpha: restAlpha,
              restTransform: exitRestTransform,
              restingBgPair: exitRestBgPair
            )
          )
        }
      default:
        break
      }
    }
    if !initialExitPose.isEmpty {
      if let op = initialExitPose.opacity {
        ghost.opacity = Float(min(max(CGFloat(op), 0), 1))
      }
      if initialExitPose.hasTransform {
        ghost.transform = makeTransform(
          for: initialExitPose, restTransform: exitRestTransform
        )
      }
      if let bg = initialExitPose.background {
        ghost.backgroundColor = packedCGColor(isDark ? bg.1 : bg.0)
      }
    }
    CATransaction.commit()
  }

  private func pruneGhosts(attachedTo viewLayer: CALayer?, paintLayer: CALayer?) {
    guard !activeGhosts.isEmpty else { return }
    var removed: [UInt64] = []
    for (key, exit) in activeGhosts {
      let ghost = exit.layer
      let sup = ghost.superlayer
      if (viewLayer != nil && sup === viewLayer) || (paintLayer != nil && sup === paintLayer) {
        ghost.removeAllAnimations()
        ghost.removeFromSuperlayer()
        removed.append(key)
      }
    }
    for key in removed {
      activeGhosts.removeValue(forKey: key)
    }
  }

  func retire(_ id: UInt32, on session: SessionView) {
    let departing = isDeparting(id, on: session)
    retirePress(id, departing: departing, on: session)
    retireKeyframes(id, departing: departing, on: session)
    if !departing {
      let view = session.views[id]
      let paintLayer = paintLayerFor(id, on: session)
      clearPaintAnimations(paintLayer)
      pruneGhosts(attachedTo: view?.layer, paintLayer: paintLayer)
    }
  }

  func resetPooledLayer(_ layer: CALayer) {
    clearPaintAnimations(layer)
    pruneGhosts(attachedTo: nil, paintLayer: layer)
  }

  func resetRecycled(_ id: UInt32, _ view: UIView, on session: SessionView) {
    self.session = session
    if let old = pressStates.removeValue(forKey: id) {
      old.control?.removeTarget(self, action: nil, for: .allEvents)
    }
    if let control = view as? UIControl {
      control.removeTarget(self, action: nil, for: .allEvents)
    }
    let paintLayer = paintLayerFor(id, on: session)
    removePressAnimations(from: view.layer)
    clearShadowPress(id, on: session)
    if let paintLayer {
      removePressAnimations(from: paintLayer)
    }
    if let state = animStates.removeValue(forKey: id) {
      for key in state.keys {
        removeKeyframe(key, view: view, paintLayer: paintLayer)
      }
    }
    clearPaintAnimations(paintLayer)
    pruneGhosts(attachedTo: view.layer, paintLayer: paintLayer)
    CATransaction.begin()
    CATransaction.setDisableActions(true)
    view.layer.transform = CATransform3DIdentity
    view.alpha = 1
    view.layer.opacity = 1
    view.layer.backgroundColor = nil
    if let paintLayer {
      paintLayer.transform = CATransform3DIdentity
      paintLayer.opacity = 1
      paintLayer.backgroundColor = nil
      #if APPEARANCE
        session.paintCache.removeValue(forKey: ObjectIdentifier(paintLayer))
      #endif
    }
    syncBoxShadowTransformHook(session, id, CATransform3DIdentity)
    CATransaction.commit()
  }

  func clearShadowPress(_ id: UInt32, on session: SessionView) {
    for layer in outerShadowLayers(session, id) {
      layer.removeAnimation(forKey: "exact.press.transform")
    }
  }

  func gestureVisual(
    for id: UInt32, rest: MotionRestTransform, alpha: CGFloat
  ) -> (CATransform3D, CGFloat)? {
    let press = pressStates[id]
    let held = animStates[id]?.committedPose
    guard press != nil || held?.hasTransform == true || held?.opacity != nil else { return nil }
    let row = press?.isPressed == true ? press?.row : nil
    let matrix = makeTransform(for: held ?? MotionPose(), restTransform: rest, press: row)
    let opacity = pressedAlpha(held?.opacity.map { CGFloat($0) } ?? alpha, row)

    // An explicit press animation masks model updates. Let a moving channel take
    // over while a stationary one finishes its press curve.
    if let press, let layer = press.control?.layer, let session {
      if press.row.flags & MotionPressFlag.hasScale != 0,
        !CATransform3DEqualToTransform(layer.transform, matrix)
      {
        cancelStalePressTransform(id, layer: layer, target: matrix, on: session)
      }
      if press.row.flags & MotionPressFlag.hasOpacity != 0, layer.opacity != Float(opacity) {
        cancelStalePressOpacity(id, layer: layer, target: Float(opacity), on: session)
      }
    }
    return (matrix, opacity)
  }

  private func syncPress(_ id: UInt32, on session: SessionView) {
    guard let snapshot = session.snapshot,
      let row: ExactScenePressFeedback = snapshot.row(id, .pressfeedback),
      row.flags != 0
    else {
      retirePress(id, departing: false, on: session)
      return
    }
    let control = session.views[id] as? UIControl
    let previousRow = pressStates[id]?.row
    var state = pressStates[id] ?? PressState(row: row, control: nil, isPressed: false)
    state.row = row
    if state.control !== control {
      state.control?.removeTarget(self, action: nil, for: .allEvents)
      state.control = control
      if let control {
        control.addTarget(
          self, action: #selector(handlePressDown(_:)), for: [.touchDown, .touchDragEnter]
        )
        control.addTarget(
          self, action: #selector(handlePressUp(_:)),
          for: [.touchUpInside, .touchUpOutside, .touchCancel, .touchDragExit]
        )
      }
      state.isPressed = false
    }
    guard let control, control.isEnabled, control.isUserInteractionEnabled else {
      let wasPressed = state.isPressed
      state.isPressed = false
      pressStates[id] = state
      if wasPressed {
        applyPressVisual(id, row: previousRow ?? row, pressed: false, animated: false, on: session)
      }
      return
    }
    pressStates[id] = state
    if state.isPressed {
      if let prev = previousRow {
        let channelMask =
          MotionPressFlag.hasOpacity | MotionPressFlag.hasScale | MotionPressFlag.hasBg
        let droppedFlags = (prev.flags & ~row.flags) & channelMask
        if droppedFlags != 0 {
          var droppedRow = prev
          droppedRow.flags = droppedFlags
          applyPressVisual(id, row: droppedRow, pressed: false, animated: false, on: session)
        }
      }
      applyPressVisual(id, row: row, pressed: true, animated: false, on: session)
    } else {
      inheritPressRelease(
        from: control.layer, to: paintLayerFor(id, on: session),
        shadows: outerShadowLayers(session, id)
      )
    }
  }

  @objc private func handlePressDown(_ control: UIControl) {
    guard let session, control.isEnabled, control.isUserInteractionEnabled else { return }
    let id = UInt32(bitPattern: Int32(truncatingIfNeeded: control.tag))
    guard var state = pressStates[id], state.control === control else { return }
    if state.isPressed { return }
    state.isPressed = true
    pressStates[id] = state
    applyPressVisual(id, row: state.row, pressed: true, animated: true, on: session)
  }

  @objc private func handlePressUp(_ control: UIControl) {
    guard let session else { return }
    let id = UInt32(bitPattern: Int32(truncatingIfNeeded: control.tag))
    guard var state = pressStates[id], state.control === control else { return }
    if !state.isPressed { return }
    state.isPressed = false
    pressStates[id] = state
    applyPressVisual(id, row: state.row, pressed: false, animated: true, on: session)
  }

  private func flushElapsedEnterSpecs(
    for id: UInt32, on session: SessionView, reapplyPress: Bool = true
  ) {
    guard let state = animStates[id], !state.keys.isEmpty else { return }
    let now = CACurrentMediaTime()
    for (idx, spec) in state.enterSpecs.enumerated() {
      guard !spec.paused, !state.completedSpecs.contains(idx) else { continue }
      let dur = Double(spec.durationMs) / 1000.0
      let delay = Double(spec.delayMs) / 1000.0
      let isZeroActive = dur == 0.0 || (!spec.infinite && spec.iterations == 0.0)
      if spec.infinite && !isZeroActive { continue }
      let activeDur = isZeroActive ? 0.0 : (dur * Double(spec.iterations))
      let endSec = max(delay + activeDur, 0.0)
      let start = state.specStartTimes[idx] ?? state.attachedAt
      if now >= start + endSec {
        handleEnterSpecCompleted(
          nodeId: id, specIndex: idx, runToken: state.runToken, reapplyPress: reapplyPress
        )
      }
    }
  }

  private func applyPressVisual(
    _ id: UInt32,
    row: ExactScenePressFeedback,
    pressed: Bool,
    animated: Bool,
    on session: SessionView
  ) {
    guard let view = session.views[id] else { return }
    flushElapsedEnterSpecs(for: id, on: session, reapplyPress: false)
    let paintLayer = paintLayerFor(id, on: session)
    let dur: CFTimeInterval = (animated && !isReduceMotionEnabled) ? pressDuration : 0
    let timing = CAMediaTimingFunction(name: .easeOut)
    let committed = animStates[id]?.committedPose
    let gesture =
      row.flags & MotionPressFlag.hasOpacity != 0 && committed?.opacity == nil
      ? gestureMotionPose(session, id) : nil

    CATransaction.begin()
    CATransaction.setDisableActions(true)

    if row.flags & MotionPressFlag.hasOpacity != 0 {
      let restAlpha =
        committed?.opacity.map { CGFloat($0) }
        ?? gesture?.alpha ?? restingAlpha(for: id, on: session)
      let targetAlpha = pressedAlpha(restAlpha, pressed ? row : nil)
      let targetFloat = Float(targetAlpha)
      let oldViewOp = view.layer.presentation()?.opacity ?? view.layer.opacity
      view.alpha = targetAlpha
      animatePressProp(
        on: view.layer, keyPath: "opacity", key: "exact.press.opacity",
        from: oldViewOp, to: targetFloat, duration: dur, timing: timing
      )
      if let paintLayer {
        let oldPaintOp = paintLayer.presentation()?.opacity ?? paintLayer.opacity
        paintLayer.opacity = targetFloat
        animatePressProp(
          on: paintLayer, keyPath: "opacity", key: "exact.press.opacity",
          from: oldPaintOp, to: targetFloat, duration: dur, timing: timing
        )
      }
    }

    if row.flags & MotionPressFlag.hasScale != 0 {
      let size = targetBoundsSize(for: id, view: view, on: session)
      let restTransform = gesture?.transform ?? restingTransform(for: id, size: size, on: session)
      let target = makeTransform(
        for: committed ?? MotionPose(), restTransform: restTransform, press: pressed ? row : nil)
      let start = view.layer.presentation()?.transform ?? view.layer.transform
      view.layer.transform = target
      paintLayer?.transform = target
      syncBoxShadowTransformHook(session, id, target)
      func animate(_ layer: CALayer) {
        animatePressProp(
          on: layer, keyPath: "transform", key: "exact.press.transform",
          from: NSValue(caTransform3D: start), to: NSValue(caTransform3D: target),
          duration: dur, timing: timing
        )
      }
      animate(view.layer)
      if let paintLayer { animate(paintLayer) }
      for layer in outerShadowLayers(session, id) { animate(layer) }
    }

    if row.flags & MotionPressFlag.hasBg != 0 {
      let bgLayer = paintLayer ?? view.layer
      let oldBg = bgLayer.presentation()?.backgroundColor ?? bgLayer.backgroundColor
      let targetBg: CGColor?
      if pressed {
        targetBg = resolvePackedColor(row.bg_light, row.bg_dark, for: view, on: session).cgColor
      } else if let cbg = committed?.background {
        targetBg = resolvePackedColor(cbg.0, cbg.1, for: view, on: session).cgColor
      } else {
        targetBg = restingBackgroundColor(for: id, view: view, on: session)
      }
      bgLayer.backgroundColor = targetBg
      if dur > 0, let fromColor = oldBg ?? UIColor.clear.cgColor as CGColor?,
        let toColor = targetBg ?? UIColor.clear.cgColor as CGColor?
      {
        animatePressProp(
          on: bgLayer, keyPath: "backgroundColor", key: "exact.press.backgroundColor",
          from: fromColor, to: toColor, duration: dur, timing: timing
        )
      } else {
        bgLayer.removeAnimation(forKey: "exact.press.backgroundColor")
      }
    }

    CATransaction.commit()
  }

  private func retirePress(_ id: UInt32, departing: Bool, on session: SessionView) {
    guard let old = pressStates.removeValue(forKey: id) else { return }
    old.control?.removeTarget(self, action: nil, for: .allEvents)
    if departing { return }
    clearShadowPress(id, on: session)
    if let view = session.views[id] {
      removePressAnimations(from: view.layer)
    }
    if let paintLayer = paintLayerFor(id, on: session) {
      removePressAnimations(from: paintLayer)
    }
    if old.isPressed {
      applyPressVisual(id, row: old.row, pressed: false, animated: false, on: session)
    }
  }

  // MARK: - Part B: CSS Keyframe Animations

  private func recomputeCommittedPose(
    for state: AnimState,
    size: CGSize,
    restingAlpha: CGFloat,
    restTransform: MotionRestTransform,
    restingBgPair: (UInt32, UInt32)?
  ) -> MotionPose {
    var pose = MotionPose()
    for (idx, spec) in state.enterSpecs.enumerated() {
      if spec.stops.isEmpty { continue }
      if state.reducedMotion {
        if spec.paused {
          let localT = state.pausedTimes[idx] ?? 0.0
          if let p = Self.directedProgress(spec, atLocalTime: localT) {
            pose.merge(
              sampleSpec(
                spec, atProgress: p, size: size, restingAlpha: restingAlpha,
                restTransform: restTransform, restingBgPair: restingBgPair
              ))
          }
        } else if (!spec.infinite || spec.durationMs == 0)
          && (spec.fillMode == 1 || spec.fillMode == 3)
        {
          let p = Self.finalDirectedProgress(
            direction: spec.direction, iterations: spec.iterations, infinite: spec.infinite
          )
          pose.merge(
            sampleSpec(
              spec, atProgress: p, size: size, restingAlpha: restingAlpha,
              restTransform: restTransform, restingBgPair: restingBgPair
            ))
        }
        continue
      }
      if spec.paused {
        let localT = state.pausedTimes[idx] ?? 0.0
        if let p = Self.directedProgress(spec, atLocalTime: localT) {
          pose.merge(
            sampleSpec(
              spec, atProgress: p, size: size, restingAlpha: restingAlpha,
              restTransform: restTransform, restingBgPair: restingBgPair
            ))
        }
        continue
      }
      if state.completedSpecs.contains(idx) {
        if spec.fillMode == 1 || spec.fillMode == 3 {
          let p = Self.finalDirectedProgress(
            direction: spec.direction, iterations: spec.iterations, infinite: spec.infinite
          )
          pose.merge(
            sampleSpec(
              spec, atProgress: p, size: size, restingAlpha: restingAlpha,
              restTransform: restTransform, restingBgPair: restingBgPair
            ))
        }
      } else if state.pendingDelayedSpecs.contains(idx) {
        if spec.fillMode == 2 || spec.fillMode == 3 {
          let forwards = (spec.direction == 0 || spec.direction == 2)
          let p = forwards ? 0.0 : 1.0
          pose.merge(
            sampleSpec(
              spec, atProgress: p, size: size, restingAlpha: restingAlpha,
              restTransform: restTransform, restingBgPair: restingBgPair
            ))
        }
      }
    }
    if state.superseded.contains(.opacity) { pose.opacity = nil }
    if state.superseded.contains(.translate) { pose.translate = nil }
    if state.superseded.contains(.scale) { pose.scale = nil }
    if state.superseded.contains(.rotate) { pose.rotateDeg = nil }
    if state.superseded.contains(.background) { pose.background = nil }
    return pose
  }

  private func specTouches(_ spec: MotionAnimSpec, channel: PoseChannel) -> Bool {
    spec.stops.contains { stop in
      switch channel {
      case .opacity: return stop.opacity != nil
      case .translate: return stop.translate != nil
      case .scale: return stop.scale != nil
      case .rotate: return stop.rotate != nil
      case .background: return stop.background != nil
      }
    }
  }

  private func isHeldByCompletedPose(_ state: AnimState, channel: PoseChannel) -> Bool {
    var heldByCompleted = false
    for (idx, spec) in state.enterSpecs.enumerated() {
      guard specTouches(spec, channel: channel) else { continue }
      let isCompletedFill: Bool
      if state.reducedMotion {
        isCompletedFill =
          !spec.paused && (!spec.infinite || spec.durationMs == 0)
          && (spec.fillMode == 1 || spec.fillMode == 3)
      } else {
        isCompletedFill =
          !spec.paused && state.completedSpecs.contains(idx)
          && (spec.fillMode == 1 || spec.fillMode == 3)
      }
      if isCompletedFill {
        heldByCompleted = true
      } else if spec.paused || state.pendingDelayedSpecs.contains(idx)
        || (!state.reducedMotion && !state.completedSpecs.contains(idx))
      {
        heldByCompleted = false
      }
    }
    return heldByCompleted
  }

  private func isOverriddenByLaterCompletedFill(
    _ specIndex: Int, channel: PoseChannel, in state: AnimState
  ) -> Bool {
    for j in (specIndex + 1)..<state.enterSpecs.count {
      let later = state.enterSpecs[j]
      if state.completedSpecs.contains(j) && (later.fillMode == 1 || later.fillMode == 3)
        && specTouches(later, channel: channel)
      {
        return true
      }
    }
    return false
  }

  private func clearSupersededIfNotOverridden(
    specIndex: Int, spec: MotionAnimSpec, in state: inout AnimState
  ) {
    for channel in PoseChannel.allCases
    where specTouches(spec, channel: channel)
      && !isOverriddenByLaterCompletedFill(specIndex, channel: channel, in: state)
    {
      state.superseded.remove(channel)
    }
  }

  private func updateRestingTransform(_ rest: MotionRestTransform, in state: inout AnimState) {
    let old = state.lastRestingTransform
    guard old != rest else { return }
    state.lastRestingTransform = rest
    if (old.offset != rest.offset || old.depth != rest.depth)
      && isHeldByCompletedPose(state, channel: .translate)
    {
      state.superseded.insert(.translate)
      state.committedPose.translate = nil
    }
    if old.scale != rest.scale && isHeldByCompletedPose(state, channel: .scale) {
      state.superseded.insert(.scale)
      state.committedPose.scale = nil
    }
    if (old.angle != rest.angle || old.axisX != rest.axisX || old.axisY != rest.axisY
      || old.axisZ != rest.axisZ) && isHeldByCompletedPose(state, channel: .rotate)
    {
      state.superseded.insert(.rotate)
      state.committedPose.rotateDeg = nil
    }
  }

  private func specHoldsCommittedPose(
    _ spec: MotionAnimSpec, at idx: Int, in state: AnimState
  ) -> Bool {
    if spec.stops.isEmpty { return false }
    if spec.paused {
      return Self.directedProgress(spec, atLocalTime: state.pausedTimes[idx] ?? 0.0) != nil
    }
    if state.completedSpecs.contains(idx) {
      return spec.fillMode == 1 || spec.fillMode == 3
    }
    return false
  }

  private func pruneOverriddenEarlierKeys(
    overridingIndex: Int,
    spec: MotionAnimSpec,
    state: inout AnimState,
    view: UIView?,
    paintLayer: CALayer?
  ) {
    let overridden = Self.animatedKeyPaths(of: spec)
    guard !overridden.isEmpty else { return }
    state.keys.removeAll { key in
      guard let (idx, keyPath) = Self.parseKeyframeKey(key),
        idx < overridingIndex,
        overridden.contains(keyPath)
      else { return false }
      removeKeyframe(key, view: view, paintLayer: paintLayer)
      return true
    }
  }

  private func pruneAllOverriddenEarlierKeys(
    state: inout AnimState,
    view: UIView?,
    paintLayer: CALayer?
  ) {
    for (j, spec) in state.enterSpecs.enumerated()
    where specHoldsCommittedPose(spec, at: j, in: state) {
      pruneOverriddenEarlierKeys(
        overridingIndex: j, spec: spec, state: &state, view: view, paintLayer: paintLayer
      )
    }
  }

  func handleEnterSpecCompleted(
    nodeId: UInt32, specIndex: Int, runToken: UInt64, reapplyPress: Bool = true
  ) {
    guard let session, var state = animStates[nodeId], state.runToken == runToken else { return }
    guard specIndex >= 0, specIndex < state.enterSpecs.count,
      !state.completedSpecs.contains(specIndex)
    else { return }
    state.completedSpecs.insert(specIndex)
    state.pendingDelayedSpecs.remove(specIndex)

    let spec = state.enterSpecs[specIndex]
    if spec.fillMode == 1 || spec.fillMode == 3 {
      clearSupersededIfNotOverridden(specIndex: specIndex, spec: spec, in: &state)
    }

    let prefix = "exact.keyframe.\(specIndex)."
    let view = session.views[nodeId]
    let paintLayer = paintLayerFor(nodeId, on: session)
    let size = targetBoundsSize(for: nodeId, view: view, on: session)
    let restAlpha = restingAlpha(for: nodeId, on: session)
    let restTransform = restingTransform(for: nodeId, size: size, on: session)
    let restBgPair = restingBackgroundPair(for: nodeId, on: session)
    let oldPose = state.committedPose
    let newPose = recomputeCommittedPose(
      for: state,
      size: size,
      restingAlpha: restAlpha,
      restTransform: restTransform,
      restingBgPair: restBgPair
    )
    state.committedPose = newPose

    CATransaction.begin()
    CATransaction.setDisableActions(true)
    for key in state.keys where key.hasPrefix(prefix) {
      removeKeyframe(key, view: view, paintLayer: paintLayer)
    }
    state.keys.removeAll { $0.hasPrefix(prefix) }
    if spec.fillMode == 1 || spec.fillMode == 3 {
      pruneOverriddenEarlierKeys(
        overridingIndex: specIndex, spec: spec, state: &state, view: view, paintLayer: paintLayer
      )
    }
    animStates[nodeId] = state
    applyPoseTransition(
      from: oldPose,
      to: newPose,
      for: nodeId,
      view: view,
      paintLayer: paintLayer,
      size: size,
      restTransform: restTransform,
      isDark: isDarkScheme(for: view, on: session),
      on: session
    )
    CATransaction.commit()

    if reapplyPress, let press = pressStates[nodeId], press.isPressed {
      applyPressVisual(nodeId, row: press.row, pressed: true, animated: false, on: session)
    }
  }

  private func syncKeyframes(_ id: UInt32, on session: SessionView) {
    guard let snapshot = session.snapshot,
      snapshot.row(id, .keyframeanim) as ExactSceneKeyframeAnim? != nil
    else {
      retireKeyframes(id, departing: false, on: session)
      return
    }
    let wire = stringBytes {
      exact_snapshot_side_text(snapshot.raw, SceneTable.keyframeanim.rawValue, UInt64(id), $0)
    }
    guard let decoded = MotionWire.decode(wire) else {
      retireKeyframes(id, departing: false, on: session)
      return
    }
    let gen = snapshot.node(id)?.generation ?? 0
    let parentId = snapshot.parent(id)
    let view = session.views[id]
    let paintLayer = paintLayerFor(id, on: session)
    let viewLayerId = view.map { ObjectIdentifier($0.layer) }
    let paintLayerId = paintLayer.map { ObjectIdentifier($0) }
    let size = targetBoundsSize(for: id, view: view, on: session)
    let isDark = isDarkScheme(for: view, on: session)
    let reduced = isReduceMotionEnabled
    let hasPct = decoded.enter.contains { spec in
      spec.stops.contains { s in
        if let t = s.translate { return t.2 != 0 || t.3 != 0 }
        return false
      }
    }
    let hasBgTrack = decoded.enter.contains { spec in
      spec.stops.contains { $0.background != nil }
    }
    let restEffect = (snapshot.row(id, .effect) as ExactSceneEffect?)?.opacity
    let restBgPair = restingBackgroundPair(for: id, on: session)
    let resting = authoredTransform(for: id, size: size, on: session)

    flushElapsedEnterSpecs(for: id, on: session)

    if var existing = animStates[id] {
      existing.generation = gen
      existing.parentId = parentId
      existing.exitSpecs = decoded.exit
      let sizeUnchanged = !existing.hasPercentTranslate || existing.lastSize == size
      let layersUnchanged =
        existing.lastViewLayerId == viewLayerId && existing.lastPaintLayerId == paintLayerId
      let schemeUnchanged = !existing.hasBackgroundTrack || existing.isDark == isDark
      let sameSpecsModuloPaused =
        existing.enterSpecs.count == decoded.enter.count
        && zip(existing.enterSpecs, decoded.enter).allSatisfy {
          Self.sameSpecIgnoringPaused($0, $1)
        }

      if sameSpecsModuloPaused && layersUnchanged && existing.reducedMotion == reduced {
        let preSupersedePose = existing.committedPose
        if existing.lastRestingEffect != restEffect {
          existing.lastRestingEffect = restEffect
          if isHeldByCompletedPose(existing, channel: .opacity) {
            existing.superseded.insert(.opacity)
            existing.committedPose.opacity = nil
          }
        }
        if existing.lastRestingBg?.0 != restBgPair?.0 || existing.lastRestingBg?.1 != restBgPair?.1
        {
          existing.lastRestingBg = restBgPair
          if isHeldByCompletedPose(existing, channel: .background) {
            existing.superseded.insert(.background)
            existing.committedPose.background = nil
          }
        }
        updateRestingTransform(resting, in: &existing)

        if existing.enterSpecs == decoded.enter
          && (existing.keys.isEmpty || (sizeUnchanged && schemeUnchanged))
        {
          let needsResizeRecompute = existing.keys.isEmpty && !sizeUnchanged
          existing.lastSize = size
          existing.isDark = isDark
          let restTransform = restingTransform(for: id, size: size, on: session)
          if needsResizeRecompute {
            let restAlpha = restingAlpha(for: id, on: session)
            existing.committedPose = recomputeCommittedPose(
              for: existing,
              size: size,
              restingAlpha: restAlpha,
              restTransform: restTransform,
              restingBgPair: restBgPair
            )
          }
          animStates[id] = existing
          if !preSupersedePose.isEmpty || !existing.committedPose.isEmpty {
            CATransaction.begin()
            CATransaction.setDisableActions(true)
            applyPoseTransition(
              from: preSupersedePose,
              to: existing.committedPose,
              for: id,
              view: view,
              paintLayer: paintLayer,
              size: size,
              restTransform: restTransform,
              isDark: isDark,
              on: session
            )
            CATransaction.commit()
          }
          if let press = pressStates[id], press.isPressed {
            applyPressVisual(id, row: press.row, pressed: true, animated: false, on: session)
          }
          return
        } else if !reduced {
          // Only `paused` toggled and/or size/appearance changed with running specs:
          // preserve `completedSpecs` and elapsed progress on running specs!
          var targetLayers: [CALayer] = []
          if let v = view { targetLayers.append(v.layer) }
          if let pl = paintLayer { targetLayers.append(pl) }
          if let primaryBg = paintLayer ?? view?.layer, !targetLayers.isEmpty {
            let now = CACurrentMediaTime()
            let oldSpecs = existing.enterSpecs
            let reattachRunning = !sizeUnchanged || !schemeUnchanged
            existing.enterSpecs = decoded.enter
            existing.lastSize = size
            existing.isDark = isDark
            if reattachRunning {
              let token = nextRunToken
              nextRunToken &+= 1
              for key in existing.keys {
                removeKeyframe(key, view: view, paintLayer: paintLayer)
              }
              existing.runToken = token
              existing.keys = []
              existing.pendingDelayedSpecs.removeAll()
            }

            var toAttach: [(Int, Double)] = []
            for (idx, newSpec) in decoded.enter.enumerated() {
              let oldSpec = oldSpecs[idx]
              if !oldSpec.paused && newSpec.paused {
                let elapsed = max(now - (existing.specStartTimes[idx] ?? existing.attachedAt), 0.0)
                existing.pausedTimes[idx] = elapsed
                existing.pendingDelayedSpecs.remove(idx)
                clearSupersededIfNotOverridden(specIndex: idx, spec: newSpec, in: &existing)
                if !reattachRunning {
                  let prefix = "exact.keyframe.\(idx)."
                  for key in existing.keys where key.hasPrefix(prefix) {
                    removeKeyframe(key, view: view, paintLayer: paintLayer)
                  }
                  existing.keys.removeAll { $0.hasPrefix(prefix) }
                }
              } else if oldSpec.paused && !newSpec.paused {
                let resumedAt = existing.pausedTimes.removeValue(forKey: idx) ?? 0.0
                existing.specStartTimes[idx] = now - resumedAt
                toAttach.append((idx, resumedAt))
              } else if reattachRunning && !newSpec.paused && !existing.completedSpecs.contains(idx)
              {
                let elapsed = max(now - (existing.specStartTimes[idx] ?? existing.attachedAt), 0.0)
                toAttach.append((idx, elapsed))
              }
            }

            let restAlpha = restingAlpha(for: id, on: session)
            let restTransform = restingTransform(for: id, size: size, on: session)
            let restBg = restingBackgroundColor(for: id, view: view, on: session)
            var newPose = recomputeCommittedPose(
              for: existing,
              size: size,
              restingAlpha: restAlpha,
              restTransform: restTransform,
              restingBgPair: restBgPair
            )

            CATransaction.begin()
            CATransaction.setDisableActions(true)
            if !preSupersedePose.isEmpty || !newPose.isEmpty {
              applyPoseTransition(
                from: preSupersedePose,
                to: newPose,
                for: id,
                view: view,
                paintLayer: paintLayer,
                size: size,
                restTransform: restTransform,
                isDark: isDark,
                on: session
              )
            }
            var poseChangedAfterAttach = false
            for (idx, localTime) in toAttach {
              let outcome = attachSingleKeyframeSpec(
                decoded.enter[idx],
                index: idx,
                initialLocalTime: localTime,
                nodeId: id,
                runToken: existing.runToken,
                layers: targetLayers,
                bgLayer: primaryBg,
                size: size,
                restingAlpha: restAlpha,
                restTransform: restTransform,
                restingBg: restBg,
                isDark: isDark,
                isExit: false
              )
              switch outcome {
              case .running(let added):
                existing.keys.append(contentsOf: added)
              case .delayedZeroActive(let added):
                existing.pendingDelayedSpecs.insert(idx)
                existing.keys.append(contentsOf: added)
                if decoded.enter[idx].fillMode == 2 || decoded.enter[idx].fillMode == 3 {
                  clearSupersededIfNotOverridden(
                    specIndex: idx, spec: decoded.enter[idx], in: &existing
                  )
                }
                poseChangedAfterAttach = true
              case .completedImmediately:
                existing.completedSpecs.insert(idx)
                if decoded.enter[idx].fillMode == 1 || decoded.enter[idx].fillMode == 3 {
                  clearSupersededIfNotOverridden(
                    specIndex: idx, spec: decoded.enter[idx], in: &existing
                  )
                }
                poseChangedAfterAttach = true
              case .paused, .none:
                break
              }
            }
            pruneAllOverriddenEarlierKeys(state: &existing, view: view, paintLayer: paintLayer)
            if poseChangedAfterAttach {
              let finalPose = recomputeCommittedPose(
                for: existing,
                size: size,
                restingAlpha: restAlpha,
                restTransform: restTransform,
                restingBgPair: restBgPair
              )
              applyPoseTransition(
                from: newPose,
                to: finalPose,
                for: id,
                view: view,
                paintLayer: paintLayer,
                size: size,
                restTransform: restTransform,
                isDark: isDark,
                on: session
              )
              newPose = finalPose
            }
            CATransaction.commit()

            existing.committedPose = newPose
            animStates[id] = existing
            if let press = pressStates[id], press.isPressed {
              applyPressVisual(id, row: press.row, pressed: true, animated: false, on: session)
            }
            return
          }
        }
        existing.committedPose = preSupersedePose
      }
      clearEnterAnimations(existing, id: id, on: session)
    }

    var targetLayers: [CALayer] = []
    if let v = view { targetLayers.append(v.layer) }
    if let pl = paintLayer { targetLayers.append(pl) }
    let token = nextRunToken
    nextRunToken &+= 1
    let attachNow = CACurrentMediaTime()
    guard let primaryBg = paintLayer ?? view?.layer, !targetLayers.isEmpty else {
      animStates[id] = AnimState(
        generation: gen,
        parentId: parentId,
        runToken: token,
        attachedAt: attachNow,
        enterSpecs: decoded.enter,
        exitSpecs: decoded.exit,
        keys: [],
        completedSpecs: [],
        pendingDelayedSpecs: [],
        specStartTimes: [:],
        pausedTimes: [:],
        committedPose: MotionPose(),
        hasPercentTranslate: hasPct,
        hasBackgroundTrack: hasBgTrack,
        lastSize: size,
        lastViewLayerId: viewLayerId,
        lastPaintLayerId: paintLayerId,
        lastRestingEffect: restEffect,
        lastRestingBg: restBgPair,
        lastRestingTransform: resting,
        isDark: isDark,
        reducedMotion: reduced
      )
      return
    }

    let restAlpha = restingAlpha(for: id, on: session)
    let restTransform = restingTransform(for: id, size: size, on: session)
    let restBg = restingBackgroundColor(for: id, view: view, on: session)

    var keys: [String] = []
    var completedSpecs = Set<Int>()
    var pendingDelayedSpecs = Set<Int>()
    var specStartTimes: [Int: CFTimeInterval] = [:]
    var pausedTimes: [Int: Double] = [:]

    if reduced {
      for (idx, spec) in decoded.enter.enumerated() where spec.paused {
        pausedTimes[idx] = 0.0
      }
    } else if !decoded.enter.isEmpty {
      for (idx, spec) in decoded.enter.enumerated() {
        let outcome = attachSingleKeyframeSpec(
          spec,
          index: idx,
          initialLocalTime: 0.0,
          nodeId: id,
          runToken: token,
          layers: targetLayers,
          bgLayer: primaryBg,
          size: size,
          restingAlpha: restAlpha,
          restTransform: restTransform,
          restingBg: restBg,
          isDark: isDark,
          isExit: false
        )
        switch outcome {
        case .running(let added):
          specStartTimes[idx] = attachNow
          keys.append(contentsOf: added)
        case .delayedZeroActive(let added):
          specStartTimes[idx] = attachNow
          pendingDelayedSpecs.insert(idx)
          keys.append(contentsOf: added)
        case .completedImmediately:
          specStartTimes[idx] = attachNow
          completedSpecs.insert(idx)
        case .paused:
          pausedTimes[idx] = 0.0
        case .none:
          break
        }
      }
    }

    var state = AnimState(
      generation: gen,
      parentId: parentId,
      runToken: token,
      attachedAt: attachNow,
      enterSpecs: decoded.enter,
      exitSpecs: decoded.exit,
      keys: keys,
      completedSpecs: completedSpecs,
      pendingDelayedSpecs: pendingDelayedSpecs,
      specStartTimes: specStartTimes,
      pausedTimes: pausedTimes,
      committedPose: MotionPose(),
      hasPercentTranslate: hasPct,
      hasBackgroundTrack: hasBgTrack,
      lastSize: size,
      lastViewLayerId: viewLayerId,
      lastPaintLayerId: paintLayerId,
      lastRestingEffect: restEffect,
      lastRestingBg: restBgPair,
      lastRestingTransform: resting,
      isDark: isDark,
      reducedMotion: reduced
    )
    state.committedPose = recomputeCommittedPose(
      for: state,
      size: size,
      restingAlpha: restAlpha,
      restTransform: restTransform,
      restingBgPair: restBgPair
    )

    if !state.completedSpecs.isEmpty || !state.committedPose.isEmpty {
      CATransaction.begin()
      CATransaction.setDisableActions(true)
      pruneAllOverriddenEarlierKeys(state: &state, view: view, paintLayer: paintLayer)
      if !state.committedPose.isEmpty {
        applyPose(
          state.committedPose,
          for: id,
          view: view,
          paintLayer: paintLayer,
          size: size,
          restTransform: restTransform,
          isDark: isDark,
          on: session
        )
      }
      CATransaction.commit()
    }

    animStates[id] = state
  }

  private func clearEnterAnimations(_ state: AnimState, id: UInt32, on session: SessionView) {
    let view = session.views[id]
    let paintLayer = paintLayerFor(id, on: session)
    for key in state.keys {
      removeKeyframe(key, view: view, paintLayer: paintLayer)
    }
    if !state.committedPose.isEmpty {
      CATransaction.begin()
      CATransaction.setDisableActions(true)
      if state.committedPose.opacity != nil {
        let restAlpha = restingAlpha(for: id, on: session)
        view?.alpha = restAlpha
        paintLayer?.opacity = Float(restAlpha)
      }
      if state.committedPose.hasTransform {
        let base = baseTransform(for: id, on: session)
        view?.layer.transform = base
        paintLayer?.transform = base
        syncBoxShadowTransformHook(session, id, base)
      }
      if state.committedPose.background != nil, let bgLayer = paintLayer ?? view?.layer {
        bgLayer.backgroundColor = restingBackgroundColor(for: id, view: view, on: session)
      }
      CATransaction.commit()
    }
  }

  private func retireKeyframes(_ id: UInt32, departing: Bool, on session: SessionView) {
    guard let old = animStates.removeValue(forKey: id) else { return }
    if departing { return }
    clearEnterAnimations(old, id: id, on: session)
  }
}

extension SessionView {
  func syncMotionApply(_ touched: Set<UInt32>) {
    guard let snapshot,
      MotionHost.attached(to: self) != nil
        || touched.contains(where: { id in
          snapshot.row(id, .pressfeedback) as ExactScenePressFeedback? != nil
            || snapshot.row(id, .keyframeanim) as ExactSceneKeyframeAnim? != nil
        })
    else { return }
    MotionHost.ensure(on: self).syncTouched(touched, on: self)
  }

  func reapplyMotionTransforms(_ revision: SceneRevision) {
    MotionHost.attached(to: self)?.reapplyTransforms(revision, on: self)
  }

  func prepareExitMotion(_ id: UInt32) {
    MotionHost.attached(to: self)?.prepareExit(id, on: self)
  }

  func retireMotion(_ id: UInt32) {
    MotionHost.attached(to: self)?.retire(id, on: self)
  }

  func resetRecycledMotionView(_ id: UInt32, _ view: UIView) {
    MotionHost.attached(to: self)?.resetRecycled(id, view, on: self)
  }

  func resetPooledMotionLayer(_ layer: CALayer) {
    MotionHost.attached(to: self)?.resetPooledLayer(layer)
  }

  func refreshMotionAppearance() {
    MotionHost.attached(to: self)?.refreshAppearance(on: self)
  }

  func detachMotionHost() {
    MotionHost.detach(from: self)
  }
}
