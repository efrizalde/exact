import UIKit

extension SessionView: UINavigationControllerDelegate, UISheetPresentationControllerDelegate {
  /// The first stack in scene order sets the viewport. Outlet IDs carry no order.
  var viewportOutlet: UInt32? {
    if navigation.count < 2 { return navigation.keys.first }
    guard let scene = snapshot else { return nil }
    let placed = navigation.keys.compactMap { id in scene.place(id).map { ($0, id) } }
    return placed.min { $0.0 < $1.0 }?.1
  }
  func entryGroups() -> [UInt32: [ExactSceneEntry]] {
    #if NATIVE_HINTS
      let entries = snapshot?.entries ?? []
      let tabbed = entries.contains { $0.presented_stack != 0 }
      var groups: [UInt32: [ExactSceneEntry]] = [:]
      for entry in entries
      where entry.column != 3 && entry.modal_group == 0 && entry.outlet != 0
        && (!tabbed || entry.presented_stack != 0)
      {
        groups[entry.outlet, default: []].append(entry)
      }
      return groups
    #else
      var outlet: UInt32 = 0
      var groups: [UInt32: [ExactSceneEntry]] = [:]
      for entry in snapshot?.entries ?? [] {
        if entry.node != 0 { outlet = entry.outlet }
        if entry.column != 3 && entry.modal_group == 0 {
          groups[outlet, default: []].append(entry)
        }
      }
      return groups
    #endif
  }
  typealias ModalGroup = (
    group: UInt32, outlet: UInt32, presentation: ScenePresentation, entries: [ExactSceneEntry]
  )
  func modalEntryGroups() -> [ModalGroup] {
    let entries = snapshot?.entries ?? []
    #if NATIVE_HINTS
      let tabbed = entries.contains { $0.presented_stack != 0 }
      let visible = entries.filter { !tabbed || $0.presented_stack != 0 }
    #else
      let visible = entries
    #endif
    var grouped: [UInt32: [ExactSceneEntry]] = [:]
    var order: [UInt32] = []
    let outlet = entries.last { $0.node != 0 }?.outlet ?? 0
    for entry in visible where entry.modal_group != 0 {
      if grouped[entry.modal_group] == nil { order.append(entry.modal_group) }
      grouped[entry.modal_group, default: []].append(entry)
    }
    return order.compactMap { group in
      guard let rows = grouped[group], let root = rows.first else { return nil }
      let pres = ScenePresentation(rawValue: root.presentation) ?? .sheet
      let resolvedOutlet = root.outlet != 0 ? root.outlet : outlet
      return (group: group, outlet: resolvedOutlet, presentation: pres, entries: rows)
    }
  }
  private var activeTransitionView: UIView? {
    guard !isHidden else { return nil }
    if window != nil { return self }
    if let view = modals.windowedView { return view }
    guard let first = hostViewController()?.presentedViewController else { return nil }
    return Array(sequence(first: first, next: \.presentedViewController))
      .last { $0.viewIfLoaded?.window != nil && $0.viewIfLoaded?.isHidden == false }?
      .viewIfLoaded
  }
  private func clearModalInteractiveState(_ group: UInt32, _ nav: UINavigationController) {
    let id = ObjectIdentifier(nav)
    (interactiveDivergedNavs[id], interactiveChromeCoords[id]) = (nil, nil)
    if modals.navigation[group] == nil || modals.navigation[group] === nav {
      (interactiveReconcileModals[group], pendingModalBarHidden[group]) = (nil, nil)
      modals.dismissalOwners.removeValue(forKey: group)
    }
  }
  private static let placeholderVisitBit: UInt64 = 1 << 63

