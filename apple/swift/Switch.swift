import UIKit

@_cdecl("exact_uikit_switch_metrics")
@MainActor public func exactUIKitSwitchMetrics(_ out: UnsafeMutablePointer<ExactSceneMetrics>) {
  let size = UISwitch().sizeThatFits(.zero)
  out.pointee.width = Float(size.width)
  out.pointee.height = Float(size.height)
}

/// Native `UISwitch` presenting `input type="checkbox" switch` (`SceneKind.switch`, `P9`).
final class SceneSwitch: UISwitch {
  weak var host: SessionView?
  var node: UInt32?

  convenience init() {
    self.init(frame: .zero)
    addTarget(self, action: #selector(toggled), for: .valueChanged)
  }

  // UIKit can draw the switch wider than intrinsicContentSize.
  override var frame: CGRect {
    get { super.frame }
    set {
      let size = sizeThatFits(.zero)
      super.frame = CGRect(
        x: newValue.midX - size.width / 2, y: newValue.midY - size.height / 2,
        width: size.width, height: size.height)
    }
  }

  /// UIKit's own switch traits read the state as on or off, and dimmed while disabled.
  override var accessibilityTraits: UIAccessibilityTraits {
    get { super.accessibilityTraits }
    set {}
  }

  /// An authored accent can change on an ancestor alone; its scope sets that ancestor's tint.
  override func tintColorDidChange() {
    super.tintColorDidChange()
    if let host, let node { host.syncSwitchAccent(node) }
  }

  @objc private func toggled() {
    guard let host, let node else { return }
    host.deliverSwitch(node, isOn)
  }
}

extension SessionView {
  func syncSwitchFace(_ id: UInt32) {
    guard let snapshot, let toggle = views[id] as? SceneSwitch else { return }
    let authored: ExactSceneAuthored? = snapshot.row(id, .authored)
    let on = (authored?.state ?? 0) & SceneState.checked != 0
    if toggle.isOn != on { toggle.setOn(on, animated: toggle.node == id && toggle.window != nil) }
    toggle.node = id
    syncSwitchAccent(id)
  }

  func syncSwitchAccent(_ id: UInt32) {
    guard let snapshot, let toggle = views[id] as? SceneSwitch else { return }
    toggle.onTintColor = switchAccent(snapshot, id)
  }

  /// A toggle is the control's `input` and then its `change`, as a checkbox's click is
  /// (https://html.spec.whatwg.org/multipage/input.html#checkbox-state-(type=checkbox)).
  /// The face then follows the scene, so a handler that keeps the state turns it back.
  func deliverSwitch(_ id: UInt32, _ on: Bool) {
    guard let snapshot, let n = snapshot.node(id), !snapshot.inert(n.node),
      n.flags & SceneFlag.disabled == 0, let target = snapshot.nativeTarget(id)
    else { return syncSwitchFace(id) }
    let value = on ? "true" : "false"
    let runs = [SceneNativeEvent.controlinput, .controlchange].filter {
      postNativeInput(target, $0, value: value)
    }.count
    guard runs > 0 else { return syncSwitchFace(id) }
    // Each run dispatches one posted event; the face follows the last.
    for run in 1...runs {
      runPosted(shown: true) { [weak self] _ in if run == runs { self?.syncSwitchFace(id) } }
    }
  }
}
