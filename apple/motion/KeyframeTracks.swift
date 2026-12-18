import QuartzCore

extension MotionEasingSpec {
  func timingFunction() -> CAMediaTimingFunction {
    switch self {
    case .linear:
      return CAMediaTimingFunction(name: .linear)
    case .ease:
      return CAMediaTimingFunction(controlPoints: 0.25, 0.1, 0.25, 1.0)
    case .easeIn:
      return CAMediaTimingFunction(controlPoints: 0.42, 0.0, 1.0, 1.0)
    case .easeOut:
      return CAMediaTimingFunction(controlPoints: 0.0, 0.0, 0.58, 1.0)
    case .easeInOut:
      return CAMediaTimingFunction(controlPoints: 0.42, 0.0, 0.58, 1.0)
    case .cubicBezier(let x1, let y1, let x2, let y2):
      return CAMediaTimingFunction(controlPoints: x1, y1, x2, y2)
    }
  }

  /// Mirror cubic-bezier control points `(1 - x2, 1 - y2, 1 - x1, 1 - y1)` so playing a
  /// reversed keyframe track evaluates `1 - f(1 - u)` matching CSS Animations / Rust `exact_motion`.
  func reversed() -> MotionEasingSpec {
    switch self {
    case .linear:
      return .linear
    case .ease:
      return .cubicBezier(0.75, 0.0, 0.75, 0.9)
    case .easeIn:
      return .easeOut
    case .easeOut:
      return .easeIn
    case .easeInOut:
      return .easeInOut
    case .cubicBezier(let x1, let y1, let x2, let y2):
      return .cubicBezier(1.0 - x2, 1.0 - y2, 1.0 - x1, 1.0 - y1)
    }
  }

  func evaluate(at input: Double) -> Double {
    let x = min(max(input, 0.0), 1.0)
    switch self {
    case .linear:
      return x
    case .ease:
      return Self.solveBezier(x1: 0.25, y1: 0.1, x2: 0.25, y2: 1.0, x: x)
    case .easeIn:
      return Self.solveBezier(x1: 0.42, y1: 0.0, x2: 1.0, y2: 1.0, x: x)
    case .easeOut:
      return Self.solveBezier(x1: 0.0, y1: 0.0, x2: 0.58, y2: 1.0, x: x)
    case .easeInOut:
      return Self.solveBezier(x1: 0.42, y1: 0.0, x2: 0.58, y2: 1.0, x: x)
    case .cubicBezier(let x1, let y1, let x2, let y2):
      return Self.solveBezier(
        x1: Double(x1), y1: Double(y1), x2: Double(x2), y2: Double(y2), x: x
      )
    }
  }

  private static func bezierAxis(_ c1: Double, _ c2: Double, _ t: Double) -> Double {
    let inv = 1.0 - t
    return 3.0 * inv * inv * t * c1 + 3.0 * inv * t * t * c2 + t * t * t
  }

  private static func bezierDerivative(_ c1: Double, _ c2: Double, _ t: Double) -> Double {
    let inv = 1.0 - t
    return 3.0 * inv * inv * c1 + 6.0 * inv * t * (c2 - c1) + 3.0 * t * t * (1.0 - c2)
  }

  private static func solveBezier(
    x1: Double, y1: Double, x2: Double, y2: Double, x: Double
  ) -> Double {
    if x <= 0.0 { return 0.0 }
    if x >= 1.0 { return 1.0 }
    let eps = 1e-7
    var t = x
    var solved = false
    for _ in 0..<8 {
      let err = bezierAxis(x1, x2, t) - x
      if abs(err) < eps {
        solved = true
        break
      }
      let slope = bezierDerivative(x1, x2, t)
      if abs(slope) < 1e-6 { break }
      t -= err / slope
    }
    if !solved {
      var low = 0.0
      var high = 1.0
      t = x
      for _ in 0..<64 {
        if high - low <= eps { break }
        if bezierAxis(x1, x2, t) < x {
          low = t
        } else {
          high = t
        }
        t = (low + high) * 0.5
      }
    }
    return bezierAxis(y1, y2, t)
  }
}

struct ResolvedTrack<T> {
  let times: [NSNumber]
  let values: [T]
  let timings: [CAMediaTimingFunction]
}

@MainActor protocol AppleKeyframeTracks {}

extension AppleKeyframeTracks {
  static func sameSpecIgnoringPaused(_ a: MotionAnimSpec, _ b: MotionAnimSpec) -> Bool {
    a.name == b.name
      && a.durationMs == b.durationMs
      && a.delayMs == b.delayMs
      && a.iterations == b.iterations
      && a.infinite == b.infinite
      && a.direction == b.direction
      && a.fillMode == b.fillMode
      && a.easing == b.easing
      && a.stops == b.stops
  }