  var backGuardsActive: Bool {
    #if BACK_GUARDS && RESIDENT
      return usesBackGuards
    #elseif BACK_GUARDS
      return true
    #else
      return false
    #endif
  }
  func makePrimaryNavigationController(outlet: UInt32) -> UINavigationController {
    let nav = makeNavigationController(outlet: outlet)
    nav.delegate = self
    return nav
  }
  func switchPrimaryNavigation(outlet: UInt32, to nav: UINavigationController) {
    if let previous = navigation[outlet], previous !== nav {
      let id = ObjectIdentifier(previous)
      pendingPops.removeValue(forKey: outlet)
      pendingBarHidden.removeValue(forKey: outlet)
      interactiveReconcileOutlets.removeValue(forKey: outlet)
      interactiveDivergedNavs.removeValue(forKey: id)
      interactiveChromeCoords.removeValue(forKey: id)
    }
    navigation[outlet] = nav
  }
  func makeNavigationController(outlet: UInt32) -> UINavigationController {
    #if BACK_GUARDS
      if backGuardsActive { return GuardedNavigationController(outlet: outlet) }
    #endif
    return UINavigationController()
  }
  func entriesForPop(_ outlet: UInt32, column: UInt32? = nil) -> [ExactSceneEntry] {
    let rows = (entryGroups()[outlet] ?? []).filter { $0.visit < Self.placeholderVisitBit }
    if let column { return rows.filter { $0.column == column } }
    return rows
  }
  func entryContent(_ entry: ExactSceneEntry) -> CGRect {
    #if NAV_CHROME
      return chromeRect(entry)
    #else
      let nav =
        entry.column > 0 ? splitColumnNav(entry.outlet, entry.column) : navigation[entry.outlet]
      let page = controllers[entry.visit] ?? nav?.topViewController
      // A freshly covered entry has no bounds until UIKit presents it.
      let front = page?.navigationController?.topViewController?.viewIfLoaded
      let guide = page?.view.bounds.isEmpty == true ? front ?? page?.view : page?.view
      return guide?.safeAreaLayoutGuide.layoutFrame ?? bounds
    #endif
  }
  func presentEntries(animatePush: Bool = false) throws {
    guard let snapshot = snapshot else { return }
    let entries = snapshot.entries
    #if BACK_GUARDS && DEVELOPMENT
      if backGuardsActive { worked("back-guard-stack", 0) }
    #endif
    #if NATIVE_HINTS
      // A realised visit can keep content while its stack is off screen.
      for entry in entries
      where entry.node != 0 && entry.presented_stack == 0 && controllers[entry.visit] == nil {
        _ = modalEntryController(entry)
      }
    #endif
    installing = true
    defer { installing = false }
    let animateTransitions = shouldAnimateTransition(
      animatePush, in: activeTransitionView, wholeOrInitial: snapshot.header.whole != 0)
    var desiredModals = modalEntryGroups()
    let desiredModalGroups = Set(desiredModals.map(\.group))
    let liveVisits = Set(entries.map(\.visit))
    retireModals(keeping: desiredModalGroups, liveVisits: liveVisits, animated: animateTransitions)
    let groups = entryGroups()
    var stacks: [UInt32: [UIViewController]] = [:]
    for (outlet, group) in groups {
      prepareTabStack(self, outlet, group)
      for entry in group {
        stacks[outlet, default: []].append(modalEntryController(entry))
      }
    }
    // Decide before retiring visits. A replacement can look like a push after removal.
    let mainUncovered =
      desiredModals.isEmpty && modalPresenter()?.presentedViewController == nil
      && hostViewController()?.presentedViewController == nil
    var pushes = Set<UInt32>()
    var deferredInteractive = Set<UInt32>()
    var deferredRetiring = Set<UInt32>()
    for (outlet, stack) in stacks
    where stack.contains(where: { modals.holdsRetiringController($0) }) {
      deferredRetiring.insert(outlet)
      modals.needsEntryReconcile = true
    }
    for (outlet, nav) in navigation {
      if deferredRetiring.contains(outlet) { continue }
      if let coordinator = nav.transitionCoordinator, isInteractiveTransition(coordinator) {
        deferredInteractive.insert(outlet)
        let desiredStack =
          splitColumnCount(outlet) > 1
          ? (groups[outlet] ?? []).filter { $0.column == 0 }.compactMap { controllers[$0.visit] }
          : (stacks[outlet] ?? [])
        recordInteractiveDeferral(
          nav: nav, desiredStack: desiredStack, key: outlet, modal: false,
          modalTopmost: desiredModals.isEmpty, coordinator: coordinator)
        continue
      }
      #if BACK_GUARDS
        if let outgoing = nav.topViewController, outgoing.navigationItem.routeBackAction != nil,
          let layer = outgoing.viewIfLoaded?.layer,
          departingLayers.contains(layer),
          let stack = stacks[outlet], !stack.isEmpty,
          nav.viewControllers.dropLast().elementsEqual(stack), nav.viewIfLoaded?.window != nil
        {
          #if NATIVE_HINTS && DEVELOPMENT
            worked("navigation-stack", outlet)
          #endif
          worked("back-pop-staged", outlet)
          pendingPops[outlet] = stack.last
          continue
        }
      #endif
      if animateTransitions, mainUncovered, splitColumnCount(outlet) <= 1,
        let stack = stacks[outlet], let current = settledTop(nav)
      {
        if stagePop(stack, on: nav, from: current, outlet: outlet) {
          #if NATIVE_HINTS && DEVELOPMENT
            worked("navigation-stack", outlet)
          #endif
          continue
        }
        if singlePush(stack, on: nav) != nil {
          pushes.insert(outlet)
          continue
        }
      }
      let retained = nav.viewControllers.filter { c in
        stacks[outlet]?.contains(where: { $0 === c }) == true
      }
      if retained != nav.viewControllers {
        #if NATIVE_HINTS && DEVELOPMENT
          worked("navigation-stack", outlet)
        #endif
        nav.setViewControllers(retained, animated: false)
      }
    }
    for outlet in Array(navigation.keys) where stacks[outlet] == nil {
      teardownSplitColumns(outlet)
      let nav = navigation.removeValue(forKey: outlet)!
      interactiveReconcileOutlets.removeValue(forKey: outlet)
      interactiveDivergedNavs.removeValue(forKey: ObjectIdentifier(nav))
      interactiveChromeCoords.removeValue(forKey: ObjectIdentifier(nav))
      pendingBarHidden.removeValue(forKey: outlet)
      #if ROUTED_PAINT
        navigationAncestors.removeValue(forKey: outlet)
      #endif
      worked("navigation-remove", outlet)
      nav.willMove(toParent: nil)
      nav.view.removeFromSuperview()
      nav.removeFromParent()
    }
    for (outlet, stack) in stacks.sorted(by: {
      (snapshot.all.firstIndex(of: $0.key) ?? 0) < (snapshot.all.firstIndex(of: $1.key) ?? 0)
    }) {
      let nav = navigation[outlet] ?? makePrimaryNavigationController(outlet: outlet)
      if navigation[outlet] == nil {
        hostViewController()?.addChild(nav)
        worked("navigation-insert", outlet)
        addSubview(nav.view)
        nav.view.frame = bounds
        nav.didMove(toParent: nav.parent)
        navigation[outlet] = nav
      }
      if pendingPops[outlet] != nil || deferredInteractive.contains(outlet)
        || deferredRetiring.contains(outlet)
      {
        continue
      }
      if let group = groups[outlet],
        syncSplitColumns(
          outlet, group, animatePush: animateTransitions && mainUncovered,
          { self.modalEntryController($0) },
          { self.makeNavigationController(outlet: $0) })
      {
        continue
      }
      if nav.viewControllers != stack {
        #if NATIVE_HINTS && DEVELOPMENT
          worked("navigation-stack", outlet)
        #endif
        if pushes.contains(outlet), let destination = stack.last {
          pushAnimated(destination, groups[outlet]?.last, on: nav)
          continue
        }
        nav.setViewControllers(stack, animated: false)
      }
      nav.view.layoutIfNeeded()
    }
    layoutEntries()
    if let visit = syncInspector(self, entries) {
      desiredModals.removeAll { $0.entries.first?.visit == visit }
    }
    presentModals(desiredModals, animateTransitions: animateTransitions)
    publishWindowActivity()
    drainWindowIntents()
    for visit in Array(controllers.keys) where !liveVisits.contains(visit) {
      controllers.removeValue(forKey: visit)
    }
  }
  func hostViewController() -> UIViewController? {
    var responder: UIResponder? = self
    while responder != nil && !(responder is UIViewController) { responder = responder?.next }
    return responder as? UIViewController
  }
  func modalEntryController(_ entry: ExactSceneEntry) -> UIViewController {
    if let existing = controllers[entry.visit] {
      existing.view.tag = Int(entry.node)
      return existing
    }
    let modalController = UIViewController()
    let content = SceneContent()
    content.host = self
    content.tag = Int(entry.node)
    content.backgroundColor = .systemBackground
    modalController.view = content
    controllers[entry.visit] = modalController
    return modalController
  }
  /// The controller the first modal group is presented from: the host, or the topmost
  /// controller above it that is no modal group, not retiring, and not being dismissed.
  private func modalPresenter() -> UIViewController? {
    var presenter = hostViewController()
    while let next = presenter?.presentedViewController, !next.isBeingDismissed,
      modals.group(of: next) == nil, !modals.isRetiring(next)
    {
      if retiringDialog(next) { break }
      presenter = next
    }
    return presenter
  }
  func settledTop(_ nav: UINavigationController) -> UIViewController? {
    guard let current = nav.topViewController, current.viewIfLoaded?.window != nil,
      !nav.view.isHidden, nav.visibleViewController === current, nav.transitionCoordinator == nil
    else { return nil }
    return current
  }

  func stagePop(
    _ stack: [UIViewController], on nav: UINavigationController, from current: UIViewController,
    outlet: UInt32
  ) -> Bool {
    guard let destination = stack.last, let layer = current.viewIfLoaded?.layer,
      departingLayers.contains(layer), nav.viewControllers.dropLast().elementsEqual(stack)
    else { return false }
    pendingPops[outlet] = destination
    return true
  }

  func columnStack(
    _ stack: [UIViewController], on nav: UINavigationController, column: UInt32
  ) -> [UIViewController] {
    column == 1 ? searchDetailStack(nav, stack) ?? stack : stack
  }

  func singlePush(_ stack: [UIViewController], on nav: UINavigationController) -> UIViewController?
  {
    let previous = nav.viewControllers
    guard stack.count == previous.count + 1, let destination = stack.last,
      destination.parent == nil, stack.dropLast().elementsEqual(previous)
    else { return nil }
    return destination
  }

