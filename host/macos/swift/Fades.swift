/// Keep animation time on the layer. A retained row can move or receive
/// different exit instructions without restarting its entrance.
@MainActor final class MacFades: AppleKeyframeTracks {
  /// Transform tracks add to the static transform the laid-out frame holds.
  typealias Track = (path: String, value: (MotionStopSpec) -> Double?)
  struct Basis: Equatable { let reduced: Bool, opacity, w, h, angle, x, y: Float }

  typealias Clock = (start: Double, pause: Double?)

  private struct State {
    weak var layer: CALayer?
    let generation: UInt32
    let wire: String
    let enter: [MotionAnimSpec]
    let exit: [MotionAnimSpec]
    let clocks: [Clock]
    let basis: Basis

    func clear() {
      for key in layer?.animationKeys() ?? [] where key.hasPrefix("exact.keyframe.") {
        layer?.removeAnimation(forKey: key)
      }
    }
  }

  private var states: [UInt32: State] = [:]

  func retire(
    _ host: SessionView, _ snapshot: Snapshot, _ removed: [UInt32], _ whole: Bool,
    _ recycled: (UInt32) -> Bool
  ) {
    guard !states.isEmpty else { return }
    let gone = whole ? host.views.keys.filter { snapshot.node($0) == nil } : removed
    guard !gone.isEmpty else { return }
    let retiring = Set(gone.compactMap { host.views[$0].map(ObjectIdentifier.init) })
    for id in gone {
      guard let old = states.removeValue(forKey: id) else { continue }
      defer { old.clear() }
      guard !old.exit.isEmpty, !recycled(id),
        !NSWorkspace.shared.accessibilityDisplayShouldReduceMotion,
        let view = host.views[id], view.window != nil, !view.isHiddenOrHasHiddenAncestor,
        let layer = old.layer, layer === view.layer
      else { continue }
      var parent = view.superview
      while let item = parent, !retiring.contains(ObjectIdentifier(item)) {
        parent = item.superview
      }
      if parent == nil { depart(layer, old.exit, old.basis, scale: host.textScale) }
    }
  }

  func apply(_ host: SessionView, _ snapshot: Snapshot, _ updates: [UInt32]) {
    for id in updates {
      guard let view = host.views[id], let layer = view.layer,
        let node = snapshot.node(id),
        snapshot.row(id, .keyframeanim) as ExactSceneKeyframeAnim? != nil
      else {
        states.removeValue(forKey: id)?.clear()
        continue
      }
      let wire = stringBytes {
        exact_snapshot_side_text(snapshot.raw, SceneTable.keyframeanim.rawValue, UInt64(id), $0)
      }
      let r: ExactSceneTransform = snapshot.row(id, .transform) ?? .init()
      let (w, h) = (Float(view.bounds.width) / 100, Float(view.bounds.height) / 100)
      let basis = Basis(
        reduced: NSWorkspace.shared.accessibilityDisplayShouldReduceMotion, opacity: layer.opacity,
        w: w, h: h,
        angle: r.axis_z < 0 ? -r.angle : r.angle,
        x: r.tx + r.tx_pct * w, y: r.ty + r.ty_pct * h)
      var old = states[id]
      if old?.layer !== layer || old?.generation != node.generation {
        old?.clear()
        old = nil
      }
      if let old, old.wire == wire, old.basis == basis { continue }
      guard let decoded = MotionWire.decode(wire) else {
        states.removeValue(forKey: id)?.clear()
        continue
      }
      // Newly mounted layers can still be waiting for AppKit to attach
      // their ancestors. Start them on the window's existing clock.
      let now = (host.layer ?? layer).convertTime(CACurrentMediaTime(), from: nil)
      let clocks = decoded.enter.enumerated().map { i, spec -> Clock in
        var elapsed = 0.0
        if let old, old.enter.indices.contains(i), Self.sameSpecIgnoringPaused(old.enter[i], spec) {
          elapsed = old.clocks[i].pause ?? (now - old.clocks[i].start)
        }
        return (now - elapsed, spec.paused ? elapsed : nil)
      }
      if old?.enter != decoded.enter || old?.basis != basis {
        old?.clear()
        play(decoded.enter, layer, basis, now, clocks: clocks)
      }
      states[id] = State(
        layer: layer, generation: node.generation, wire: wire, enter: decoded.enter,
        exit: decoded.exit, clocks: clocks, basis: basis)
    }
  }

  func play(
    _ specs: [MotionAnimSpec], _ layer: CALayer, _ b: Basis, _ now: Double, clocks: [Clock]? = nil
  ) {
    let channels: [Track] = [
      ("opacity", { $0.opacity.map(Double.init) }),
      ("transform", { $0.rotate.map { Double($0 - b.angle) * .pi / 180 } }),
      ("transform.translation.x", { $0.translate.map { Double($0.0 + $0.2 * b.w - b.x) } }),
      ("transform.translation.y", { $0.translate.map { Double($0.1 + $0.3 * b.h - b.y) } }),
    ]
    // Additive transforms would sum. Keep every clock but play only the last writer.
    let prefix = clocks == nil ? "exact.exit" : "exact.keyframe"
    for track in channels {
      guard let i = specs.lastIndex(where: { $0.stops.contains { track.value($0) != nil } })
      else { continue }
      let elapsed = clocks.map { now - $0[i].start } ?? 0
      let key = "\(prefix).\(i).\(track.path)"
      play(specs[i], layer, key, elapsed, b.reduced, clocks == nil, now, track)
    }
  }

