import QuartzCore

extension ExactSceneTransitionTiming {
  // A covered property with zero duration keeps its clock until its target changes.
  var disabled: Bool { curve == .max }

  func animation(
    _ key: String, from: Any, to: Any, now: CFTimeInterval,
    replacing previous: CABasicAnimation? = nil
  ) -> CABasicAnimation {
    let animation: CABasicAnimation
    if curve == 5 {
      let spring = CASpringAnimation(keyPath: key)
      spring.mass = CGFloat(mass)
      spring.stiffness = CGFloat(stiffness)
      spring.damping = CGFloat(damping)
      animation = spring
    } else {
      animation = CABasicAnimation(keyPath: key)
      switch curve {
      case 1: animation.timingFunction = CAMediaTimingFunction(controlPoints: 0.25, 0.1, 0.25, 1)
      case 2: animation.timingFunction = CAMediaTimingFunction(name: .easeIn)
      case 3: animation.timingFunction = CAMediaTimingFunction(name: .easeOut)
      case 4: animation.timingFunction = CAMediaTimingFunction(name: .easeInEaseOut)
      case 6: animation.timingFunction = CAMediaTimingFunction(controlPoints: x1, y1, x2, y2)
      default: animation.timingFunction = CAMediaTimingFunction(name: .linear)
      }
    }
    animation.fromValue = from
    if duration == 0 {
      // A delayed step holds the old value until removal exposes the new model value.
      animation.toValue = from
      animation.duration = Double(delay)
    } else {
      animation.toValue = to
      var factor = 1.0
      if curve != 5, let previous, previous.reverses(to: to) {
        // CSS Transitions §3.2. Store the adjusted start and factor on the
        // animation so removal, recycling and transfer also handle its history.
        let last = previous.value(forKey: "exactFactor") as? Double ?? 1
        factor = min(1, abs(previous.progress(at: now) * last + (1 - last)))
        animation.setValue(previous.toValue, forKey: "exactStart")
        animation.setValue(factor, forKey: "exactFactor")
      }
      animation.duration = Double(duration) * factor
      animation.beginTime = now + Double(delay) * (delay < 0 ? factor : 1)
      if delay > 0 { animation.fillMode = .backwards }
    }
    return animation
  }
}

extension CABasicAnimation {
  fileprivate func reverses(to target: Any) -> Bool {
    let start = value(forKey: "exactStart") ?? fromValue
    return (start as? NSObject)?.isEqual(target) == true
  }

  // Use the old curve, including overshoot that opacity clamps at presentation.
  fileprivate func progress(at now: CFTimeInterval) -> Double {
    guard !(self is CASpringAnimation), duration > 0 else { return 1 }
    let x = (now - beginTime) / duration
    if x <= 0 { return 0 }
    guard x < 1, let timingFunction else { return 1 }
    var p = [Float](repeating: 0, count: 2)
    var q = p
    timingFunction.getControlPoint(at: 1, values: &p)
    timingFunction.getControlPoint(at: 2, values: &q)
    func point(_ axis: Int, _ t: Double) -> Double {
      let s = 1 - t
      return 3 * t * s * (s * Double(p[axis]) + t * Double(q[axis])) + t * t * t
    }
    var low = 0.0
    var high = 1.0
    for _ in 0..<24 {
      let t = (low + high) / 2
      if point(0, t) < x { low = t } else { high = t }
    }
    return point(1, (low + high) / 2)
  }
}

// Read the model after the host paints. Only a running animation owns
// a more recent starting color than the previous model.
@MainActor final class BackgroundTransition {
  static let key = "exact.backgroundColor"
  private weak var owner: CALayer?
  // The old layer can enter the pool before its replacement paints.
  private struct Transfer {
    let clock: CABasicAnimation
    let displayed: CGColor?
    let instant: CFTimeInterval
    let elapsed: CFTimeInterval
  }
  private var transfer: Transfer?
  private var sampled = false
  private var color: CGColor?
  private var timing = ExactSceneTransitionTiming()

  func configure(_ next: ExactSceneTransitionTiming) {
    timing = next
    if timing.disabled { cancel() }
  }

  func cancel() {
    transfer = nil
    owner?.removeAnimation(forKey: Self.key)
  }

  private func displayed() -> CGColor? {
    guard let owner, owner.animation(forKey: Self.key) != nil, let live = owner.presentation()
    else { return color }
    if let shape = live as? CAShapeLayer { return shape.fillColor ?? color }
    return live.backgroundColor ?? color
  }

  func detach() {
    guard let owner else { return }
    if let clock = owner.animation(forKey: Self.key)?.copy() as? CABasicAnimation {
      let instant = CACurrentMediaTime()
      transfer = Transfer(
        clock: clock, displayed: displayed(), instant: instant,
        elapsed: owner.convertTime(instant, from: nil) - clock.beginTime)
      owner.removeAnimation(forKey: Self.key)
    }
    self.owner = nil
  }

  func painted(_ target: CALayer, reduced: Bool) {
    let shape = target as? CAShapeLayer
    let end = shape == nil ? target.backgroundColor : shape?.fillColor
    defer {
      color = end
      owner = target
      sampled = true
      transfer = nil
    }
    guard sampled else { return }
    if owner !== target { detach() }
    guard !reduced, !timing.disabled else {
      cancel()
      return
    }
    let path = shape == nil ? "backgroundColor" : "fillColor"
    if color == end {
      // Reparenting the same fill preserves the easing curve and deadline,
      // including any part of the delay that has already elapsed.
      if let transfer {
        transfer.clock.keyPath = path
        transfer.clock.beginTime =
          target.convertTime(transfer.instant, from: nil) - transfer.elapsed
        target.add(transfer.clock, forKey: Self.key)
      }
      return
    }
    guard timing.duration + timing.delay > 0 else {
      cancel()
      return
    }
    let start = transfer?.displayed ?? displayed()
    // A missing fill is transparent in the other endpoint's color space.
    guard let from = start ?? end?.copy(alpha: 0), let to = end ?? start?.copy(alpha: 0) else {
      return
    }
    if timing.curve != 5 && from == to { return cancel() }
    let now = target.convertTime(CACurrentMediaTime(), from: nil)
    let previous = transfer?.clock ?? (owner?.animation(forKey: Self.key) as? CABasicAnimation)
    if let transfer { previous?.beginTime = now - transfer.elapsed }
    let animation = timing.animation(path, from: from, to: to, now: now, replacing: previous)
    if timing.duration == 0 { animation.beginTime = now }
    target.add(animation, forKey: Self.key)
  }
}