  func pushAnimated(
    _ destination: UIViewController, _ entry: ExactSceneEntry?, on nav: UINavigationController
  ) {
    #if NAV_CHROME
      // A sheet can keep the smaller subtitle font UIKit chose when the push began,
      // and UIKit takes both navigation items into the push transition.
      if let entry, let snapshot {
        let bar = projectChromeTitle(destination, entry.node, in: snapshot, on: nav.navigationBar)
        if !nav.viewControllers.isEmpty {
          bindChromeBackItem(destination, routeNode: entry.node, chrome: bar)
        }
        applyChromeBarItems(destination, routeNode: entry.node, chrome: bar, in: snapshot)
      }
    #endif
    withAnimationsEnabled {
      nav.pushViewController(destination, animated: true)
      // UIKit starts the push during layout. Restoring suppression first cuts to the destination.
      nav.view.layoutIfNeeded()
    }
  }
  private func interactiveSwipeAwaitsBack(
    _ nav: UINavigationController?, from: UIViewController?, to: UIViewController?
  ) -> Bool {
    guard let nav, let from, let to, nav.topViewController === to,
      let entries = popStack(nav)?.1, let top = entries.last, let previous = entries.dropLast().last
    else { return false }
    return controllers[top.visit] === from && controllers[previous.visit] === to
  }
  private func recordInteractiveDeferral(
    nav: UINavigationController, desiredStack: [UIViewController], key: UInt32, modal: Bool,
    modalTopmost: Bool, coordinator: UIViewControllerTransitionCoordinator
  ) {
    let navId = ObjectIdentifier(nav)
    let coordId = ObjectIdentifier(coordinator)
    var before = nav.viewControllers
    if let from = coordinator.viewController(forKey: .from),
      !before.contains(where: { $0 === from })
    {
      before.append(from)
    }
    interactiveDivergedNavs[navId] = modalTopmost && desiredStack == before ? nil : coordId
    let pending =
      modal ? \SessionView.interactiveReconcileModals : \SessionView.interactiveReconcileOutlets
    guard self[keyPath: pending][key] != coordId else { return }
    self[keyPath: pending][key] = coordId
    awaitInteractiveCoordinator(
      coordinator, on: nav,
      isActive: { [weak self] in self?[keyPath: pending][key] == coordId },
      completion: { [weak self] cancelled, from, to in
        guard let self, self[keyPath: pending][key] == coordId else { return }
        self[keyPath: pending][key] = nil
        let current = modal ? self.modals.navigation[key] : self.navigation[key]
        let id = current.map(ObjectIdentifier.init)
        let diverged = id.flatMap { self.interactiveDivergedNavs[$0] } == coordId
        if diverged, let id { self.interactiveDivergedNavs[id] = nil }
        guard self.snapshot != nil, !self.installing else { return }
        if !diverged, !cancelled, self.interactiveSwipeAwaitsBack(current, from: from, to: to) {
          return
        }
        if let id, self.interactiveChromeCoords[id] == coordId {
          self.interactiveChromeCoords[id] = nil
        }
        self[keyPath: self.pendingBar(modal)][key] = nil
        self.reconcileEntriesWithoutAnimation()
      })
  }
  private func pendingBar(_ modal: Bool) -> ReferenceWritableKeyPath<SessionView, [UInt32: Bool]> {
    modal ? \.pendingModalBarHidden : \.pendingBarHidden
  }
  private func reconcileEntriesWithoutAnimation() {
    UIView.performWithoutAnimation {
      try? presentEntries(animatePush: false)
      #if BACK_GUARDS
        if backGuardsActive, let entries = snapshot?.entries {
          entries.withUnsafeBufferPointer { applyBackGuards($0) }
        }
      #endif
      #if NAV_CHROME
        applyNavigationChrome(changed: true, coverage: [])
      #endif
    }
  }
  fileprivate func deferBarHidden(_ hidden: Bool, key: UInt32, modal: Bool) -> Bool {
    let pending = modal ? pendingModalPops.contains(key) : pendingPops[key] != nil
    let nav = modal ? modals.navigation[key] : navigation[key]
    let coordinator = pending ? nil : nav?.transitionCoordinator
    guard pending || isInteractiveTransition(coordinator) else { return false }
    self[keyPath: pendingBar(modal)][key] = hidden
    if let nav, let coordinator {
      scheduleInteractiveChromeApply(key: key, modal: modal, nav: nav, coordinator: coordinator)
    }
    return true
  }
  private func scheduleInteractiveChromeApply(
    key: UInt32, modal: Bool, nav: UINavigationController,
    coordinator: UIViewControllerTransitionCoordinator
  ) {
    let navId = ObjectIdentifier(nav)
    let coordId = ObjectIdentifier(coordinator)
    guard interactiveChromeCoords[navId] != coordId else { return }
    interactiveChromeCoords[navId] = coordId
    awaitInteractiveCoordinator(
      coordinator, on: nav,
      isActive: { [weak self] in self?.interactiveChromeCoords[navId] == coordId },
      completion: { [weak self, weak nav] cancelled, fromVC, toVC in
        self?.applyDeferredInteractiveChrome(
          key: key, modal: modal, navId: navId, nav: nav, coordId: coordId, cancelled: cancelled,
          from: fromVC, to: toVC)
      })
  }
  private func applyDeferredInteractiveChrome(
    key: UInt32, modal: Bool, navId: ObjectIdentifier, nav: UINavigationController?,
    coordId: ObjectIdentifier, cancelled: Bool, from: UIViewController?, to: UIViewController?
  ) {
    guard interactiveChromeCoords[navId] == coordId else { return }
    interactiveChromeCoords.removeValue(forKey: navId)
    let currentNav = modal ? modals.navigation[key] : navigation[key]
    guard let nav, currentNav === nav else {
      self[keyPath: pendingBar(modal)][key] = nil
      return
    }
    if let active = nav.transitionCoordinator, isInteractiveTransition(active) {
      scheduleInteractiveChromeApply(key: key, modal: modal, nav: nav, coordinator: active)
      return
    }
    guard let hidden = self[keyPath: pendingBar(modal)].removeValue(forKey: key),
      snapshot != nil, !installing
    else { return }
    if !cancelled, interactiveSwipeAwaitsBack(nav, from: from, to: to) { return }
    UIView.performWithoutAnimation {
      #if NAV_CHROME
        if modal {
          applyModalChrome()
        } else {
          applyNavigationChrome(changed: true, coverage: [])
        }
      #else
        if cancelled || from == nil || nav.topViewController === from,
          nav.isNavigationBarHidden != hidden
        {
          nav.setNavigationBarHidden(hidden, animated: false)
          nav.view.layoutIfNeeded()
        }
      #endif
    }
  }
  private func presentModals(_ desired: [ModalGroup], animateTransitions: Bool = false) {
    // A sheet drag owns the registered visit until UIKit completes or
    // cancels it. Retrying here would lose the dismissal delegate's group.
    if desired.contains(where: { item in
      guard let nav = modals.navigation[item.group] else { return false }
      return nav.isBeingDismissed && modals.dismissalOwners[item.group] != nil
        || (item.presentation == .inspector && nav.transitionCoordinator?.isInteractive == true)
    }) {
      return
    }
    // UIKit fixes the presentation style at presentation time. Rebuild the
    // affected chain on a size class change, retaining its visit controllers.
    var desiredGroups = Set<UInt32>()
    for item in desired {
      if let nav = modals.navigation[item.group],
        (nav.modalPresentationStyle == .fullScreen || nav.modalPresentationStyle == .overFullScreen)
          != (item.presentation == .fullscreen)
      {
        if nav.transitionCoordinator?.isInteractive == true { return }
        break
      }
      desiredGroups.insert(item.group)
    }
    let liveVisits = Set((snapshot?.entries ?? []).map(\.visit))
    retireModals(keeping: desiredGroups, liveVisits: liveVisits, animated: animateTransitions)
    if desired.contains(where: { item in
      item.entries.contains { entry in
        controllers[entry.visit].map { modals.holdsRetiringController($0) } == true
      }
    }) {
      modals.needsEntryReconcile = true
      return
    }
    let make = { (index: Int, registered: UINavigationController?) -> UINavigationController in
      let item = desired[index]
      let stack = item.entries.map { self.modalEntryController($0) }
      let nav =
        registered ?? makeSystemBarStack(self, item.outlet)
        ?? self.makeNavigationController(outlet: item.outlet)
      nav.delegate = self
      if let coordinator = nav.transitionCoordinator, self.isInteractiveTransition(coordinator) {
        self.recordInteractiveDeferral(
          nav: nav, desiredStack: stack, key: item.group, modal: true,
          modalTopmost: index == desired.count - 1, coordinator: coordinator)
      } else if nav.viewControllers != stack {
        let liveModal =
          registered != nil && index == desired.count - 1
          && nav.presentingViewController != nil
          && nav.presentedViewController == nil
          && !nav.isBeingPresented && !nav.isBeingDismissed
          && nav.viewIfLoaded?.window != nil && !nav.view.isHidden
          && nav.transitionCoordinator == nil
        #if BACK_GUARDS
          let guardedModalPop =
            self.backGuardsActive && nav.topViewController?.navigationItem.routeBackAction != nil
        #else
          let guardedModalPop = false
        #endif
        if animateTransitions, liveModal, let current = nav.topViewController,
          current.viewIfLoaded?.window != nil, nav.visibleViewController === current,
          let destination = self.singlePush(stack, on: nav)
        {
          self.pushAnimated(destination, item.entries.last, on: nav)
        } else if liveModal, let outgoing = nav.topViewController, !stack.isEmpty,
          let layer = outgoing.viewIfLoaded?.layer, self.departingLayers.contains(layer),
          stack.count + 1 == nav.viewControllers.count,
          nav.viewControllers.dropLast().elementsEqual(stack),
          outgoing.viewIfLoaded?.window != nil, nav.visibleViewController === outgoing,
          animateTransitions || guardedModalPop
        {
          self.pendingModalPops.insert(item.group)
        } else {
          nav.setViewControllers(stack, animated: false)
        }
      }
      let guarded = item.entries.contains { $0.backGuarded }
      nav.isModalInPresentation = guarded
      switch item.presentation {
      case .fullscreen:
        if registered == nil {
          // UIKit removes the presenting view for fullScreen. The route paints
          // its own scrim, so the controller behind that paint must stay clear.
          let overlay = item.entries.first.map { needsFullscreenBackdrop(self, $0.node) } ?? false
          nav.modalPresentationStyle = overlay ? .overFullScreen : .fullScreen
          if overlay, let content = stack.first?.view {
            content.backgroundColor = .clear
            content.isOpaque = false
          }
        }
      default:
        nav.modalPresentationStyle = .automatic
        if let sheet = nav.sheetPresentationController, registered == nil {
          let r = item.entries.first
          configureSheetDetents(
            sheet, overrideDetents: self.routeDetents[r?.route ?? 0],
            declared: { self.declaredRouteDetents(r?.route ?? 0, visit: r?.visit ?? 0) },
            declaredInitial: { routeInitialDetent(self, r?.route ?? 0) })
        }
      }
      nav.presentationController?.delegate = self
      return nav
    }
    modals.present(
      desired.map { (group: $0.group, outlet: $0.outlet) }, above: modalPresenter(),
      animated: animateTransitions, make: make,
      onDisplaced: { [weak self] group, nav in self?.clearModalInteractiveState(group, nav) },
      onSettled: { [weak self] in self?.retryPendingDialogs() },
      retry: { [weak self] in self?.presentWaitingModals() })
    scheduleModalBoundsSyncHook(self)
    for item in desired where item.presentation != .fullscreen {
      if let coordinator = modals.navigation[item.group]?.transitionCoordinator,
        coordinator.isAnimated
      {
        coordinator.animate(alongsideTransition: nil) { [weak self] _ in
          if let self { scheduleModalBoundsSyncHook(self) }
        }
      }
    }
  }
  func sceneContentDidLayout(_ content: SceneContent) {
    let node = UInt32(clamping: content.tag)
    guard let entry = entryByNode[node], entry.modal_group != 0,
      entry.presentation != ScenePresentation.fullscreen.rawValue,
      modals.navigation[entry.modal_group] != nil
    else { return }
    let size = entryContent(entry).size
    guard size.width.isFinite, size.height.isFinite, size.width > 0, size.height > 0,
      modals.reportedBounds[entry.modal_group] != size
    else { return }
    scheduleModalBoundsSyncHook(self)
  }
  func sheetPresentationControllerDidChangeSelectedDetentIdentifier(
    _ sheetPresentationController: UISheetPresentationController
  ) {
    if modalGroup(for: sheetPresentationController) != nil { scheduleModalBoundsSyncHook(self) }
  }
  func scheduleModalBoundsSync() {
    guard !modals.navigation.isEmpty, !modals.boundsUpdatePending else { return }
    modals.boundsUpdatePending = true
    DispatchQueue.main.async { [weak self] in
      guard let self else { return }
      self.modals.boundsUpdatePending = false
      self.syncModalContainerBounds()
    }
  }
  func syncModalContainerBounds() {
    guard let session else { return }
    var changedGroups: [UInt32] = []
    var failure: String?
    for item in modalEntryGroups() {
      guard item.presentation != .fullscreen,
        let nav = modals.navigation[item.group], nav.viewIfLoaded?.window != nil,
        !nav.isBeingDismissed,
        let top = item.entries.last, let c = controllers[top.visit], c.isViewLoaded
      else { continue }
      let size = entryContent(top).size
      guard size.width.isFinite, size.height.isFinite, size.width > 0, size.height > 0,
        modals.reportedBounds[item.group] != size
      else { continue }
      let status = exact_session_set_modal_bounds(
        session, item.group, Float(size.width), Float(size.height))
      if status < 0 {
        failure = sessionError()
        break
      }
      modals.reportedBounds[item.group] = size
      if status > 0 { changedGroups.append(item.group) }
    }
    if !changedGroups.isEmpty {
      take()
      for group in changedGroups {
        modals.navigation[group]?.sheetPresentationController?.invalidateDetents()
      }
    }
    if let failure { refuse(failure) }
  }
  #if ALERTS
    private func retryPendingDialogs() { dialogues.retryPendingShows() }
    private func retiringDialog(_ owner: UIViewController) -> Bool { dialogues.isRetiring(owner) }
  #else
    private func retryPendingDialogs() {}
    private func retiringDialog(_: UIViewController) -> Bool { false }
  #endif
  private func reconcileAfterModalRetirement() {
    guard snapshot != nil, !installing else { return }
    if modals.needsEntryReconcile {
      modals.needsEntryReconcile = false
      reconcileEntriesWithoutAnimation()
    } else {
      presentWaitingModals()
    }
    retryPendingDialogs()
  }
  /// Presents the snapshot's modal groups UIKit has not presented in their place: after a
  /// presenter's transition ends or its view enters a window.
  func presentWaitingModals(animated: Bool? = nil) {
    guard snapshot != nil, !installing else { return }
    var desired = modalEntryGroups()
    if let visit = mountedInspector(self) {
      desired.removeAll { $0.entries.first?.visit == visit }
    }
    guard modals.waiting(desired.map(\.group), above: modalPresenter()) else { return }
    let requested = animated ?? modals.pendingAnimated
    let transitionView = activeTransitionView
    let animate = shouldAnimateTransition(
      requested, in: transitionView, wholeOrInitial: snapshot?.header.whole != 0)
    installing = true
    defer { installing = false }
    presentModals(desired, animateTransitions: animate)
    if transitionView == nil && requested && snapshot?.header.whole == 0
      && modals.waiting(desired.map(\.group), above: modalPresenter())
    {
      modals.pendingAnimated = true
    }
    applyModalBackGuardsHook(self, desired)
    #if NAV_CHROME
      applyModalChrome()
    #endif
  }
  private func retireModals(keeping: Set<UInt32>, liveVisits: Set<UInt64>, animated: Bool) {
    let animateRetire =
      animated && !reusesRetiringModalController(keeping, liveVisits)
    for (group, nav) in modals.navigation where !keeping.contains(group) {
      clearModalInteractiveState(group, nav)
    }
    modals.retire(
      keeping: keeping, animated: animateRetire,
      onSettled: { [weak self] in self?.reconcileAfterModalRetirement() })
  }
  private func reusesRetiringModalController(
    _ desiredGroups: Set<UInt32>, _ liveVisits: Set<UInt64>
  ) -> Bool {
    modals.order.contains { group in
      !desiredGroups.contains(group)
        && modals.navigation[group].map { nav in
          nav.viewControllers.contains { vc in
            controllers.contains { liveVisits.contains($0.key) && $0.value === vc }
          }
        } == true
    }
  }
  private func modalGroup(for controller: UIPresentationController) -> UInt32? {
    modals.group(of: controller.presentedViewController)
  }
  func presentationControllerShouldDismiss(_ presentationController: UIPresentationController)
    -> Bool
  {
    guard let group = modalGroup(for: presentationController) else { return true }
    return !guardedSheet(group)
  }
  private func guardedSheet(_ group: UInt32) -> Bool {
    snapshot?.entries.contains { $0.modal_group == group && $0.backGuarded } == true
  }
  func presentationControllerDidAttemptToDismiss(_ presentationController: UIPresentationController)
  {
    // UIKit can veto a drag through isModalInPresentation without asking
    // shouldDismiss. Deliver Back only for the completed attempt.
    guard let group = modalGroup(for: presentationController), guardedSheet(group),
      modalEntryGroups().last?.group == group,
      let outlet = modals.outlets[group]
    else { return }
    postBack(outlet)
  }
  func presentationControllerWillDismiss(_ presentationController: UIPresentationController) {
    guard let group = modalGroup(for: presentationController),
      let entry = snapshot?.entries.first(where: { $0.modal_group == group }),
      let generation = snapshot?.node(entry.node)?.generation
    else { return }
    modals.dismissalOwners[group] = (entry.visit, entry.node, generation)
    if let coordinator = presentationController.presentedViewController.transitionCoordinator {
      coordinator.animate(
        alongsideTransition: nil,
        completion: { [weak self, weak presentationController] context in
          if context.isCancelled, let presentationController {
            self?.cancelledSheetDrag(presentationController)
          }
        })
    }
  }

