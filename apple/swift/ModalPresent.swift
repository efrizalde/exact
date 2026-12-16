import UIKit

/// Whether `host` can present a modal now: its view is in a window, it is in no presentation
/// or dismissal, and it presents nothing. Otherwise UIKit declines the presentation and runs no
/// completion.
@MainActor func canPresentModal(from host: UIViewController) -> Bool {
  host.viewIfLoaded?.window != nil && !host.isBeingPresented && !host.isBeingDismissed
    && host.presentedViewController == nil
}

/// Presents `modal` from `host` when `host` can present and `modal` is presented nowhere,
/// answering whether UIKit took it. Otherwise nothing is presented and `retry` runs once what
/// blocks it ends: after the transition its coordinator runs, or after `modalRetryDelay` when
/// one of them is mid-transition without a coordinator that takes the completion. A host
/// outside a window, or one presenting a controller that is in no transition, schedules
/// nothing: its caller retries when the host enters a window or the presented controller is
/// dismissed.
@MainActor func presentModal(
  _ modal: UIViewController, from host: UIViewController,
  animated: Bool = false,
  retry: @escaping @MainActor () -> Void
) -> Bool {
  if canPresentModal(from: host), modal.presentingViewController == nil {
    let shouldAnimate = shouldAnimateTransition(animated, in: host.viewIfLoaded)
    withAnimationsEnabled(shouldAnimate) {
      host.present(modal, animated: shouldAnimate)
    }
    if modal.presentingViewController != nil { return true }
  }
  let presented = host.presentedViewController
  let coordinator =
    host.transitionCoordinator ?? presented?.transitionCoordinator ?? modal.transitionCoordinator
  if let coordinator,
    coordinator.animate(
      alongsideTransition: nil, completion: { _ in DispatchQueue.main.async { retry() } })
  {
    return false
  }
  let moving = [host, presented, modal].contains {
    $0?.isBeingPresented == true || $0?.isBeingDismissed == true
  }
  if coordinator != nil || moving {
    DispatchQueue.main.asyncAfter(deadline: .now() + modalRetryDelay) { retry() }
  }
  return false
}

/// The modal groups a session presents, in order, each with its navigation controller and
/// outlet. A group is recorded only once UIKit presents it, above the group before it.
@MainActor final class ModalChain {
  var navigation: [UInt32: UINavigationController] = [:]
  var outlets: [UInt32: UInt32] = [:]
  var order: [UInt32] = []
  var inspectorFills: (owner: ObjectIdentifier?, route: UInt32, scroll: UInt32) = (nil, 0, 0)
  var reportedBounds: [UInt32: CGSize] = [:]
  var boundsUpdatePending = false
  var dismissalOwners: [UInt32: (visit: UInt64, node: UInt32, generation: UInt32)] = [:]

  /// A fullscreen presentation detaches the presenter's view from its window.
  var presentedWindow: UIWindow? {
    for group in order.reversed() {
      if let window = navigation[group]?.viewIfLoaded?.window { return window }
    }
    return nil
  }
  var pendingAnimated = false
  var needsEntryReconcile = false
  private var retiring: [UINavigationController] = []
  private var displaced: [(epoch: UInt64, nav: UINavigationController)] = []
  private var dismissEpoch: UInt64 = 0

  /// The group whose navigation controller is `controller`.
  func group(of controller: UIViewController?) -> UInt32? {
    navigation.first { $0.value === controller }?.key
  }

  /// The topmost visible window-attached modal view across active, retiring, and displaced chains.
  var windowedView: UIView? {
    let isVisible: (UIView?) -> Bool = { $0?.window != nil && $0?.isHidden == false }
    return order.last { isVisible(navigation[$0]?.viewIfLoaded) }
      .flatMap { navigation[$0]?.viewIfLoaded }
      ?? retiring.last { isVisible($0.viewIfLoaded) }?.viewIfLoaded
      ?? displaced.last { isVisible($0.nav.viewIfLoaded) }?.nav.viewIfLoaded
  }

