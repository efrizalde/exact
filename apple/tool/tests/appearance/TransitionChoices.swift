import UIKit

extension SessionView {
  func checkVoice(_ snapshot: Snapshot, _ check: (Bool, String) -> Void) {
    let id: UInt32 = 89
    let button = UIButton(frame: CGRect(x: 20, y: 120, width: 100, height: 44))
    button.setTitle("Voice", for: .normal)
    button.backgroundColor = .systemBlue
    let layer = button.layer
    layer.speed = 0
    layer.timeOffset = 10
    views[id] = button
    addSubview(button)
    defer {
      retireTransform(id)
      views.removeValue(forKey: id)
      snapshot.transform = nil
      button.removeFromSuperview()
    }
    let presenter = TransformHost.ensure(on: self)
    var row = ExactSceneTransform()
    row.node = id
    row.transitions = 2
    row.scale = 1
    func update(_ target: Float, _ seconds: Float, _ curve: UInt32) {
      row.opacity_timing.duration = seconds
      row.opacity_timing.curve = curve
      snapshot.transform = row
      layer.opacity = target
      presenter.sync(id, on: self)
      presenter.finish(in: self)
      CATransaction.flush()
    }
    func sample(_ elapsed: Double, _ expected: Float, _ label: String) {
      layer.timeOffset += elapsed
      CATransaction.flush()
      let shown = layer.presentation()?.opacity ?? -1
      check(abs(shown - expected) < 0.015, "\(label) expected \(expected), displayed \(shown)")
    }
    update(1, 0.5, 3)
    update(0.5, 0.11, 0)
    sample(0.055, 0.75, "press")
    update(0.5, 0.5, 3)
    sample(0.0275, 0.625, "changed timing")
    update(0.5, 0, 0)
    sample(0, 0.625, "zero duration without a new target")
    sample(0.0275, 0.5, "pressed")
    update(1, 0.5, 3)
    sample(0.25, 0.8423, "release")
    sample(0.25, 1, "released")
    update(0.5, 0.11, 0)
    sample(0.055, 0.75, "before reversal")
    update(1, 0.5, 3)
    sample(0, 0.75, "reversal start")
    sample(0.125, 0.9212, "shortened release")
    update(1, 0, .max)
    sample(0, 1, "Reduce Motion cancels")
    update(0.5, 0, .max)
    sample(0, 0.5, "Reduce Motion tracks the target")
    update(1, 0.5, 3)
    sample(0.25, 0.8423, "release after Reduce Motion")
    sample(0.25, 1, "release complete")
    update(0.5, 0.11, 0)
    sample(0.055, 0.75, "half press")
    update(1, 0.5, 3)
    sample(0.125, 0.9212, "first reversal")
    update(0.5, 0.11, 0)
    // The first reversal travelled 68.46% of half the distance.
    sample(0.04633, 0.7106, "second reversal")
    sample(0.04633, 0.5, "second reversal complete")
    row.opacity_timing.delay = 0.1
    update(1, 0.5, 3)
    sample(0.05, 0.5, "release delay")
    update(0.5, 0.11, 0)
    check(
      layer.animation(forKey: "exact.opacity") == nil, "a reversal during the delay kept a clock")
  }
}
