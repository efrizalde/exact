import Foundation
import UIKit

enum ScenePresentation: UInt32 {
  case push = 0
  case sheet = 1
  case fullscreen = 2
  case inspector = 4
}
enum SceneTable: UInt32 { case paintorder = 1 }

struct ExactSceneHeader { var whole: UInt32 = 0 }
struct ExactSceneEntry {
  var visit: UInt64 = 0
  var node: UInt32 = 0
  var outlet: UInt32 = 0
  var order: UInt32 = 0
  var presentation: UInt32 = 0
  var route: UInt32 = 0
  var modal_group: UInt32 = 0
  var column: UInt32 = 0
  var backGuarded: Bool = false
  var stackOrder: UInt32 { order }
}

struct ProbeNode { let generation: UInt32 }
final class Snapshot {
  func node(_ id: UInt32) -> ProbeNode? { ProbeNode(generation: 1) }
  let raw = UnsafeMutableRawPointer.allocate(byteCount: 1, alignment: 1)
  deinit { raw.deallocate() }
  var header = ExactSceneHeader()
  var all: [UInt32] = []
  var entries: [ExactSceneEntry] = []
  func place(_ id: UInt32) -> Int? { all.firstIndex(of: id) }
}

func exact_snapshot_entries(
  _ raw: UnsafeRawPointer?, _ count: UnsafeMutablePointer<Int>?
) -> UnsafePointer<ExactSceneEntry>? {
  count?.pointee = 0
  return nil
}
func exact_session_set_modal_bounds(
  _ raw: UnsafeMutableRawPointer?, _ group: UInt32, _ width: Float, _ height: Float
) -> Int32 { 0 }
func exact_session_dismiss_modal(
  _ raw: UnsafeMutableRawPointer?, _ visit: UInt64, _ count: UInt32
) -> Bool { true }
func exact_session_back(_ raw: UnsafeMutableRawPointer?) -> Bool { true }

@MainActor @inline(__always)
func sceneContentDidLayoutHook(_ view: SessionView, _ content: UIView) {
  if let c = content as? SceneContent { view.sceneContentDidLayout(c) }
}
@MainActor @inline(__always)
func scheduleModalBoundsSyncHook(_ view: SessionView) {
  view.scheduleModalBoundsSync()
}

final class SessionView: UIView {
  var session: UnsafeMutableRawPointer?
  var snapshot: Snapshot?
  var views: [UInt32: UIView] = [:]
  var navigation: [UInt32: UINavigationController] = [:]
  var controllers: [UInt64: UIViewController] = [:]
  let modals = ModalChain()
  var routeDetents: [UInt32: [UISheetPresentationController.Detent]] = [:]
  var entryByNode: [UInt32: ExactSceneEntry] = [:]
  var installing = false
  var departingLayers: Set<CALayer> = []
  var pendingPops: [UInt32: UIViewController] = [:]
  var pendingModalPops: Set<UInt32> = []
  var pendingBarHidden: [UInt32: Bool] = [:]
  var pendingModalBarHidden: [UInt32: Bool] = [:]
  var interactiveReconcileOutlets: [UInt32: ObjectIdentifier] = [:]
  var interactiveReconcileModals: [UInt32: ObjectIdentifier] = [:]
  var interactiveDivergedNavs: [ObjectIdentifier: ObjectIdentifier] = [:]
  var interactiveChromeCoords: [ObjectIdentifier: ObjectIdentifier] = [:]
  var refused: String?
  var posts = 0

  func take() {}
  func runPosted() { posts += 1 }
  func sessionError() -> String { "err" }
  func refuse(_ msg: String) { refused = msg }
  func worked(_ name: String, _ id: UInt32) {}
  func placement(_ id: UInt32) -> (UIView, CGRect)? { nil }
  func mountOrder(_ ids: [UInt32]) -> [UInt32] { ids }
  func accessibleContent(_ root: UInt32?) -> [Any] { [] }
  func declaredRouteDetents(_ route: UInt32, visit: UInt64) -> [UISheetPresentationController
    .Detent]?
  { nil }
  func publishWindowActivity() {}
  func drainWindowIntents() {}
  func syncSplitColumns(
    _ outlet: UInt32, _ entries: [ExactSceneEntry], animatePush _: Bool,
    _ build: (ExactSceneEntry) -> UIViewController,
    _ makeNav: (UInt32) -> UINavigationController
  ) -> Bool { false }
  func splitColumnCount(_ outlet: UInt32) -> Int { 1 }
  func layoutSplitColumns(_ outlet: UInt32) {}
  func splitColumnNavs() -> [UINavigationController] { [] }
  func splitColumnOwner(_ nav: UINavigationController) -> (outlet: UInt32, column: UInt32)? { nil }
  func splitColumnNav(_ outlet: UInt32, _ column: UInt32) -> UINavigationController? { nil }
  func teardownSplitColumns(_ outlet: UInt32) {}
}

final class InteractiveModalDismissAnimator: NSObject, UIViewControllerAnimatedTransitioning {
  func transitionDuration(using transitionContext: UIViewControllerContextTransitioning?)
    -> TimeInterval
  { 0.3 }
  func animateTransition(using transitionContext: UIViewControllerContextTransitioning) {
    guard let fromView = transitionContext.view(forKey: .from) else {
      transitionContext.completeTransition(!transitionContext.transitionWasCancelled)
      return
    }
    let height = transitionContext.containerView.bounds.height
    UIView.animate(
      withDuration: transitionDuration(using: transitionContext),
      animations: { fromView.frame.origin.y = height },
      completion: { _ in
        let completed = !transitionContext.transitionWasCancelled
        if !completed { fromView.frame.origin.y = 0 }
        transitionContext.completeTransition(completed)
      })
  }
}

final class InteractiveModalDelegate: NSObject, UIViewControllerTransitioningDelegate {
  var animator: InteractiveModalDismissAnimator?
  var driver: UIPercentDrivenInteractiveTransition?

  func animationController(forDismissed dismissed: UIViewController)
    -> UIViewControllerAnimatedTransitioning?
  { animator }
  func interactionControllerForDismissal(using animator: UIViewControllerAnimatedTransitioning)
    -> UIViewControllerInteractiveTransitioning?
  { driver }
}

final class GuardedPresenterVC: UIViewController {
  var dismissCalledDuringPresent = 0
  override func dismiss(animated flag: Bool, completion: (() -> Void)? = nil) {
    var cur = presentedViewController
    var childPresenting = false
    while let vc = cur {
      if vc.isBeingPresented {
        childPresenting = true
        break
      }
      cur = vc.presentedViewController
    }
    if isBeingPresented || childPresenting {
      dismissCalledDuringPresent += 1
      return
    }
    super.dismiss(animated: flag, completion: completion)
  }
}

@main
final class ProbeAppDelegate: UIResponder, UIApplicationDelegate {
  func application(
    _ application: UIApplication,
    configurationForConnecting connectingSceneSession: UISceneSession,
    options: UIScene.ConnectionOptions
  ) -> UISceneConfiguration {
    let config = UISceneConfiguration(name: "Exact", sessionRole: connectingSceneSession.role)
    config.delegateClass = SceneDelegate.self
    return config
  }
}

@MainActor
final class SceneDelegate: UIResponder, UIWindowSceneDelegate {
  var window: UIWindow?

  func scene(
    _ scene: UIScene, willConnectTo session: UISceneSession,
    options connectionOptions: UIScene.ConnectionOptions
  ) {
    guard let ws = scene as? UIWindowScene else { return }
    let window = UIWindow(windowScene: ws)
    let rootVC = GuardedPresenterVC()
    let host = SessionView(frame: window.bounds)
    host.session = UnsafeMutableRawPointer.allocate(byteCount: 1, alignment: 1)
    rootVC.view = host
    window.rootViewController = rootVC
    window.makeKeyAndVisible()
    self.window = window

    let onlyCase = CommandLine.arguments.first(where: { $0.hasPrefix("--only=") })?
      .replacingOccurrences(of: "--only=", with: "")
    let shouldRun: (String) -> Bool = { name in onlyCase == nil || onlyCase == name }

    DispatchQueue.main.asyncAfter(deadline: .now() + 0.15) {
      Task { @MainActor in
        await Self.runChecks(window: window, rootVC: rootVC, host: host, shouldRun: shouldRun)
      }
    }
  }