  // A push inside a moving sheet can change its stack without changing
  // either the group or the root mount. Replay the current entries once.
  func cancelledSheetDrag(_ controller: UIPresentationController) {
    guard let group = modalGroup(for: controller),
      modals.dismissalOwners.removeValue(forKey: group) != nil
    else { return }
    restoreModalPlacement()
  }

  private func restoreModalPlacement() {
    DispatchQueue.main.async { [weak self] in
      guard let self, self.window != nil else { return }
      do { try self.presentEntries() } catch { self.refuse(String(describing: error)) }
      #if NAV_CHROME
        self.applyModalChrome()
      #endif
    }
  }

  func presentationControllerDidDismiss(_ presentationController: UIPresentationController) {
    guard let group = modalGroup(for: presentationController),
      let owner = modals.dismissalOwners.removeValue(forKey: group)
    else { return }
    finishSheetDismissal(group, owner)
  }
  func finishSheetDismissal(
    _ group: UInt32, _ owner: (visit: UInt64, node: UInt32, generation: UInt32)
  ) {
    guard let nav = modals.navigation.removeValue(forKey: group) else { return }
    clearModalInteractiveState(group, nav)
    modals.order.removeAll { $0 == group }
    modals.reportedBounds.removeValue(forKey: group)
    let outlet = modals.outlets.removeValue(forKey: group) ?? 0
    guard let current = modalEntryGroups().last, current.group == group,
      let root = current.entries.first, owner.visit == root.visit, root.node == owner.node,
      snapshot?.node(owner.node)?.generation == owner.generation
    else {
      restoreModalPlacement()
      return
    }
    // A child may have started guarding Back after UIKit accepted the drag.
    if current.entries.contains(where: { $0.backGuarded }) {
      if !installing { postBack(outlet) }
      restoreModalPlacement()
    } else if !installing {
      postBack(outlet, dismissModal: (root.visit, UInt32(current.entries.count)))
    }
  }
  static func changesNavigation(from old: ExactSceneEntry, to entry: ExactSceneEntry) -> Bool {
    #if NATIVE_HINTS
      if old.presented_stack != entry.presented_stack { return true }
    #endif
    return old.node != entry.node || old.outlet != entry.outlet
      || old.presentation != entry.presentation || old.route != entry.route
      || old.modal_group != entry.modal_group || old.stackOrder != entry.stackOrder
      || old.column != entry.column || old.backGuarded != entry.backGuarded
  }

