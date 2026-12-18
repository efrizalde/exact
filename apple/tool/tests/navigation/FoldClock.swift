import QuartzCore

// Sample the live springs even when the simulator cannot render at 60 Hz.
@MainActor
struct FoldClock {
  let layer: CALayer

  init(_ layer: CALayer) {
    self.layer = layer
    CATransaction.flush()
    layer.timeOffset = layer.convertTime(CACurrentMediaTime(), from: nil)
    layer.speed = 0
  }

  func step() {
    CATransaction.flush()
    layer.timeOffset += 1.0 / 60
    CATransaction.flush()
  }

  func intermediate(_ child: CALayer, above low: CGFloat, below high: CGFloat) -> CALayer? {
    for _ in 0..<25 {
      step()
      if let p = child.presentation(), p.bounds.width > low, p.bounds.width < high { return p }
    }
    return nil
  }

  func resume() {
    layer.speed = 1
    layer.timeOffset = 0
  }
}