  static func writeReport(failures: [String]) {
    let dir = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
    let out = dir.appendingPathComponent("modal-races.json")
    let data = try! JSONSerialization.data(withJSONObject: ["failures": failures])
    try! data.write(to: out, options: .atomic)
  }

  static func runChecks(
    window: UIWindow, rootVC: GuardedPresenterVC, host: SessionView,
    shouldRun: (String) -> Bool
  ) async {
    var failures: [String] = []
    func check(_ cond: Bool, _ msg: String) {
      if !cond { failures.append(msg) }
    }
    func waitUntil(timeoutMs: UInt64 = 2500, _ predicate: () -> Bool) async -> Bool {
      let deadline = Date(timeIntervalSinceNow: Double(timeoutMs) / 1000.0)
      while !predicate() && Date() < deadline {
        try? await Task.sleep(nanoseconds: 10_000_000)
      }
      return predicate()
    }
    func drain() async {
      for _ in 0..<3 {
        await withCheckedContinuation { cont in
          DispatchQueue.main.async { cont.resume() }
        }
      }
    }

    let snap = Snapshot()
    let home = ExactSceneEntry(
      visit: 1, node: 10, outlet: 100, order: 0,
      presentation: ScenePresentation.push.rawValue, route: 1, modal_group: 0)
    snap.all = [
      100, 10, 20, 30, 40, 50, 60, 70, 80, 90, 91, 110, 120, 130, 140, 141, 150, 160, 170, 171,
      181, 182, 183, 184,
    ]
    host.snapshot = snap

    func install(_ entries: [ExactSceneEntry], animate: Bool, whole: UInt32 = 0) {
      snap.header.whole = whole
      snap.entries = entries
      host.entryByNode = Dictionary(uniqueKeysWithValues: entries.map { ($0.node, $0) })
      UIView.performWithoutAnimation {
        try! host.presentEntries(animatePush: animate)
        entries.withUnsafeBufferPointer { host.applyBackGuards($0) }
      }
    }

    install([home], animate: false)
    _ = await waitUntil { host.navigation[100]?.viewIfLoaded?.window != nil }

    if #available(iOS 26.0, *), shouldRun("strip_back") {
      final class ForwardPan: UIPanGestureRecognizer {
        override func location(in view: UIView?) -> CGPoint {
          guard let view else { return .zero }
          return CGPoint(x: view.bounds.midX, y: view.bounds.midY)
        }
        override func velocity(in view: UIView?) -> CGPoint { CGPoint(x: 200, y: 0) }
      }

      let nav = host.makeNavigationController(outlet: 100)
      let detail = UIViewController()
      detail.additionalSafeAreaInsets.left = 100
      nav.setViewControllers([UIViewController(), detail], animated: false)
      nav.setNavigationBarHidden(true, animated: false)
      nav.view.semanticContentAttribute = .forceLeftToRight
      nav.view.frame = host.bounds
      rootVC.addChild(nav)
      host.addSubview(nav.view)
      nav.didMove(toParent: rootVC)
      nav.view.layoutIfNeeded()
      let strip = UIScrollView(frame: detail.view.bounds)
      strip.contentInsetAdjustmentBehavior = .always
      detail.view.addSubview(strip)
      strip.layoutIfNeeded()
      let pan = ForwardPan()
      nav.view.addGestureRecognizer(pan)
      func canPop() -> Bool? {
        nav.interactiveContentPopGestureRecognizer?.delegate?.gestureRecognizerShouldBegin?(pan)
      }
      let width = strip.bounds.width
      strip.contentSize = CGSize(width: width - 40, height: 100)
      check(strip.adjustedContentInset.left >= 100, "strip missing controller clearance")
      check(canPop() == false, "content Back took a drag inside the inset strip")
      strip.isScrollEnabled = false
      check(canPop() == true, "disabled strip blocked content Back")
      strip.isScrollEnabled = true
      strip.contentInsetAdjustmentBehavior = .never
      check(canPop() == true, "a fitting document blocked content Back")
      strip.alwaysBounceHorizontal = true
      check(canPop() == false, "content Back took a horizontal bounce")
      strip.bounces = false
      check(canPop() == true, "disabled bounce blocked content Back")
      let back = UIBarButtonItem(title: "Back", style: .plain, target: nil, action: nil)
      detail.navigationItem.hidesBackButton = true
      detail.navigationItem.leftBarButtonItem = back
      nav.setNavigationBarHidden(false, animated: false)
      func refresh() {
        nav.view.setNeedsLayout()
        nav.view.layoutIfNeeded()
      }
      func edgePop() -> Bool? {
        guard let edge = nav.interactivePopGestureRecognizer else { return nil }
        return edge.delegate?.gestureRecognizerShouldBegin?(edge)
      }
      detail.navigationItem.backAction = UIAction { _ in }
      refresh()
      check(edgePop() == false && canPop() == false, "guarded replacement allowed a swipe")
      detail.navigationItem.backAction = nil
      refresh()
      check(edgePop() == true && canPop() == true, "replacement blocked the unguarded swipe")
      back.isEnabled = false
      check(edgePop() == false && canPop() == false, "a disabled replacement allowed a swipe")
      back.isEnabled = true
      strip.bounces = true
      check(canPop() == false, "replacement took a drag from the horizontal strip")
      detail.navigationItem.backAction = UIAction { _ in }
      refresh()
      check(edgePop() == false, "rearming Back allowed a swipe")
      nav.willMove(toParent: nil)
      nav.view.removeFromSuperview()
      nav.removeFromParent()
    }