  func finishPendingPops() {
    let pops = pendingPops
    pendingPops.removeAll()
    for (outlet, destination) in pops {
      let hidden = pendingBarHidden.removeValue(forKey: outlet)
      guard let nav = destination.navigationController,
        nav.viewControllers.dropLast().last === destination
      else { continue }
      nav.popViewController(animated: !UIAccessibility.isReduceMotionEnabled)
      #if DEVELOPMENT
        if let transition = nav.transitionCoordinator, transition.isAnimated {
          worked("back-pop-ms", UInt32(transition.transitionDuration * 1000))
        }
      #endif
      if let hidden, nav.isNavigationBarHidden != hidden {
        nav.setNavigationBarHidden(hidden, animated: !UIAccessibility.isReduceMotionEnabled)
      }
    }
    let modalPops = pendingModalPops
    pendingModalPops.removeAll()
    for group in modalPops {
      let hidden = pendingModalBarHidden.removeValue(forKey: group)
      guard let nav = modals.navigation[group] else { continue }
      nav.popViewController(animated: !UIAccessibility.isReduceMotionEnabled)
      if let hidden, nav.isNavigationBarHidden != hidden {
        nav.setNavigationBarHidden(hidden, animated: !UIAccessibility.isReduceMotionEnabled)
      }
    }
  }

