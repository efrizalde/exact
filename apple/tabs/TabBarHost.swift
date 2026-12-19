import ObjectiveC
import UIKit

private final class TabBarHostAssocKey {
  static let token = TabBarHostAssocKey()
}

/// Opt-in UIKit native `UITabBarController` + `UITabAccessory` (`bottomAccessory`) presenter
/// (`LLP 1059`, `LLP 1212`, `P9` opt-in link unit, `P12` session-scoped via associated object).
///
/// Projects a qualifying root `role="tablist"` (`Table::TabBar`, `Table::TabBarItem`,
/// `Table::TabBarAccessory`) onto UIKit's native `UITabBarController`:
/// - On iOS 18+ / 26+ / 27+: creates `UITab` (and `UISearchTab` for `rel="search"`), delivers
///   floating Liquid Glass tab bar chrome on compact iPhone / folded iPhone Duo and automatic
///   right-edge floating vertical tab rail adaptation on unfolded iPhone Duo, and hosts dynamic
///   interactive Contract views inside `UITabBarController.bottomAccessory` (`UITabAccessory`).
/// - On iOS 16–17: uses `UITabBarController.viewControllers` with `UITabBarItem`s.
/// - A tab tap dispatches a native `Press` to the authored control. Realized tabs select directly
///   in the touch transaction; shared-outlet or lazy tabs keep the outgoing preview until commit.
/// - Mirrors `testId` onto `UITab.accessibilityIdentifier` / `UITabBarItem.accessibilityIdentifier`
///   and exposes the tab controller’s visible controls in `SessionView.rootAccessibility`.
@MainActor
final class TabBarHost: NSObject, UITabBarControllerDelegate, UINavigationControllerDelegate {
  private struct ItemSpec: Equatable {
    let node: UInt32
    let ordinal: UInt32
    let title: String
    let symbol: String
    let badge: String
    let disabled: Bool
    let isSearch: Bool
    var identifier: String?
  }

  #if COLOUR_SCOPES
    private struct ScopeSpec: Equatable {
      let scheme: UInt32
      let accent: UInt32
      let light: UInt32
      let dark: UInt32
    }
    private struct TabScopePair: Equatable {
      let outlet: ScopeSpec
      let bar: ScopeSpec
    }
  #endif

  private weak var sessionView: SessionView?
  private var tabController: UITabBarController?
  private var appliedMinimize: UInt32 = 0
  private weak var mountParent: UIView?
  private var barNode: UInt32 = 0
  private var outletNode: UInt32 = 0
  private var currentItems: [ItemSpec] = []
  #if COLOUR_SCOPES
    private var currentScope: TabScopePair?
  #endif
  private var slotControllers: [UIViewController] = []
  private var selectedTabIndex: Int = 0
  private weak var adoptedNav: UINavigationController?
  private var adoptedSecondaryNavs: [UINavigationController] = []
  private var accessoryNode: UInt32 = 0
  private weak var accessoryView: UIView?
  private var accessoryWrapper: UIView?
  private var hidden = false
  private var updating = false
  private var pendingSelectionToken: UInt64 = 0

  private static func assocKey() -> UnsafeRawPointer {
    UnsafeRawPointer(Unmanaged.passUnretained(TabBarHostAssocKey.token).toOpaque())
  }

  static func attached(to view: SessionView) -> TabBarHost? {
    objc_getAssociatedObject(view, assocKey()) as? TabBarHost
  }