    if shouldRun("gating") {
      let detached = UIView()
      let hidden = UIView(frame: CGRect(x: 0, y: 0, width: 10, height: 10))
      hidden.isHidden = true
      host.addSubview(hidden)
      check(shouldAnimateTransition(true, in: host), "live visible view should animate")
      check(!shouldAnimateTransition(false, in: host), "unrequested transition must not animate")
      check(
        !shouldAnimateTransition(true, in: host, wholeOrInitial: true),
        "wholeOrInitial must not animate")
      check(!shouldAnimateTransition(true, in: detached), "off-window view must not animate")
      check(!shouldAnimateTransition(true, in: hidden), "hidden view must not animate")
      hidden.removeFromSuperview()

      let sheet = ExactSceneEntry(
        visit: 2, node: 20, outlet: 100, order: 1,
        presentation: ScenePresentation.sheet.rawValue, route: 2, modal_group: 2)
      install([home, sheet], animate: false)
      if let nav = host.modals.navigation[2] {
        check(
          nav.transitionCoordinator?.isAnimated != true,
          "animatePush: false modal present animated unexpectedly")
        _ = await waitUntil {
          nav.viewIfLoaded?.window != nil && nav.transitionCoordinator == nil
            && !nav.isBeingPresented
        }
        await drain()
        install([home], animate: false)
        _ = await waitUntil {
          nav.presentingViewController == nil && host.modals.navigation[2] == nil
        }
      } else {
        check(false, "gating: failed to present synchronous modal")
      }
      await drain()

      // Full-screen modal presentation detaches rootVC.view (and host) from UIWindow;
      // dismissing it must still animate via activeTransitionView.
      let full = ExactSceneEntry(
        visit: 3, node: 30, outlet: 100, order: 1,
        presentation: ScenePresentation.fullscreen.rawValue, route: 3, modal_group: 3)
      install([home, full], animate: true)
      if let fullNav = host.modals.navigation[3] {
        _ = await waitUntil(timeoutMs: 2500) {
          fullNav.viewIfLoaded?.window != nil && fullNav.transitionCoordinator == nil
        }
        await drain()
        install([home], animate: true)
        check(
          fullNav.transitionCoordinator?.isAnimated == true,
          "full-screen modal dismissal must animate even when underlying SessionView is detached from window"
        )
        _ = await waitUntil(timeoutMs: 2500) {
          fullNav.presentingViewController == nil && host.modals.navigation[3] == nil
            && host.window != nil
        }
      } else {
        check(false, "gating: failed to present full-screen modal")
      }
      await drain()

      // Stacked modal retirement where topmost modal is .fullScreen detaches the lower modal's view;
      // dismissing the chain must still animate by evaluating shouldAnimateTransition on the topmost visible view.
      let stackM1 = ExactSceneEntry(
        visit: 130, node: 130, outlet: 100, order: 1,
        presentation: ScenePresentation.sheet.rawValue, route: 13, modal_group: 130)
      let stackM2 = ExactSceneEntry(
        visit: 140, node: 140, outlet: 100, order: 2,
        presentation: ScenePresentation.fullscreen.rawValue, route: 14, modal_group: 140)
      install([home, stackM1], animate: false)
      _ = await waitUntil(timeoutMs: 2500) {
        host.modals.navigation[130]?.viewIfLoaded?.window != nil
          && host.modals.navigation[130]?.transitionCoordinator == nil
          && host.modals.navigation[130]?.isBeingPresented == false
      }
      await drain()
      install([home, stackM1, stackM2], animate: false)
      _ = await waitUntil(timeoutMs: 2500) {
        host.modals.navigation[140]?.viewIfLoaded?.window != nil
          && host.modals.navigation[140]?.transitionCoordinator == nil
      }
      await drain()
      if let navM1 = host.modals.navigation[130], let navM2 = host.modals.navigation[140] {
        check(
          navM1.viewIfLoaded?.window == nil && navM2.viewIfLoaded?.window != nil,
          "stacked .fullScreen setup expected M1 view detached and M2 view in window"
        )
        install([home], animate: true)
        check(
          navM1.transitionCoordinator?.isAnimated == true
            || navM2.transitionCoordinator?.isAnimated == true,
          "stacked .fullScreen modal retirement must animate even when underlying modal view is detached"
        )
        _ = await waitUntil(timeoutMs: 2500) {
          navM1.presentingViewController == nil && navM2.presentingViewController == nil
            && rootVC.presentedViewController == nil && host.window != nil
        }
      } else {
        check(false, "gating: failed to present stacked [sheet, fullscreen] modals")
      }
      await drain()
    }

    if shouldRun("reorder_revert_race") {
      let modalA = ExactSceneEntry(
        visit: 110, node: 110, outlet: 100, order: 1,
        presentation: ScenePresentation.sheet.rawValue, route: 11, modal_group: 110)
      let modalB = ExactSceneEntry(
        visit: 120, node: 120, outlet: 100, order: 2,
        presentation: ScenePresentation.sheet.rawValue, route: 12, modal_group: 120)

      // 1. Present [A] and settle.
      install([home, modalA], animate: false)
      _ = await waitUntil(timeoutMs: 2500) {
        host.modals.navigation[110]?.viewIfLoaded?.window != nil
          && host.modals.navigation[110]?.isBeingPresented == false
      }
      guard let navA = host.modals.navigation[110] else {
        check(false, "reorder_revert_race: failed to present modal A")
        writeReport(failures: failures)
        return
      }

      // 2. Start presenting [A, B] animated, then while navB.isBeingPresented == true reorder to [B, A],
      //    then revert to [A]. navB must NOT blank mid-dismissal and must NOT be orphaned above navA!
      install([home, modalA, modalB], animate: true)
      guard let navB = host.modals.navigation[120] else {
        check(false, "reorder_revert_race: failed to start presenting modal B")
        writeReport(failures: failures)
        return
      }
      try? await Task.sleep(nanoseconds: 50_000_000)
      check(
        navB.isBeingPresented && navB.presentingViewController === navA
          && navB.viewControllers.count == 1,
        "reorder_revert_race: expected navB mid-presentation above navA"
      )

      install([home, modalB, modalA], animate: true)
      check(
        navB.viewControllers.count == 1,
        "reorder mid-present blanked still-presented navB viewControllers"
      )
      check(
        host.modals.navigation[120] === navB && host.modals.order.contains(120),
        "reorder mid-present dropped still-presented modal B tracking"
      )

      install([home, modalA], animate: true)
      let settled = await waitUntil(timeoutMs: 3000) {
        navB.presentingViewController == nil && navB.viewControllers.isEmpty
          && navA.presentingViewController === rootVC && navA.presentedViewController == nil
          && host.modals.order == [110] && host.modals.navigation[120] == nil
      }
      await drain()
      check(
        settled && navB.presentingViewController == nil && navA.presentedViewController == nil,
        "revert [A,B]->[B,A]->[A] mid-present orphaned navB above navA"
      )
      check(
        navB.viewControllers.isEmpty && navA.presentingViewController === rootVC
          && host.modals.order == [110],
        "revert [A,B]->[B,A]->[A] mid-present left stale modal state"
      )

      install([home], animate: false)
      _ = await waitUntil(timeoutMs: 2500) { rootVC.presentedViewController == nil }
      await drain()
    }

    if shouldRun("present_dismiss_race") {
      let sheetA = ExactSceneEntry(
        visit: 20, node: 20, outlet: 100, order: 1,
        presentation: ScenePresentation.sheet.rawValue, route: 2, modal_group: 20)
      let sheetB = ExactSceneEntry(
        visit: 30, node: 30, outlet: 100, order: 1,
        presentation: ScenePresentation.sheet.rawValue, route: 3, modal_group: 30)

      // 1. Present sheetA animated, wait 50ms so UIKit commits the active presentation transition,
      //    then while isBeingPresented == true retire it and request sheetB.
      rootVC.dismissCalledDuringPresent = 0
      install([home, sheetA], animate: true)
      guard let navA = host.modals.navigation[20] else {
        check(false, "present_dismiss_race: sheetA did not start presenting")
        writeReport(failures: failures)
        return
      }
      try? await Task.sleep(nanoseconds: 50_000_000)
      check(navA.isBeingPresented, "present_dismiss_race: sheetA expected isBeingPresented == true")
      install([home, sheetB], animate: true)

      let settled = await waitUntil(timeoutMs: 3000) {
        navA.presentingViewController == nil && navA.viewControllers.isEmpty
          && host.modals.navigation[30]?.presentingViewController === rootVC
          && host.modals.navigation[30]?.transitionCoordinator == nil
      }
      await drain()
      check(
        rootVC.dismissCalledDuringPresent == 0,
        "modal rapid present-then-dismiss called dismiss() while isBeingPresented == true"
      )
      check(
        settled && navA.presentingViewController == nil && navA.viewControllers.isEmpty,
        "modal rapid present-then-dismiss left zombie modal A on screen"
      )
      check(
        rootVC.presentedViewController === host.modals.navigation[30],
        "modal rapid present-then-dismiss deadlocked subsequent modal B"
      )

      // Clean up sheetB before sub-case 2.
      install([home], animate: false)
      _ = await waitUntil { rootVC.presentedViewController == nil }
      await drain()

      // 2. Rapid present then retire to empty on .fullScreen mid-presentation, then present a subsequent modal.
      let sheetC = ExactSceneEntry(
        visit: 40, node: 40, outlet: 100, order: 1,
        presentation: ScenePresentation.fullscreen.rawValue, route: 4, modal_group: 40)
      let sheetD = ExactSceneEntry(
        visit: 50, node: 50, outlet: 100, order: 1,
        presentation: ScenePresentation.sheet.rawValue, route: 5, modal_group: 50)
      install([home, sheetC], animate: true)
      let navC = host.modals.navigation[40]
      try? await Task.sleep(nanoseconds: 50_000_000)
      check(
        navC?.isBeingPresented == true, "present_dismiss_race: sheetC expected isBeingPresented")
      install([home], animate: true)
      let cleared = await waitUntil(timeoutMs: 3000) {
        navC?.presentingViewController == nil && rootVC.presentedViewController == nil
          && navC?.viewControllers.isEmpty == true
      }
      check(cleared, "modal rapid present-then-retire-empty left zombie modal C")
      install([home, sheetD], animate: true)
      let presentedD = await waitUntil(timeoutMs: 2500) {
        host.modals.navigation[50]?.presentingViewController === rootVC
          && host.modals.navigation[50]?.transitionCoordinator == nil
      }
      check(presentedD, "modal after rapid retire-empty failed to present")
      install([home], animate: false)
      _ = await waitUntil { rootVC.presentedViewController == nil }
      await drain()
    }