  func retainDepartingLayers(
    _ removed: Set<UInt64>, replacing old: [ExactSceneEntry], with snapshot: Snapshot,
    animated: Bool = true
  ) {
    let visits =
      old.isEmpty
      ? removed
      : Set(old.lazy.map(\.visit)).subtracting(snapshot.entries.lazy.map(\.visit))
    let modalGroups = modalEntryGroups()
    let animate = shouldAnimateTransition(
      animated, in: activeTransitionView, wholeOrInitial: snapshot.header.whole != 0)
    var retained = Set<CALayer>()
    if !visits.isEmpty {
      let mainGroups = entryGroups()
      let mainUncovered =
        modalGroups.isEmpty && modalPresenter()?.presentedViewController == nil
        && hostViewController()?.presentedViewController == nil
      var interactiveFrom = Set<ObjectIdentifier>()
      for nav in Array(navigation.values) + Array(modals.navigation.values) + splitColumnNavs() {
        guard nav.viewIfLoaded?.window != nil, !nav.view.isHidden,
          let coordinator = nav.transitionCoordinator, isInteractiveTransition(coordinator),
          let from = coordinator.viewController(forKey: .from)
        else { continue }
        interactiveFrom.insert(ObjectIdentifier(from))
      }
      for visit in visits {
        guard let controller = controllers[visit] else { continue }
        if interactiveFrom.contains(ObjectIdentifier(controller)) {
          if let layer = controller.viewIfLoaded?.layer { retained.insert(layer) }
          continue
        }
        guard let nav = controller.navigationController,
          nav.topViewController === controller,
          nav.viewControllers.count > 1,
          nav.viewIfLoaded?.window != nil
        else { continue }
        if let owner = splitColumnOwner(nav) {
          guard animate, mainUncovered, settledTop(nav) === controller,
            let entries = mainGroups[owner.outlet], entries.last?.column == owner.column
          else { continue }
          let column = entries.filter { $0.column == owner.column }
          let stack = column.compactMap { controllers[$0.visit] }
          guard stack.count == column.count,
            nav.viewControllers.dropLast().elementsEqual(
              columnStack(stack, on: nav, column: owner.column))
          else { continue }
          if let layer = controller.viewIfLoaded?.layer { retained.insert(layer) }
          continue
        }
        let remaining: [ExactSceneEntry]
        let animatedEligible: Bool
        if let outlet = navigation.first(where: { $0.value === nav })?.key {
          remaining = mainGroups[outlet] ?? []
          animatedEligible = animate && splitColumnCount(outlet) <= 1 && mainUncovered
        } else if let group = modals.group(of: nav) {
          remaining = modalGroups.first(where: { $0.group == group })?.entries ?? []
          animatedEligible =
            animate && modalGroups.last?.group == group
            && nav.presentingViewController != nil
            && nav.presentedViewController == nil
            && !nav.isBeingPresented && !nav.isBeingDismissed
        } else {
          continue
        }
        let predecessorMatches =
          !remaining.isEmpty
          && remaining.count + 1 == nav.viewControllers.count
          && zip(nav.viewControllers.dropLast(), remaining).allSatisfy {
            controllers[$1.visit] === $0
          }
        guard predecessorMatches else { continue }
        #if BACK_GUARDS
          let guarded = backGuardsActive && controller.navigationItem.routeBackAction != nil
          #if DEVELOPMENT
            if guarded { worked("back-pop-visit", 0) }
          #endif
          if guarded {
            if let layer = controller.viewIfLoaded?.layer { retained.insert(layer) }
            continue
          }
        #endif
        guard animatedEligible, !nav.view.isHidden, nav.visibleViewController === controller,
          nav.transitionCoordinator == nil
        else { continue }
        if let layer = controller.viewIfLoaded?.layer { retained.insert(layer) }
      }
    }
    if !modals.order.isEmpty {
      let desiredModalGroups = Set(modalGroups.map(\.group))
      let liveVisits = Set(snapshot.entries.map(\.visit))
      if !reusesRetiringModalController(desiredModalGroups, liveVisits) {
        for group in modals.order where !desiredModalGroups.contains(group) {
          guard let nav = modals.navigation[group], nav.presentingViewController != nil,
            nav.isBeingDismissed
              || shouldAnimateTransition(
                animate,
                in: nav.viewIfLoaded?.window != nil ? nav.viewIfLoaded : activeTransitionView
              )
          else { continue }
          for controller in nav.viewControllers {
            if let layer = controller.viewIfLoaded?.layer { retained.insert(layer) }
          }
        }
      }
    }
    departingLayers = retained
  }

  #if BACK_GUARDS
    func changesNavigation(_ entries: UnsafeBufferPointer<ExactSceneEntry>, from snapshot: Snapshot)
      -> Bool
    {
      if entries.isEmpty { return false }
      var count = 0
      let rows = UnsafeBufferPointer(
        start: exact_snapshot_entries(snapshot.raw, &count), count: count)
      return entries.contains { entry in
        guard let old = rows.first(where: { $0.visit == entry.visit }) else { return true }
        return Self.changesNavigation(from: old, to: entry)
      }
    }

    func applyBackGuards(_ entries: UnsafeBufferPointer<ExactSceneEntry>) {
      #if DEVELOPMENT
        let started = CACurrentMediaTime()
        operationWork["back-guard-rows"] = entries.count
        defer {
          operationWork["back-guard-ns"] = Int((CACurrentMediaTime() - started) * 1_000_000_000)
        }
      #endif
      entries.forEach(updateBackGuard)
    }