  /// Whether `controller` or an ancestor is a retiring or displaced modal waiting to dismiss.
  func isRetiring(_ controller: UIViewController) -> Bool {
    sequence(first: controller, next: \.presentingViewController).contains { vc in
      retiring.contains { $0 === vc }
        || displaced.contains {
          ($0.epoch == dismissEpoch || $0.nav.isBeingDismissed) && $0.nav === vc
        }
    }
  }

  /// Whether `controller` is still owned by a retiring modal waiting for dismissal to settle.
  func holdsRetiringController(_ controller: UIViewController) -> Bool {
    retiring.contains { nav in
      nav.presentingViewController != nil && nav.viewControllers.contains { $0 === controller }
    }
  }

  /// Dismisses `nav` through its presenter once neither `presenter`, `nav`, nor any presented
  /// controller above `nav` is mid-transition, and recovers if an interactive dismissal is
  /// cancelled while `shouldProceed()` still holds.
  private func dismissWhenReady(
    _ nav: UINavigationController, animated: Bool,
    attemptsLeft: Int = modalRetryLimit,
    shouldProceed: @escaping @MainActor () -> Bool,
    beforeSyncDismiss: (@MainActor () -> Void)? = nil,
    afterDismiss: @escaping @MainActor () -> Void
  ) {
    guard shouldProceed() else { return }
    var finished = false
    let finishOnce: @MainActor () -> Void = {
      guard !finished else { return }
      finished = true
      afterDismiss()
    }
    guard let presenter = nav.presentingViewController else {
      finishOnce()
      return
    }
    let chain = Array(sequence(first: nav as UIViewController, next: \.presentedViewController))
    let step: @MainActor (Int) -> Void = { [weak self, weak nav] left in
      guard let self, let nav, shouldProceed() else { return }
      self.dismissWhenReady(
        nav, animated: animated, attemptsLeft: left, shouldProceed: shouldProceed,
        beforeSyncDismiss: beforeSyncDismiss, afterDismiss: afterDismiss)
    }
    func waitAndRetry(
      _ coordinator: UIViewControllerTransitionCoordinator?, checkCancel: Bool
    ) {
      waitForTransitionRetry(
        coordinator: coordinator,
        attemptsLeft: attemptsLeft,
        exhaustedMessage:
          "modal dismissal transition did not settle after \(modalRetryLimit) retries; inspect stuck presentation",
        onExhausted: {
          if let presenter = nav.presentingViewController {
            if !nav.isBeingDismissed { beforeSyncDismiss?() }
            presenter.dismiss(animated: false) { finishOnce() }
            if nav.presentingViewController != nil { finishOnce() }
          } else {
            finishOnce()
          }
        },
        retry: { [weak nav] cancelled in
          guard let nav, shouldProceed() else { return }
          if !checkCancel || cancelled || nav.presentingViewController != nil {
            step(attemptsLeft - 1)
          } else {
            finishOnce()
          }
        })
    }
    if presenter.isBeingPresented || chain.contains(where: \.isBeingPresented) {
      let coordinator =
        chain.compactMap(\.transitionCoordinator).first ?? presenter.transitionCoordinator
      waitAndRetry(coordinator, checkCancel: false)
      return
    }
    if nav.isBeingDismissed {
      waitAndRetry(nav.transitionCoordinator ?? presenter.transitionCoordinator, checkCancel: true)
      return
    }
    if chain.dropFirst().contains(where: { child in
      child.isBeingDismissed
        || (child.modalPresentationStyle == .fullScreen && retiring.contains { $0 === child })
    }) {
      waitAndRetry(
        chain.dropFirst().compactMap(\.transitionCoordinator).first ?? nav.transitionCoordinator,
        checkCancel: false)
      return
    }
    let visibleView =
      chain.last(where: { $0.viewIfLoaded?.window != nil })?.viewIfLoaded ?? nav.viewIfLoaded
    let animate = shouldAnimateTransition(animated, in: visibleView)
    if let fullScreen = chain.dropFirst().last(where: { $0.modalPresentationStyle == .fullScreen }),
      let childPresenter = fullScreen.presentingViewController
    {
      var continued = false
      let retrySelf: @MainActor () -> Void = {
        guard !continued else { return }
        continued = true
        step(attemptsLeft)
      }
      withAnimationsEnabled(animate) { childPresenter.dismiss(animated: animate) { retrySelf() } }
      if !animate && fullScreen.presentingViewController == nil {
        retrySelf()
      } else if fullScreen.presentingViewController != nil && !fullScreen.isBeingDismissed {
        waitAndRetry(
          fullScreen.transitionCoordinator ?? childPresenter.transitionCoordinator,
          checkCancel: false)
      }
      return
    }
    if !animate { beforeSyncDismiss?() }
    // Its presenter dismisses the group with every controller above it. Asked of the group
    // while it presents another, UIKit would dismiss only that one and leave the group.
    withAnimationsEnabled(animate) {
      presenter.dismiss(animated: animate) { finishOnce() }
    }
    if nav.presentingViewController != nil && !nav.isBeingDismissed {
      waitAndRetry(nav.transitionCoordinator ?? presenter.transitionCoordinator, checkCancel: false)
    }
  }