    if shouldRun("cancelled_swipe") {
      let fullA = ExactSceneEntry(
        visit: 60, node: 60, outlet: 100, order: 1,
        presentation: ScenePresentation.fullscreen.rawValue, route: 6, modal_group: 60)
      let sheetNext = ExactSceneEntry(
        visit: 70, node: 70, outlet: 100, order: 1,
        presentation: ScenePresentation.sheet.rawValue, route: 7, modal_group: 70)

      install([home, fullA], animate: false)
      let ready = await waitUntil {
        host.modals.navigation[60]?.viewIfLoaded?.window != nil
          && host.modals.navigation[60]?.isBeingPresented == false
      }
      guard ready, let nav60 = host.modals.navigation[60] else {
        check(false, "cancelled_swipe: failed to present modal 60")
        writeReport(failures: failures)
        return
      }
      let delegate = InteractiveModalDelegate()
      let animator = InteractiveModalDismissAnimator()
      let driver = UIPercentDrivenInteractiveTransition()
      delegate.animator = animator
      delegate.driver = driver
      nav60.transitioningDelegate = delegate

      rootVC.dismiss(animated: true)
      let enteredInteractive = await waitUntil(timeoutMs: 1000) {
        nav60.isBeingDismissed && nav60.transitionCoordinator?.isInteractive == true
      }
      check(enteredInteractive, "cancelled_swipe: did not enter interactive modal dismissal")
      driver.update(0.35)

      // Retire modal 60 and request modal 70 while user is mid interactive swipe-down.
      install([home, sheetNext], animate: true)

      // User cancels swipe-down!
      delegate.driver = nil
      delegate.animator = nil
      driver.cancel()

      let recovered = await waitUntil(timeoutMs: 3000) {
        nav60.presentingViewController == nil && nav60.viewControllers.isEmpty
          && host.modals.navigation[70]?.presentingViewController === rootVC
          && host.modals.navigation[70]?.transitionCoordinator == nil
      }
      await drain()
      check(
        recovered && nav60.presentingViewController == nil && nav60.viewControllers.isEmpty,
        "cancelled interactive modal dismissal left zombie modal 60 on screen"
      )
      check(
        rootVC.presentedViewController === host.modals.navigation[70],
        "cancelled interactive modal dismissal blocked next modal 70"
      )
      install([home], animate: false)
      _ = await waitUntil { rootVC.presentedViewController == nil }
      await drain()
    }

    if shouldRun("retry_back_guards") {
      let blocker = ExactSceneEntry(
        visit: 80, node: 80, outlet: 100, order: 1,
        presentation: ScenePresentation.sheet.rawValue, route: 8, modal_group: 80)
      let guardedRoot = ExactSceneEntry(
        visit: 90, node: 90, outlet: 100, order: 1,
        presentation: ScenePresentation.sheet.rawValue, route: 9, modal_group: 90,
        backGuarded: false)
      let guardedDetail = ExactSceneEntry(
        visit: 91, node: 91, outlet: 100, order: 2,
        presentation: ScenePresentation.sheet.rawValue, route: 10, modal_group: 90,
        backGuarded: true)

      // Present blocker, settle, then retire blocker animated while requesting guarded modal 90.
      install([home, blocker], animate: false)
      _ = await waitUntil {
        host.modals.navigation[80]?.viewIfLoaded?.window != nil
          && host.modals.navigation[80]?.isBeingPresented == false
      }
      install([home, guardedRoot, guardedDetail], animate: true)
      check(
        host.modals.navigation[90] == nil,
        "retry_back_guards: expected modal 90 to be deferred while blocker dismisses"
      )
      let presented = await waitUntil(timeoutMs: 3000) {
        host.modals.navigation[90]?.presentingViewController === rootVC
          && host.modals.navigation[90]?.transitionCoordinator == nil
      }
      await drain()
      if presented, let nav90 = host.modals.navigation[90],
        let detailVC = host.controllers[guardedDetail.visit]
      {
        check(
          nav90.isModalInPresentation,
          "retried guarded modal must keep isModalInPresentation = true"
        )
        check(
          detailVC.navigationItem.backAction != nil,
          "retried modal presentation lost Back guard backAction"
        )
        check(
          nav90.interactivePopGestureRecognizer?.delegate != nil,
          "retried modal presentation lost PopGuard delegate"
        )
      } else {
        check(false, "retry_back_guards: retried modal 90 did not present")
      }
      install([home], animate: false)
      _ = await waitUntil { rootVC.presentedViewController == nil }
      await drain()
    }

    if shouldRun("compact_to_regular_resize") {
      let sheet2 = ExactSceneEntry(
        visit: 2, node: 20, outlet: 100, order: 1,
        presentation: ScenePresentation.sheet.rawValue, route: 2, modal_group: 2)
      let detail2 = ExactSceneEntry(
        visit: 2, node: 20, outlet: 100, order: 1,
        presentation: ScenePresentation.push.rawValue, route: 2, modal_group: 0)
      let mainNav = host.navigation[100]!
      let homeVC = host.controllers[home.visit]!

      rootVC.dismissCalledDuringPresent = 0
      install([home, sheet2], animate: true)
      guard let modalNav = host.modals.navigation[2], let visit2VC = host.controllers[2] else {
        check(false, "compact_to_regular_resize: failed to start presenting modal visit 2")
        writeReport(failures: failures)
        return
      }
      try? await Task.sleep(nanoseconds: 50_000_000)
      check(
        modalNav.isBeingPresented && modalNav.viewControllers == [visit2VC],
        "compact_to_regular_resize: expected modalNav presenting visit 2"
      )

      // Compact-to-regular resize: reproject visit 2 from presenting modal onto main stack.
      install([home, detail2], animate: true)
      check(
        rootVC.dismissCalledDuringPresent == 0,
        "compact-to-regular resize called dismiss() while modalNav.isBeingPresented == true"
      )
      check(
        modalNav.viewControllers == [visit2VC],
        "compact-to-regular resize mid-presentation left empty presenting sheet (count=\(modalNav.viewControllers.count))"
      )
      check(
        mainNav.viewControllers == [homeVC],
        "compact-to-regular resize mid-presentation ripped visit 2 into mainNav before dismissal settled"
      )

      let settled = await waitUntil(timeoutMs: 3000) {
        modalNav.presentingViewController == nil && modalNav.viewControllers.isEmpty
          && rootVC.presentedViewController == nil && mainNav.viewControllers == [homeVC, visit2VC]
          && visit2VC.viewIfLoaded?.window != nil
      }
      await drain()
      check(
        settled && rootVC.dismissCalledDuringPresent == 0 && host.refused == nil
          && mainNav.viewControllers == [homeVC, visit2VC] && visit2VC.parent === mainNav,
        "compact-to-regular resize mid-presentation failed to settle onto main stack (settled=\(settled), mainCount=\(mainNav.viewControllers.count), modalUp=\(modalNav.presentingViewController != nil), refused=\(host.refused ?? "nil"))"
      )

      install([home], animate: false)
      _ = await waitUntil {
        rootVC.presentedViewController == nil && mainNav.viewControllers == [homeVC]
      }
      await drain()
    }