    func updateBackGuard(_ entry: ExactSceneEntry) {
      #if DEVELOPMENT
        worked("back-guard-check", entry.node)
      #endif
      guard entry.visit < Self.placeholderVisitBit,
        let controller = controllers[entry.visit]
      else { return }
      let ownerNav: UINavigationController? =
        entry.modal_group != 0
        ? modals.navigation[entry.modal_group]
        : (entry.column > 0
          ? splitColumnNav(entry.outlet, entry.column)
          : (controller.navigationController ?? navigation[entry.outlet]))
      guard let nav = ownerNav as? GuardedNavigationController else { return }
      if entry.modal_group != 0 {
        let groupGuarded =
          modalEntryGroups().first(where: { $0.group == entry.modal_group })?.entries
          .contains(where: { $0.backGuarded }) ?? entry.backGuarded
        nav.isModalInPresentation = groupGuarded
      }
      let item = controller.navigationItem
      let guarded =
        nav.viewControllers.first !== controller
        && (entry.backGuarded
          || (nav.topViewController === controller && inspectorGuardsDetail(self, nav)))
      guard (item.routeBackAction != nil) != guarded else { return }
      worked("back-guard-update", entry.node)
      // backAction preserves UIKit's button appearance and replaces its tap action.
      // https://developer.apple.com/documentation/uikit/uinavigationitem/backaction
      item.routeBackAction =
        guarded
        ? UIAction { [weak self, weak controller] _ in
          guard let controller,
            let nav = controller.navigationController as? GuardedNavigationController,
            nav.topViewController === controller
          else { return }
          self?.postBack(nav.outlet)
        } : nil
      if nav.topViewController === controller { nav.updatePopGuard() }
    }
  #endif
  func layoutEntries(containersOnly: Bool = false) {
    defer { layoutSearchPanes(self) }
    #if DEVELOPMENT && OBSERVATION
      let countCoverWork = argument("--viewport-cover-work") != nil
      #if VIEWPORT
        func readCover() -> Bool {
          if countCoverWork { operationWork["cover-flag-reads", default: 0] += 1 }
          return viewportCover
        }
      #endif
    #endif
    #if NATIVE_HINTS
      let tabbedDelta =
        snapshot?.header.whole == 0
        && snapshot?.entries.contains { $0.presented_stack != 0 } == true
    #else
      let tabbedDelta = false
    #endif
    var orderParents: Set<ObjectIdentifier> = []
    for (outlet, nav) in navigation {
      if tabBarOwnsOutletHook(self, outlet) {
        layoutTabBarHostHook(self)
        continue
      }
      layoutSplitColumns(outlet)
      if splitColumnCount(outlet) > 1 {
        if !tabbedDelta { orderParents.insert(ObjectIdentifier(self)) }
        continue
      }
      // Native tab and split containers above can resize independently of the session.
      if containersOnly { continue }
      let placed =
        snapshot?.entries.contains(where: { $0.node == outlet }) == true ? nil : placement(outlet)
      var frame = bounds
      if let (parent, rect) = placed {
        frame = parent.convert(rect, to: self)
        #if DEVELOPMENT && OBSERVATION
          if countCoverWork { operationWork["placed-outlets", default: 0] += 1 }
        #endif
        #if VIEWPORT
          #if DEVELOPMENT && OBSERVATION
            let cover = readCover()
          #else
            let cover = viewportCover
          #endif
          // The root placement still describes the previous viewport during
          // rotation. Clamping it against the new bounds would report a
          // page with the smaller dimension of each orientation.
          if parent === self, frame.origin == .zero, frame.size == rotatingFrom,
            frame.size != bounds.size
          {
            frame = bounds
          }
          // The owner viewport already spans the controller. A hidden bar's
          // frame can end above zero during layout.
          let chrome =
            cover || usesOwnerViewport(self)
            ? 0 : nav.navigationBar.frame.maxY + nav.view.safeAreaInsets.bottom
          frame.size.height = min(frame.height + chrome, max(0, bounds.maxY - frame.minY))
        #else
          frame.size.height = min(
            frame.height + nav.navigationBar.frame.maxY + nav.view.safeAreaInsets.bottom,
            max(0, bounds.maxY - frame.minY))
        #endif
        frame.size.width = min(frame.width, max(0, bounds.maxX - frame.minX))
      }
      frame = searchSidebar(self, outlet, frame)
      #if ROUTED_PAINT
        if installing {
          if let parent = nav.view.superview { nav.view.frame = convert(frame, to: parent) }
          nav.view.layoutIfNeeded()
          continue
        }
        var target = placed?.0 ?? self
        if installing || navigationAncestors[outlet] == nil {
          var backing: UIView?
          let destination = pendingPops[outlet] ?? nav.topViewController
          if !installing, let snapshot = snapshot {
            var ancestors = Set<UInt32>()
            var at = Int64(destination?.view.tag ?? 0)
            while at >= 0 {
              let id = UInt32(at)
              ancestors.insert(id)
              at = navigationParent(snapshot, id)
              guard at >= 0, backing == nil,
                let view = views[UInt32(at)],
                layers[UInt32(at)] != nil || view.layer.backgroundColor != nil,
                !view.isDescendant(of: nav.view),
                view.convert(view.bounds, to: target).contains(placed?.1 ?? bounds),
                target.isDescendant(of: view) || view.isDescendant(of: target)
              else { continue }
              backing = view
              if view.isDescendant(of: target) {
                target = view
              }
            }
            navigationAncestors[outlet] = ancestors
          }
          let clear =
            backing.flatMap {
              (layers[UInt32($0.tag)]?.backgroundColor ?? $0.layer.backgroundColor)?.alpha
            } == 1
          let backingEntry = destination
          for entry in nav.viewControllers {
            if pendingPops[outlet] != nil && entry === nav.topViewController
              && entry !== backingEntry
            {
              continue
            }
            let content = entry.view!
            let clear = clear && entry === backingEntry
            let background: UIColor = clear ? .clear : .systemBackground
            if content.backgroundColor != background { content.backgroundColor = background }
            if content.isOpaque == clear { content.isOpaque = !clear }
          }
        } else {
          target = nav.view.superview ?? target
        }
      #else
        let target = placed?.0 ?? self
      #endif
      let inserting = nav.view.superview !== target
      if inserting || !tabbedDelta { orderParents.insert(ObjectIdentifier(target)) }
      if inserting {
        worked("navigation-insert", outlet)
        #if ALERTS
          attachStack(nav, to: target)
        #else
          target.addSubview(nav.view)
        #endif
      }
      nav.view.frame = convert(frame, to: target)
      #if APPEARANCE
        let outletZ = snapshot.map { mountedRank(outlet, $0) } ?? 0
        if nav.view.layer.zPosition != outletZ { nav.view.layer.zPosition = outletZ }
      #endif
      nav.view.layoutIfNeeded()
    }
    if containersOnly { return }
    if tabbedDelta && orderParents.isEmpty { return }
    if let snapshot, !orderParents.isEmpty {
      for id in mountOrder(snapshot.all) {
        // Restore only siblings of outlets. Raising a scroll view's document
        // here would cover UIKit's edge effect and scroll indicators.
        if let view = views[id], let parent = view.superview,
          orderParents.contains(ObjectIdentifier(parent))
        {
          worked("ordered", id)
          parent.bringSubviewToFront(view)
          #if APPEARANCE
            if let layer = layers[id] {
              view.layer.superlayer?.insertSublayer(layer, below: view.layer)
            }
          #endif
        }
        guard let nav = navigation[id], !tabBarOwnsOutletHook(self, id) else { continue }
        if splitColumnCount(id) > 1 {
          guard orderParents.contains(ObjectIdentifier(self)) else { continue }
          if nav.view.superview === self { bringSubviewToFront(nav.view) }
          for sec in splitColumnNavs() where splitColumnOwner(sec)?.outlet == id {
            let container = columnContainer(sec)
            container.view.superview?.bringSubviewToFront(container.view)
          }
        } else if let parent = nav.view.superview, orderParents.contains(ObjectIdentifier(parent)) {
          parent.bringSubviewToFront(nav.view)
        } else {
          continue
        }
        worked("ordered", id)
      }
    }
    restoreExitOrderHook(self)
  }
  #if ALERTS
    func attachStack(
      _ nav: UINavigationController, to target: UIView, owner: UIViewController? = nil
    ) {
      let controller =
        owner
        ?? (sequence(first: target as UIResponder, next: { $0.next }).first {
          $0 is UIViewController
        } as? UIViewController)
      guard let controller = controller, nav.parent !== controller else {
        target.addSubview(nav.view)
        return
      }
      nav.willMove(toParent: nil)
      nav.view.removeFromSuperview()
      nav.removeFromParent()
      controller.addChild(nav)
      target.addSubview(nav.view)
      nav.didMove(toParent: controller)
    }
  #endif
  #if ROUTED_PAINT
    private func navigationParent(_ snapshot: Snapshot, _ id: UInt32) -> Int64 {
      #if DEVELOPMENT
        if argument("--navigation-walk") != nil { operationWork["root-ancestors", default: 0] += 1 }
      #endif
      return snapshot.parent(id)
    }
  #endif
  private func isInteractiveTransition(_ coordinator: UIViewControllerTransitionCoordinator?)
    -> Bool
  {
    guard let coordinator else { return false }
    return coordinator.isInteractive || coordinator.initiallyInteractive
  }

  func isPushing(_ owner: UIViewController?) -> Bool {
    guard let owner, let nav = owner.navigationController, let change = nav.transitionCoordinator,
      !isInteractiveTransition(change), nav.topViewController === owner,
      change.viewController(forKey: .to) === owner,
      let from = change.viewController(forKey: .from)
    else { return false }
    // A pop has already removed its source from the stack.
    return nav.viewControllers.contains { $0 === from }
  }