  static func ensure(on view: SessionView) -> TabBarHost {
    if let existing = attached(to: view) { return existing }
    let host = TabBarHost(sessionView: view)
    objc_setAssociatedObject(view, assocKey(), host, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
    return host
  }

  static func detach(from view: SessionView) {
    guard let host = attached(to: view) else { return }
    host.teardown(restoringSession: nil)
    objc_setAssociatedObject(view, assocKey(), nil, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
  }

  private init(sessionView: SessionView) {
    self.sessionView = sessionView
    super.init()
  }

  var isActive: Bool { tabController != nil }

  func ownsOutlet(_ outlet: UInt32) -> Bool {
    tabController != nil && outletNode == outlet
  }

  func ownsAccessory(_ id: UInt32) -> Bool {
    tabController != nil && accessoryWrapper != nil && accessoryNode != 0 && accessoryNode == id
  }

  func accessibleChrome() -> [UIView] {
    guard let tbc = tabController else { return [] }
    if let selected = tbc.selectedViewController as? UINavigationController,
      selected === tbc.moreNavigationController
    {
      return [tbc.view]
    }
    guard let root = tbc.viewIfLoaded,
      var branch = activeContainerController(in: tbc)?.viewIfLoaded,
      branch.isDescendant(of: root)
    else { return hidden || tbc.tabBar.isHidden ? [] : [tbc.tabBar] }

    // UIKit can place Back and tabs together outside the tab bar. The session
    // already publishes page content, including during a tab transition.
    let pages = slotControllers.compactMap(\.viewIfLoaded)
    var chrome: [UIView] = []
    while branch !== root, let parent = branch.superview {
      for sibling in parent.subviews where sibling !== branch {
        if sibling.isHidden || sibling.accessibilityElementsHidden || sibling.alpha <= 0.01 {
          continue
        }
        if hidden && sibling === tbc.tabBar { continue }
        if !pages.contains(where: { $0.isDescendant(of: sibling) }) {
          chrome.append(sibling)
        }
      }
      branch = parent
    }
    return chrome
  }

  func attachToHostController(_ owner: UIViewController) {
    guard let tbc = tabController, tbc.parent == nil else { return }
    owner.addChild(tbc)
    tbc.didMove(toParent: owner)
  }

  func retireAccessory(_ id: UInt32) {
    guard accessoryNode != 0 && accessoryNode == id else { return }
    releaseAccessory()
  }

  func sync(on session: SessionView) {
    let wasActive = tabController != nil
    let wasHidden = hidden
    let hadAccessory = accessoryNode != 0
    guard let snapshot = session.snapshot, let bar = findTabBar(in: snapshot) else {
      teardown(restoringSession: session)
      if wasActive { notifyViewportIfNeeded(on: session) }
      return
    }
    let items = collectItems(barNode: bar.node, in: snapshot, session: session)
    guard items.count >= 2 else {
      teardown(restoringSession: session)
      if wasActive { notifyViewportIfNeeded(on: session) }
      return
    }

    barNode = bar.node
    outletNode = bar.outlet
    pendingSelectionToken &+= 1
    if #available(iOS 18.0, *), tabController != nil,
      items.contains(where: { $0.identifier != nil })
        || currentItems.contains(where: { $0.identifier != nil })
    {
      let needsRebuild =
        items.count != currentItems.count
        || zip(items, currentItems).contains { a, b in
          a.node != b.node || a.isSearch != b.isSearch || a.identifier != b.identifier
        }
      if needsRebuild {
        rebuildTabController(on: session)
        return
      }
    }
    let tbc: UITabBarController
    if let existing = tabController {
      tbc = existing
      ensureTabController(tbc: tbc, outlet: bar.outlet, on: session)
      syncTabs(tbc: tbc, items: items, selectedIndex: Int(bar.selected_index), on: session)
    } else {
      tbc = UITabBarController()
      appliedMinimize = 0
      tbc.delegate = self
      if #available(iOS 18.0, *) {
        tbc.mode = .tabBar
      }
      // UIKit copies tab identifiers to its buttons when the controller first appears.
      syncTabs(tbc: tbc, items: items, selectedIndex: Int(bar.selected_index), on: session)
      selectTab(tbc: tbc, index: selectedTabIndex)
      tabController = tbc
      ensureTabController(tbc: tbc, outlet: bar.outlet, on: session)
    }
    #if os(iOS)
      // Apply only authored changes so native overrides survive unrelated updates.
      if #available(iOS 26.0, *), appliedMinimize != bar.minimize {
        appliedMinimize = bar.minimize
        switch bar.minimize {
        case 1: tbc.tabBarMinimizeBehavior = .never
        case 2: tbc.tabBarMinimizeBehavior = .onScrollDown
        case 3: tbc.tabBarMinimizeBehavior = .onScrollUp
        default: tbc.tabBarMinimizeBehavior = .automatic
        }
      }
    #endif
    syncTabBarScope(
      barNode: bar.node, outletNode: bar.outlet, snapshot: snapshot, tbc: tbc, on: session)
    // The selected slot takes the outlet's navigation controller before UIKit shows it.
    let destination = slotControllers[selectedTabIndex]
    let previous = adoptedNav?.parent
    let entered = adoptOutletNav(
      outlet: bar.outlet, into: destination, on: session)
    selectTab(tbc: tbc, index: selectedTabIndex, animate: !entered && !hidden && bar.hidden == 0)
    // The selected slot can still be offscreen when UIKit starts the crossfade.
    // Keep the last rendered frame on the outgoing slot until UIKit retires it.
    if let previous, previous !== destination, !entered,
      let transition = tbc.transitionCoordinator, transition.isAnimated,
      transition.viewController(forKey: .from) === previous,
      transition.viewController(forKey: .to) === destination,
      let source = previous.viewIfLoaded, source.window != nil,
      let preview = preview(of: source, in: source)
    {
      transition.animate(alongsideTransition: nil) { _ in preview.removeFromSuperview() }
    }
    // On an unfolded iPhone Duo, UIKit needs a visibility refresh when an outside stack enters
    // a visible tab bar. Showing it on a route that hides the bar causes a flash.
    if entered, bar.hidden == 0, #available(iOS 18.0, *), !tbc.isTabBarHidden {
      tbc.setTabBarHidden(true, animated: false)
      tbc.setTabBarHidden(false, animated: false)
    }
    syncHidden(tbc: tbc, isHidden: bar.hidden != 0)
    syncAccessory(accessoryId: bar.accessory, tbc: tbc, on: session)
    layout(on: session)
    let isNowActive = tabController != nil
    let hasAccessoryNow = accessoryNode != 0
    if wasActive != isNowActive || wasHidden != hidden || hadAccessory != hasAccessoryNow {
      notifyViewportIfNeeded(on: session)
    }
  }

  private func notifyViewportIfNeeded(on session: SessionView) {
    #if VIEWPORT
      session.scheduleViewportUpdate()
    #else
      let _ = session
    #endif
  }

  func layout(on session: SessionView) {
    guard let tbc = tabController else { return }
    let targetBounds = mountParent?.bounds ?? tbc.view.superview?.bounds ?? session.bounds
    if tbc.view.frame != targetBounds {
      tbc.view.frame = targetBounds
    }
    // When a bar changes edges it can cover the whole controller and give
    // the selected child a full-height bottom inset. Let UIKit place it again.
    if !hidden, tbc.view.window != nil, !tbc.view.bounds.isEmpty,
      tbc.tabBar.bounds.size == tbc.view.bounds.size, !tbc.tabBar.isHidden,
      tbc.tabBar.convert(tbc.tabBar.bounds, to: tbc.view) == tbc.view.bounds
    {
      tbc.view.setNeedsLayout()
    }
    #if NAVIGATION
      if session.splitColumnCount(outletNode) > 1 {
        session.layoutSplitColumns(outletNode)
      } else if let nav = adoptedNav, let container = activeContainerController(in: tbc) {
        // More owns the way back from a tab root. On a detail the inner
        // stack supplies Back and its own safe area.
        if let more = container.navigationController, more === tbc.moreNavigationController,
          more.topViewController === container
        {
          let detail = nav.viewControllers.count > 1
          if more.isNavigationBarHidden != detail {
            more.setNavigationBarHidden(detail, animated: false)
          }
        }
        if nav.view.frame != container.view.bounds {
          nav.view.frame = container.view.bounds
        }
      }
    #endif
    if let wrap = accessoryWrapper, let view = accessoryView {
      let sz = wrap.bounds.size
      if sz.width > 0 && sz.height > 0 && view.frame != CGRect(origin: .zero, size: sz) {
        view.frame = CGRect(origin: .zero, size: sz)
      }
    }
  }

  private func rebuildTabController(on session: SessionView) {
    UIView.performWithoutAnimation {
      teardown(restoringSession: session)
      sync(on: session)
    }
  }

  func updateTestIdentifier(_ id: UInt32, identifier: String?) {
    guard let tbc = tabController,
      let idx = currentItems.firstIndex(where: { $0.node == id })
    else { return }
    let next = (identifier?.isEmpty == false) ? identifier : nil
    guard currentItems[idx].identifier != next else { return }
    currentItems[idx].identifier = next
    if #available(iOS 18.0, *) {
      // A rename must also update the already visible tab button in the automation tree.
      if let session = sessionView {
        rebuildTabController(on: session)
        return
      }
      if idx < tbc.tabs.count {
        tbc.tabs[idx].accessibilityIdentifier = next
      }
    }
    if let items = authoredItems(in: tbc), idx < items.count {
      items[idx].accessibilityIdentifier = next
    }
  }

  /// Return the content safe rect accounting for tab bar clearance while preserving
  /// `navigationBar="transparent"` top-chrome policy and `viewport-fit="cover"`.
  func contentSafeRect(in session: SessionView) -> CGRect? {
    guard let tbc = tabController else { return nil }
    #if VIEWPORT
      if session.viewportCover { return session.bounds }
    #endif
    let multiColumn: Bool
    #if NAVIGATION
      multiColumn = session.splitColumnCount(outletNode) > 1
    #else
      multiColumn = false
    #endif
    let activeView = adoptedNav?.topViewController?.viewIfLoaded
    let target =
      (multiColumn ? tbc.view : (activeView?.window != nil ? activeView : nil)) ?? tbc.view!
    let safe = target.safeAreaLayoutGuide.layoutFrame
    let whole = target.bounds
    guard whole.width > 0, whole.height > 0 else { return nil }
    var topInset = max(0, safe.minY - whole.minY)
    #if NAVIGATION && NAV_CHROME
      if let entry = session.entryGroups()[outletNode]?.last,
        session.chrome(entry.node)?.mode == 2
      {
        topInset = 0
      }
    #endif
    return session.bounds.inset(
      by: UIEdgeInsets(
        top: topInset,
        left: max(0, safe.minX - whole.minX),
        bottom: max(0, whole.maxY - safe.maxY),
        right: max(0, whole.maxX - safe.maxX)))
  }

  private static func detachController(_ controller: UIViewController) {
    controller.willMove(toParent: nil)
    controller.view.removeFromSuperview()
    controller.removeFromParent()
  }

  func teardown(restoringSession session: SessionView?) {
    let releasedAccessory = accessoryNode
    releaseAccessory()
    if let session, releasedAccessory != 0, session.views[releasedAccessory] != nil {
      session.mount(releasedAccessory, ordering: true, framing: true)
    }
    let restoreNav: (UINavigationController) -> Void = { nav in
      Self.detachController(nav)
      guard let session else { return }
      if let owner = session.hostViewController() {
        owner.addChild(nav)
        session.addSubview(nav.view)
        nav.view.frame = session.bounds
        nav.didMove(toParent: owner)
      } else {
        session.addSubview(nav.view)
        nav.view.frame = session.bounds
      }
    }
    for sec in adoptedSecondaryNavs {
      restoreNav(sec)
    }
    adoptedSecondaryNavs.removeAll()
    if let nav = adoptedNav {
      adoptedNav = nil
      #if NAVIGATION
        if let session, session.navigation[outletNode] === nav {
          restoreNav(nav)
          session.layoutEntries()
        } else {
          nav.delegate = nil
          Self.detachController(nav)
        }
      #else
        nav.delegate = nil
        Self.detachController(nav)
      #endif
    }
    detachInactiveSlotNavs(except: nil)
    if let tbc = tabController {
      tbc.delegate = nil
      Self.detachController(tbc)
      tabController = nil
    }
    mountParent = nil
    slotControllers.removeAll()
    selectedTabIndex = 0
    currentItems.removeAll()
    #if COLOUR_SCOPES
      currentScope = nil
    #endif
    barNode = 0
    outletNode = 0
    hidden = false
  }

  // UIKit pushes a More row without calling the tab selection delegate.
  func navigationController(
    _ navigationController: UINavigationController, willShow viewController: UIViewController,
    animated: Bool
  ) {
    guard !updating, let tbc = tabController, navigationController === tbc.moreNavigationController,
      let idx = slotControllers.firstIndex(where: { $0 === viewController }),
      idx != selectedTabIndex
    else { return }
    _ = sendTabPress(at: idx)
  }

  // MARK: - UITabBarControllerDelegate

  @available(iOS 18.0, *)
  func tabBarController(_ tabBarController: UITabBarController, shouldSelectTab tab: UITab) -> Bool
  {
    if updating { return true }
    guard let idx = tabBarController.tabs.firstIndex(where: { $0 === tab }),
      idx < currentItems.count
    else { return false }
    return dispatchTabPress(at: idx, in: tabBarController)
  }

  func tabBarController(
    _ tabBarController: UITabBarController, shouldSelect viewController: UIViewController
  ) -> Bool {
    if updating { return true }
    guard let idx = slotControllers.firstIndex(where: { $0 === viewController }),
      idx < currentItems.count
    else { return false }
    return dispatchTabPress(at: idx, in: tabBarController)
  }

  // MARK: - Private helpers

  private func sendTabPress(at index: Int) -> Bool {
    let item = currentItems[index]
    guard !item.disabled, let session = sessionView, let snapshot = session.snapshot,
      let node = snapshot.node(item.node)
    else { return false }
    session.dispatchPress(node.node, generation: node.generation, snapshot: snapshot)

    return true
  }

  private func preview(of source: UIView, in slot: UIView) -> UIView? {
    guard let preview = source.snapshotView(afterScreenUpdates: false) else { return nil }
    preview.frame = source.bounds
    preview.isUserInteractionEnabled = false
    preview.accessibilityElementsHidden = true
    slot.insertSubview(preview, at: 0)
    return preview
  }

  private func dispatchTabPress(at index: Int, in controller: UITabBarController) -> Bool {
    guard sendTabPress(at: index) else { return false }
    // A realized tab keeps its navigation stack mounted and selects directly in the touch turn.
    // Lazy, inert, multi-column, retired-controller, or unacknowledged turns defer UIKit selection.
    #if NAVIGATION && NATIVE_HINTS
      guard let session = sessionView, let snapshot = session.snapshot,
        let node = snapshot.node(currentItems[index].node),
        snapshot.acceptsTarget(node.node, generation: node.generation),
        session.acknowledgement == nil,
        session.splitColumnCount(outletNode) <= 1,
        slotControllers.indices.contains(index),
        let nav = slotControllers[index].children.first as? UINavigationController,
        !nav.viewControllers.isEmpty,
        nav.viewControllers.allSatisfy({ vc in session.controllers.values.contains { $0 === vc } })
      else { return false }
      if index != selectedTabIndex {
        pendingSelectionToken &+= 1
        let token = pendingSelectionToken
        DispatchQueue.main.async { [weak self] in
          guard let self, self.pendingSelectionToken == token, self.selectedTabIndex != index,
            let tbc = self.tabController
          else { return }
          self.selectTab(tbc: tbc, index: self.selectedTabIndex)
        }
      }
      return true
    #else
      // Vetoing an in-flight glass animation sends the highlight back to the old tab.
      // Keep the outgoing content visible until the engine moves the shared outlet.
      guard #available(iOS 26.0, *), !UIAccessibility.isReduceMotionEnabled,
        index != selectedTabIndex, slotControllers.indices.contains(index),
        let source = controller.selectedViewController?.viewIfLoaded, source.window != nil
      else { return false }
      let preview = preview(of: source, in: slotControllers[index].view)

      // A refused press can leave the revision unchanged. Reconcile after the posted input turn.
      DispatchQueue.main.async { [weak self, weak controller] in
        preview?.removeFromSuperview()
        guard let self, let controller, self.tabController === controller else { return }
        self.selectTab(tbc: controller, index: self.selectedTabIndex)
      }
      return true
    #endif
  }

  private func detachInactiveSlotNavs(except active: UINavigationController?) {
    for slot in slotControllers {
      for child in slot.children {
        guard let nav = child as? UINavigationController, nav !== active else { continue }
        nav.delegate = nil
        Self.detachController(nav)
      }
    }
  }

  private func findTabBar(in snapshot: Snapshot) -> ExactSceneTabBar? {
    for id in snapshot.all {
      if let row: ExactSceneTabBar = snapshot.row(id, .tabbar) {
        return row
      }
    }
    return nil
  }

  private func decodeTabBarItemSpec(_ raw: String) -> (String, String, String) {
    let bytes = Array(raw.utf8)
    var pos = 0
    func readField() -> String {
      var len = 0
      let start = pos
      while pos < bytes.count, bytes[pos] >= 48, bytes[pos] <= 57 {
        len = len &* 10 &+ Int(bytes[pos] - 48)
        pos += 1
      }
      guard pos > start, pos < bytes.count, bytes[pos] == 58 else { return "" }
      pos += 1
      guard len >= 0, pos + len <= bytes.count else { return "" }
      let slice = bytes[pos..<(pos + len)]
      pos += len
      return String(decoding: slice, as: UTF8.self)
    }
    return (readField(), readField(), readField())
  }

  private func collectItems(barNode: UInt32, in snapshot: Snapshot, session: SessionView)
    -> [ItemSpec]
  {
    var specs: [ItemSpec] = []
    for cid in snapshot.children(barNode) {
      guard let row: ExactSceneTabBarItem = snapshot.row(cid, .tabbaritem),
        row.bar == barNode
      else { continue }
      let raw = stringBytes {
        exact_snapshot_side_text(snapshot.raw, SceneTable.tabbaritem.rawValue, UInt64(cid), $0)
      }
      let (title, symbol, badge) = decodeTabBarItemSpec(raw)
      specs.append(
        ItemSpec(
          node: cid,
          ordinal: row.ordinal,
          title: title,
          symbol: symbol,
          badge: badge,
          disabled: (row.flags & (1 << 1)) != 0,
          isSearch: (row.flags & (1 << 2)) != 0,
          identifier: tabTestIdentifier(session, cid)))
    }
    specs.sort { $0.ordinal < $1.ordinal }
    return specs
  }

  private func tabTestIdentifier(_ session: SessionView, _ id: UInt32) -> String? {
    #if TEST_IDENTIFIERS
      let raw = session.testIdentifier(id)
      return (raw?.isEmpty == false) ? raw : nil
    #else
      let _ = (session, id)
      return nil
    #endif
  }

  private func ensureTabController(
    tbc: UITabBarController, outlet: UInt32, on session: SessionView
  ) {
    let mountTarget: UIView
    var routeSibling: UIView?
    #if NAVIGATION
      // The adopted stack's superview is a UIKit slot, not its scene parent.
      // Keep later siblings (such as floating order controls) above the stack.
      if let scene = session.snapshot, let barParent = session.placement(barNode)?.0,
        let entry = session.entryGroups()[outlet]?.first
      {
        var at = scene.parent(entry.node)
        while at >= 0 {
          if let ancestor = session.views[UInt32(at)] {
            if ancestor === barParent { break }
            if ancestor.superview === barParent {
              routeSibling = ancestor
              break
            }
          }
          at = scene.parent(UInt32(at))
        }
      }
      if let parent = routeSibling?.superview {
        mountTarget = parent
      } else if let existingNav = session.navigation[outlet],
        let navParent = existingNav.view.superview,
        navParent !== tbc.view,
        !slotControllers.contains(where: { $0.view === navParent })
      {
        mountTarget = navParent
      } else {
        mountTarget = session.placement(outlet)?.0 ?? session
      }
    #else
      let _ = outlet
      mountTarget = session
    #endif

    mountParent = mountTarget
    // The scene assigns a paint rank to the outlet. Its native replacement must share it.
    tbc.view.layer.zPosition = routeSibling?.layer.zPosition ?? 0
    let insertInTarget = {
      if let routeSibling {
        mountTarget.insertSubview(tbc.view, aboveSubview: routeSibling)
        return
      }
      #if NAVIGATION
        if let nav = session.navigation[outlet], nav.view.superview === mountTarget {
          mountTarget.insertSubview(tbc.view, aboveSubview: nav.view)
          return
        }
      #endif
      mountTarget.addSubview(tbc.view)
    }
    if tbc.view.superview != nil {
      if tbc.parent == nil, let owner = session.hostViewController() {
        owner.addChild(tbc)
        tbc.didMove(toParent: owner)
      }
      if tbc.view.superview !== mountTarget {
        insertInTarget()
      } else if let routeSibling, let index = mountTarget.subviews.firstIndex(of: routeSibling),
        mountTarget.subviews.dropFirst(index + 1).first !== tbc.view
      {
        insertInTarget()
      }
      return
    }
    if let owner = session.hostViewController() {
      owner.addChild(tbc)
      insertInTarget()
      tbc.view.frame = mountTarget.bounds
      tbc.didMove(toParent: owner)
    } else {
      insertInTarget()
      tbc.view.frame = mountTarget.bounds
    }
  }

  // The last visible item can be UIKit’s More control.
  private func authoredItems(in tbc: UITabBarController) -> ArraySlice<UITabBarItem>? {
    guard let items = tbc.tabBar.items else { return nil }
    return items.count < slotControllers.count ? items.dropLast() : items[...]
  }

  private func syncTabs(
    tbc: UITabBarController, items: [ItemSpec], selectedIndex: Int, on session: SessionView
  ) {
    let traits = tbc.traitCollection
    let points: CGFloat =
      traits.userInterfaceIdiom == .pad && traits.horizontalSizeClass == .regular ? 17 : 23
    func tabImage(_ source: String) -> UIImage? {
      guard source.hasPrefix("assets/") else {
        return session.symbolImage(source, points: points)
      }
      guard !source.split(separator: "/").contains(".."),
        let image = UIImage(named: source, in: .main, compatibleWith: traits),
        image.size.width > 0, image.size.height > 0
      else { return nil }
      let fit = points / max(image.size.width, image.size.height)
      let size = CGSize(
        width: (image.size.width * fit).rounded(), height: (image.size.height * fit).rounded())
      guard size.width > 0, size.height > 0 else { return nil }
      let drawn = UIGraphicsImageRenderer(size: size).image { _ in
        image.draw(in: CGRect(origin: .zero, size: size))
      }
      return drawn.withRenderingMode(.alwaysTemplate)
    }
    selectedTabIndex = min(max(0, selectedIndex), items.count - 1)
    let structureChanged =
      items.count != currentItems.count
      || zip(items, currentItems).contains { a, b in
        a.node != b.node || a.isSearch != b.isSearch
      }

    updating = true
    defer { updating = false }

    if structureChanged {
      // Detach adopted navigation controllers before replacing slotControllers so UIKit
      // never orphans them inside discarded slot view controllers.
      if let nav = adoptedNav { Self.detachController(nav) }
      for sec in adoptedSecondaryNavs { Self.detachController(sec) }
    }

    if #available(iOS 18.0, *) {
      if structureChanged {
        detachInactiveSlotNavs(except: adoptedNav)
        slotControllers = items.map { _ in
          let vc = UIViewController()
          vc.view.backgroundColor = .clear
          return vc
        }
        var searchAssigned = false
        let uiTabs: [UITab] = items.enumerated().map { idx, spec in
          let vc = slotControllers[idx]
          let img = tabImage(spec.symbol)
          let tab: UITab
          // UIKit enforces a single UISearchTab system identifier per UITabBarController;
          // fall back to a distinct UITab for any duplicate rel="search" entry.
          if spec.isSearch && !searchAssigned {
            searchAssigned = true
            let st = UISearchTab { _ in vc }
            st.title = spec.title
            st.image = img
            tab = st
          } else {
            tab = UITab(title: spec.title, image: img, identifier: "exact-tab-\(spec.node)") {
              _ in vc
            }
          }
          tab.badgeValue = spec.badge.isEmpty ? nil : spec.badge
          if #available(iOS 18.4, *) {
            tab.isEnabled = !spec.disabled
          }
          tab.accessibilityIdentifier = spec.identifier
          vc.tabBarItem.accessibilityIdentifier = spec.identifier
          return tab
        }
        tbc.tabs = uiTabs
        if let barItems = authoredItems(in: tbc) {
          for (idx, spec) in items.enumerated() where idx < barItems.count {
            barItems[idx].accessibilityIdentifier = spec.identifier
          }
        }
      } else {
        for (idx, spec) in items.enumerated() where idx < tbc.tabs.count {
          let prev = currentItems[idx]
          let tab = tbc.tabs[idx]
          if prev.title != spec.title { tab.title = spec.title }
          if prev.symbol != spec.symbol {
            tab.image = tabImage(spec.symbol)
          }
          if prev.badge != spec.badge {
            tab.badgeValue = spec.badge.isEmpty ? nil : spec.badge
          }
          if prev.disabled != spec.disabled, #available(iOS 18.4, *) {
            tab.isEnabled = !spec.disabled
          }
          if prev.identifier != spec.identifier {
            tab.accessibilityIdentifier = spec.identifier
            if let barItems = authoredItems(in: tbc), idx < barItems.count {
              barItems[idx].accessibilityIdentifier = spec.identifier
            }
          }
        }
      }
      if #unavailable(iOS 18.4), let barItems = authoredItems(in: tbc) {
        for (idx, spec) in items.enumerated() where idx < barItems.count {
          if barItems[idx].isEnabled != !spec.disabled {
            barItems[idx].isEnabled = !spec.disabled
          }
        }
      }
    } else {
      if structureChanged {
        detachInactiveSlotNavs(except: adoptedNav)
        slotControllers = items.map { spec in
          let vc = UIViewController()
          vc.view.backgroundColor = .clear
          let img = tabImage(spec.symbol)
          vc.tabBarItem = UITabBarItem(title: spec.title, image: img, tag: Int(spec.node))
          vc.tabBarItem.badgeValue = spec.badge.isEmpty ? nil : spec.badge
          vc.tabBarItem.isEnabled = !spec.disabled
          vc.tabBarItem.accessibilityIdentifier = spec.identifier
          return vc
        }
        tbc.setViewControllers(slotControllers, animated: false)
      } else {
        for (idx, spec) in items.enumerated() where idx < slotControllers.count {
          let prev = currentItems[idx]
          let item = slotControllers[idx].tabBarItem!
          if prev.title != spec.title { item.title = spec.title }
          if prev.symbol != spec.symbol {
            item.image = tabImage(spec.symbol)
          }
          if prev.badge != spec.badge {
            item.badgeValue = spec.badge.isEmpty ? nil : spec.badge
          }
          if prev.disabled != spec.disabled { item.isEnabled = !spec.disabled }
          if prev.identifier != spec.identifier {
            item.accessibilityIdentifier = spec.identifier
          }
        }
      }
    }

    currentItems = items
    if let visible = tbc.tabBar.items, visible.count < items.count {
      let more = tbc.moreNavigationController
      if more.delegate == nil { more.delegate = self }
    }
  }

  private func selectTab(tbc: UITabBarController, index: Int, animate: Bool = false) {
    let select: () -> Void
    if #available(iOS 18.0, *) {
      guard tbc.tabs.indices.contains(index) else { return }
      let tab = tbc.tabs[index]
      guard tbc.selectedViewController !== slotControllers[index] else { return }
      select = { tbc.selectedTab = tab }
    } else {
      guard tbc.selectedIndex != index else { return }
      select = { tbc.selectedIndex = index }
    }
    updating = true
    defer { updating = false }
    // The initial slot must be mounted synchronously. Once visible, suppressing
    // animations also prevents the glass highlight from moving between tabs.
    if #available(iOS 26.0, *), animate, tbc.viewIfLoaded?.window != nil,
      !UIAccessibility.isReduceMotionEnabled
    {
      select()
    } else {
      UIView.performWithoutAnimation(select)
    }
  }

  private func activeContainerController(in tbc: UITabBarController) -> UIViewController? {
    if let visible = tbc.selectedViewController { return visible }
    if #available(iOS 18.0, *) {
      if let vc = tbc.selectedTab?.viewController { return vc }
      if let selected = tbc.selectedTab,
        let idx = tbc.tabs.firstIndex(where: { $0 === selected }),
        idx < slotControllers.count
      {
        return slotControllers[idx]
      }
    }
    if slotControllers.indices.contains(selectedTabIndex) {
      return slotControllers[selectedTabIndex]
    }
    return slotControllers.first
  }

  #if NAVIGATION && NATIVE_HINTS
    // Keep each realized stack in its UIKit tab. Only the selected stack projects
    // the outlet, so a tab change never removes the outgoing hierarchy.
    func prepareStack(_ outlet: UInt32, entries: [ExactSceneEntry]) {
      guard outlet == outletNode, let session = sessionView, let scene = session.snapshot,
        entries.allSatisfy({ $0.presented_stack != 0 })
      else { return }
      let detachOutgoingSplit = {
        if session.splitColumnCount(outlet) > 1, let outgoing = self.adoptedNav {
          outgoing.delegate = nil
          Self.detachController(outgoing)
        }
      }
      // Resolve an existing primary slot owner for any retained incoming visit before
      // checking the current bar row or slot indices, so collapsing from 2 tabs to 1,
      // replacing the tab list node, or hiding/reordering tabs never gives one visit
      // controller two UINavigationController parents.
      let primaryControllers = entries.compactMap {
        $0.column == 0 ? session.controllers[$0.visit] : nil
      }
      if let ownerNav = slotControllers.compactMap({ $0.children.first as? UINavigationController })
        .first(where: { nav in
          primaryControllers.contains { vc in nav.viewControllers.contains { $0 === vc } }
        })
      {
        if adoptedNav !== ownerNav {
          detachOutgoingSplit()
          adoptedNav = ownerNav
          session.switchPrimaryNavigation(outlet: outletNode, to: ownerNav)
        }
        return
      }
      guard let bar: ExactSceneTabBar = scene.row(barNode, .tabbar), bar.outlet == outlet else {
        return
      }
      let nextItems = collectItems(barNode: barNode, in: scene, session: session)
      let selected = Int(bar.selected_index)
      guard nextItems.count == slotControllers.count,
        slotControllers.indices.contains(selected),
        currentItems.indices.contains(selected),
        nextItems[selected].node == currentItems[selected].node
      else { return }
      let slot = slotControllers[selected]
      if adoptedNav?.parent === slot { return }
      detachOutgoingSplit()
      let nav: UINavigationController
      if let existing = slot.children.first as? UINavigationController {
        nav = existing
      } else {
        nav = session.makePrimaryNavigationController(outlet: outlet)
        slot.addChild(nav)
        nav.view.frame = slot.view.bounds
        nav.view.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        slot.view.addSubview(nav.view)
        nav.didMove(toParent: slot)
      }
      adoptedNav = nav
      session.switchPrimaryNavigation(outlet: outletNode, to: nav)
    }
  #endif

  /// Move the outlet's navigation controllers into `container`, and answer whether one came from
  /// outside the tab slots.
  private func adoptOutletNav(
    outlet: UInt32, into container: UIViewController, on session: SessionView
  ) -> Bool {
    #if NAVIGATION
      guard let nav = session.navigation[outlet] else { return false }
      let multiColumn = session.splitColumnCount(outlet) > 1
      let secondaryNavs =
        multiColumn
        ? session.splitColumnNavs().filter { session.splitColumnOwner($0)?.outlet == outlet }
        : []
      let activeNavs = [nav] + secondaryNavs
      for child in container.children {
        guard let existing = child as? UINavigationController,
          !activeNavs.contains(where: { $0 === existing })
        else { continue }
        existing.delegate = nil
        Self.detachController(existing)
      }
      // When multi-column splits are active on this outlet, also adopt secondary column navs
      // into the active tab container so split panes render inside the tab controller.
      var enteredFromOutside = false
      let adoptOne: (UINavigationController) -> Void = { controller in
        controller.view.autoresizingMask = multiColumn ? [] : [.flexibleWidth, .flexibleHeight]
        if controller.parent !== container {
          enteredFromOutside =
            enteredFromOutside || !self.slotControllers.contains { $0 === controller.parent }
          Self.detachController(controller)
          container.addChild(controller)
          container.view.addSubview(controller.view)
          controller.didMove(toParent: container)
        } else if controller.view.superview !== container.view {
          container.view.addSubview(controller.view)
        }
      }
      if let prev = adoptedNav, prev !== nav,
        prev.parent === container || !slotControllers.contains(where: { $0 === prev.parent })
      {
        Self.detachController(prev)
      }
      adoptOne(nav)
      adoptedSecondaryNavs.removeAll()
      if multiColumn {
        for sec in secondaryNavs {
          adoptOne(sec)
          adoptedSecondaryNavs.append(sec)
        }
      } else {
        nav.view.frame = container.view.bounds
      }
      adoptedNav = nav
      return enteredFromOutside
    #else
      let _ = (outlet, container, session)
      return false
    #endif
  }

  #if COLOUR_SCOPES
    private func resolveScope(startingAt startNode: UInt32, in snapshot: Snapshot) -> ScopeSpec {
      var resolvedScheme: UInt32 = 0
      var resolvedAccent: UInt32 = 0
      var resolvedLight: UInt32 = 0
      var resolvedDark: UInt32 = 0
      var cursor = Int64(startNode)
      var seen = Set<UInt32>()
      while cursor >= 0 {
        let id = UInt32(cursor)
        guard seen.insert(id).inserted else { break }
        if let scope: ExactSceneColourScope = snapshot.row(id, .colourscope) {
          if resolvedScheme == 0 && scope.scheme != 0 {
            resolvedScheme = scope.scheme
          }
          if resolvedAccent == 0 && scope.accent != 0 {
            resolvedAccent = scope.accent
            resolvedLight = scope.light
            resolvedDark = scope.dark
          }
          if resolvedScheme != 0 && resolvedAccent != 0 { break }
        }
        cursor = snapshot.parent(id)
      }
      return ScopeSpec(
        scheme: resolvedScheme, accent: resolvedAccent, light: resolvedLight, dark: resolvedDark)
    }

    private func uiStyle(for scheme: UInt32) -> UIUserInterfaceStyle {
      switch SceneScopeScheme(rawValue: scheme) ?? .inherit {
      case .inherit: return .unspecified
      case .light: return .light
      case .dark: return .dark
      }
    }

    private func uiTint(
      for spec: ScopeSpec, fixedScheme: UIUserInterfaceStyle?, session: SessionView
    )
      -> UIColor?
    {
      switch SceneScopeAccent(rawValue: spec.accent) ?? .inherit {
      case .inherit:
        return nil
      case .auto:
        return UIColor { [weak session] traits in
          let effective = fixedScheme.map { UITraitCollection(userInterfaceStyle: $0) } ?? traits
          return (session?.window?.tintColor ?? .systemBlue).resolvedColor(with: effective)
        }
      case .rgba:
        let dynamic = session.packedControlColour(spec.light, spec.dark)
        if let fixedScheme {
          return dynamic.resolvedColor(with: UITraitCollection(userInterfaceStyle: fixedScheme))
        }
        return dynamic
      }
    }
  #endif

  private func syncTabBarScope(
    barNode: UInt32, outletNode: UInt32, snapshot: Snapshot, tbc: UITabBarController,
    on session: SessionView
  ) {
    #if COLOUR_SCOPES
      // Resolve the outlet's enclosing scope separately from the tablist's own scope so a
      // tablist-local `accent-color` or `color-scheme` tints only the tab bar chrome without
      // bleeding into adopted route navigation controllers.
      let barScope = resolveScope(startingAt: barNode, in: snapshot)
      let outletStart: UInt32 =
        snapshot.node(outletNode) != nil
        ? outletNode
        : {
          let p = snapshot.parent(barNode)
          return p >= 0 ? UInt32(p) : barNode
        }()
      let outletScope = resolveScope(startingAt: outletStart, in: snapshot)
      let next = TabScopePair(outlet: outletScope, bar: barScope)
      guard currentScope != next else { return }
      currentScope = next

      let outletStyle = uiStyle(for: outletScope.scheme)
      let barStyle = uiStyle(for: barScope.scheme)
      if tbc.overrideUserInterfaceStyle != outletStyle {
        tbc.overrideUserInterfaceStyle = outletStyle
      }
      if tbc.tabBar.overrideUserInterfaceStyle != barStyle {
        tbc.tabBar.overrideUserInterfaceStyle = barStyle
      }
      tbc.view.tintColor = uiTint(for: outletScope, fixedScheme: nil, session: session)
      // When the tablist pins a scheme that differs from `tbc`, resolve `light-dark(...)`
      // against the tablist's pinned scheme so iOS 26+ Liquid Glass selected content matches.
      let pinnedBarScheme: UIUserInterfaceStyle? =
        (barStyle != .unspecified && barStyle != outletStyle) ? barStyle : nil
      tbc.tabBar.tintColor = uiTint(
        for: barScope, fixedScheme: pinnedBarScheme, session: session)
    #else
      let _ = (barNode, outletNode, snapshot, tbc, session)
    #endif
  }

  private func syncHidden(tbc: UITabBarController, isHidden: Bool) {
    guard hidden != isHidden else { return }
    hidden = isHidden
    if #available(iOS 18.0, *) {
      tbc.setTabBarHidden(isHidden, animated: false)
    } else {
      tbc.tabBar.isHidden = isHidden
    }
  }

  private func syncAccessory(accessoryId: UInt32, tbc: UITabBarController, on session: SessionView)
  {
    guard #available(iOS 26.0, *) else {
      let _ = (accessoryId, tbc, session)
      return
    }
    guard accessoryId != 0, let view = session.views[accessoryId] else {
      let old = accessoryNode
      releaseAccessory()
      if old != 0 && session.views[old] != nil {
        session.mount(old, ordering: true, framing: true)
      }
      return
    }
    if accessoryNode == accessoryId && accessoryView === view, let wrap = accessoryWrapper {
      if view.superview !== wrap {
        wrap.addSubview(view)
      }
      view.frame = CGRect(origin: .zero, size: view.frame.size)
      return
    }
    let old = accessoryNode
    releaseAccessory()
    if old != 0 && old != accessoryId && session.views[old] != nil {
      session.mount(old, ordering: true, framing: true)
    }
    let wrap = UIView(frame: CGRect(origin: .zero, size: view.frame.size))
    wrap.backgroundColor = .clear
    view.removeFromSuperview()
    if !syncNativeAccessoryMaskHook(session, view, true) {
      view.autoresizingMask = [.flexibleWidth, .flexibleHeight]
    }
    view.frame = CGRect(origin: .zero, size: view.frame.size)
    wrap.addSubview(view)
    #if APPEARANCE
      if let layer = session.layers[accessoryId] {
        session.placeLayer(layer, below: view.layer, in: wrap.layer)
        layer.frame = view.frame
      }
    #endif
    accessoryNode = accessoryId
    accessoryView = view
    accessoryWrapper = wrap
    tbc.bottomAccessory = UITabAccessory(contentView: wrap)
  }

  private func releaseAccessory() {
    if #available(iOS 26.0, *) {
      tabController?.bottomAccessory = nil
    }
    if let view = accessoryView {
      if let session = sessionView {
        if !syncNativeAccessoryMaskHook(session, view, false) { view.autoresizingMask = [] }
      } else {
        view.autoresizingMask = []
      }
      view.removeFromSuperview()
    }
    #if APPEARANCE
      if accessoryNode != 0, let session = sessionView,
        let layer = session.layers[accessoryNode],
        let wrapLayer = accessoryWrapper?.layer,
        layer.superlayer === wrapLayer
      {
        layer.removeFromSuperlayer()
      }
    #endif
    accessoryView = nil
    accessoryWrapper = nil
    accessoryNode = 0
  }
}