    if shouldRun("retiring_modal_presenter") {
      let modalA = ExactSceneEntry(
        visit: 150, node: 150, outlet: 100, order: 1,
        presentation: ScenePresentation.sheet.rawValue, route: 15, modal_group: 150)
      let modalB = ExactSceneEntry(
        visit: 160, node: 160, outlet: 100, order: 1,
        presentation: ScenePresentation.sheet.rawValue, route: 16, modal_group: 160)

      // 1. Present modal A and a child VC (extVC) above it, start animated dismissal of extVC,
      //    retire modal A (so navA enters modals.retiring while navA.isBeingDismissed == false),
      //    and request modal B right when extVC finishes dismissing (before dismissWhenReady's
      //    async retry starts dismissing navA). modalPresenter() must NOT walk onto retiring navA
      //    and modal B must NOT be presented on top of navA.
      install([home, modalA], animate: false)
      _ = await waitUntil(timeoutMs: 2500) {
        host.modals.navigation[150]?.viewIfLoaded?.window != nil
          && host.modals.navigation[150]?.isBeingPresented == false
          && host.modals.navigation[150]?.transitionCoordinator == nil
      }
      guard let navA = host.modals.navigation[150] else {
        check(false, "retiring_modal_presenter: failed to present modal A")
        writeReport(failures: failures)
        return
      }
      let extVC = UIViewController()
      extVC.view.backgroundColor = .systemBackground
      extVC.modalPresentationStyle = .pageSheet
      navA.present(extVC, animated: false)
      _ = await waitUntil(timeoutMs: 2500) {
        extVC.presentingViewController === navA && extVC.viewIfLoaded?.window != nil
          && !extVC.isBeingPresented && extVC.transitionCoordinator == nil
      }
      await drain()

      var requestedB = false
      var presentedBOnRetiringA = false
      withAnimationsEnabled {
        navA.dismiss(animated: true) {
          install([home, modalB], animate: true)
          requestedB = true
          if navA.presentedViewController != nil
            || host.modals.navigation[160]?.presentingViewController === navA
          {
            presentedBOnRetiringA = true
          }
        }
      }
      check(
        extVC.isBeingDismissed && !navA.isBeingDismissed,
        "retiring_modal_presenter: expected extVC dismissing while navA is not"
      )
      install([home], animate: true)
      check(
        host.modals.isRetiring(navA) && !navA.isBeingDismissed
          && navA.presentingViewController === rootVC,
        "retiring_modal_presenter: expected navA in modals.retiring awaiting extVC dismissal"
      )

      let settled1 = await waitUntil(timeoutMs: 3500) {
        requestedB && navA.presentingViewController == nil && navA.viewControllers.isEmpty
          && !host.modals.isRetiring(navA)
          && host.modals.navigation[160]?.presentingViewController === rootVC
          && host.modals.navigation[160]?.transitionCoordinator == nil
      }
      await drain()
      check(
        !presentedBOnRetiringA,
        "retiring_modal_presenter: modalPresenter() returned retiring navA and presented modal B on top of navA"
      )
      check(
        settled1 && navA.presentingViewController == nil
          && host.modals.navigation[160]?.presentingViewController === rootVC,
        "retiring_modal_presenter: modal B failed to present cleanly on rootVC after retiring navA settled"
      )
      install([home], animate: false)
      _ = await waitUntil(timeoutMs: 2500) { rootVC.presentedViewController == nil }
      if rootVC.presentedViewController != nil {
        rootVC.dismiss(animated: false)
        _ = await waitUntil { rootVC.presentedViewController == nil }
      }
      await drain()

      // 2. Single-step transition: while extVC is dismissing above navA2, retire A and request B
      //    in the same revision. navB must never present on top of navA2 and must settle on rootVC.
      install([home, modalA], animate: false)
      _ = await waitUntil(timeoutMs: 2500) {
        host.modals.navigation[150]?.viewIfLoaded?.window != nil
          && host.modals.navigation[150]?.isBeingPresented == false
          && host.modals.navigation[150]?.transitionCoordinator == nil
      }
      guard let navA2 = host.modals.navigation[150] else {
        check(false, "retiring_modal_presenter: failed to present modal A (subcase 2)")
        writeReport(failures: failures)
        return
      }
      let extVC2 = UIViewController()
      extVC2.view.backgroundColor = .systemBackground
      extVC2.modalPresentationStyle = .pageSheet
      navA2.present(extVC2, animated: false)
      _ = await waitUntil(timeoutMs: 2500) {
        extVC2.presentingViewController === navA2 && extVC2.viewIfLoaded?.window != nil
          && !extVC2.isBeingPresented && extVC2.transitionCoordinator == nil
      }
      await drain()

      var presentedB2OnRetiringA2 = false
      withAnimationsEnabled {
        navA2.dismiss(animated: true) {
          host.presentWaitingModals(animated: true)
          if navA2.presentedViewController != nil
            || host.modals.navigation[160]?.presentingViewController === navA2
          {
            presentedB2OnRetiringA2 = true
          }
        }
      }
      check(
        extVC2.isBeingDismissed && !navA2.isBeingDismissed,
        "retiring_modal_presenter: expected extVC2 dismissing while navA2 is not"
      )
      install([home, modalB], animate: true)
      check(
        host.modals.isRetiring(navA2) && host.modals.navigation[160] == nil,
        "retiring_modal_presenter: expected modal B deferred while navA2 is retiring"
      )
      let settled2 = await waitUntil(timeoutMs: 3500) {
        navA2.presentingViewController == nil && navA2.viewControllers.isEmpty
          && !host.modals.isRetiring(navA2)
          && host.modals.navigation[160]?.presentingViewController === rootVC
          && host.modals.navigation[160]?.transitionCoordinator == nil
      }
      await drain()
      check(
        !presentedB2OnRetiringA2,
        "retiring_modal_presenter: presentWaitingModals walked onto retiring navA2 and presented modal B on top of navA2"
      )
      check(
        settled2 && navA2.presentingViewController == nil
          && host.modals.navigation[160]?.presentingViewController === rootVC,
        "retiring_modal_presenter: single-step replacement modal B failed to settle on rootVC"
      )
      install([home], animate: false)
      _ = await waitUntil(timeoutMs: 2500) { rootVC.presentedViewController == nil }
      if rootVC.presentedViewController != nil {
        rootVC.dismiss(animated: false)
        _ = await waitUntil { rootVC.presentedViewController == nil }
      }
      await drain()

      // 3. Stacked [pageSheet, fullScreen] disposed via ModalChain.dispose() must dismiss
      //    the .fullScreen child before the lower sheet with zero UIKit unbalanced warnings.
      var nav172: UINavigationController!
      var nav173: UINavigationController!
      do {
        let chain3 = ModalChain()
        chain3.present(
          [(group: 172, outlet: 100)], above: rootVC, animated: false,
          make: { _, _ in
            let vc = UIViewController()
            vc.view.backgroundColor = .systemBackground
            let nav = UINavigationController(rootViewController: vc)
            nav.modalPresentationStyle = .pageSheet
            nav172 = nav
            return nav
          }, retry: {})
        _ = await waitUntil { nav172.viewIfLoaded?.window != nil && !nav172.isBeingPresented }
        await drain()
        chain3.present(
          [(group: 172, outlet: 100), (group: 173, outlet: 100)], above: rootVC, animated: false,
          make: { index, reg in
            if let reg { return reg }
            let vc = UIViewController()
            vc.view.backgroundColor = .systemBackground
            let nav = UINavigationController(rootViewController: vc)
            nav.modalPresentationStyle = .fullScreen
            nav173 = nav
            return nav
          }, retry: {})
        _ = await waitUntil { nav173.viewIfLoaded?.window != nil && !nav173.isBeingPresented }
        await drain()
        chain3.dispose()
      }
      let disposedStacked = await waitUntil(timeoutMs: 3000) {
        nav172.presentingViewController == nil && nav173.presentingViewController == nil
          && rootVC.presentedViewController == nil && host.window != nil
      }
      await drain()
      check(
        disposedStacked && rootVC.presentedViewController == nil && host.window != nil,
        "dispose_modal_chain: stacked [sheet, fullScreen] ModalChain.dispose() failed to settle"
      )
    }