  private func play(
    _ spec: MotionAnimSpec, _ layer: CALayer, _ key: String, _ elapsed: Double,
    _ reduced: Bool, _ exit: Bool, _ now: Double, _ track: Track
  ) {
    let resting = track.path == "opacity" ? Double(layer.opacity) : 0
    // AppKit anchors a layer at its origin. Turn about the centre instead.
    // The window server applies each additive whole matrix after the last.
    func add(_ anim: CAKeyframeAnimation) {
      anim.isAdditive = track.path != "opacity"
      guard track.path == "transform" else { return layer.add(anim, forKey: key) }
      anim.valueFunction = CAValueFunction(name: .rotateZ)
      let (w, h) = (layer.bounds.width / 2, layer.bounds.height / 2)
      for sign: CGFloat in [-1, 0, 1] {
        let pin = sign == 0 ? anim : anim.copy() as! CAKeyframeAnimation
        let move = NSValue(caTransform3D: CATransform3DMakeTranslation(sign * w, sign * h, 0))
        if sign != 0 { (pin.valueFunction, pin.values) = (nil, anim.values?.map { _ in move }) }
        layer.add(pin, forKey: sign == 0 ? key : "\(key).\(sign)")
      }
    }
    let delay = Double(spec.delayMs) / 1000 - elapsed
    let duration = Double(spec.durationMs) / 1000
    let active =
      duration == 0 ? 0 : (spec.infinite ? Double.infinity : duration * Double(spec.iterations))
    func sample(_ progress: Double) -> Double {
      sampleTrack(
        spec: spec, progress: progress, resting: resting, extract: track.value,
        lerp: { $0 + ($1 - $0) * $2 }) ?? resting
    }

    if spec.paused || reduced || active == 0 || delay + active <= 0 {
      let forward = spec.fillMode == 1 || spec.fillMode == 3
      let final = Self.finalDirectedProgress(
        direction: spec.direction, iterations: spec.iterations, infinite: spec.infinite)
      let held = CAKeyframeAnimation(keyPath: track.path)
      (held.duration, held.fillMode, held.isRemovedOnCompletion) = (0.0001, .both, false)
      if spec.paused {
        guard let p = Self.directedProgress(spec, atLocalTime: elapsed) else { return }
        held.values = Array(repeating: sample(p), count: 2)
      } else if !reduced && active == 0 && delay > 0 {
        let before = Self.directedProgress(spec, atLocalTime: elapsed).map(sample) ?? resting
        (held.calculationMode, held.keyTimes) = (.discrete, [0, 1])
        held.values = [before, forward ? sample(final) : resting]
        (held.duration, held.beginTime, held.isRemovedOnCompletion) = (delay, now, !forward)
      } else {
        guard forward && active.isFinite else { return }
        let value = sample(final)
        guard value != resting else { return }
        held.values = [value, value]
      }
      return add(held)
    }
    guard
      let frames = buildTrack(
        spec: spec, reverse: spec.direction == 1 || spec.direction == 3, resting: resting,
        extract: track.value)
    else { return }
    let (anim, _) = makeAppleKeyframe(
      spec, track.path, frames.times, frames.values, frames.timings, layer, delay, exit, now: now)
    if delay == 0 { anim.beginTime = now }
    add(anim)
  }

  // Only the image outlives the view. An exiting card neither receives
  // events nor remains in AppKit's accessibility tree.
  private func depart(_ source: CALayer, _ specs: [MotionAnimSpec], _ b: Basis, scale: CGFloat) {
    let visible = specs.contains {
      Double($0.durationMs) * Double($0.iterations) + Double($0.delayMs) > 0
    }
    let live = source.presentation() ?? source
    let bounds = source.bounds
    guard visible, let parent = source.superlayer, !bounds.isEmpty else { return }
    let factor = min(scale, 2048 / max(bounds.width, bounds.height))
    guard
      let context = CGContext(
        data: nil, width: Int(ceil(bounds.width * factor)),
        height: Int(ceil(bounds.height * factor)),
        bitsPerComponent: 8, bytesPerRow: 0, space: CGColorSpaceCreateDeviceRGB(),
        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
    else { return }
    let ghost = CALayer()
    ghost.name = "exact.exit"
    ghost.position = live.position
    ghost.anchorPoint = live.anchorPoint
    ghost.bounds = live.bounds
    ghost.transform = live.transform
    ghost.zPosition = live.zPosition
    ghost.opacity = live.opacity
    ghost.contentsScale = factor
    // AppKit can flip an ancestor alone. Match the source's effective
    // coordinates when drawing into the bottom-up bitmap context.
    let flipped = source.contentsAreFlipped()
    if flipped { context.translateBy(x: 0, y: CGFloat(context.height)) }
    context.scaleBy(x: factor, y: flipped ? -factor : factor)
    context.translateBy(x: -bounds.origin.x, y: -bounds.origin.y)
    let alpha = source.opacity
    source.opacity = 1
    source.render(in: context)
    source.opacity = alpha
    guard let image = context.makeImage() else { return }
    ghost.contents = image
    parent.insertSublayer(ghost, above: source)
    CATransaction.begin()
    CATransaction.setCompletionBlock { [weak ghost] in ghost?.removeFromSuperlayer() }
    let now = parent.convertTime(CACurrentMediaTime(), from: nil)
    play(specs, ghost, b, now)
    CATransaction.commit()
  }
}
