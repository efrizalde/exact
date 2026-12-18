import Foundation
import UIKit

enum ScenePresentation: UInt32 {
  case push = 0
  case sheet = 1
  case fullscreen = 2
  case inspector = 4
}
enum SceneTable: UInt32 {
  case dialog = 1
  case dialogpart = 2
  case invocation = 3
  case paintorder = 4
}
enum SceneKind: UInt32 {
  case box = 1
  case text = 2
  case button = 3
  case field = 4
}
enum SceneFlag { static let disabled: UInt32 = 1 << 0 }
enum SceneNativeEvent: UInt32 {
  case activate = 1
  case close = 2
  case requestclose = 3
}

struct ExactSceneHeader {
  var session: UInt64 = 1
  var revision: UInt64 = 1
  var generation: UInt64 = 1
  var whole: UInt32 = 0
}
struct ExactSceneAcknowledgement {
  var session: UInt64 = 1
  var revision: UInt64 = 1
  var generation: UInt64 = 1
}
struct ExactSceneTarget {
  var revision: UInt64
  var node: UInt32
  var generation: UInt32
}
struct NativeTarget { var target: ExactSceneTarget }
struct ExactSceneNode {
  var node: UInt32
  var generation: UInt32
  var kind: UInt32
  var flags: UInt32
  var width: Float
  var height: Float
}
struct ExactSceneDialog {
  var node: UInt32
  var kind: UInt32
  var commanded: UInt32
  var closedby: UInt32
  var has_detents: UInt32 = 0
  var grabber: UInt32 = 0
}
struct ExactSceneDialogPart {
  var node: UInt32
  var owner: UInt32
  var part: UInt32
  var style: UInt32
}
struct ExactSceneInvocation {
  var target: UInt32
  var command: UInt32
}
struct ExactSceneNativeDecision {
  var request: UInt64 = 0
  var node: UInt32 = 0
  var generation: UInt32 = 0
  var allowed: UInt32 = 0
}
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
func exact_snapshot_side_text(
  _ raw: UnsafeRawPointer?, _ table: UInt32, _ id: UInt64, _ count: UnsafeMutablePointer<Int>?
) -> UnsafePointer<UInt8>? {
  count?.pointee = 0
  return nil
}
func exact_session_native_decision(
  _ session: UnsafeMutableRawPointer?, _ out: UnsafeMutablePointer<ExactSceneNativeDecision>?
) -> Bool { false }
func stringBytes(_ read: (UnsafeMutablePointer<Int>) -> UnsafePointer<UInt8>?) -> String {
  "Dialog"
}
func takeDialogCommands(
  _ session: UnsafeMutableRawPointer,
  _ ack: UnsafeMutablePointer<ExactSceneAcknowledgement>,
  _ ctx: UnsafeMutableRawPointer?,
  _ recv: @convention(c) (UnsafeMutableRawPointer?, UInt32, Bool) -> Void
) -> Bool { true }
func publishDialogStack(
  _ session: UnsafeMutableRawPointer, _ ptr: UnsafePointer<UInt32>?, _ count: Int
) {}

@MainActor @inline(__always)
func sceneContentDidLayoutHook(_ view: SessionView, _ content: UIView) {
  if let c = content as? SceneContent { view.sceneContentDidLayout(c) }
}
@MainActor @inline(__always)
func scheduleModalBoundsSyncHook(_ view: SessionView) {
  view.scheduleModalBoundsSync()
}

final class Snapshot {
  let raw = UnsafeMutableRawPointer.allocate(byteCount: 1, alignment: 1)
  deinit { raw.deallocate() }
  var header = ExactSceneHeader()
  var all: [UInt32] = []
  var entries: [ExactSceneEntry] = []
  var dialogs: [UInt32: ExactSceneDialog] = [:]
  var parts: [UInt32: ExactSceneDialogPart] = [:]
  var invocations: [UInt32: ExactSceneInvocation] = [:]
  var nodes: [UInt32: ExactSceneNode] = [:]
  var names: [UInt32: String] = [:]
  func place(_ id: UInt32) -> Int? { all.firstIndex(of: id) }
  func subtree(_ roots: [UInt32]) -> [UInt32] { [] }
  func node(_ id: UInt32) -> ExactSceneNode? { nodes[id] }
  func name(_ id: UInt32) -> String { names[id] ?? "Sheet" }
  func text(_ id: UInt32) -> String { "" }
  func inert(_ id: UInt32) -> Bool { false }
  func nativeTarget(_ id: UInt32) -> NativeTarget? {
    nodes[id].map {
      NativeTarget(
        target: ExactSceneTarget(revision: header.revision, node: id, generation: $0.generation))
    }
  }
  func row<T>(_ id: UInt32, _ table: SceneTable) -> T? {
    switch table {
    case .dialog: return dialogs[id] as? T
    case .dialogpart: return parts[id] as? T
    case .invocation: return invocations[id] as? T
    case .paintorder: return nil
    }
  }
}

