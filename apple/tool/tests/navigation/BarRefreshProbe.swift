@MainActor
extension SceneDelegate {
  static func runBarRefresh(
    host: SessionView,
    home: ExactSceneEntry,
    check: (Bool, String) -> Void,
    waitUntil: (UInt64, () -> Bool) async -> Bool
  ) async {
    let snap = Snapshot()
    snap.all = [100, 10]
    snap.entries = [home]
    host.snapshot = snap
    host.entryByNode = [10: home]
    try? host.presentEntries()
    guard let homeNav = host.navigation[100] else {
      check(false, "expected home navigation controller for bar_refresh")
      return
    }
    await checkBarRefreshMoving(host: host, nav: homeNav, check: check, waitUntil: waitUntil)

    // Simulate a fade before UIKit commits the first frame and after didShow.
    let fade = FadingBarLayer()
    homeNav.navigationBar.layer.addSublayer(fade)
    defer { fade.removeFromSuperlayer() }
    let source = homeNav.topViewController
    let page = UIViewController()
    homeNav.pushViewController(page, animated: true)
    homeNav.view.layoutIfNeeded()
    check(host.isPushing(page), "the pushed owner must be able to publish its first layout")
    check(!host.isPushing(source), "an outgoing owner must wait")
    check(host.barsMoving(), "the bar must still be moving during the push")
    check(!host.barsMoving(ignoringPushes: true), "push held the next scene for the bar")
    let other = UINavigationController(rootViewController: UIViewController())
    host.secondary = other
    host.addSubview(other.view)
    other.navigationBar.layer.addSublayer(FadingBarLayer())
    check(host.barsMoving(ignoringPushes: true), "push released another column's moving bar")
    other.view.removeFromSuperview()
    host.secondary = nil
    let shown = await waitUntil(2000) { homeNav.transitionCoordinator == nil }
    check(shown && !host.isPushing(page), "a settled page must wait for ordinary bar changes")
    check(host.barsMoving(ignoringPushes: true), "a completed push released a later bar change")
    homeNav.popViewController(animated: true)
    homeNav.view.layoutIfNeeded()
    check(!host.isPushing(source), "a pop must still wait for the bar")
    check(
      host.barsMoving(ignoringPushes: true), "pop released the next scene before the bar settled")
    _ = await waitUntil(2000) { homeNav.transitionCoordinator == nil }
  }

  static func checkBarRefreshMoving(
    host: SessionView,
    nav: UINavigationController,
    check: (Bool, String) -> Void,
    waitUntil: (UInt64, () -> Bool) async -> Bool
  ) async {
    let bar = nav.navigationBar
    let refresh = UIRefreshControl()
    let refreshChild = CALayer()
    refreshChild.frame = CGRect(x: 0, y: 0, width: 8, height: 8)
    refresh.layer.addSublayer(refreshChild)

    let readout = UIView(frame: CGRect(x: 0, y: 0, width: 16, height: 16))
    readout.tag = 42
    host.views[42] = readout
    let readoutChild = CALayer()
    readoutChild.frame = CGRect(x: 0, y: 0, width: 8, height: 8)
    readout.layer.addSublayer(readoutChild)

    let scroll = UIScrollView(frame: readout.bounds)
    scroll.refreshControl = refresh
    let spinnerMax = UIView(frame: readout.bounds)
    let spinnerInf = UIView(frame: readout.bounds)
    let spinnerDur = UIView(frame: readout.bounds)
    let item = nav.topViewController!.navigationItem
    item.rightBarButtonItems = [
      UIBarButtonItem(customView: scroll),
      UIBarButtonItem(customView: readout),
      UIBarButtonItem(customView: spinnerMax),
      UIBarButtonItem(customView: spinnerInf),
      UIBarButtonItem(customView: spinnerDur),
    ]
    nav.setNavigationBarHidden(false, animated: false)
    nav.view.layoutIfNeeded()

    let fade = CABasicAnimation(keyPath: "opacity")
    fade.fromValue = 0.25
    fade.toValue = 1
    fade.duration = 30
    for layer in [refresh.layer, refreshChild, readout.layer, readoutChild] {
      layer.add(fade, forKey: "progress")
    }

    let spinMax = CABasicAnimation(keyPath: "opacity")
    spinMax.fromValue = 0.4
    spinMax.toValue = 1
    spinMax.duration = 1
    spinMax.repeatCount = .greatestFiniteMagnitude
    spinnerMax.layer.add(spinMax, forKey: "spinnerMax")

    let spinInf = CABasicAnimation(keyPath: "opacity")
    spinInf.fromValue = 0.4
    spinInf.toValue = 1
    spinInf.duration = 1
    spinInf.repeatCount = .infinity
    spinnerInf.layer.add(spinInf, forKey: "spinnerInf")

    let spinDur = CABasicAnimation(keyPath: "opacity")
    spinDur.fromValue = 0.4
    spinDur.toValue = 1
    spinDur.duration = 1
    spinDur.repeatDuration = .infinity
    spinnerDur.layer.add(spinDur, forKey: "spinnerDur")

    let live = await waitUntil(2000) {
      [
        refresh.layer, refreshChild, readout.layer, readoutChild,
        spinnerMax.layer, spinnerInf.layer, spinnerDur.layer,
      ].allSatisfy { ($0.presentation()?.opacity ?? 1) < 1 }
    }
    check(live, "expected the refresh, readout, and standing animations to be visible")
    let settled = await waitUntil(500) { !host.barsMoving() }
    check(settled, "a control or standing spinner in the bar blocked publication")

    bar.layer.add(fade, forKey: "transition")
    let moving = await waitUntil(2000) { host.barsMoving() }
    check(moving, "a navigation bar transition must still delay acknowledgment")
    bar.layer.removeAnimation(forKey: "transition")

    // An ordinary layer with a standing animation still checks finite child animations.
    let finiteChild = CALayer()
    finiteChild.frame = CGRect(x: 0, y: 0, width: 6, height: 6)
    spinnerMax.layer.addSublayer(finiteChild)
    finiteChild.add(fade, forKey: "childFade")
    let childMoving = await waitUntil(2000) {
      (finiteChild.presentation()?.opacity ?? 1) < 1 && host.barsMoving()
    }
    check(childMoving, "finite fade under a standing non-excluded parent must delay acknowledgment")
    finiteChild.removeAnimation(forKey: "childFade")
    finiteChild.removeFromSuperlayer()
    let resettled = await waitUntil(500) { !host.barsMoving() }
    check(resettled, "removing child fade under standing parent must settle again")

    spinnerMax.layer.removeAnimation(forKey: "spinnerMax")
    spinnerInf.layer.removeAnimation(forKey: "spinnerInf")
    spinnerDur.layer.removeAnimation(forKey: "spinnerDur")
    item.rightBarButtonItems = nil
    host.views[42] = nil
  }

