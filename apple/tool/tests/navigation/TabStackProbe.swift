import UIKit

// Exercises per-tab navigation controller retention, lazy vs realized UIKit tab selection,
// disabled tab refusal, and teardown cleanup for inactive tab stacks.
@main
@MainActor
struct TabStackProbeMain {
  private final class SpyDelegate: NSObject, UINavigationControllerDelegate {}

  static func main() {
    guard #available(iOS 18.0, *) else {
      print("TAB_STACK_SKIPPED: UITab needs iOS 18")
      exit(0)
    }
    var failures: [String] = []
    func check(_ ok: Bool, _ msg: String) {
      if !ok { failures.append(msg) }
    }

    let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 390, height: 844))
    let owner = UIViewController()
    window.rootViewController = owner
    window.isHidden = false
    let session = SessionView(frame: window.bounds)
    owner.view.addSubview(session)
    session.owner = owner
    let spy = SpyDelegate()
    session.navDelegate = spy

    let nav0 = session.makePrimaryNavigationController(outlet: 10)
    let tab0Root = UIViewController()
    session.controllers[1] = tab0Root
    nav0.setViewControllers([tab0Root], animated: false)
    owner.addChild(nav0)
    session.addSubview(nav0.view)
    nav0.view.frame = session.bounds
    nav0.didMove(toParent: owner)
    session.navigation[10] = nav0

    let snap = Snapshot()
    snap.all = [1, 10, 2, 3, 4, 5]
    snap.parents = [1: -1, 10: 1, 2: 1, 3: 2, 4: 2, 5: 2]
    snap.kids = [1: [10, 2], 2: [3, 4, 5]]
    snap.sideTexts.texts[3] = "4:Home10:house.fill0:"
    snap.sideTexts.texts[4] = "8:Settings4:gear0:"
    snap.sideTexts.texts[5] = "6:Locked4:lock0:"
    session.snapshot = snap

    func setBar(selected: UInt32) {
      snap.tabBarRow = ExactSceneTabBar(
        node: 2, outlet: 10, selected_index: selected, hidden: 0, accessory: 0, item_count: 3)
      snap.itemRows[3] = ExactSceneTabBarItem(
        node: 3, bar: 2, ordinal: 0, flags: selected == 0 ? 1 : 0)
      snap.itemRows[4] = ExactSceneTabBarItem(
        node: 4, bar: 2, ordinal: 1, flags: selected == 1 ? 1 : 0)
      snap.itemRows[5] = ExactSceneTabBarItem(
        node: 5, bar: 2, ordinal: 2, flags: 1 << 1)
    }

    setBar(selected: 0)
    session.syncTabBarHost()

    guard let tbc = owner.children.compactMap({ $0 as? UITabBarController }).first,
      let host = TabBarHost.attached(to: session)
    else {
      fputs("FAIL: missing UITabBarController or TabBarHost\n", stderr)
      exit(2)
    }
    let slot0 = tbc.tabs[0].viewController!
    let slot1 = tbc.tabs[1].viewController!
    check(nav0.parent === slot0, "initial tab 0 must hold nav0")
    check(slot1.children.isEmpty, "unvisited lazy tab 1 must start empty")

    // 1. Tapping disabled tab 2 returns false without dispatching Press.
    session.pressedNodes.removeAll()
    let disabledAllowed = host.tabBarController(tbc, shouldSelectTab: tbc.tabs[2])
    check(!disabledAllowed && session.pressedNodes.isEmpty, "disabled tab must not select or press")

    // 2. Tapping lazy tab 1 dispatches Press and returns false so UIKit never flashes an empty slot.
    // Real native tab bars cover the entire authored tab list, making items inert() while
    // acceptsTarget() still admits enabled tabs through their own bar cover (B1).
    snap.barCovered = [3, 4, 5]
    check(
      snap.inert(3) && snap.acceptsTarget(3, generation: 1),
      "fixture setup: authored tab item must be bar-covered inert yet accept native target")
    let lazyAllowed = host.tabBarController(tbc, shouldSelectTab: tbc.tabs[1])
    check(!lazyAllowed, "lazy tab must defer UIKit selection until its stack exists")
    check(session.pressedNodes == [4], "lazy tab tap must still dispatch Press")

    // 3. Revision arrives selecting tab 1: prepareTabStack attaches nav1 in slot1 and leaves nav0 in slot0.
    setBar(selected: 1)
    prepareTabStack(
      session, 10, [ExactSceneEntry(visit: 2, node: 20, outlet: 10, presented_stack: 1, column: 0)])
    guard let nav1 = session.navigation[10] else {
      fputs("FAIL: prepareTabStack did not install nav1\n", stderr)
      exit(2)
    }
    let tab1Root = UIViewController()
    session.controllers[2] = tab1Root
    nav1.setViewControllers([tab1Root], animated: false)
    check(nav1 !== nav0, "tab 1 must receive its own UINavigationController")
    check(nav1.parent === slot1, "nav1 must attach to slot1")
    check(
      nav0.parent === slot0 && nav0.view.superview === slot0.view,
      "tab 0 stack must remain attached in slot0")
    check(nav0.viewControllers == [tab0Root], "tab 0 stack viewControllers must stay intact")

    session.syncTabBarHost()
    check(nav0.parent === slot0, "syncTabBarHost must not detach outgoing tab 0 stack")
    check(
      nav1.parent === slot1 && tbc.selectedTab === tbc.tabs[1],
      "syncTabBarHost must select slot1 with nav1")

    // 3b. Inert, unacknowledged, or retired-controller tabs must defer UIKit selection.
    snap.inertNodes.insert(3)
    check(
      !host.tabBarController(tbc, shouldSelectTab: tbc.tabs[0]),
      "inert tab must not allow direct UIKit selection")
    snap.inertNodes.remove(3)

    session.acknowledgement = NSObject()
    check(
      !host.tabBarController(tbc, shouldSelectTab: tbc.tabs[0]),
      "unacknowledged turn must defer direct UIKit selection")
    session.acknowledgement = nil

    session.controllers.removeValue(forKey: 1)
    check(
      !host.tabBarController(tbc, shouldSelectTab: tbc.tabs[0]),
      "retired controller in inactive slot must defer UIKit selection")
    session.controllers[1] = tab0Root

    // 4. Now tapping realized tab 0 dispatches Press and returns true directly in the touch transaction.
    //    If the engine refuses (no revision arrives), post-turn reconciliation reverts UIKit selection.
    session.pressedNodes.removeAll()
    let realizedAllowed = host.tabBarController(tbc, shouldSelectTab: tbc.tabs[0])
    check(realizedAllowed, "realized tab must allow direct UIKit selection")
    check(session.pressedNodes == [3], "realized tab tap must dispatch Press")
    tbc.selectedTab = tbc.tabs[0]
    var drained = false
    DispatchQueue.main.async { drained = true }
    while !drained { RunLoop.main.run(mode: .default, before: Date(timeIntervalSinceNow: 0.01)) }
    check(
      tbc.selectedTab === tbc.tabs[1],
      "refused realized tab tap must revert UIKit selection to engine tab")

    // 4b. Multi-column <-> single-column transitions:
    //     - in-place multi-column toggle clears autoresizingMask
    //     - leaving a multi-column tab detaches its narrow split nav from slot1
    //     - tapping that tab defers selection instead of flashing half-width nav1
    //     - returning to multi-column tab 1 preserves nav0 in slot0
    let secNav = UINavigationController(rootViewController: UIViewController())
    session.splitCounts[10] = 2
    session.secondaryNavs = [(outlet: 10, column: 1, nav: secNav)]
    session.syncTabBarHost()
    check(
      nav1.view.autoresizingMask.isEmpty,
      "in-place multi-column transition must clear nav autoresizingMask")

    setBar(selected: 0)
    prepareTabStack(
      session, 10, [ExactSceneEntry(visit: 1, node: 10, outlet: 10, presented_stack: 1, column: 0)])
    session.splitCounts[10] = 1
    session.secondaryNavs.removeAll()
    secNav.willMove(toParent: nil)
    secNav.view.removeFromSuperview()
    secNav.removeFromParent()
    check(session.navigation[10] === nav0, "returning to tab 0 must reuse nav0")
    check(
      nav1.parent == nil && nav1.delegate == nil && slot1.children.isEmpty,
      "leaving multi-column tab must detach its narrow split nav from slot1")
    session.syncTabBarHost()
    check(
      slot0.children.count == 1 && slot0.children.first === nav0,
      "slot0 must hold only nav0 without duplicates")
    check(
      nav0.view.autoresizingMask == [.flexibleWidth, .flexibleHeight],
      "single-column nav must have flexibleWidth and flexibleHeight mask")
    check(
      !host.tabBarController(tbc, shouldSelectTab: tbc.tabs[1]),
      "tapping cleared multi-column tab must defer selection until revision")

    // 5. Return to tab 1 with two-entry payload: prepareTabStack creates fresh nav1b in slot1
    //    without hijacking nav0 from slot0.
    setBar(selected: 1)
    prepareTabStack(
      session, 10,
      [
        ExactSceneEntry(visit: 2, node: 20, outlet: 10, presented_stack: 1, column: 0),
        ExactSceneEntry(visit: 3, node: 21, outlet: 10, presented_stack: 1, column: 1),
      ])
    if let nav1b = session.navigation[10] {
      check(nav1b !== nav0, "returning to multi-column tab 1 hijacked nav0")
      nav1b.setViewControllers([tab1Root], animated: false)
      check(nav0.parent === slot0, "returning to multi-column tab 1 must preserve nav0 in slot0")
      session.syncTabBarHost()

      // Switch back to tab 0 in single-column mode so both nav0 and nav1b are attached in their slots.
      setBar(selected: 0)
      prepareTabStack(
        session, 10,
        [ExactSceneEntry(visit: 1, node: 10, outlet: 10, presented_stack: 1, column: 0)]
      )
      session.syncTabBarHost()
      check(nav0.parent === slot0, "single-column nav0 must stay attached in slot0")
      check(nav1b.parent === slot1, "single-column nav1b must stay attached in slot1")

      // 6. Teardown restores active nav0 to session owner and detaches inactive nav1b with delegate cleared.
      snap.tabBarRow = nil
      session.syncTabBarHost()
      check(nav0.parent === owner, "teardown must restore active nav0 to session owner")
      check(
        nav1b.parent == nil && nav1b.delegate == nil,
        "teardown must detach inactive nav1 and clear its delegate")
    } else {
      check(false, "prepareTabStack did not install nav1b")
    }
    session.detachTabBarHost()

    // 7. Isolated structural transitions:
    //    7a. 3-tab -> 2-tab hide A while selecting B keeps B's existing navB as sole owner.
    //    7b. 2-tab -> 1-tab hide A while selecting B (tab bar disappears, tabBarRow = nil)
    //        still resolves B's existing navB before presentEntries and restores navB to owner on sync.
    //    7c. Replacing tab-list node id (2 -> 99) while selecting B still resolves B's existing navB.
    do {
      let sOwner = UIViewController()
      let sSession = SessionView(frame: CGRect(x: 0, y: 0, width: 390, height: 844))
      sOwner.view.addSubview(sSession)
      sSession.owner = sOwner
      let vcA = UIViewController()
      let vcB = UIViewController()
      let vcC = UIViewController()
      sSession.controllers = [1: vcA, 2: vcB, 3: vcC]
      let navA = sSession.makePrimaryNavigationController(outlet: 10)
      navA.setViewControllers([vcA], animated: false)
      sOwner.addChild(navA)
      sSession.addSubview(navA.view)
      navA.view.frame = sSession.bounds
      navA.didMove(toParent: sOwner)
      sSession.navigation[10] = navA

      let sSnap = Snapshot()
      sSnap.all = [1, 10, 2, 3, 4, 5]
      sSnap.parents = [1: -1, 10: 1, 2: 1, 3: 2, 4: 2, 5: 2]
      sSnap.kids = [1: [10, 2], 2: [3, 4, 5]]
      sSnap.sideTexts.texts[3] = "1:A4:star0:"
      sSnap.sideTexts.texts[4] = "1:B4:gear0:"
      sSnap.sideTexts.texts[5] = "1:C4:bell0:"
      sSnap.tabBarRow = ExactSceneTabBar(
        node: 2, outlet: 10, selected_index: 0, hidden: 0, accessory: 0, item_count: 3)
      sSnap.itemRows[3] = ExactSceneTabBarItem(node: 3, bar: 2, ordinal: 0, flags: 1)
      sSnap.itemRows[4] = ExactSceneTabBarItem(node: 4, bar: 2, ordinal: 1, flags: 0)
      sSnap.itemRows[5] = ExactSceneTabBarItem(node: 5, bar: 2, ordinal: 2, flags: 0)
      sSession.snapshot = sSnap
      sSession.syncTabBarHost()

      // Realize tab B (index 1) then tab C (index 2).
      sSnap.tabBarRow = ExactSceneTabBar(
        node: 2, outlet: 10, selected_index: 1, hidden: 0, accessory: 0, item_count: 3)
      sSnap.itemRows[3]?.flags = 0
      sSnap.itemRows[4]?.flags = 1
      prepareTabStack(
        sSession, 10,
        [ExactSceneEntry(visit: 2, node: 20, outlet: 10, presented_stack: 1, column: 0)])
      let navB = sSession.navigation[10]
      check(navB != nil && navB !== navA, "structural fixture: tab B must receive its own navB")
      navB?.setViewControllers([vcB], animated: false)
      sSession.syncTabBarHost()

      sSnap.tabBarRow = ExactSceneTabBar(
        node: 2, outlet: 10, selected_index: 2, hidden: 0, accessory: 0, item_count: 3)
      sSnap.itemRows[4]?.flags = 0
      sSnap.itemRows[5]?.flags = 1
      prepareTabStack(
        sSession, 10,
        [ExactSceneEntry(visit: 3, node: 30, outlet: 10, presented_stack: 1, column: 0)])
      let navC = sSession.navigation[10]
      check(
        navC != nil && navC !== navA && navC !== navB,
        "structural fixture: tab C must receive its own navC")
      navC?.setViewControllers([vcC], animated: false)
      sSession.syncTabBarHost()

      // 7a. Hide A (node 3) and select B (node 4, now ordinal 0 of 2) while C was active.
      sSnap.kids[2] = [4, 5]
      sSnap.itemRows[3] = nil
      sSnap.itemRows[4] = ExactSceneTabBarItem(node: 4, bar: 2, ordinal: 0, flags: 1)
      sSnap.itemRows[5] = ExactSceneTabBarItem(node: 5, bar: 2, ordinal: 1, flags: 0)
      sSnap.tabBarRow = ExactSceneTabBar(
        node: 2, outlet: 10, selected_index: 0, hidden: 0, accessory: 0, item_count: 2)
      prepareTabStack(
        sSession, 10,
        [ExactSceneEntry(visit: 2, node: 20, outlet: 10, presented_stack: 1, column: 0)])
      check(
        sSession.navigation[10] === navB && vcB.navigationController === navB,
        "hiding A while selecting B must switch outlet to B's existing navB before presentEntries")
      sSession.syncTabBarHost()
      check(
        sSession.navigation[10] === navB && vcB.navigationController === navB,
        "post-sync hide+select must keep B's sole parent navB")

      // 7b. Realize C again in the 2-tab [B, C] bar, then collapse 2->1 (hide C, select B, tabBarRow = nil).
      sSnap.itemRows[4]?.flags = 0
      sSnap.itemRows[5]?.flags = 1
      sSnap.tabBarRow = ExactSceneTabBar(
        node: 2, outlet: 10, selected_index: 1, hidden: 0, accessory: 0, item_count: 2)
      prepareTabStack(
        sSession, 10,
        [ExactSceneEntry(visit: 3, node: 30, outlet: 10, presented_stack: 1, column: 0)])
      let navC2 = sSession.navigation[10]
      navC2?.setViewControllers([vcC], animated: false)
      sSession.syncTabBarHost()
      check(
        sSession.navigation[10] === navC2 && navC2 !== navB,
        "2-tab fixture: C active before collapse")

      sSnap.tabBarRow = nil
      prepareTabStack(
        sSession, 10,
        [ExactSceneEntry(visit: 2, node: 20, outlet: 10, presented_stack: 1, column: 0)])
      check(
        sSession.navigation[10] === navB && vcB.navigationController === navB,
        "collapsing 2-tab to 1-tab while selecting B must switch outlet to B's existing navB even without a bar row"
      )
      sSession.syncTabBarHost()
      check(
        navB?.parent === sOwner && navC2?.parent == nil,
        "2-tab to 1-tab collapse must restore B's navB to host owner and detach inactive C")
      sSession.detachTabBarHost()

      // 7c. Replacement tab-list node (2 -> 99) while switching from A to realized B still resolves navB.
      let rOwner = UIViewController()
      let rSession = SessionView(frame: CGRect(x: 0, y: 0, width: 390, height: 844))
      rOwner.view.addSubview(rSession)
      rSession.owner = rOwner
      let rA = UIViewController()
      let rB = UIViewController()
      rSession.controllers = [1: rA, 2: rB]
      let rNavA = rSession.makePrimaryNavigationController(outlet: 10)
      rNavA.setViewControllers([rA], animated: false)
      rOwner.addChild(rNavA)
      rSession.addSubview(rNavA.view)
      rNavA.view.frame = rSession.bounds
      rNavA.didMove(toParent: rOwner)
      rSession.navigation[10] = rNavA
      let rSnap = Snapshot()
      rSnap.all = [1, 10, 2, 3, 4]
      rSnap.parents = [1: -1, 10: 1, 2: 1, 3: 2, 4: 2]
      rSnap.kids = [1: [10, 2], 2: [3, 4]]
      rSnap.sideTexts.texts[3] = "1:A4:star0:"
      rSnap.sideTexts.texts[4] = "1:B4:gear0:"
      rSnap.tabBarRow = ExactSceneTabBar(
        node: 2, outlet: 10, selected_index: 0, hidden: 0, accessory: 0, item_count: 2)
      rSnap.itemRows[3] = ExactSceneTabBarItem(node: 3, bar: 2, ordinal: 0, flags: 1)
      rSnap.itemRows[4] = ExactSceneTabBarItem(node: 4, bar: 2, ordinal: 1, flags: 0)
      rSession.snapshot = rSnap
      rSession.syncTabBarHost()
      rSnap.tabBarRow = ExactSceneTabBar(
        node: 2, outlet: 10, selected_index: 1, hidden: 0, accessory: 0, item_count: 2)
      rSnap.itemRows[3]?.flags = 0
      rSnap.itemRows[4]?.flags = 1
      prepareTabStack(
        rSession, 10,
        [ExactSceneEntry(visit: 2, node: 20, outlet: 10, presented_stack: 1, column: 0)])
      let rNavB = rSession.navigation[10]
      rNavB?.setViewControllers([rB], animated: false)
      rSession.syncTabBarHost()
      rSnap.tabBarRow = ExactSceneTabBar(
        node: 2, outlet: 10, selected_index: 0, hidden: 0, accessory: 0, item_count: 2)
      rSnap.itemRows[3]?.flags = 1
      rSnap.itemRows[4]?.flags = 0
      prepareTabStack(
        rSession, 10,
        [ExactSceneEntry(visit: 1, node: 10, outlet: 10, presented_stack: 1, column: 0)])
      rSession.syncTabBarHost()
      // Replace bar node 2 with node 99 while selecting B.
      rSnap.all = [1, 10, 99, 103, 104]
      rSnap.parents = [1: -1, 10: 1, 99: 1, 103: 99, 104: 99]
      rSnap.kids = [1: [10, 99], 99: [103, 104]]
      rSnap.sideTexts.texts[103] = "1:A4:star0:"
      rSnap.sideTexts.texts[104] = "1:B4:gear0:"
      rSnap.tabBarRow = ExactSceneTabBar(
        node: 99, outlet: 10, selected_index: 1, hidden: 0, accessory: 0, item_count: 2)
      rSnap.itemRows = [
        103: ExactSceneTabBarItem(node: 103, bar: 99, ordinal: 0, flags: 0),
        104: ExactSceneTabBarItem(node: 104, bar: 99, ordinal: 1, flags: 1),
      ]
      prepareTabStack(
        rSession, 10,
        [ExactSceneEntry(visit: 2, node: 20, outlet: 10, presented_stack: 1, column: 0)])
      check(
        rSession.navigation[10] === rNavB && rB.navigationController === rNavB,
        "replacing tab bar node while selecting B must switch outlet to B's existing rNavB")
      rSession.detachTabBarHost()
    }

    withExtendedLifetime(spy) {}
    if failures.isEmpty {
      print("TAB_STACK_PASSED")
      exit(0)
    }
    for f in failures { fputs("FAIL: \(f)\n", stderr) }
    exit(2)
  }
}