  private static func dismissDetached(
    _ nav: UINavigationController, attemptsLeft: Int = modalRetryLimit
  ) {
    guard let presenter = nav.presentingViewController else {
      nav.setViewControllers([], animated: false)
      return
    }
    let chain = Array(sequence(first: nav as UIViewController, next: \.presentedViewController))
    if !nav.isBeingDismissed, !presenter.isBeingPresented,
      !chain.contains(where: \.isBeingPresented),
      !chain.dropFirst().contains(where: \.isBeingDismissed)
    {
      let fs = chain.dropFirst().reversed().filter { $0.modalPresentationStyle == .fullScreen }
      for child in fs { child.presentingViewController?.dismiss(animated: false) }
      if !fs.contains(where: { $0.presentingViewController != nil }) {
        presenter.dismiss(animated: false) { nav.setViewControllers([], animated: false) }
        if nav.presentingViewController == nil {
          nav.setViewControllers([], animated: false)
          return
        }
        if nav.isBeingDismissed { return }
      }
    }
    waitForTransitionRetry(
      coordinator: chain.compactMap(\.transitionCoordinator).first
        ?? presenter.transitionCoordinator,
      attemptsLeft: attemptsLeft,
      exhaustedMessage:
        "disposed modal dismissal did not settle after \(modalRetryLimit) retries; inspect stuck presentation",
      onExhausted: {
        nav.setViewControllers([], animated: false)
        nav.presentingViewController?.dismiss(animated: false)
      },
      retry: { [weak nav] _ in
        if let nav { Self.dismissDetached(nav, attemptsLeft: attemptsLeft - 1) }
      })
  }

  /// Tears down every active, retiring, and displaced modal controller without capturing `self`.
  func dispose() {
    dismissEpoch &+= 1
    dismissalOwners.removeAll()
    let active = Array(navigation.values) + retiring + displaced.map(\.nav)
    (navigation, outlets, order, reportedBounds) = ([:], [:], [], [:])
    (retiring, displaced) = ([], [])
    (boundsUpdatePending, pendingAnimated, needsEntryReconcile) = (false, false, false)
    let depth: (UIViewController) -> Int = {
      sequence(first: $0, next: \.presentingViewController).reduce(0) { n, _ in n + 1 }
    }
    var seen = Set<ObjectIdentifier>()
    for nav in active.sorted(by: { depth($0) > depth($1) })
    where seen.insert(ObjectIdentifier(nav)).inserted {
      Self.dismissDetached(nav)
    }
  }