  static func checkLargeFirstDetents(
    host: SessionView,
    home: ExactSceneEntry,
    check: (Bool, String) -> Void,
    waitUntil: (UInt64, () -> Bool) async -> Bool
  ) async {
    // 1. Declared ascending detents + routeInitialDetent(.large) opens .large and keeps drag.
    func presentAndCheck(
      _ group: UInt32,
      _ visit: UInt64,
      _ node: UInt32,
      _ overrideDetents: [UISheetPresentationController.Detent]?,
      _ verify: (UISheetPresentationController) async -> Void
    ) async {
      host.routeDetents[5] = overrideDetents
      let entry = ExactSceneEntry(
        visit: visit, node: node, outlet: 100, presentation: 1, route: 5, modal_group: group)
      let snap = Snapshot()
      snap.all = [100, 10, node]
      snap.entries = [home, entry]
      host.snapshot = snap
      host.entryByNode = [10: home, node: entry]
      do {
        try host.presentEntries()
      } catch {
        check(false, "presentEntries for sheet group \(group) threw: \(error)")
      }
      let mounted = await waitUntil(1200) {
        host.modals.navigation[group]?.viewIfLoaded?.window != nil
      }
      check(mounted, "sheet group \(group) must mount")
      if let nav = host.modals.navigation[group], let sheet = nav.sheetPresentationController {
        await verify(sheet)
      } else {
        check(false, "expected modal group \(group) sheet presentation controller")
      }
      snap.entries = [home]
      host.entryByNode = [10: home]
      try? host.presentEntries()
      _ = await waitUntil(1200) {
        host.modals.navigation[group] == nil
          && host.window?.rootViewController?.presentedViewController == nil
      }
      host.routeDetents[5] = nil
    }

    await presentAndCheck(5, 50, 55, nil) { sheet in
      check(
        sheet.detents.map(\.identifier) == [.medium, .large],
        "UIKit requires ascending detents")
      check(
        sheet.selectedDetentIdentifier == .large,
        "the first declared detent opens the sheet")
      sheet.selectedDetentIdentifier = .medium
      try? host.presentEntries()
      host.syncModalContainerBounds()
      check(
        sheet.selectedDetentIdentifier == .medium,
        "user detent selection must persist across subsequent presentEntries")
    }

    // 2. Ascending runtime override must NOT inherit declared routeInitialDetent(.large).
    await presentAndCheck(6, 51, 56, [.medium(), .large()]) { sheet in
      check(
        sheet.detents.map(\.identifier) == [.medium, .large],
        "ascending override keeps ascending detents")
      check(
        sheet.selectedDetentIdentifier != .large,
        "ascending runtime override must not leak declared initial .large")
    }

    // 3. Descending runtime override reverses to ascending and opens at .large.
    await presentAndCheck(7, 52, 57, [.large(), .medium()]) { sheet in
      check(
        sheet.detents.map(\.identifier) == [.medium, .large],
        "descending override reverses to ascending detents")
      check(
        sheet.selectedDetentIdentifier == .large,
        "descending override opens at .large")
    }
  }
}

private final class FadingBarLayer: CALayer {
  override func presentation() -> Self? {
    let copy = Self.init()
    copy.opacity = 0
    return copy
  }
}
