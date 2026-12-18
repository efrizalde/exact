import UIKit

/// A system picker delivers to the field that opened it, even across intervening scene updates.
class ScenePickerButton: UIButton {
  weak var host: SessionView?

  func presentation() -> (UIViewController, NativeTarget)? {
    guard let host, let id = UInt32(exactly: tag), host.views[id] === self,
      isEnabled, let snapshot = host.snapshot, !snapshot.inert(id),
      let target = snapshot.nativeTarget(id),
      snapshot.acceptsTarget(id, generation: target.target.generation),
      let owner = sequence(first: next, next: { $0?.next }).compactMap({ $0 as? UIViewController })
        .first,
      owner.presentedViewController == nil, owner.view.window != nil
    else { return nil }
    return (owner, target)
  }

  func present(_ panel: UIViewController, from owner: UIViewController) {
    panel.popoverPresentationController?.sourceView = self
    panel.popoverPresentationController?.sourceRect = bounds
    owner.present(panel, animated: true)
  }

  @discardableResult func deliver(_ target: NativeTarget, _ payload: String) -> Bool {
    let id = target.target.node
    guard let host, host.views[id] === self, isEnabled, window != nil,
      let snapshot = host.snapshot, !snapshot.inert(id),
      snapshot.acceptsTarget(id, generation: target.target.generation)
    else { return false }
    // Queue both events against the same selection before either action can redraw.
    let runs = [SceneNativeEvent.controlinput, .controlchange].filter {
      host.postNativeInput(target, $0, value: payload)
    }.count
    for _ in 0..<runs { host.runPosted(shown: true) }
    return runs > 0
  }
}