  // A detached sidebar can keep its last presentation layer until it returns.
  func barsMoving(ignoringPushes: Bool = false) -> Bool {
    func moving(_ l: CALayer) -> Bool {
      if let v = l.delegate as? UIView,
        isRefreshControlHook(self, v) || UInt32(exactly: v.tag).map({ views[$0] === v }) == true
      {
        return false
      }
      let keys = l.animationKeys() ?? []
      let standing =
        !keys.isEmpty
        && keys.allSatisfy {
          l.animation(forKey: $0).map {
            $0.duration >= .greatestFiniteMagnitude || $0.repeatDuration >= .greatestFiniteMagnitude
              || $0.repeatCount >= .greatestFiniteMagnitude
          } ?? false
        }
      if !standing, let p = l.presentation(),
        p.opacity != l.opacity || p.position != l.position || p.bounds != l.bounds
          || !CATransform3DEqualToTransform(p.transform, l.transform)
      {
        return true
      }
      return l.sublayers?.contains(where: moving) ?? false
    }
    func blocks(_ nav: UINavigationController) -> Bool {
      nav.navigationBar.window != nil && moving(nav.navigationBar.layer)
        && !(ignoringPushes && isPushing(nav.topViewController))
    }
    return navigation.values.contains(where: blocks) || splitColumnNavs().contains(where: blocks)
  }
  #if BACK_GUARDS
    func navigationController(
      _ navigationController: UINavigationController, willShow viewController: UIViewController,
      animated: Bool
    ) {
      (navigationController as? GuardedNavigationController)?.expectCompletion(viewController)
    }
  #endif
  func navigationController(
    _ navigationController: UINavigationController, didShow viewController: UIViewController,
    animated: Bool
  ) {
    // A later revision may have replaced the stack before this transition completed.
    guard navigationController.topViewController === viewController else { return }
    #if BACK_GUARDS
      let guardedNavigation = navigationController as? GuardedNavigationController
      guardedNavigation?.updatePopGuard()
      defer { guardedNavigation?.expectCompletion(nil) }
    #endif
    if let divergedCoord = interactiveDivergedNavs[ObjectIdentifier(navigationController)] {
      guard let active = navigationController.transitionCoordinator,
        ObjectIdentifier(active) != divergedCoord
      else { return }
    }
    guard !installing else { return }
    refreshSystemBars(self)
    guard let (outlet, entries) = popStack(navigationController) else { return }
    // Compare the shown platform destination with the entries; the native array is never the stack.
    guard let top = entries.last, controllers[top.visit] !== viewController else { return }
    let previous = entries.dropLast().last
    let result = searchDetailBase(viewController)
    if result == top.visit { return }
    guard
      previous.map({ controllers[$0.visit] === viewController }) == true
        || result == (previous?.visit ?? 0)
    else {
      refuse("pop destination differs from the previous scene entry; request a whole snapshot")
      return
    }
    #if BACK_GUARDS
      if let guardedNavigation {
        if guardedNavigation.consumeCompletion(viewController) { postBack(outlet) }
        return
      }
    #endif
    postBack(outlet)
  }

  func popStack(_ navigationController: UINavigationController) -> (
    UInt32, [ExactSceneEntry]
  )? {
    if let group = modals.group(of: navigationController), let outlet = modals.outlets[group] {
      guard modalEntryGroups().last?.group == group else { return nil }
      return (outlet, (snapshot?.entries ?? []).filter { $0.modal_group == group })
    }
    guard modalEntryGroups().isEmpty else { return nil }
    let matched: (outlet: UInt32, column: UInt32?)? =
      navigation.first(where: { $0.value === navigationController })
      .map { (outlet: $0.key, column: splitColumnCount($0.key) > 1 ? 0 : nil) }
      ?? splitColumnOwner(navigationController).map { (outlet: $0.outlet, column: $0.column) }
    guard let matched else { return nil }
    return (matched.outlet, entriesForPop(matched.outlet, column: matched.column))
  }

  func postBack(_ outlet: UInt32, dismissModal: (UInt64, UInt32)? = nil) {
    #if BACK_GUARDS && DEVELOPMENT
      operationWork["back-deliveries", default: 0] += 1
    #endif
    #if RESIDENT
      hostWitness.delivered()
    #endif
    #if DEVELOPMENT
      if let session = session {
        navigationTrace.append([
          "phase": "didShow", "url": stringBytes { exact_session_url(session, $0) },
        ])
      }
      if let sink = backSink {
        let count = Int(dismissModal?.1 ?? 1)
        for _ in 0..<max(1, count) { sink(outlet) }
        return
      }
    #endif
    guard let session = session else {
      refuse("pop needs an event sink; attach a session")
      return
    }
    let ok =
      dismissModal.map { exact_session_dismiss_modal(session, $0.0, $0.1) }
      ?? exact_session_back(session)
    if !ok { refuse(sessionError()) }
    runPosted()
  }
}
@MainActor @inline(__always)
private func prepareTabStack<T: UIView>(_: T, _: UInt32, _: [ExactSceneEntry]) {}
@inline(__always)
private func needsFullscreenBackdrop<T: UIView>(_: T, _: UInt32) -> Bool { false }
@inline(__always)
private func tabBarOwnsOutletHook<T: UIView>(_: T, _: UInt32) -> Bool { false }
@inline(__always)
private func layoutTabBarHostHook<T: UIView>(_: T) {}
@inline(__always)
private func restoreExitOrderHook<T: UIView>(_: T) {}
@inline(__always)
private func scheduleModalBoundsSyncHook<T: UIView>(_: T) {}
@inline(__always)
private func applyModalBackGuardsHook<T: UIView, G>(_: T, _: G) {}
@MainActor @inline(__always)
func deferPendingNavigationBarHidden(
  _ view: SessionView, outlet: UInt32, column: UInt32 = 0, hidden: Bool
) -> Bool {
  if let nav = view.pendingPops[outlet]?.navigationController {
    guard (view.splitColumnOwner(nav)?.column ?? 0) == column else { return false }
  } else if column != 0 {
    return false
  }
  return view.deferBarHidden(hidden, key: outlet, modal: false)
}
@MainActor @inline(__always)
func deferPendingModalBarHidden(_ view: SessionView, group: UInt32, hidden: Bool) -> Bool {
  view.deferBarHidden(hidden, key: group, modal: true)
}

#if BACK_GUARDS
  @MainActor @inline(__always)
  func applyModalBackGuardsHook(_ view: SessionView, _ groups: [SessionView.ModalGroup]) {
    guard view.backGuardsActive, !groups.isEmpty else { return }
    let entries = groups.flatMap(\.entries)
    guard !entries.isEmpty else { return }
    entries.withUnsafeBufferPointer { view.applyBackGuards($0) }
  }
#endif

@inline(__always) private func columnContainer<T: UIViewController>(_ nav: T) -> UIViewController {
  nav
}
@inline(__always) private func inspectorGuardsDetail<T: UIView>(_: T, _: UINavigationController)
  -> Bool
{ false }
@inline(__always) private func mountedInspector<T: UIView>(_: T) -> UInt64? { nil }
@inline(__always) private func syncInspector<T: UIView>(_: T, _: [ExactSceneEntry]) -> UInt64? {
  nil
}

@inline(__always) private func usesOwnerViewport<T: UIView>(_: T) -> Bool { false }
@inline(__always) private func searchDetailBase<T: UIViewController>(_ controller: T?) -> UInt64? {
  nil
}
@MainActor private func makeSystemBarStack<T: UIView>(_: T, _: UInt32) -> UINavigationController? {
  nil
}
@MainActor private func refreshSystemBars<T: UIView>(_: T) {}
@inline(__always) private func routeInitialDetent<T: UIView>(_: T, _: UInt32)
  -> UISheetPresentationController.Detent.Identifier?
{ nil }
@inline(__always) private func isRefreshControlHook<T: UIView>(_: T, _: UIView) -> Bool { false }

@inline(__always) private func searchDetailStack<T: UINavigationController>(
  _ nav: T, _ pages: [UIViewController]
) -> [UIViewController]? { nil }