final class SessionView: UIView {
  var session: UnsafeMutableRawPointer?
  var snapshot: Snapshot? = Snapshot()
  var views: [UInt32: UIView] = [:]
  var navigation: [UInt32: UINavigationController] = [:]
  var controllers: [UInt64: UIViewController] = [:]
  let modals = ModalChain()
  lazy var dialogues = DialogHost(self)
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

  var events: [(UInt32, SceneNativeEvent)] = []
  func take() {}
  func runPosted() {}
  func sessionError() -> String { "err" }
  func refuse(_ msg: String) {}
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
  @discardableResult func nativeInput(
    _ input: NativeTarget, _ kind: SceneNativeEvent, request: UInt64 = 0, value: String = "",
    reportError: Bool = true
  ) -> Bool {
    events.append((input.target.node, kind))
    return true
  }
}

extension DialogHost {
  func allowsRetiredAlertHandler() -> Bool { false }
  func auditDialogDetached(_ host: SessionView) {}
  func auditDialogInnerCover(_ content: SceneContent) {}
  func auditDialogFocus(_ phase: String, _ labels: [String]) {}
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

final class ObservingRootVC: UIViewController {
  var presentedAnimatedFlags: [ObjectIdentifier: Bool] = [:]
  override func present(
    _ viewControllerToPresent: UIViewController, animated flag: Bool,
    completion: (() -> Void)? = nil
  ) {
    presentedAnimatedFlags[ObjectIdentifier(viewControllerToPresent)] = flag
    super.present(viewControllerToPresent, animated: flag, completion: completion)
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
    let rootVC = ObservingRootVC()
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
    let out = dir.appendingPathComponent("cross-presenter.json")
    let data = try! JSONSerialization.data(withJSONObject: ["failures": failures])
    try! data.write(to: out, options: .atomic)
  }

