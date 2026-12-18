import UIKit

// Only a route or arranged pane owns its controller. A descendant's
// declaration must never change the nearest controller up the responder chain.
@MainActor
func applyControllerMinimum(_ host: SessionView, _ node: UInt32, _ controller: UIViewController)
  -> Bool
{
  let policy: ExactSceneControllerMargins? = host.snapshot?.row(node, .controllermargins)
  let respects = policy?.minimum != 2
  guard controller.viewRespectsSystemMinimumLayoutMargins != respects else { return false }
  controller.viewRespectsSystemMinimumLayoutMargins = respects
  return true
}

@MainActor
func syncControllerMargins(_ host: SessionView, _ revision: Revision, _ moved: Bool) {
  guard
    moved || !revision.controller_margins.isEmpty
      || revision.removals.contains(where: { $0.table == SceneTable.controllermargins.rawValue })
  else { return }
  for (node, entry) in host.entryByNode {
    guard let controller = host.controllers[entry.visit],
      applyControllerMinimum(host, node, controller),
      let content = controller.viewIfLoaded as? SceneContent
    else { continue }
    // A larger safe area can mask a change to the minimum in the margin callback.
    sceneContentDidLayoutHook(host, content)
  }
}

@inline(__always) private func sceneContentDidLayoutHook<T: UIView>(_: T, _: UIView) {}
