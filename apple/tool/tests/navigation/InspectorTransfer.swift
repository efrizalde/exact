import UIKit

extension SessionView {
  @available(iOS 26, *)
  func checkInspectorTransfer(_ info: ExactSceneEntry, _ check: (Bool, String) -> Void) {
    guard let original = secondary, let parent = window?.rootViewController,
      let controller = controllers[info.visit], let entries = snapshot?.entries
    else {
      check(false, "missing inspector before transfer")
      return
    }
    let replacement = UINavigationController(rootViewController: UIViewController())
    let split = makeColumnContainer(self, replacement) as! UISplitViewController
    split.traitOverrides.horizontalSizeClass = .regular
    parent.addChild(split)
    addSubview(split.view)
    split.view.frame = CGRect(x: 0, y: 0, width: 1050, height: 700)
    split.didMove(toParent: parent)
    split.view.layoutIfNeeded()
    guard let (panel, _) = inspectorChrome(self) else {
      check(false, "missing panel before transfer")
      return
    }
    paintProbe.implicit_backgrounds = 1
    refreshInspectorPaint(self, panel, info)
    func checkFills() {
      let clear = ExactScenePaint(background_light: 0, background_dark: 0)
      check(
        paintProbe.applied[info.node] == clear
          && paintProbe.applied[paintProbe.scroll] == paintProbe.paint,
        "transfer erased authored scroll or covered route")
    }
    checkFills()
    secondary = replacement
    check(syncInspector(self, entries) == info.visit, "replacement inspector unavailable")
    checkFills()
    secondary = original
    check(mountedInspector(self) == nil, "previous split retained inspector")
    check(syncInspector(self, entries) == info.visit, "inspector did not return to original split")
    split.willMove(toParent: nil)
    split.view.removeFromSuperview()
    split.removeFromParent()
    checkFills()
    check(
      controller.navigationController === inspectorChrome(self)?.0
        && controller.view.backgroundColor == .clear && !controller.view.isOpaque,
      "old panel restored the attached inspector")
  }
}