  static func runChecks(
    window: UIWindow, rootVC: ObservingRootVC, host: SessionView,
    shouldRun: (String) -> Bool
  ) async {
    var failures: [String] = []
    func check(_ cond: Bool, _ msg: String) {
      if !cond { failures.append(msg) }
    }
    func waitUntil(timeoutMs: UInt64 = 3500, _ predicate: () -> Bool) async -> Bool {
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

    let s = host.snapshot!
    let d = host.dialogues
    let home = ExactSceneEntry(visit: 1, node: 101, outlet: 100, order: 0, route: 1)
    let modalA = ExactSceneEntry(
      visit: 150, node: 150, outlet: 100, order: 1,
      presentation: ScenePresentation.sheet.rawValue, route: 15, modal_group: 150)
    let modalB = ExactSceneEntry(
      visit: 160, node: 160, outlet: 100, order: 2,
      presentation: ScenePresentation.sheet.rawValue, route: 16, modal_group: 160)

    func registerSheet(_ id: UInt32) {
      s.dialogs[id] = ExactSceneDialog(node: id, kind: 1, commanded: 1, closedby: 1)
      s.nodes[id] = ExactSceneNode(
        node: id, generation: 1, kind: SceneKind.box.rawValue, flags: 0, width: 320, height: 240)
      if !s.all.contains(id) { s.all.append(id) }
    }
    func install(_ entries: [ExactSceneEntry], animate: Bool) {
      s.header.whole = 0
      s.entries = entries
      host.entryByNode = Dictionary(uniqueKeysWithValues: entries.map { ($0.node, $0) })
      try? host.presentEntries(animatePush: animate)
    }

    install([home], animate: false)

    if shouldRun("modal_skips_retiring_dialog") {
      // Dialog 30 is settled with an extVC dismissing above it; close(30) defers in dismissEpochs
      // while vc30.isBeingDismissed == false. When extVC finishes dismissing, modalPresenter()
      // MUST skip retiring vc30 instead of presenting modalA on top of retiring vc30.
      registerSheet(30)
      d.refresh(replaced: [], animated: false)
      d.show(30, animated: false)
      _ = await waitUntil {
        d.controllers[30]?.viewIfLoaded?.window != nil
          && d.controllers[30]?.isBeingPresented == false
      }
      guard let vc30 = d.controllers[30] else {
        check(false, "modal_skips_retiring_dialog: missing vc30")
        writeReport(failures: failures)
        return
      }
      let extVC = UIViewController()
      extVC.view.backgroundColor = .systemBackground
      extVC.modalPresentationStyle = .pageSheet
      vc30.present(extVC, animated: false)
      _ = await waitUntil {
        extVC.presentingViewController === vc30 && extVC.viewIfLoaded?.window != nil
          && !extVC.isBeingPresented && extVC.transitionCoordinator == nil
      }
      await drain()

      var presentedModalOnRetiringDialog = false
      withAnimationsEnabled {
        vc30.dismiss(animated: true) {
          install([home, modalA], animate: true)
          if vc30.presentedViewController != nil
            || host.modals.navigation[150]?.presentingViewController === vc30
          {
            presentedModalOnRetiringDialog = true
          }
        }
      }
      check(
        extVC.isBeingDismissed && !vc30.isBeingDismissed,
        "modal_skips_retiring_dialog: expected extVC dismissing while vc30 is not"
      )
      d.close(30)
      check(
        d.isRetiring(vc30) && !vc30.isBeingDismissed && vc30.presentingViewController === rootVC,
        "modal_skips_retiring_dialog: expected vc30 retiring in dismissEpochs while extVC dismisses"
      )
      let settled = await waitUntil(timeoutMs: 3500) {
        vc30.presentingViewController == nil && !d.isRetiring(vc30)
          && host.modals.navigation[150]?.presentingViewController === rootVC
          && host.modals.navigation[150]?.transitionCoordinator == nil
      }
      await drain()
      check(
        !presentedModalOnRetiringDialog,
        "modal_skips_retiring_dialog: modalPresenter() walked onto retiring dialog vc30 and presented modalA on top"
      )
      check(
        settled && vc30.presentingViewController == nil
          && host.modals.navigation[150]?.presentingViewController === rootVC,
        "modal_skips_retiring_dialog: modalA failed to settle on rootVC after retiring dialog vc30 dismissed"
      )
      install([home], animate: false)
      _ = await waitUntil { rootVC.presentedViewController == nil }
      if rootVC.presentedViewController != nil {
        rootVC.dismiss(animated: false)
        _ = await waitUntil { rootVC.presentedViewController == nil }
      }
      await drain()
    }

    if shouldRun("dialog_skips_retiring_modal") {
      // Modal navA is settled with an extVC dismissing above it; retiring modalA puts navA in
      // modals.retiring while navA.isBeingDismissed == false. When extVC finishes dismissing,
      // DialogHost.owner() MUST skip retiring navA instead of presenting dialog 32 on top of navA.
      registerSheet(32)
      d.refresh(replaced: [], animated: false)
      install([home, modalA], animate: false)
      _ = await waitUntil {
        host.modals.navigation[150]?.viewIfLoaded?.window != nil
          && host.modals.navigation[150]?.isBeingPresented == false
          && host.modals.navigation[150]?.transitionCoordinator == nil
      }
      guard let navA = host.modals.navigation[150] else {
        check(false, "dialog_skips_retiring_modal: missing navA")
        writeReport(failures: failures)
        return
      }
      let extVC = UIViewController()
      extVC.view.backgroundColor = .systemBackground
      extVC.modalPresentationStyle = .pageSheet
      navA.present(extVC, animated: false)
      _ = await waitUntil {
        extVC.presentingViewController === navA && extVC.viewIfLoaded?.window != nil
          && !extVC.isBeingPresented && extVC.transitionCoordinator == nil
      }
      await drain()

      var presentedDialogOnRetiringModal = false
      withAnimationsEnabled {
        navA.dismiss(animated: true) {
          d.show(32, animated: true)
          if navA.presentedViewController != nil
            || d.controllers[32]?.presentingViewController === navA
          {
            presentedDialogOnRetiringModal = true
          }
        }
      }
      check(
        extVC.isBeingDismissed && !navA.isBeingDismissed,
        "dialog_skips_retiring_modal: expected extVC dismissing while navA is not"
      )
      install([home], animate: true)
      check(
        host.modals.isRetiring(navA) && !navA.isBeingDismissed
          && navA.presentingViewController === rootVC,
        "dialog_skips_retiring_modal: expected navA in modals.retiring while extVC dismisses"
      )
      let settled = await waitUntil(timeoutMs: 3500) {
        navA.presentingViewController == nil && !host.modals.isRetiring(navA)
          && d.controllers[32]?.presentingViewController === rootVC
          && d.controllers[32]?.transitionCoordinator == nil
      }
      await drain()
      check(
        !presentedDialogOnRetiringModal,
        "dialog_skips_retiring_modal: DialogHost.owner() walked onto retiring modal navA and presented dialog 32 on top"
      )
      check(
        settled && navA.presentingViewController == nil
          && d.controllers[32]?.presentingViewController === rootVC,
        "dialog_skips_retiring_modal: dialog 32 failed to settle on rootVC after retiring modal navA dismissed"
      )
      d.close(32)
      _ = await waitUntil { rootVC.presentedViewController == nil }
      if rootVC.presentedViewController != nil {
        rootVC.dismiss(animated: false)
        _ = await waitUntil { rootVC.presentedViewController == nil }
      }
      await drain()
    }

    if shouldRun("dialog_skips_displaced_modal") {
      // 1. Reorder [A] -> [B, A] while extVC is dismissing above navA: navA is displaced (not
      //    retired!). DialogHost.owner() MUST treat displaced navA as retiring so dialog 34 does
      //    not mount on doomed navA, and wakes up to mount cleanly once [B, A] re-presents.
      registerSheet(34)
      registerSheet(35)
      d.refresh(replaced: [], animated: false)
      install([home, modalA], animate: false)
      _ = await waitUntil {
        host.modals.navigation[150]?.viewIfLoaded?.window != nil
          && host.modals.navigation[150]?.isBeingPresented == false
          && host.modals.navigation[150]?.transitionCoordinator == nil
      }
      guard let navA = host.modals.navigation[150] else {
        check(false, "dialog_skips_displaced_modal: missing navA")
        writeReport(failures: failures)
        return
      }
      let extVC = UIViewController()
      extVC.view.backgroundColor = .systemBackground
      extVC.modalPresentationStyle = .pageSheet
      navA.present(extVC, animated: false)
      _ = await waitUntil {
        extVC.presentingViewController === navA && extVC.viewIfLoaded?.window != nil
          && !extVC.isBeingPresented && extVC.transitionCoordinator == nil
      }
      await drain()

      var mountedDialogOnDisplacedA = false
      withAnimationsEnabled {
        navA.dismiss(animated: true) {
          d.show(34, animated: true)
          if navA.presentedViewController != nil
            || d.controllers[34]?.presentingViewController === navA
          {
            mountedDialogOnDisplacedA = true
          }
        }
      }
      check(
        extVC.isBeingDismissed && !navA.isBeingDismissed,
        "dialog_skips_displaced_modal: expected extVC dismissing while navA is not"
      )
      install([home, modalB, modalA], animate: true)
      check(
        host.modals.isRetiring(navA) && !navA.isBeingDismissed,
        "dialog_skips_displaced_modal: displaced navA was invisible to ModalChain.isRetiring"
      )
      let settled1 = await waitUntil(timeoutMs: 4500) {
        if navA.presentedViewController === d.controllers[34] {
          mountedDialogOnDisplacedA = true
        }
        guard navA.presentingViewController == nil, !host.modals.isRetiring(navA),
          let navB = host.modals.navigation[160], let newNavA = host.modals.navigation[150],
          newNavA !== navA
        else { return false }
        return navB.presentingViewController === rootVC
          && newNavA.presentingViewController === navB
          && d.controllers[34]?.presentingViewController === newNavA
          && d.controllers[34]?.transitionCoordinator == nil
          && d.controllers[34]?.viewIfLoaded?.window != nil
      }
      await drain()
      check(
        !mountedDialogOnDisplacedA,
        "dialog_skips_displaced_modal: DialogHost.owner() mounted dialog 34 on doomed displaced navA"
      )
      check(
        settled1 && navA.presentingViewController == nil
          && d.controllers[34]?.presentingViewController === host.modals.navigation[150]
          && host.modals.navigation[150] !== navA,
        "dialog_skips_displaced_modal: dialog 34 failed to wake and settle on reordered [B, A]"
      )
      d.close(34)
      _ = await waitUntil { d.controllers[34]?.presentingViewController == nil }
      install([home], animate: false)
      _ = await waitUntil { rootVC.presentedViewController == nil }
      if rootVC.presentedViewController != nil {
        rootVC.dismiss(animated: false)
        _ = await waitUntil { rootVC.presentedViewController == nil }
      }
      await drain()

      // 2. Reorder [A] -> [B, A] while navA.isBeingPresented == true + queued dialog 35:
      //    dialog 35 must never mount on doomed navA and must settle on re-presented [B, A].
      install([home, modalA], animate: true)
      guard let navA2 = host.modals.navigation[150] else {
        check(false, "dialog_skips_displaced_modal: missing navA2")
        writeReport(failures: failures)
        return
      }
      try? await Task.sleep(nanoseconds: 50_000_000)
      check(
        navA2.isBeingPresented,
        "dialog_skips_displaced_modal: expected navA2.isBeingPresented == true"
      )
      install([home, modalB, modalA], animate: true)
      check(
        host.modals.isRetiring(navA2),
        "dialog_skips_displaced_modal: mid-present displaced navA2 invisible to ModalChain.isRetiring"
      )
      d.show(35, animated: true)
      var mounted35OnDisplacedA2 = false
      let settled2 = await waitUntil(timeoutMs: 4500) {
        if d.controllers[35]?.presentingViewController === navA2 {
          mounted35OnDisplacedA2 = true
        }
        guard navA2.presentingViewController == nil, !host.modals.isRetiring(navA2),
          let navB2 = host.modals.navigation[160], let newNavA2 = host.modals.navigation[150],
          newNavA2 !== navA2
        else { return false }
        return navB2.presentingViewController === rootVC
          && newNavA2.presentingViewController === navB2
          && d.controllers[35]?.presentingViewController === newNavA2
          && d.controllers[35]?.transitionCoordinator == nil
          && d.controllers[35]?.viewIfLoaded?.window != nil
      }
      await drain()
      check(
        !mounted35OnDisplacedA2,
        "dialog_skips_displaced_modal: DialogHost.owner() mounted dialog 35 on doomed mid-present displaced navA2"
      )
      check(
        settled2 && navA2.presentingViewController == nil
          && d.controllers[35]?.presentingViewController === host.modals.navigation[150],
        "dialog_skips_displaced_modal: dialog 35 failed to settle on reordered [B, A] after mid-present displace"
      )
      d.close(35)
      _ = await waitUntil { d.controllers[35]?.presentingViewController == nil }
      install([home], animate: false)
      _ = await waitUntil { rootVC.presentedViewController == nil }
      if rootVC.presentedViewController != nil {
        rootVC.dismiss(animated: false)
        _ = await waitUntil { rootVC.presentedViewController == nil }
      }
      await drain()
    }

    if shouldRun("modal_retire_with_child_dialog_retire") {
      // Modal A hosts dialogs [41, 42, 43]. When ModalChain.retire starts animated dismissal of
      // navA and the same revision retires dialog 41 (keeping 42, 43 active), DialogHost.refresh
      // MUST NOT misclassify ModalChain's dismissal as an in-flight DialogHost.close: it must emit
      // [43, 42, 41] cleanly and never stash 41 in deferredCloseTargets.
      for id: UInt32 in [41, 42, 43, 44, 45] { registerSheet(id) }
      d.refresh(replaced: [], animated: false)
      install([home, modalA], animate: false)
      _ = await waitUntil {
        host.modals.navigation[150]?.viewIfLoaded?.window != nil
          && host.modals.navigation[150]?.isBeingPresented == false
          && host.modals.navigation[150]?.transitionCoordinator == nil
      }
      guard let navA = host.modals.navigation[150] else {
        check(false, "modal_retire_with_child_dialog_retire: missing navA")
        writeReport(failures: failures)
        return
      }
      for id: UInt32 in [41, 42, 43] {
        d.show(id, animated: false)
        _ = await waitUntil {
          d.controllers[id]?.viewIfLoaded?.window != nil
            && d.controllers[id]?.isBeingPresented == false
        }
      }
      check(
        d.controllers[41]?.presentingViewController === navA,
        "modal_retire_with_child_dialog_retire: expected dialog 41 mounted on navA"
      )
      host.events.removeAll()
      install([home], animate: true)
      check(
        navA.isBeingDismissed && d.controllers[41]?.isBeingDismissed == true
          && d.controllers[42]?.isBeingDismissed == true
          && d.controllers[43]?.isBeingDismissed == true,
        "modal_retire_with_child_dialog_retire: expected navA and child dialogs dismissing via ModalChain"
      )
      s.all.removeAll { $0 == 41 }
      UIView.performWithoutAnimation { d.refresh(replaced: [], animated: true) }
      let settled = await waitUntil(timeoutMs: 3500) {
        navA.presentingViewController == nil && rootVC.presentedViewController == nil && !d.moving
      }
      await drain()
      let closes = host.events.filter { $0.1 == .close }.map(\.0)
      check(
        settled && closes == [43, 42, 41],
        "modal_retire_with_child_dialog_retire: ModalChain dismissal misclassified as DialogHost.close (expected [43, 42, 41], got \(closes))"
      )
      // Verify no stale deferredCloseTargets leak into a subsequent cascading close.
      host.events.removeAll()
      for id: UInt32 in [44, 45] {
        d.show(id, animated: false)
        _ = await waitUntil {
          d.controllers[id]?.viewIfLoaded?.window != nil
            && d.controllers[id]?.isBeingPresented == false
        }
      }
      d.close(44)
      _ = await waitUntil(timeoutMs: 3500) {
        rootVC.presentedViewController == nil && !d.moving
      }
      await drain()
      let followUpCloses = host.events.filter { $0.1 == .close }.map(\.0)
      check(
        followUpCloses == [45, 44],
        "modal_retire_with_child_dialog_retire: follow-up cascading close polluted by leaked deferredCloseTargets (got \(followUpCloses))"
      )
      s.all.removeAll { [42, 43, 44, 45].contains($0) }
      d.refresh(replaced: [], animated: false)
    }

    if shouldRun("fullscreen_retire_dialog_preserves_pending_animated") {
      // rootVC -> navM1(.fullScreen) -> vc36(dialog) detaches host.window (nil).
      // close(36) starts animated dismissal; while vc36 dismisses, a revision retires M1 and queues
      // M2 with animatePush: true. When vc36 finishes dismissing, presentWaitingModals() MUST NOT
      // see activeTransitionView == nil and clobber modals.pendingAnimated to false: M2 must
      // present with animated: true once navM1 finishes dismissing.
      let modalFullM1 = ExactSceneEntry(
        visit: 170, node: 170, outlet: 100, order: 1,
        presentation: ScenePresentation.fullscreen.rawValue, route: 17, modal_group: 170)
      let modalM2 = ExactSceneEntry(
        visit: 180, node: 180, outlet: 100, order: 2,
        presentation: ScenePresentation.sheet.rawValue, route: 18, modal_group: 180)
      registerSheet(36)
      d.refresh(replaced: [], animated: false)
      install([home, modalFullM1], animate: false)
      _ = await waitUntil {
        host.modals.navigation[170]?.viewIfLoaded?.window != nil
          && host.modals.navigation[170]?.isBeingPresented == false
          && host.modals.navigation[170]?.transitionCoordinator == nil
      }
      guard let navM1 = host.modals.navigation[170] else {
        check(false, "fullscreen_retire_dialog_preserves_pending_animated: missing navM1")
        writeReport(failures: failures)
        return
      }
      await drain()
      check(
        host.window == nil,
        "fullscreen_retire_dialog_preserves_pending_animated: expected .fullScreen navM1 to detach host.window"
      )
      d.show(36, animated: false)
      _ = await waitUntil {
        d.controllers[36]?.presentingViewController === navM1
          && d.controllers[36]?.viewIfLoaded?.window != nil
          && d.controllers[36]?.isBeingPresented == false
      }
      guard let vc36 = d.controllers[36] else {
        check(false, "fullscreen_retire_dialog_preserves_pending_animated: missing vc36")
        writeReport(failures: failures)
        return
      }
      rootVC.presentedAnimatedFlags.removeAll()
      d.close(36)
      check(
        vc36.isBeingDismissed,
        "fullscreen_retire_dialog_preserves_pending_animated: expected vc36 dismissing"
      )
      install([home, modalM2], animate: true)
      check(
        host.modals.order.isEmpty && host.modals.isRetiring(navM1) && host.modals.pendingAnimated,
        "fullscreen_retire_dialog_preserves_pending_animated: expected navM1 retiring with pendingAnimated == true"
      )
      var pendingAnimatedClobbered = false
      let settled = await waitUntil(timeoutMs: 4500) {
        if host.modals.navigation[180] == nil && !host.modals.pendingAnimated {
          pendingAnimatedClobbered = true
        }
        return navM1.presentingViewController == nil && vc36.presentingViewController == nil
          && host.modals.navigation[180]?.presentingViewController === rootVC
          && host.modals.navigation[180]?.transitionCoordinator == nil
      }
      await drain()
      let navM2Animated = host.modals.navigation[180].flatMap {
        rootVC.presentedAnimatedFlags[ObjectIdentifier($0)]
      }
      check(
        !pendingAnimatedClobbered,
        "fullscreen_retire_dialog_preserves_pending_animated: presentWaitingModals() clobbered modals.pendingAnimated to false while .fullScreen navM1 was retiring"
      )
      check(
        settled && navM2Animated == true,
        "fullscreen_retire_dialog_preserves_pending_animated: M2 snapped in without animation after retiring .fullScreen navM1 (animated=\(String(describing: navM2Animated)))"
      )

      // Also verify direct stall with activeTransitionView == nil does not downgrade pendingAnimated.
      install([home], animate: false)
      _ = await waitUntil { rootVC.presentedViewController == nil }
      await drain()
      let blocker = UIViewController()
      blocker.view.backgroundColor = .systemBackground
      blocker.modalPresentationStyle = .pageSheet
      rootVC.present(blocker, animated: false)
      _ = await waitUntil {
        blocker.presentingViewController === rootVC && blocker.viewIfLoaded?.window != nil
          && !blocker.isBeingPresented && blocker.transitionCoordinator == nil
      }
      await drain()
      withAnimationsEnabled { rootVC.dismiss(animated: true) }
      check(
        blocker.isBeingDismissed,
        "fullscreen_retire_dialog_preserves_pending_animated: expected blocker dismissing for nil-view stall"
      )
      host.isHidden = true
      s.header.whole = 0
      s.entries = [home, modalM2]
      host.entryByNode = Dictionary(uniqueKeysWithValues: s.entries.map { ($0.node, $0) })
      host.modals.pendingAnimated = true
      host.presentWaitingModals()
      let keptAfterHiddenStall = host.modals.pendingAnimated
      host.isHidden = false
      check(
        keptAfterHiddenStall,
        "fullscreen_retire_dialog_preserves_pending_animated: presentWaitingModals() downgraded modals.pendingAnimated to false when activeTransitionView == nil"
      )
      _ = await waitUntil { blocker.presentingViewController == nil }
      install([home], animate: false)
      _ = await waitUntil { rootVC.presentedViewController == nil }
      s.all.removeAll { $0 == 36 }
      d.refresh(replaced: [], animated: false)
      await drain()
    }

    _ = window
    writeReport(failures: failures)
  }
}

@MainActor func layoutSearchPanes(_ host: SessionView) {}
@MainActor func searchSidebar(_ host: SessionView, _ outlet: UInt32, _ frame: CGRect) -> CGRect {
  frame
}