  /// Dismisses and forgets every group not in `desired`, the topmost first.
  func retire(
    keeping desired: Set<UInt32>, animated: Bool = false,
    onSettled: (@MainActor () -> Void)? = nil
  ) {
    var retiredNavs: [UINavigationController] = []
    for group in order.reversed() where !desired.contains(group) {
      if let nav = navigation.removeValue(forKey: group) { retiredNavs.append(nav) }
      (outlets[group], reportedBounds[group]) = (nil, nil)
      dismissalOwners.removeValue(forKey: group)
    }
    order.removeAll { !desired.contains($0) }
    guard !retiredNavs.isEmpty else { return }
    retiring.append(contentsOf: retiredNavs.filter { $0.presentingViewController != nil })
    let retiringSet = Set(retiring.map(ObjectIdentifier.init))
    displaced.removeAll { retiringSet.contains(ObjectIdentifier($0.nav)) }
    let clearRetired: @MainActor (UINavigationController) -> Void = { [weak self] root in
      let settled = Set(
        sequence(first: root as UIViewController, next: \.presentedViewController)
          .map(ObjectIdentifier.init))
      guard let self else {
        if root.presentingViewController == nil { root.setViewControllers([], animated: false) }
        return
      }
      for nav in self.retiring where nav.presentingViewController == nil {
        nav.setViewControllers([], animated: false)
      }
      self.retiring.removeAll { nav in
        nav.presentingViewController == nil || settled.contains(ObjectIdentifier(nav))
      }
    }
    for nav in retiredNavs {
      guard let presenter = nav.presentingViewController else {
        nav.setViewControllers([], animated: false)
        continue
      }
      if nav.modalPresentationStyle != .fullScreen,
        sequence(first: presenter, next: \.presentingViewController).contains(where: {
          retiringSet.contains(ObjectIdentifier($0))
        })
      {
        continue
      }
      dismissWhenReady(
        nav, animated: animated,
        shouldProceed: { [weak self, weak nav] in
          guard let self, let nav else { return false }
          return self.group(of: nav) == nil && self.retiring.contains { $0 === nav }
        },
        beforeSyncDismiss: { [weak self, weak nav] in
          guard let self, let nav else { return }
          let subtree = Set(
            sequence(first: nav as UIViewController, next: \.presentedViewController)
              .map(ObjectIdentifier.init))
          for retired in self.retiring where subtree.contains(ObjectIdentifier(retired)) {
            retired.setViewControllers([], animated: false)
          }
        },
        afterDismiss: {
          clearRetired(nav)
          onSettled?()
        })
    }
  }

  /// The recorded groups UIKit presents above `presenter`, in order, up to the first that is
  /// being dismissed.
  func shown(above presenter: UIViewController?) -> [UInt32] {
    var shown: [UInt32] = []
    var top = presenter?.presentedViewController
    while let controller = top, !controller.isBeingDismissed, let group = group(of: controller) {
      shown.append(group)
      top = controller.presentedViewController
    }
    return shown
  }

  /// Whether a group of `desired` is not yet presented in its place above `presenter`.
  func waiting(_ desired: [UInt32], above presenter: UIViewController?) -> Bool {
    shown(above: presenter) != desired
  }