    if shouldRun("dispose_modal_chain") {
      // 1. Active modal mid-presentation (`isBeingPresented == true`) when ModalChain disposes
      //    and deallocates MUST still dismiss once presentation settles (no permanent zombie!).
      rootVC.dismissCalledDuringPresent = 0
      var nav170: UINavigationController!
      weak var weakChain1: ModalChain?
      do {
        let chain1 = ModalChain()
        weakChain1 = chain1
        chain1.present(
          [(group: 170, outlet: 100)], above: rootVC, animated: true,
          make: { _, _ in
            let vc = UIViewController()
            vc.view.backgroundColor = .systemBackground
            let nav = UINavigationController(rootViewController: vc)
            nav.modalPresentationStyle = .pageSheet
            nav170 = nav
            return nav
          },
          retry: {})
        try? await Task.sleep(nanoseconds: 50_000_000)
        check(
          nav170.isBeingPresented && nav170.presentingViewController === rootVC,
          "dispose_modal_chain: expected nav170 mid-presentation before dispose"
        )
        chain1.dispose()
      }
      await drain()
      check(weakChain1 == nil, "dispose_modal_chain: expected local ModalChain 1 to deallocate")
      let disposedActive = await waitUntil(timeoutMs: 3000) {
        nav170.presentingViewController == nil && nav170.viewControllers.isEmpty
          && rootVC.presentedViewController == nil
      }
      await drain()
      check(
        rootVC.dismissCalledDuringPresent == 0,
        "dispose_modal_chain: active dispose called dismiss() while isBeingPresented == true"
      )
      check(
        disposedActive && nav170.presentingViewController == nil && nav170.viewControllers.isEmpty,
        "dispose_modal_chain: active modal mid-present left zombie after ModalChain.dispose()"
      )
      if rootVC.presentedViewController != nil {
        rootVC.dismiss(animated: false)
        _ = await waitUntil { rootVC.presentedViewController == nil }
      }
      await drain()

      // 2. Already-retiring modal (`in modals.retiring`, `isBeingPresented == true`) when
      //    ModalChain disposes and deallocates MUST still dismiss (no zombie!).
      rootVC.dismissCalledDuringPresent = 0
      var nav171: UINavigationController!
      weak var weakChain2: ModalChain?
      do {
        let chain2 = ModalChain()
        weakChain2 = chain2
        chain2.present(
          [(group: 171, outlet: 100)], above: rootVC, animated: true,
          make: { _, _ in
            let vc = UIViewController()
            vc.view.backgroundColor = .systemBackground
            let nav = UINavigationController(rootViewController: vc)
            nav.modalPresentationStyle = .pageSheet
            nav171 = nav
            return nav
          },
          retry: {})
        try? await Task.sleep(nanoseconds: 50_000_000)
        check(
          nav171.isBeingPresented && nav171.presentingViewController === rootVC,
          "dispose_modal_chain: expected nav171 mid-presentation before retire+dispose"
        )
        chain2.retire(keeping: [], animated: true)
        check(
          chain2.navigation.isEmpty && chain2.isRetiring(nav171),
          "dispose_modal_chain: expected nav171 in retiring before dispose"
        )
        chain2.dispose()
      }
      await drain()
      check(weakChain2 == nil, "dispose_modal_chain: expected local ModalChain 2 to deallocate")
      let disposedRetiring = await waitUntil(timeoutMs: 3000) {
        nav171.presentingViewController == nil && nav171.viewControllers.isEmpty
          && rootVC.presentedViewController == nil
      }
      await drain()
      check(
        rootVC.dismissCalledDuringPresent == 0,
        "dispose_modal_chain: retiring dispose called dismiss() while isBeingPresented == true"
      )
      check(
        disposedRetiring && nav171.presentingViewController == nil
          && nav171.viewControllers.isEmpty,
        "dispose_modal_chain: retiring modal mid-present left zombie after ModalChain.dispose()"
      )
      if rootVC.presentedViewController != nil {
        rootVC.dismiss(animated: false)
        _ = await waitUntil { rootVC.presentedViewController == nil }
      }
      await drain()

      // 3. Stacked [pageSheet, fullScreen] disposed via ModalChain.dispose() must dismiss
      //    the .fullScreen child before the lower sheet with zero UIKit unbalanced warnings.
      var nav172: UINavigationController!
      var nav173: UINavigationController!
      do {
        let chain3 = ModalChain()
        chain3.present(
          [(group: 172, outlet: 100)], above: rootVC, animated: false,
          make: { _, _ in
            let vc = UIViewController()
            vc.view.backgroundColor = .systemBackground
            let nav = UINavigationController(rootViewController: vc)
            nav.modalPresentationStyle = .pageSheet
            nav172 = nav
            return nav
          }, retry: {})
        _ = await waitUntil { nav172.viewIfLoaded?.window != nil && !nav172.isBeingPresented }
        await drain()
        chain3.present(
          [(group: 172, outlet: 100), (group: 173, outlet: 100)], above: rootVC, animated: false,
          make: { index, reg in
            if let reg { return reg }
            let vc = UIViewController()
            vc.view.backgroundColor = .systemBackground
            let nav = UINavigationController(rootViewController: vc)
            nav.modalPresentationStyle = .fullScreen
            nav173 = nav
            return nav
          }, retry: {})
        _ = await waitUntil { nav173.viewIfLoaded?.window != nil && !nav173.isBeingPresented }
        await drain()
        chain3.dispose()
      }
      let disposedStacked = await waitUntil(timeoutMs: 3000) {
        nav172.presentingViewController == nil && nav173.presentingViewController == nil
          && rootVC.presentedViewController == nil && host.window != nil
      }
      await drain()
      check(
        disposedStacked && rootVC.presentedViewController == nil && host.window != nil,
        "dispose_modal_chain: stacked [sheet, fullScreen] ModalChain.dispose() failed to settle"
      )
    }