  /// Exact Web Animations / Rust `exact_motion` directed progress in `[0, 1]` at `Phase::After`
  /// for any finite non-negative `iterations` (or `infinite` with `duration == 0`), computed
  /// purely in floating point (zero `Int` cast).
  static func finalDirectedProgress(direction: UInt8, iterations: Float, infinite: Bool) -> Double {
    let simple: Double
    let odd: Bool
    if infinite {
      simple = 1.0
      odd = false
    } else {
      guard iterations.isFinite && iterations >= 0 else { return 0.0 }
      let overall = Double(iterations)
      if overall == 0.0 {
        simple = 0.0
        odd = false
      } else {
        let floored = floor(overall)
        let frac = overall - floored
        if frac == 0.0 {
          simple = 1.0
          // Exact integer `overall >= 1`: last iteration index is `overall - 1`, which is odd iff
          // `overall` is even (including finite Float >= 16_777_216 which is always an exact even int).
          odd = overall.truncatingRemainder(dividingBy: 2.0) == 0.0
        } else {
          simple = frac
          odd = floored.truncatingRemainder(dividingBy: 2.0) != 0.0
        }
      }
    }
    let forwards: Bool
    switch direction {
    case 1: forwards = false
    case 2: forwards = !odd
    case 3: forwards = odd
    default: forwards = true
    }
    return forwards ? simple : (1.0 - simple)
  }

  /// Exact Web Animations / Rust `exact_motion` directed progress at local time `t` (seconds),
  /// or `nil` when the animation has no effect at `t`.
  static func directedProgress(_ spec: MotionAnimSpec, atLocalTime t: Double) -> Double? {
    guard t.isFinite, spec.durationMs.isFinite, spec.durationMs >= 0, spec.delayMs.isFinite,
      spec.iterations.isFinite, spec.iterations >= 0
    else { return nil }
    let dur = Double(spec.durationMs) / 1000.0
    let delay = Double(spec.delayMs) / 1000.0
    let isZeroIter = !spec.infinite && spec.iterations == 0.0
    let ad: Double =
      (dur == 0.0 || isZeroIter) ? 0.0 : (spec.infinite ? .infinity : dur * Double(spec.iterations))
    let end = max(delay + ad, 0.0)
    let before = max(min(delay, end), 0.0)
    let after = max(min(delay + ad, end), 0.0)
    let phase: Int
    if t < before {
      phase = 0
    } else if t >= after {
      phase = 2
    } else {
      phase = 1
    }
    let active: Double
    switch phase {
    case 0:
      guard spec.fillMode == 2 || spec.fillMode == 3 else { return nil }
      active = max(t - delay, 0.0)
    case 1:
      active = t - delay
    default:
      guard spec.fillMode == 1 || spec.fillMode == 3 else { return nil }
      active = max(min(t - delay, ad), 0.0)
    }
    let overall: Double
    if dur == 0.0 {
      overall = (phase == 0) ? 0.0 : (spec.infinite ? .infinity : Double(spec.iterations))
    } else {
      overall = active / dur
    }
    var simple: Double
    if !overall.isFinite {
      simple = 0.0
    } else {
      simple = overall - floor(overall)
    }
    if simple == 0.0 && phase != 0 && active == ad && !isZeroIter {
      simple = 1.0
    }
    let odd: Bool
    if (phase == 2 && spec.infinite) || !overall.isFinite {
      odd = false
    } else if simple == 1.0 {
      odd = floor(overall).truncatingRemainder(dividingBy: 2.0) == 0.0
    } else {
      odd = floor(overall).truncatingRemainder(dividingBy: 2.0) != 0.0
    }
    let forwards: Bool
    switch spec.direction {
    case 1: forwards = false
    case 2: forwards = !odd
    case 3: forwards = odd
    default: forwards = true
    }
    return forwards ? simple : (1.0 - simple)
  }