  /// Presents `desired` in order above `presenter`, each group from the one before it, with
  /// the navigation controller `make(index, registered)` returns. The first group presented
  /// out of that order is dismissed, with every group above it, so the order is presented
  /// once the dismissal ends. A group UIKit does not take is forgotten and waits, with the
  /// groups after it; `retry` runs when what blocks it ends.
  func present(
    _ desired: [(group: UInt32, outlet: UInt32)], above presenter: UIViewController?,
    animated: Bool = false,
    make: (Int, UINavigationController?) -> UINavigationController,
    onDisplaced: (@MainActor (UInt32, UINavigationController) -> Void)? = nil,
    onSettled: (@MainActor () -> Void)? = nil,
    retry: @escaping @MainActor () -> Void
  ) {
    let hadDisplaced = !displaced.isEmpty
    dismissEpoch &+= 1
    displaced.removeAll { !$0.nav.isBeingDismissed || $0.nav.presentingViewController == nil }
    let shown = shown(above: presenter)
    let kept = zip(shown, desired).prefix { $0.0 == $0.1.group }.count
    if kept < shown.count {
      let displacedItems = shown[kept...].compactMap { group in
        navigation[group].map { (group: group, nav: $0) }
      }
      if let first = displacedItems.first {
        let epoch = dismissEpoch
        displaced.append(contentsOf: displacedItems.map { (epoch: epoch, nav: $0.nav) })
        dismissWhenReady(
          first.nav, animated: animated,
          shouldProceed: { [weak self, weak nav = first.nav] in
            guard let self, let nav else { return false }
            return self.dismissEpoch == epoch && self.group(of: nav) != nil
          },
          afterDismiss: { [weak self] in
            if let self {
              self.displaced.removeAll {
                $0.epoch == epoch || $0.nav.presentingViewController == nil
              }
              for item in displacedItems where item.nav.presentingViewController == nil {
                item.nav.setViewControllers([], animated: false)
                if self.navigation[item.group] === item.nav {
                  self.navigation.removeValue(forKey: item.group)
                  self.outlets.removeValue(forKey: item.group)
                  self.reportedBounds.removeValue(forKey: item.group)
                  self.order.removeAll { $0 == item.group }
                }
                onDisplaced?(item.group, item.nav)
              }
            }
            retry()
            onSettled?()
          })
      }
      for group in shown[kept...] { reportedBounds.removeValue(forKey: group) }
    } else if hadDisplaced && displaced.isEmpty, let onSettled {
      DispatchQueue.main.async { onSettled() }
    }
    var next: [UInt32] = []
    var host = presenter
    var stalled = false
    for (index, item) in desired.enumerated() {
      let registered = navigation[item.group]
      let nav = make(index, registered)
      if index >= kept {
        guard let host, presentModal(nav, from: host, animated: animated, retry: retry) else {
          stalled = true
          if nav.presentingViewController == nil {
            if registered != nil {
              navigation.removeValue(forKey: item.group)
              outlets.removeValue(forKey: item.group)
              reportedBounds.removeValue(forKey: item.group)
              onDisplaced?(item.group, nav)
            }
            nav.setViewControllers([], animated: false)
          }
          for group in shown[kept...] where !next.contains(group) && navigation[group] != nil {
            next.append(group)
          }
          for group in desired[index...].map(\.group)
          where !next.contains(group) && navigation[group] != nil {
            next.append(group)
          }
          break
        }
      }
      navigation[item.group] = nav
      outlets[item.group] = item.outlet
      host = nav
      next.append(item.group)
    }
    pendingAnimated = stalled && animated
    order = next
  }
}

@MainActor func awaitInteractiveCoordinator(
  _ coordinator: UIViewControllerTransitionCoordinator, on nav: UINavigationController,
  isActive: @escaping @MainActor () -> Bool,
  completion: @escaping @MainActor (Bool, UIViewController?, UIViewController?) -> Void
) {
  let coordId = ObjectIdentifier(coordinator)
  let fromVC = coordinator.viewController(forKey: .from)
  let toVC = coordinator.viewController(forKey: .to)
  if !coordinator.animate(
    alongsideTransition: nil,
    completion: { context in
      let cancelled = context.isCancelled
      DispatchQueue.main.async { completion(cancelled, fromVC, toVC) }
    })
  {
    func pollFallback() {
      DispatchQueue.main.asyncAfter(deadline: .now() + modalRetryDelay) { [weak nav] in
        guard isActive() else { return }
        if let nav, let active = nav.transitionCoordinator, ObjectIdentifier(active) == coordId {
          pollFallback()
          return
        }
        let cancelled: Bool
        if let nav, let toVC, nav.topViewController === toVC,
          fromVC.map({ from in !nav.viewControllers.contains(where: { $0 === from }) }) ?? true
        {
          cancelled = false
        } else {
          cancelled = true
        }
        completion(cancelled, fromVC, toVC)
      }
    }
    pollFallback()
  }
}