    if shouldRun("non_contiguous_retire") {
      let m1 = ExactSceneEntry(
        visit: 181, node: 181, outlet: 100, order: 1,
        presentation: ScenePresentation.sheet.rawValue, route: 18, modal_group: 181)
      let m2 = ExactSceneEntry(
        visit: 182, node: 182, outlet: 100, order: 2,
        presentation: ScenePresentation.sheet.rawValue, route: 19, modal_group: 182)
      let m3 = ExactSceneEntry(
        visit: 183, node: 183, outlet: 100, order: 3,
        presentation: ScenePresentation.sheet.rawValue, route: 20, modal_group: 183)
      let m4 = ExactSceneEntry(
        visit: 184, node: 184, outlet: 100, order: 4,
        presentation: ScenePresentation.sheet.rawValue, route: 21, modal_group: 184)

      // 1. Single-step non-contiguous retire [m1, m2, m3] -> [m2, m4]:
      //    nav3 must be skipped because its ancestor nav1 is retiring; nav1 must start
      //    dismissing immediately and nav4 must never mount on doomed nav2.
      install([home, m1], animate: false)
      _ = await waitUntil {
        host.modals.navigation[181]?.viewIfLoaded?.window != nil
          && host.modals.navigation[181]?.isBeingPresented == false
      }
      install([home, m1, m2], animate: false)
      _ = await waitUntil {
        host.modals.navigation[182]?.viewIfLoaded?.window != nil
          && host.modals.navigation[182]?.isBeingPresented == false
      }
      install([home, m1, m2, m3], animate: false)
      _ = await waitUntil {
        host.modals.navigation[183]?.viewIfLoaded?.window != nil
          && host.modals.navigation[183]?.isBeingPresented == false
      }
      await drain()
      guard let nav1 = host.modals.navigation[181], let nav2 = host.modals.navigation[182],
        let nav3 = host.modals.navigation[183]
      else {
        check(false, "non_contiguous_retire: failed to present [m1, m2, m3]")
        writeReport(failures: failures)
        return
      }
      install([home, m2, m4], animate: true)
      check(
        nav1.isBeingDismissed,
        "non_contiguous_retire: nav1 was forced to defer behind nav3 instead of dismissing immediately"
      )
      var mountedM4OnDoomedNav2 = false
      let settled1 = await waitUntil(timeoutMs: 3500) {
        if nav1.presentingViewController != nil
          && host.modals.navigation[184]?.presentingViewController === nav2
        {
          mountedM4OnDoomedNav2 = true
        }
        return nav1.presentingViewController == nil && nav3.presentingViewController == nil
          && nav1.viewControllers.isEmpty && nav3.viewControllers.isEmpty
          && host.modals.navigation[182]?.presentingViewController === rootVC
          && host.modals.navigation[184]?.presentingViewController === host.modals.navigation[182]
          && host.modals.navigation[184]?.transitionCoordinator == nil
          && host.modals.order == [182, 184]
      }
      await drain()
      check(
        !mountedM4OnDoomedNav2,
        "non_contiguous_retire: mounted m4 on doomed nav2 while nav1 was still presented"
      )
      check(
        settled1 && host.modals.order == [182, 184]
          && host.modals.navigation[182]?.presentingViewController === rootVC
          && host.modals.navigation[184]?.presentingViewController === host.modals.navigation[182],
        "non_contiguous_retire: [m1, m2, m3] -> [m2, m4] failed to settle cleanly"
      )
      install([home], animate: false)
      _ = await waitUntil { rootVC.presentedViewController == nil }
      if rootVC.presentedViewController != nil {
        rootVC.dismiss(animated: false)
        _ = await waitUntil { rootVC.presentedViewController == nil }
      }
      await drain()

      // 2. Two-step: retire m3 first (nav3 dismissing), then retire m1 and request [m2, m4]
      //    so nav1 defers behind nav3. When nav3 finishes, nav1 MUST remain in modals.retiring
      //    and m4 must NOT mount on doomed nav2 before nav1 dismisses!
      install([home, m1], animate: false)
      _ = await waitUntil {
        host.modals.navigation[181]?.viewIfLoaded?.window != nil
          && host.modals.navigation[181]?.isBeingPresented == false
      }
      install([home, m1, m2], animate: false)
      _ = await waitUntil {
        host.modals.navigation[182]?.viewIfLoaded?.window != nil
          && host.modals.navigation[182]?.isBeingPresented == false
      }
      install([home, m1, m2, m3], animate: false)
      _ = await waitUntil {
        host.modals.navigation[183]?.viewIfLoaded?.window != nil
          && host.modals.navigation[183]?.isBeingPresented == false
      }
      await drain()
      guard let nav1b = host.modals.navigation[181], let nav2b = host.modals.navigation[182],
        let nav3b = host.modals.navigation[183]
      else {
        check(false, "non_contiguous_retire: failed to present [m1, m2, m3] (subcase 2)")
        writeReport(failures: failures)
        return
      }
      install([home, m1, m2], animate: true)
      check(
        nav3b.isBeingDismissed && !nav1b.isBeingDismissed,
        "non_contiguous_retire: expected nav3b dismissing before retiring m1"
      )
      install([home, m2, m4], animate: true)
      check(
        host.modals.isRetiring(nav1b) && !nav1b.isBeingDismissed,
        "non_contiguous_retire: expected nav1b deferred in retiring while nav3b dismisses"
      )
      var evictedNav1Early = false
      var mountedM4Early = false
      let settled2 = await waitUntil(timeoutMs: 3500) {
        if nav1b.presentingViewController != nil && !host.modals.isRetiring(nav1b) {
          evictedNav1Early = true
        }
        if nav1b.presentingViewController != nil
          && host.modals.navigation[184]?.presentingViewController === nav2b
        {
          mountedM4Early = true
        }
        return nav1b.presentingViewController == nil && nav3b.presentingViewController == nil
          && nav1b.viewControllers.isEmpty && nav3b.viewControllers.isEmpty
          && host.modals.navigation[182]?.presentingViewController === rootVC
          && host.modals.navigation[184]?.presentingViewController === host.modals.navigation[182]
          && host.modals.navigation[184]?.transitionCoordinator == nil
          && host.modals.order == [182, 184]
      }
      await drain()
      check(
        !evictedNav1Early,
        "non_contiguous_retire: nav3b afterDismiss evicted still-presented nav1b from retiring"
      )
      check(
        !mountedM4Early,
        "non_contiguous_retire: m4 mounted on doomed nav2b before deferred nav1b dismissed"
      )
      check(
        settled2 && host.modals.order == [182, 184]
          && host.modals.navigation[182]?.presentingViewController === rootVC
          && host.modals.navigation[184]?.presentingViewController === host.modals.navigation[182],
        "non_contiguous_retire: two-step [m1, m2, m3] -> [m1, m2] -> [m2, m4] failed to settle"
      )
      install([home], animate: false)
      _ = await waitUntil { rootVC.presentedViewController == nil }
      if rootVC.presentedViewController != nil {
        rootVC.dismiss(animated: false)
        _ = await waitUntil { rootVC.presentedViewController == nil }
      }
      await drain()

      // 3. Stacked [pageSheet, fullScreen] disposed via ModalChain.dispose() must dismiss
      //    the .fullScreen child before the lower sheet with zero UIKit unbalanced warnings.
      var nav172: UINavigationController!
      var nav173: UINavigationController!
      do {
        let chain3 = ModalChain()
        chain3.present(
          [(group: 172, outlet: 100)], above: rootVC, animated: false,
          make: { _, _ in
            let vc = UIViewController()
            vc.view.backgroundColor = .systemBackground
            let nav = UINavigationController(rootViewController: vc)
            nav.modalPresentationStyle = .pageSheet
            nav172 = nav
            return nav
          }, retry: {})
        _ = await waitUntil { nav172.viewIfLoaded?.window != nil && !nav172.isBeingPresented }
        await drain()
        chain3.present(
          [(group: 172, outlet: 100), (group: 173, outlet: 100)], above: rootVC, animated: false,
          make: { index, reg in
            if let reg { return reg }
            let vc = UIViewController()
            vc.view.backgroundColor = .systemBackground
            let nav = UINavigationController(rootViewController: vc)
            nav.modalPresentationStyle = .fullScreen
            nav173 = nav
            return nav
          }, retry: {})
        _ = await waitUntil { nav173.viewIfLoaded?.window != nil && !nav173.isBeingPresented }
        await drain()
        chain3.dispose()
      }
      let disposedStacked = await waitUntil(timeoutMs: 3000) {
        nav172.presentingViewController == nil && nav173.presentingViewController == nil
          && rootVC.presentedViewController == nil && host.window != nil
      }
      await drain()
      check(
        disposedStacked && rootVC.presentedViewController == nil && host.window != nil,
        "dispose_modal_chain: stacked [sheet, fullScreen] ModalChain.dispose() failed to settle"
      )
    }