  func sampleTrack<T>(
    spec: MotionAnimSpec,
    progress p: Double,
    resting: T,
    extract: (MotionStopSpec) -> T?,
    lerp: (T, T, Double) -> T
  ) -> T? {
    var track: [(Double, MotionEasingSpec, T)] = []
    for stop in spec.stops {
      if let v = extract(stop) {
        track.append((Double(stop.offset), stop.easing ?? spec.easing, v))
      }
    }
    if track.isEmpty { return nil }
    if track.first!.0 > 0.0 {
      track.insert((0.0, spec.easing, resting), at: 0)
    }
    if track.last!.0 < 1.0 {
      track.append((1.0, spec.easing, resting))
    }
    var start = 0
    for i in 0..<track.count {
      if track[i].0 <= p && i + 1 < track.count {
        start = i
      }
    }
    if p >= 1.0 {
      let n = track.count
      if n >= 2 && track[n - 2].0 >= 1.0 {
        return track[n - 1].2
      }
      start = max(n - 2, 0)
    }
    let a = track[start]
    let b = track[min(start + 1, track.count - 1)]
    let span = b.0 - a.0
    if span <= 0.0 {
      return p >= b.0 ? b.2 : a.2
    }
    let local = (p - a.0) / span
    let eased = a.1.evaluate(at: local)
    return lerp(a.2, b.2, eased)
  }

  func buildTrack<T>(
    spec: MotionAnimSpec,
    reverse: Bool,
    resting: T,
    extract: (MotionStopSpec) -> T?
  ) -> ResolvedTrack<T>? {
    var raw: [(Double, MotionEasingSpec, T)] = []
    for stop in spec.stops {
      if let v = extract(stop) {
        raw.append((Double(stop.offset), stop.easing ?? spec.easing, v))
      }
    }
    if raw.isEmpty { return nil }
    if raw.first!.0 > 0 {
      raw.insert((0.0, spec.easing, resting), at: 0)
    }
    if raw.last!.0 < 1 {
      raw.append((1.0, spec.easing, resting))
    }
    if reverse {
      var flipped: [(Double, MotionEasingSpec, T)] = []
      flipped.reserveCapacity(raw.count)
      for i in stride(from: raw.count - 1, through: 0, by: -1) {
        let offset = 1.0 - raw[i].0
        let easing = (i > 0 ? raw[i - 1].1 : spec.easing).reversed()
        flipped.append((offset, easing, raw[i].2))
      }
      raw = flipped
    }
    let times = raw.map { NSNumber(value: $0.0) }
    let values = raw.map { $0.2 }
    var timings: [CAMediaTimingFunction] = []
    if raw.count > 1 {
      timings.reserveCapacity(raw.count - 1)
      for i in 0..<(raw.count - 1) {
        timings.append(raw[i].1.timingFunction())
      }
    }
    return ResolvedTrack(times: times, values: values, timings: timings)
  }

  func makeAppleKeyframe(
    _ spec: MotionAnimSpec, _ keyPath: String, _ keyTimes: [NSNumber],
    _ values: [Any], _ timings: [CAMediaTimingFunction], _ target: CALayer,
    _ effectiveDelay: Double, _ isExit: Bool, now: Double? = nil
  ) -> (CAKeyframeAnimation, Bool) {
    let dur = Double(spec.durationMs) / 1000
    let safeDur = max(dur, 0.0001)
    let autoreverses = spec.direction == 2 || spec.direction == 3
    let repeatCount: Float =
      spec.infinite
      ? .infinity : (autoreverses ? spec.iterations * 0.5 : spec.iterations)
    let caFill: CAMediaTimingFillMode
    let removeOnComplete: Bool
    let needsCompletionCommit: Bool
    if isExit {
      caFill = (spec.fillMode == 2 || spec.fillMode == 3) ? .both : .forwards
      removeOnComplete = false
      needsCompletionCommit = false
    } else {
      switch spec.fillMode {
      case 1:
        (caFill, removeOnComplete) = (.forwards, false)
        needsCompletionCommit = !spec.infinite
      case 2:
        (caFill, removeOnComplete) = (.backwards, !spec.infinite)
        needsCompletionCommit = false
      case 3:
        (caFill, removeOnComplete) = (.both, false)
        needsCompletionCommit = !spec.infinite
      default:
        (caFill, removeOnComplete) = (.removed, !spec.infinite)
        needsCompletionCommit = false
      }
    }

    let anim = CAKeyframeAnimation(keyPath: keyPath)
    anim.keyTimes = keyTimes
    anim.values = values
    anim.timingFunctions = timings
    anim.duration = safeDur
    anim.autoreverses = autoreverses
    anim.repeatCount = repeatCount
    anim.fillMode = caFill
    anim.isRemovedOnCompletion = removeOnComplete
    if effectiveDelay != 0 {
      let startOffset: Double
      if spec.infinite && effectiveDelay < 0 {
        let cycle = autoreverses ? 2.0 * safeDur : safeDur
        startOffset = -((-effectiveDelay).truncatingRemainder(dividingBy: cycle))
      } else {
        startOffset = effectiveDelay
      }
      anim.beginTime = (now ?? target.convertTime(CACurrentMediaTime(), from: nil)) + startOffset
    }
    return (anim, needsCompletionCommit)
  }
}