extension SessionView {
  func syncTabBarHost() {
    TabBarHost.ensure(on: self).sync(on: self)
  }

  func layoutTabBarHost() {
    TabBarHost.attached(to: self)?.layout(on: self)
  }

  func tabBarOwnsOutlet(_ outlet: UInt32) -> Bool {
    TabBarHost.attached(to: self)?.ownsOutlet(outlet) ?? false
  }

  func mountTabBarAccessory(_ id: UInt32, _ object: UIView, _ frame: CGRect, _ framing: Bool)
    -> Bool
  {
    guard let host = TabBarHost.attached(to: self), host.ownsAccessory(id) else { return false }
    if framing { frameView(object, CGRect(origin: .zero, size: frame.size)) }
    #if APPEARANCE
      if let layer = layers[id] {
        if let parent = object.layer.superlayer {
          placeLayer(layer, below: object.layer, in: parent)
        }
        frameLayer(layer, CGRect(origin: .zero, size: frame.size))
      }
    #endif
    return true
  }

  func tabBarContentRect() -> CGRect? {
    TabBarHost.attached(to: self)?.contentSafeRect(in: self)
  }

  func tabBarAccessibleViews() -> [UIView] {
    TabBarHost.attached(to: self)?.accessibleChrome() ?? []
  }

  func updateTabBarTestIdentifier(_ id: UInt32, _ identifier: String?) {
    TabBarHost.attached(to: self)?.updateTestIdentifier(id, identifier: identifier)
  }

  func attachTabBarController(to owner: UIViewController) {
    TabBarHost.attached(to: self)?.attachToHostController(owner)
  }

  func retireTabBarAccessory(_ id: UInt32) {
    TabBarHost.attached(to: self)?.retireAccessory(id)
  }

  func detachTabBarHost() {
    TabBarHost.detach(from: self)
  }
}

@inline(__always) private func syncNativeAccessoryMaskHook<T: UIView>(
  _: T, _: UIView, _: Bool
) -> Bool { false }

#if NAVIGATION && NATIVE_HINTS
  @MainActor func prepareTabStack(
    _ session: SessionView, _ outlet: UInt32, _ entries: [ExactSceneEntry]
  ) {
    TabBarHost.attached(to: session)?.prepareStack(outlet, entries: entries)
  }
#endif