    if shouldRun("stacked_fullscreen_retire") {
      // Retiring a lower .pageSheet and its presented .fullScreen child together (both animated
      // and non-animated, and mid-present) must dismiss the .fullScreen child first and settle
      // cleanly with zero UIKit unbalanced appearance transitions warnings on stderr.
      let stackM1 = ExactSceneEntry(
        visit: 130, node: 130, outlet: 100, order: 1,
        presentation: ScenePresentation.sheet.rawValue, route: 13, modal_group: 130)
      let stackM2 = ExactSceneEntry(
        visit: 140, node: 140, outlet: 100, order: 2,
        presentation: ScenePresentation.fullscreen.rawValue, route: 14, modal_group: 140)
      for animateRetire in [true, false] {
        install([home, stackM1], animate: false)
        _ = await waitUntil(timeoutMs: 2500) {
          host.modals.navigation[130]?.viewIfLoaded?.window != nil
            && host.modals.navigation[130]?.transitionCoordinator == nil
            && host.modals.navigation[130]?.isBeingPresented == false
        }
        await drain()
        install([home, stackM1, stackM2], animate: false)
        _ = await waitUntil(timeoutMs: 2500) {
          host.modals.navigation[140]?.viewIfLoaded?.window != nil
            && host.modals.navigation[140]?.transitionCoordinator == nil
            && host.modals.navigation[140]?.isBeingPresented == false
        }
        await drain()
        guard let navM1 = host.modals.navigation[130], let navM2 = host.modals.navigation[140],
          let lowerRoot = navM1.topViewController
        else {
          check(
            false,
            "stacked_fullscreen_retire(\(animateRetire)): failed to present [sheet, fullscreen]")
          continue
        }
        let lowerLabel = UILabel(frame: CGRect(x: 8, y: 8, width: 100, height: 20))
        lowerLabel.text = "Lower sheet"
        lowerRoot.view.addSubview(lowerLabel)
        snap.header.whole = 0
        snap.entries = [home]
        host.retainDepartingLayers(
          [], replacing: [home, stackM1, stackM2], with: snap, animated: animateRetire)
        let retainedLower = host.departingLayers.contains(lowerRoot.view.layer)
        if animateRetire {
          check(
            retainedLower,
            "stacked_fullscreen_retire(true): detached lower .pageSheet layer was not retained during stacked .fullScreen retirement"
          )
        } else {
          check(
            !retainedLower,
            "stacked_fullscreen_retire(false): synchronous retirement unexpectedly retained lower .pageSheet layer"
          )
        }
        if !retainedLower { lowerLabel.removeFromSuperview() }
        install([home], animate: animateRetire)
        host.departingLayers.removeAll()
        if animateRetire {
          check(
            navM2.isBeingDismissed && !navM1.isBeingDismissed
              && navM2.transitionCoordinator?.isAnimated == true,
            "stacked_fullscreen_retire(true): expected .fullScreen child to dismiss first with animation before lower .pageSheet"
          )
        }
        var sawLowerAnimatingWithContent = false
        let settled = await waitUntil(timeoutMs: 3500) {
          if animateRetire && navM1.isBeingDismissed && lowerLabel.superview === lowerRoot.view {
            sawLowerAnimatingWithContent = true
          }
          return navM1.presentingViewController == nil && navM2.presentingViewController == nil
            && navM1.viewControllers.isEmpty && navM2.viewControllers.isEmpty
            && rootVC.presentedViewController == nil && host.window != nil
        }
        await drain()
        if animateRetire {
          check(
            sawLowerAnimatingWithContent,
            "stacked_fullscreen_retire(true): lower .pageSheet lost its content label while animating out"
          )
        }
        lowerLabel.removeFromSuperview()
        check(
          settled && rootVC.presentedViewController == nil && host.window != nil,
          "stacked_fullscreen_retire(\(animateRetire)): [sheet, fullscreen] -> [] failed to settle"
        )
      }
      // Mid-present .fullScreen child retiring together with its lower .pageSheet ancestor.
      rootVC.dismissCalledDuringPresent = 0
      install([home, stackM1], animate: false)
      _ = await waitUntil(timeoutMs: 2500) {
        host.modals.navigation[130]?.viewIfLoaded?.window != nil
          && host.modals.navigation[130]?.isBeingPresented == false
      }
      await drain()
      install([home, stackM1, stackM2], animate: true)
      if let navM1 = host.modals.navigation[130], let navM2 = host.modals.navigation[140] {
        try? await Task.sleep(nanoseconds: 40_000_000)
        install([home], animate: true)
        let settledMid = await waitUntil(timeoutMs: 4000) {
          navM1.presentingViewController == nil && navM2.presentingViewController == nil
            && navM1.viewControllers.isEmpty && navM2.viewControllers.isEmpty
            && rootVC.presentedViewController == nil && host.window != nil
        }
        await drain()
        check(
          rootVC.dismissCalledDuringPresent == 0,
          "stacked_fullscreen_retire(mid-present): called dismiss() while isBeingPresented == true"
        )
        check(
          settledMid && rootVC.presentedViewController == nil && host.window != nil,
          "stacked_fullscreen_retire(mid-present): [sheet, fullscreen] mid-present retire failed to settle"
        )
      } else {
        check(false, "stacked_fullscreen_retire(mid-present): missing navM1/navM2")
      }

      // Retained .fullScreen child ([sheet, fullScreen] -> [fullScreen]) and reordered pair
      // ([sheet, fullScreen] -> [fullScreen, sheet]) must dismiss .fullScreen child first
      // with zero UIKit unbalanced appearance transitions warnings.
      for (label, targetEntries, expectedOrder) in [
        ("retain_fs_anim", [home, stackM2], [UInt32(140)]),
        ("retain_fs_sync", [home, stackM2], [UInt32(140)]),
        ("reorder_fs_anim", [home, stackM2, stackM1], [UInt32(140), UInt32(130)]),
        ("reorder_fs_sync", [home, stackM2, stackM1], [UInt32(140), UInt32(130)]),
      ] {
        let anim = label.hasSuffix("_anim")
        install([home, stackM1], animate: false)
        _ = await waitUntil(timeoutMs: 2500) {
          host.modals.navigation[130]?.viewIfLoaded?.window != nil
            && host.modals.navigation[130]?.isBeingPresented == false
        }
        await drain()
        install([home, stackM1, stackM2], animate: false)
        _ = await waitUntil(timeoutMs: 2500) {
          host.modals.navigation[140]?.viewIfLoaded?.window != nil
            && host.modals.navigation[140]?.isBeingPresented == false
        }
        await drain()
        install(targetEntries, animate: anim)
        let settledCase = await waitUntil(timeoutMs: 4000) {
          guard host.modals.order == expectedOrder,
            let top = expectedOrder.last.flatMap({ host.modals.navigation[$0] }),
            let first = expectedOrder.first.flatMap({ host.modals.navigation[$0] })
          else { return false }
          return first.presentingViewController === rootVC && !first.isBeingPresented
            && !first.isBeingDismissed && first.transitionCoordinator == nil
            && top.viewIfLoaded?.window != nil && !top.isBeingPresented && !top.isBeingDismissed
            && top.transitionCoordinator == nil
        }
        await drain()
        check(
          settledCase && host.modals.order == expectedOrder,
          "stacked_fullscreen_retire(\(label)): failed to settle expected order \(expectedOrder), got \(host.modals.order)"
        )
        install([home], animate: false)
        _ = await waitUntil(timeoutMs: 2500) {
          rootVC.presentedViewController == nil && host.window != nil
        }
        await drain()
      }

      // 3-deep [sheet, fullScreen, fullScreen] -> [] animated retirement settles top-down.
      let stackM3 = ExactSceneEntry(
        visit: 141, node: 141, outlet: 100, order: 3,
        presentation: ScenePresentation.fullscreen.rawValue, route: 14, modal_group: 141)
      for entries in [
        [home, stackM1], [home, stackM1, stackM2], [home, stackM1, stackM2, stackM3],
      ] {
        let lastGroup = entries.last!.modal_group
        install(entries, animate: false)
        _ = await waitUntil(timeoutMs: 2500) {
          host.modals.navigation[lastGroup]?.viewIfLoaded?.window != nil
            && host.modals.navigation[lastGroup]?.isBeingPresented == false
        }
        await drain()
      }
      if let n1 = host.modals.navigation[130], let n2 = host.modals.navigation[140],
        let n3 = host.modals.navigation[141]
      {
        install([home], animate: true)
        check(
          n3.isBeingDismissed && !n2.isBeingDismissed && !n1.isBeingDismissed,
          "stacked_fullscreen_retire(3-deep): expected topmost .fullScreen to dismiss first"
        )
        let settled3 = await waitUntil(timeoutMs: 4500) {
          n1.presentingViewController == nil && n2.presentingViewController == nil
            && n3.presentingViewController == nil && rootVC.presentedViewController == nil
            && host.window != nil
        }
        await drain()
        check(
          settled3 && rootVC.presentedViewController == nil && host.window != nil,
          "stacked_fullscreen_retire(3-deep): [sheet, fullScreen, fullScreen] -> [] failed to settle"
        )
      }
    }

    _ = window
    writeReport(failures: failures)
  }
}

@MainActor func layoutSearchPanes(_ host: SessionView) {}
@MainActor func searchSidebar(_ host: SessionView, _ outlet: UInt32, _ frame: CGRect) -> CGRect {
  frame
}
