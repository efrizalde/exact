import Foundation
import UIKit

enum SceneTable: UInt32 {
  case dialog = 1
  case dialogpart = 2
  case invocation = 3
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

func exact_snapshot_side_text(
  _ raw: UnsafeRawPointer?, _ table: UInt32, _ id: UInt64, _ count: UnsafeMutablePointer<Int>?
) -> UnsafePointer<UInt8>? {
  count?.pointee = 0
  return nil
}
func exact_session_native_decision(
  _ session: UnsafeMutableRawPointer?, _ out: UnsafeMutablePointer<ExactSceneNativeDecision>?
) -> Bool {
  guard let session, let out else { return false }
  let bridge = Unmanaged<DialogCommandBridge>.fromOpaque(session).takeUnretainedValue()
  guard let decision = bridge.nextDecision else { return false }
  bridge.nextDecision = nil
  out.pointee = decision
  return true
}
func stringBytes(_ read: (UnsafeMutablePointer<Int>) -> UnsafePointer<UInt8>?) -> String {
  "Dialog"
}

final class DialogCommandBridge {
  var queued: [(UInt32, Bool)] = []
  var stacks: [[UInt32]] = []
  var nextDecision: ExactSceneNativeDecision?
}

func takeDialogCommands(
  _ session: UnsafeMutableRawPointer,
  _ ack: UnsafeMutablePointer<ExactSceneAcknowledgement>,
  _ ctx: UnsafeMutableRawPointer?,
  _ recv: @convention(c) (UnsafeMutableRawPointer?, UInt32, Bool) -> Void
) -> Bool {
  let bridge = Unmanaged<DialogCommandBridge>.fromOpaque(session).takeUnretainedValue()
  let items = bridge.queued
  bridge.queued.removeAll()
  for (node, opens) in items { recv(ctx, node, opens) }
  return true
}

func publishDialogStack(
  _ session: UnsafeMutableRawPointer, _ ptr: UnsafePointer<UInt32>?, _ count: Int
) {
  let bridge = Unmanaged<DialogCommandBridge>.fromOpaque(session).takeUnretainedValue()
  if let ptr, count > 0 {
    bridge.stacks.append(Array(UnsafeBufferPointer(start: ptr, count: count)))
  } else {
    bridge.stacks.append([])
  }
}

final class SceneContent: UIView { weak var host: SessionView? }

final class Snapshot {
  let raw = UnsafeMutableRawPointer.allocate(byteCount: 1, alignment: 1)
  deinit { raw.deallocate() }
  var header = ExactSceneHeader()
  var all: [UInt32] = []
  var dialogs: [UInt32: ExactSceneDialog] = [:]
  var parts: [UInt32: ExactSceneDialogPart] = [:]
  var invocations: [UInt32: ExactSceneInvocation] = [:]
  var nodes: [UInt32: ExactSceneNode] = [:]
  var names: [UInt32: String] = [:]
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
    }
  }
}

final class SessionView: UIView {
  var session: UnsafeMutableRawPointer?
  var snapshot: Snapshot? = Snapshot()
  var views: [UInt32: UIView] = [:]
  var departingLayers = Set<CALayer>()
  var events: [(UInt32, SceneNativeEvent)] = []
  lazy var dialogues = DialogHost(self)
  func worked(_ kind: String, _ id: UInt32) {}
  func refuse(_ msg: String) {}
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
    let bridge = DialogCommandBridge()
    host.session = Unmanaged.passRetained(bridge).toOpaque()
    rootVC.view = host
    window.rootViewController = rootVC
    window.makeKeyAndVisible()
    self.window = window

    let onlyCase = CommandLine.arguments.first(where: { $0.hasPrefix("--only=") })?
      .replacingOccurrences(of: "--only=", with: "")
    let shouldRun: (String) -> Bool = { name in onlyCase == nil || onlyCase == name }

    DispatchQueue.main.asyncAfter(deadline: .now() + 0.15) {
      Task { @MainActor in
        await Self.runChecks(
          window: window, rootVC: rootVC, host: host, bridge: bridge, shouldRun: shouldRun)
      }
    }
  }

  static func writeReport(failures: [String]) {
    let dir = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
    let out = dir.appendingPathComponent("dialog-races.json")
    let data = try! JSONSerialization.data(withJSONObject: ["failures": failures])
    try! data.write(to: out, options: .atomic)
  }

  static func runChecks(
    window: UIWindow, rootVC: GuardedPresenterVC, host: SessionView,
    bridge: DialogCommandBridge, shouldRun: (String) -> Bool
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

    let s = host.snapshot!
    let d = host.dialogues

    func registerSheet(_ id: UInt32, kind: UInt32 = 1) {
      s.dialogs[id] = ExactSceneDialog(node: id, kind: kind, commanded: 1, closedby: 1)
      s.nodes[id] = ExactSceneNode(
        node: id, generation: 1, kind: SceneKind.box.rawValue, flags: 0, width: 320, height: 240)
      if !s.all.contains(id) { s.all.append(id) }
    }
    func waitShown(_ id: UInt32) async {
      _ = await waitUntil {
        d.controllers[id]?.viewIfLoaded?.window != nil
          && d.controllers[id]?.isBeingPresented == false
      }
    }
    func clearRoot() async {
      if rootVC.presentedViewController != nil {
        rootVC.dismiss(animated: false)
        _ = await waitUntil { rootVC.presentedViewController == nil }
      }
      await drain()
    }

    if shouldRun("retain_content") {
      registerSheet(10, kind: 1)
      registerSheet(99, kind: 0)
      d.refresh(replaced: [], animated: false)
      UIView.performWithoutAnimation { d.show(10, animated: true) }
      guard let sheetVC = d.controllers[10] else {
        check(false, "retain_content: missing sheet controller 10")
        writeReport(failures: failures)
        return
      }
      check(
        sheetVC.transitionCoordinator?.isAnimated == true,
        "DialogHost sheet show(animated: true) did not animate"
      )
      _ = await waitUntil {
        sheetVC.viewIfLoaded?.window != nil && sheetVC.transitionCoordinator == nil
          && !sheetVC.isBeingPresented
      }

      check(d.coversAccessibility(of: rootVC), "The open sheet must hide its presenter")
      let originalHeight = sheetVC.view.bounds.height
      d.close(10)
      let closed = await waitUntil {
        sheetVC.presentingViewController == nil && sheetVC.transitionCoordinator == nil
      }
      check(closed, "The sheet must finish closing before it reopens")
      // UIKit can clear the modal flag on dismissal when accessibility is active.
      sheetVC.view.accessibilityViewIsModal = false
      d.show(10, animated: false)
      await waitShown(10)
      check(
        abs(sheetVC.view.bounds.height - originalHeight) < 1,
        "Reopening a sheet must restore its content height")
      check(d.coversAccessibility(of: rootVC), "The reopened sheet must hide its presenter")

      for growth: CGFloat in [80, 0] {
        s.nodes[10]!.height = Float(240 + growth)
        d.refresh(replaced: [], reframed: [10], animated: false)
        let resized = await waitUntil {
          abs(sheetVC.view.bounds.height - originalHeight - growth) < 1
        }
        check(resized, "An open sheet must follow a change of \(growth) points in content height")
      }

      let childView = UILabel(frame: CGRect(x: 12, y: 12, width: 100, height: 24))
      childView.text = "Dialog content"
      sheetVC.view.addSubview(childView)
      let childLayer = CALayer()
      childLayer.frame = CGRect(x: 12, y: 40, width: 80, height: 12)
      sheetVC.view.layer.addSublayer(childLayer)

      // Synchronous dismiss must NOT retain layers.
      s.all.removeAll { $0 == 10 }
      retainDepartingDialogLayers(host, replaced: [], animated: false)
      check(
        host.departingLayers.isEmpty,
        "synchronous dialog dismiss retained departingLayers unexpectedly")

      // Animated dismiss MUST retain sheet content layer via unified departingLayers,
      // keep childView and childLayer attached while dismissing, and clean up after completion!
      retainDepartingDialogLayers(host, replaced: [], animated: true)
      check(
        host.departingLayers.contains(sheetVC.view.layer),
        "departing DialogHost sheet root layer not collected into departingLayers"
      )
      let keptView = host.retireNavigationView(childView)
      if !keptView { childView.removeFromSuperview() }
      let keptLayer = host.keepsDepartingAttachment(childLayer)
      if !keptLayer { childLayer.removeFromSuperlayer() }
      check(keptView, "retireNavigationView did not retain departing DialogHost child view")
      check(keptLayer, "keepsDepartingAttachment did not retain departing DialogHost child layer")

      UIView.performWithoutAnimation { d.refresh(replaced: [], animated: true) }
      host.departingLayers.removeAll()

      check(
        sheetVC.isBeingDismissed && sheetVC.transitionCoordinator?.isAnimated == true,
        "DialogHost sheet refresh(animated: true) did not animate dismissal"
      )
      check(
        childView.superview === sheetVC.view,
        "departing DialogHost child view detached before animated dismissal finished"
      )
      check(
        childLayer.superlayer === sheetVC.view.layer,
        "departing DialogHost child layer detached before animated dismissal finished"
      )

      let dismissed = await waitUntil {
        sheetVC.presentingViewController == nil && sheetVC.transitionCoordinator == nil
      }
      await drain()
      check(dismissed && d.controllers[10] == nil, "departing DialogHost sheet failed to settle")
      check(
        childView.superview == nil && childLayer.superlayer == nil,
        "departing DialogHost child view/layer were not cleaned up after dismissal completed"
      )

      // Alert (kind == 0) must NOT retain departingLayers.
      d.show(99, animated: false)
      _ = await waitUntil { d.controllers[99]?.viewIfLoaded?.window != nil }
      s.all.removeAll { $0 == 99 }
      retainDepartingDialogLayers(host, replaced: [], animated: true)
      check(host.departingLayers.isEmpty, "UIAlertController must not enter departingLayers")
      d.refresh(replaced: [], animated: false)
      _ = await waitUntil { rootVC.presentedViewController == nil }
      await drain()
    }

    if shouldRun("present_dismiss_race") {
      registerSheet(11, kind: 1)
      registerSheet(12, kind: 1)
      d.refresh(replaced: [], animated: false)

      // 1. Single dialog: show(11, animated: true), IMMEDIATELY retire/dismiss while
      //    isBeingPresented == true, and show(12, animated: true). Neither zombie nor deadlock!
      rootVC.dismissCalledDuringPresent = 0
      UIView.performWithoutAnimation { d.show(11, animated: true) }
      guard let vc11 = d.controllers[11] else {
        check(false, "present_dismiss_race: missing vc11")
        writeReport(failures: failures)
        return
      }
      try? await Task.sleep(nanoseconds: 50_000_000)
      check(vc11.isBeingPresented, "present_dismiss_race: expected vc11.isBeingPresented == true")
      s.all.removeAll { $0 == 11 }
      UIView.performWithoutAnimation { d.refresh(replaced: [], animated: true) }
      d.show(12, animated: true)
      let nextPresented = await waitUntil(timeoutMs: 3000) {
        vc11.presentingViewController == nil
          && d.controllers[12]?.presentingViewController === rootVC
          && d.controllers[12]?.transitionCoordinator == nil
      }
      await drain()
      check(
        rootVC.dismissCalledDuringPresent == 0,
        "DialogHost rapid present-then-dismiss called dismiss() while isBeingPresented == true"
      )
      check(
        nextPresented && vc11.presentingViewController == nil,
        "DialogHost rapid present-then-dismiss left zombie dialog 11"
      )
      check(
        d.controllers[12]?.presentingViewController === rootVC,
        "DialogHost rapid present-then-dismiss deadlocked subsequent dialog 12"
      )
      d.close(12)
      _ = await waitUntil { rootVC.presentedViewController == nil }
      await drain()

      // 2. Cascading: settle 11, open 12 on top (isBeingPresented == true), immediately close(11).
      registerSheet(11, kind: 1)
      d.refresh(replaced: [], animated: false)
      d.show(11, animated: false)
      _ = await waitUntil {
        d.controllers[11]?.viewIfLoaded?.window != nil
          && d.controllers[11]?.isBeingPresented == false
      }
      host.events.removeAll()
      bridge.stacks.removeAll()
      rootVC.dismissCalledDuringPresent = 0
      UIView.performWithoutAnimation { d.show(12, animated: true) }
      try? await Task.sleep(nanoseconds: 50_000_000)
      check(
        d.controllers[12]?.isBeingPresented == true, "cascading: expected vc12.isBeingPresented")
      d.close(11)
      let cascaded = await waitUntil(timeoutMs: 3000) {
        d.controllers[11]?.presentingViewController == nil
          && d.controllers[12]?.presentingViewController == nil
          && rootVC.presentedViewController == nil
          && host.events.filter({ $0.1 == .close }).map(\.0) == [12, 11]
      }
      await drain()
      check(
        rootVC.dismissCalledDuringPresent == 0 && cascaded && bridge.stacks.last == [],
        "DialogHost cascading close during child presentation failed (dismissDuringPresent=\(rootVC.dismissCalledDuringPresent), events=\(host.events), stacks=\(bridge.stacks))"
      )
    }

    if shouldRun("close_toggle_races") {
      registerSheet(13, kind: 1)
      registerSheet(14, kind: 1)
      registerSheet(15, kind: 1)
      registerSheet(16, kind: 1)
      registerSheet(17, kind: 1)
      registerSheet(18, kind: 3)
      s.nodes[200] = ExactSceneNode(
        node: 200, generation: 1, kind: SceneKind.button.rawValue, flags: 0, width: 80, height: 40)
      s.invocations[200] = ExactSceneInvocation(target: 15, command: 6)
      let popoverInvokerView = UIView(frame: CGRect(x: 40, y: 80, width: 44, height: 44))
      host.addSubview(popoverInvokerView)
      host.views[201] = popoverInvokerView
      s.nodes[201] = ExactSceneNode(
        node: 201, generation: 1, kind: SceneKind.button.rawValue, flags: 0, width: 44, height: 44)
      s.invocations[201] = ExactSceneInvocation(target: 18, command: 6)
      d.refresh(replaced: [], animated: false)

      // 1. close -> show(14 queued) -> close(14) must cancel stale pendingShows[14].
      d.show(13, animated: false)
      await waitShown(13)
      d.close(13)
      check(d.controllers[13]?.isBeingDismissed == true, "expected 13 to be dismissing")
      d.show(14, animated: true)
      d.close(14)
      _ = await waitUntil { d.controllers[13]?.presentingViewController == nil && !d.moving }
      try? await Task.sleep(nanoseconds: 200_000_000)
      await drain()
      check(
        d.controllers[14]?.presentingViewController == nil && rootVC.presentedViewController == nil,
        "DialogHost.close failed to cancel stale pendingShows entry for dialog 14"
      )
      if d.controllers[14]?.presentingViewController != nil {
        d.close(14)
        _ = await waitUntil { rootVC.presentedViewController == nil }
      }

      // 2. Toggle (command 6) during isBeingDismissed must reopen cleanly instead of no-op close.
      d.show(15, animated: false)
      await waitShown(15)
      d.close(15)
      check(d.controllers[15]?.isBeingDismissed == true, "expected 15 to be dismissing")
      _ = d.activate(200)
      let reopened = await waitUntil(timeoutMs: 3000) {
        d.controllers[15]?.presentingViewController === rootVC
          && d.controllers[15]?.transitionCoordinator == nil
      }
      await drain()
      check(
        reopened,
        "DialogHost toggle (command 6) during isBeingDismissed failed to reopen dialog 15"
      )
      d.close(15)
      _ = await waitUntil { rootVC.presentedViewController == nil }
      await drain()

      // 2b. Repeated toggle (close -> toggle -> toggle) during dismissal must stay CLOSED on sheet (kind=1).
      d.show(15, animated: false)
      await waitShown(15)
      d.close(15)
      check(d.controllers[15]?.isBeingDismissed == true, "expected 15 dismissing for double toggle")
      _ = d.activate(200)
      _ = d.activate(200)
      _ = await waitUntil { d.controllers[15]?.presentingViewController == nil && !d.moving }
      try? await Task.sleep(nanoseconds: 200_000_000)
      await drain()
      check(
        d.controllers[15]?.presentingViewController == nil && rootVC.presentedViewController == nil,
        "DialogHost close -> toggle -> toggle during sheet dismissal reopened instead of staying closed"
      )
      if d.controllers[15]?.presentingViewController != nil {
        d.close(15)
        _ = await waitUntil { rootVC.presentedViewController == nil }
      }

      // 2c. Repeated toggle (close -> toggle -> toggle) during dismissal must stay CLOSED on popover (kind=3).
      d.show(18, invoker: 201, animated: false)
      await waitShown(18)
      d.close(18)
      check(
        d.controllers[18]?.isBeingDismissed == true,
        "expected popover 18 dismissing for double toggle")
      _ = d.activate(201)
      _ = d.activate(201)
      _ = await waitUntil { d.controllers[18]?.presentingViewController == nil && !d.moving }
      try? await Task.sleep(nanoseconds: 200_000_000)
      await drain()
      check(
        d.controllers[18]?.presentingViewController == nil && rootVC.presentedViewController == nil,
        "DialogHost close -> toggle -> toggle during popover dismissal reopened instead of staying closed"
      )
      if d.controllers[18]?.presentingViewController != nil {
        d.close(18)
        _ = await waitUntil { rootVC.presentedViewController == nil }
      }
      popoverInvokerView.removeFromSuperview()
      host.views.removeValue(forKey: 201)

      // 3. requestClose / acknowledge(Close) during cascading animated dismissal must not duplicate Close.
      d.show(16, animated: false)
      await waitShown(16)
      d.show(17, animated: false)
      await waitShown(17)
      host.events.removeAll()
      d.close(16)
      check(d.controllers[16]?.isBeingDismissed == true, "expected cascading 16 to be dismissing")
      d.requestClose(16)
      d.requestClose(17)
      check(d.pending == nil, "requestClose started while dialog isBeingDismissed")
      var ack = ExactSceneAcknowledgement()
      bridge.queued = [(16, false), (17, false)]
      _ = d.acknowledge(host.session!, &ack)
      let settled = await waitUntil(timeoutMs: 3000) {
        d.controllers[16]?.presentingViewController == nil
          && d.controllers[17]?.presentingViewController == nil
          && rootVC.presentedViewController == nil
      }
      await drain()
      let closes = host.events.filter { $0.1 == .close }.map(\.0)
      check(
        settled && closes == [17, 16],
        "cascading close delivered duplicate or missing Close events: \(closes)"
      )

      // 4. acknowledge(ShowModal) during in-flight cascading dismissal must queue pendingShows and reopen.
      d.show(16, animated: false)
      await waitShown(16)
      d.show(17, animated: false)
      await waitShown(17)
      d.close(16)
      check(
        d.controllers[16]?.isBeingDismissed == true,
        "expected cascading 16 to be dismissing before ShowModal"
      )
      var ackShow = ExactSceneAcknowledgement()
      bridge.queued = [(16, true)]
      _ = d.acknowledge(host.session!, &ackShow)
      let reopenedAfterCascade = await waitUntil(timeoutMs: 3000) {
        d.controllers[16]?.presentingViewController === rootVC
          && d.controllers[16]?.transitionCoordinator == nil
          && d.controllers[17]?.presentingViewController == nil
      }
      await drain()
      check(
        reopenedAfterCascade,
        "DialogHost.acknowledge ShowModal during cascading dismissal was dropped instead of reopening"
      )
      d.close(16)
      _ = await waitUntil { rootVC.presentedViewController == nil }
      await drain()

      // 5. acknowledge(ShowModal 14) queued behind dismissing 13 -> acknowledge(Close 14) stays CLOSED.
      d.show(13, animated: false)
      await waitShown(13)
      d.close(13)
      check(
        d.controllers[13]?.isBeingDismissed == true, "expected 13 dismissing before ack Close(14)")
      var ackQueue14 = ExactSceneAcknowledgement()
      bridge.queued = [(14, true)]
      _ = d.acknowledge(host.session!, &ackQueue14)
      var ackCancel14 = ExactSceneAcknowledgement()
      bridge.queued = [(14, false)]
      _ = d.acknowledge(host.session!, &ackCancel14)
      _ = await waitUntil { d.controllers[13]?.presentingViewController == nil && !d.moving }
      try? await Task.sleep(nanoseconds: 200_000_000)
      await drain()
      check(
        d.controllers[14]?.presentingViewController == nil && rootVC.presentedViewController == nil,
        "DialogHost.acknowledge Close(14) failed to cancel queued ShowModal(14)"
      )
      if d.controllers[14]?.presentingViewController != nil {
        d.close(14)
        _ = await waitUntil { rootVC.presentedViewController == nil }
      }

      // 6. Close(16) -> acknowledge(ShowModal 16) -> acknowledge(Close 16) during cascading dismissal stays CLOSED.
      d.show(16, animated: false)
      await waitShown(16)
      d.show(17, animated: false)
      await waitShown(17)
      d.close(16)
      check(
        d.controllers[16]?.isBeingDismissed == true,
        "expected cascading 16 dismissing before ShowModal->Close"
      )
      var ackShow16 = ExactSceneAcknowledgement()
      bridge.queued = [(16, true)]
      _ = d.acknowledge(host.session!, &ackShow16)
      var ackClose16 = ExactSceneAcknowledgement()
      bridge.queued = [(16, false)]
      _ = d.acknowledge(host.session!, &ackClose16)
      _ = await waitUntil(timeoutMs: 3000) {
        d.controllers[16]?.presentingViewController == nil
          && d.controllers[17]?.presentingViewController == nil && !d.moving
      }
      try? await Task.sleep(nanoseconds: 200_000_000)
      await drain()
      check(
        d.controllers[16]?.presentingViewController == nil
          && d.controllers[17]?.presentingViewController == nil
          && rootVC.presentedViewController == nil,
        "DialogHost.acknowledge Close(16) during cascading dismissal failed to cancel queued ShowModal(16)"
      )
      if rootVC.presentedViewController != nil {
        d.close(16)
        _ = await waitUntil { rootVC.presentedViewController == nil }
      }

      // 7. Duplicate close(14) during isBeingPresented followed by show(14) must not dismiss re-shown 14.
      UIView.performWithoutAnimation { d.show(14, animated: true) }
      try? await Task.sleep(nanoseconds: 50_000_000)
      check(d.controllers[14]?.isBeingPresented == true, "expected 14 presenting before dup close")
      d.close(14)
      d.close(14)
      d.show(14, animated: true)
      let reshownAfterDupClose = await waitUntil(timeoutMs: 3000) {
        d.controllers[14]?.presentingViewController === rootVC
          && d.controllers[14]?.transitionCoordinator == nil
          && d.controllers[14]?.isBeingPresented == false
      }
      try? await Task.sleep(nanoseconds: 200_000_000)
      await drain()
      check(
        reshownAfterDupClose && d.controllers[14]?.presentingViewController === rootVC,
        "duplicate close(14) retry dismissed freshly re-shown controller"
      )
      d.close(14)
      _ = await waitUntil { rootVC.presentedViewController == nil }
      await drain()

      // 8. UIView.performWithoutAnimation suppression on show() must survive async retry.
      d.show(13, animated: false)
      await waitShown(13)
      d.close(13)
      check(
        d.controllers[13]?.isBeingDismissed == true,
        "expected 13 dismissing before suppressed retry")
      UIView.performWithoutAnimation { d.show(14) }
      var sawRetryAnimated = false
      let retryPresented = await waitUntil(timeoutMs: 3000) {
        if d.controllers[14]?.transitionCoordinator?.isAnimated == true {
          sawRetryAnimated = true
        }
        return d.controllers[14]?.presentingViewController === rootVC
          && d.controllers[14]?.transitionCoordinator == nil
      }
      await drain()
      check(
        retryPresented && !sawRetryAnimated,
        "UIView.performWithoutAnimation suppression did not survive DialogHost.show async retry"
      )
      d.close(14)
      _ = await waitUntil { rootVC.presentedViewController == nil }
      await drain()
    }

    if shouldRun("deferred_cascade_reopen") {
      // ShowModal, toggle (command 6), and show() during deferred cascading close() (where
      // dismissEpochs is active while isBeingDismissed == false) must queue and reopen cleanly.
      registerSheet(22, kind: 1)
      registerSheet(23, kind: 1)
      s.nodes[202] = ExactSceneNode(
        node: 202, generation: 1, kind: SceneKind.button.rawValue, flags: 0, width: 80, height: 40)
      s.invocations[202] = ExactSceneInvocation(target: 22, command: 6)
      d.refresh(replaced: [], animated: false)

      for mode in ["ack_show", "toggle", "direct_show"] {
        d.show(22, animated: false)
        await waitShown(22)
        UIView.performWithoutAnimation { d.show(23, animated: true) }
        try? await Task.sleep(nanoseconds: 50_000_000)
        check(
          d.controllers[23]?.isBeingPresented == true,
          "deferred_cascade_\(mode): expected vc23.isBeingPresented == true"
        )
        d.close(22)
        check(
          d.controllers[22]?.isBeingDismissed == false
            && d.controllers[22]?.presentingViewController === rootVC,
          "deferred_cascade_\(mode): expected vc22 deferred in dismissEpochs with isBeingDismissed == false"
        )
        switch mode {
        case "ack_show":
          var ackDeferred = ExactSceneAcknowledgement()
          bridge.queued = [(22, true)]
          _ = d.acknowledge(host.session!, &ackDeferred)
        case "toggle":
          _ = d.activate(202)
        default:
          d.show(22, animated: true)
        }
        let reopenedDeferred = await waitUntil(timeoutMs: 3500) {
          d.controllers[22]?.presentingViewController === rootVC
            && d.controllers[23]?.presentingViewController == nil
            && d.controllers[22]?.transitionCoordinator == nil
            && d.controllers[22]?.isBeingPresented == false
            && !d.moving
        }
        try? await Task.sleep(nanoseconds: 150_000_000)
        await drain()
        check(
          reopenedDeferred && d.controllers[22]?.presentingViewController === rootVC
            && d.controllers[23]?.presentingViewController == nil,
          "deferred cascading close dropped \(mode) while dismissEpochs active and isBeingDismissed == false"
        )
        if rootVC.presentedViewController != nil {
          d.close(22)
          _ = await waitUntil(timeoutMs: 3000) { rootVC.presentedViewController == nil }
          await clearRoot()
        }
      }
    }

    if shouldRun("close_retire_during_present") {
      // 1. show(19, animated: true) -> close(19) during isBeingPresented -> remove 19 + refresh()
      //    + show(20, animated: true): 19 must dismiss cleanly (no zombie!), retained content
      //    must clear, close event must not duplicate, and closing 20 must not expose 19.
      registerSheet(19, kind: 1)
      registerSheet(20, kind: 1)
      d.refresh(replaced: [], animated: false)

      host.events.removeAll()
      rootVC.dismissCalledDuringPresent = 0
      UIView.performWithoutAnimation { d.show(19, animated: true) }
      guard let vc19 = d.controllers[19] else {
        check(false, "close_retire_during_present: missing vc19")
        writeReport(failures: failures)
        return
      }
      let departingLabel = UILabel(frame: CGRect(x: 8, y: 8, width: 80, height: 20))
      departingLabel.text = "Retiring"
      vc19.view.addSubview(departingLabel)
      try? await Task.sleep(nanoseconds: 50_000_000)
      check(
        vc19.isBeingPresented,
        "close_retire_during_present: expected vc19.isBeingPresented == true"
      )

      d.close(19)
      s.all.removeAll { $0 == 19 }
      UIView.performWithoutAnimation { d.refresh(replaced: [], animated: true) }
      d.show(20, animated: true)

      let settled = await waitUntil(timeoutMs: 3000) {
        vc19.presentingViewController == nil
          && d.controllers[20]?.presentingViewController === rootVC
          && d.controllers[20]?.transitionCoordinator == nil
          && d.controllers[20]?.isBeingPresented == false
      }
      await drain()
      check(
        rootVC.dismissCalledDuringPresent == 0,
        "close_retire_during_present: called dismiss() while isBeingPresented == true"
      )
      check(
        settled && vc19.presentingViewController == nil && d.controllers[19] == nil,
        "close_retire_during_present: close + refresh during isBeingPresented left zombie dialog 19"
      )
      check(
        d.controllers[20]?.presentingViewController === rootVC,
        "close_retire_during_present: dialog 20 was not presented directly on rootVC"
      )
      check(
        departingLabel.superview == nil,
        "close_retire_during_present: retired dialog 19 content was not cleared after dismissal"
      )
      let close19Count = host.events.filter { $0.0 == 19 && $0.1 == .close }.count
      check(
        close19Count == 1,
        "close_retire_during_present: expected exactly 1 close event for 19, got \(close19Count)"
      )

      // Closing dialog 20 must leave rootVC clear and NOT expose zombie dialog 19 underneath.
      d.close(20)
      let closedAll = await waitUntil(timeoutMs: 3000) {
        d.controllers[20]?.presentingViewController == nil && rootVC.presentedViewController == nil
      }
      await drain()
      check(
        closedAll && rootVC.presentedViewController == nil && vc19.presentingViewController == nil,
        "close_retire_during_present: closing dialog 20 exposed zombie dialog 19"
      )
      if rootVC.presentedViewController != nil {
        rootVC.dismiss(animated: false)
        _ = await waitUntil { rootVC.presentedViewController == nil }
      }

      // 2. Same race when show(20) is queued BEFORE refresh() retires 19: owner() must not walk
      //    onto dismissing vc19b and present vc20 on top of retiring vc19b.
      registerSheet(19, kind: 1)
      d.refresh(replaced: [], animated: false)
      rootVC.dismissCalledDuringPresent = 0
      UIView.performWithoutAnimation { d.show(19, animated: true) }
      guard let vc19b = d.controllers[19] else {
        check(false, "close_retire_during_present: missing vc19b")
        writeReport(failures: failures)
        return
      }
      try? await Task.sleep(nanoseconds: 50_000_000)
      check(
        vc19b.isBeingPresented,
        "close_retire_during_present: expected vc19b.isBeingPresented == true"
      )
      d.close(19)
      d.show(20, animated: true)
      s.all.removeAll { $0 == 19 }
      UIView.performWithoutAnimation { d.refresh(replaced: [], animated: true) }
      let settled2 = await waitUntil(timeoutMs: 3000) {
        vc19b.presentingViewController == nil
          && d.controllers[20]?.presentingViewController === rootVC
          && d.controllers[20]?.transitionCoordinator == nil
          && d.controllers[20]?.isBeingPresented == false
      }
      await drain()
      check(
        settled2 && vc19b.presentingViewController == nil
          && d.controllers[20]?.presentingViewController === rootVC,
        "close_retire_during_present: show(20) before refresh() walked onto retiring vc19b or left zombie"
      )
      d.close(20)
      _ = await waitUntil(timeoutMs: 3000) { rootVC.presentedViewController == nil }
      await clearRoot()
    }

    if shouldRun("retire_during_inflight_close") {
      // 1. rootVC -> 16 -> 17: close(17) starts animated dismissal, then refresh() retires 16
      //    while keeping 17 active. Child 17 must NOT lose .close or reportStack().
      registerSheet(16, kind: 1)
      registerSheet(17, kind: 1)
      d.refresh(replaced: [], animated: false)
      d.show(16, animated: false)
      await waitShown(16)
      d.show(17, animated: false)
      await waitShown(17)
      guard let vc16 = d.controllers[16], let vc17 = d.controllers[17] else {
        check(false, "retire_during_inflight_close: missing vc16/vc17")
        writeReport(failures: failures)
        return
      }
      host.events.removeAll()
      bridge.stacks.removeAll()
      d.close(17)
      check(
        vc17.isBeingDismissed && !vc16.isBeingDismissed,
        "retire_during_inflight_close: expected vc17 dismissing and vc16 not dismissing"
      )
      s.all.removeAll { $0 == 16 }
      UIView.performWithoutAnimation { d.refresh(replaced: [], animated: true) }
      let settled1 = await waitUntil(timeoutMs: 3500) {
        vc16.presentingViewController == nil && vc17.presentingViewController == nil
          && rootVC.presentedViewController == nil && !d.moving
      }
      await drain()
      let close17Count = host.events.filter { $0.0 == 17 && $0.1 == .close }.count
      let close16Count = host.events.filter { $0.0 == 16 && $0.1 == .close }.count
      let closeOrder1 = host.events.filter { $0.1 == .close }.map(\.0)
      check(
        settled1 && close17Count == 1,
        "retire_during_inflight_close: close(17) + retire(16) lost Close event for child 17 (count=\(close17Count), events=\(host.events))"
      )
      check(
        close16Count == 1 && closeOrder1 == [17, 16],
        "retire_during_inflight_close: close(17) + retire(16) expected Close order [17, 16], got \(closeOrder1)"
      )
      check(
        !bridge.stacks.isEmpty && bridge.stacks.last == [],
        "retire_during_inflight_close: close(17) + retire(16) lost reportStack() publication (stacks=\(bridge.stacks))"
      )
      s.all.removeAll { $0 == 17 }
      d.refresh(replaced: [], animated: false)

      // 2. rootVC -> 26 -> 27: close(26) starts cascading animated dismissal, then refresh()
      //    retires 26 while keeping 27 active. Child 27 must NOT lose .close or reportStack().
      registerSheet(26, kind: 1)
      registerSheet(27, kind: 1)
      d.refresh(replaced: [], animated: false)
      d.show(26, animated: false)
      await waitShown(26)
      d.show(27, animated: false)
      await waitShown(27)
      guard let vc26 = d.controllers[26], let vc27 = d.controllers[27] else {
        check(false, "retire_during_inflight_close: missing vc26/vc27")
        writeReport(failures: failures)
        return
      }
      host.events.removeAll()
      bridge.stacks.removeAll()
      d.close(26)
      check(
        vc26.isBeingDismissed,
        "retire_during_inflight_close: expected vc26 dismissing during cascading close(26)"
      )
      s.all.removeAll { $0 == 26 }
      UIView.performWithoutAnimation { d.refresh(replaced: [], animated: true) }
      let settled2 = await waitUntil(timeoutMs: 3500) {
        vc26.presentingViewController == nil && vc27.presentingViewController == nil
          && rootVC.presentedViewController == nil && !d.moving
      }
      await drain()
      let close27Count = host.events.filter { $0.0 == 27 && $0.1 == .close }.count
      let close26Count = host.events.filter { $0.0 == 26 && $0.1 == .close }.count
      let closeOrder2 = host.events.filter { $0.1 == .close }.map(\.0)
      check(
        settled2 && close27Count == 1,
        "retire_during_inflight_close: close(26) + retire(26) lost Close event for child 27 (count=\(close27Count), events=\(host.events))"
      )
      check(
        close26Count == 1 && closeOrder2 == [27, 26],
        "retire_during_inflight_close: close(26) + retire(26) expected Close order [27, 26], got \(closeOrder2)"
      )
      check(
        !bridge.stacks.isEmpty && bridge.stacks.last == [],
        "retire_during_inflight_close: close(26) + retire(26) lost reportStack() publication (stacks=\(bridge.stacks))"
      )
      s.all.removeAll { $0 == 27 }
      d.refresh(replaced: [], animated: false)

      // 3. rootVC -> 26 -> 27 -> 28: close(28) starts dismissal, then refresh() retires 26
      //    while keeping 27 and 28 active. Close events MUST emit strictly top-down [28, 27, 26].
      registerSheet(26, kind: 1)
      registerSheet(27, kind: 1)
      registerSheet(28, kind: 1)
      d.refresh(replaced: [], animated: false)
      for id: UInt32 in [26, 27, 28] {
        d.show(id, animated: false)
        await waitShown(id)
      }
      host.events.removeAll()
      bridge.stacks.removeAll()
      d.close(28)
      check(
        d.controllers[28]?.isBeingDismissed == true,
        "retire_during_inflight_close: expected vc28 dismissing in [26, 27, 28]"
      )
      s.all.removeAll { $0 == 26 }
      UIView.performWithoutAnimation { d.refresh(replaced: [], animated: true) }
      let settled3 = await waitUntil(timeoutMs: 3500) {
        rootVC.presentedViewController == nil && !d.moving
          && host.events.filter({ $0.1 == .close }).count >= 3
      }
      await drain()
      let closeOrder3 = host.events.filter { $0.1 == .close }.map(\.0)
      check(
        settled3 && closeOrder3 == [28, 27, 26] && bridge.stacks.last == [],
        "retire_during_inflight_close: [26, 27, 28] close(28) + retire(26) expected [28, 27, 26], got \(closeOrder3) (stacks=\(bridge.stacks))"
      )
      s.all.removeAll { $0 == 27 || $0 == 28 }
      d.refresh(replaced: [], animated: false)
    }

    if shouldRun("dispose_retiring_during_present") {
      // show(21) -> close(21) -> refresh() retires 21 during isBeingPresented -> dispose():
      // vc21 must still be dismissed cleanly once presentation settles (no visible zombie!).
      registerSheet(21, kind: 1)
      d.refresh(replaced: [], animated: false)
      rootVC.dismissCalledDuringPresent = 0
      UIView.performWithoutAnimation { d.show(21, animated: true) }
      guard let vc21 = d.controllers[21] else {
        check(false, "dispose_retiring_during_present: missing vc21")
        writeReport(failures: failures)
        return
      }
      try? await Task.sleep(nanoseconds: 50_000_000)
      check(
        vc21.isBeingPresented,
        "dispose_retiring_during_present: expected vc21.isBeingPresented == true"
      )
      d.close(21)
      s.all.removeAll { $0 == 21 }
      UIView.performWithoutAnimation { d.refresh(replaced: [], animated: true) }
      check(
        d.controllers[21] == nil && vc21.presentingViewController === rootVC,
        "dispose_retiring_during_present: expected vc21 retired from controllers while still presenting"
      )
      d.dispose()
      let dismissed = await waitUntil(timeoutMs: 3000) {
        vc21.presentingViewController == nil && rootVC.presentedViewController == nil
      }
      try? await Task.sleep(nanoseconds: 150_000_000)
      await drain()
      check(
        rootVC.dismissCalledDuringPresent == 0,
        "dispose_retiring_during_present: dispose() called dismiss() while isBeingPresented == true"
      )
      check(
        dismissed && vc21.presentingViewController == nil && rootVC.presentedViewController == nil,
        "dispose_retiring_during_present: dispose() after show -> close -> retire during present left zombie dialog 21"
      )
      await clearRoot()
    }

    if shouldRun("pending_shows_fifo") {
      // Queueing [41, 42, 43, 44, 45] while 40 is dismissing MUST preserve strict FIFO stack
      // order in both synchronous and animated retries instead of random Dictionary.keys order.
      for id: UInt32 in [40, 41, 42, 43, 44, 45] { registerSheet(id, kind: 1) }
      d.refresh(replaced: [], animated: false)

      // 1. Batch of 5 synchronous ShowModal commands queued behind animated close(40).
      d.show(40, animated: false)
      await waitShown(40)
      bridge.stacks.removeAll()
      d.close(40)
      check(
        d.controllers[40]?.isBeingDismissed == true, "pending_shows_fifo: expected 40 dismissing")
      UIView.performWithoutAnimation {
        var ack = ExactSceneAcknowledgement()
        bridge.queued = [(41, true), (42, true), (43, true), (44, true), (45, true)]
        _ = d.acknowledge(host.session!, &ack)
      }
      func presentedTags() -> [UInt32] {
        guard let first = rootVC.presentedViewController else { return [] }
        return sequence(first: first, next: \.presentedViewController).map { UInt32($0.view.tag) }
      }
      let settledSync = await waitUntil(timeoutMs: 3500) {
        presentedTags().count == 5 && !d.moving
      }
      await drain()
      let syncChain = presentedTags()
      check(
        settledSync && syncChain == [41, 42, 43, 44, 45]
          && bridge.stacks.last == [41, 42, 43, 44, 45],
        "pending_shows_fifo: sync queued shows lost FIFO order (chain=\(syncChain), stack=\(bridge.stacks.last ?? []))"
      )
      if let bottom = syncChain.first {
        d.close(bottom)
        _ = await waitUntil(timeoutMs: 3000) { rootVC.presentedViewController == nil }
      }
      await clearRoot()

      // 2. Animated queued shows [41, 42, 43, 44] behind animated close(40).
      d.show(40, animated: false)
      await waitShown(40)
      bridge.stacks.removeAll()
      d.close(40)
      for id: UInt32 in [41, 42, 43, 44] { d.show(id, animated: true) }
      let settledAnim = await waitUntil(timeoutMs: 4500) {
        presentedTags().count == 4 && !d.moving
      }
      await drain()
      let animChain = presentedTags()
      check(
        settledAnim && animChain == [41, 42, 43, 44] && bridge.stacks.last == [41, 42, 43, 44],
        "pending_shows_fifo: animated queued shows lost FIFO order (chain=\(animChain), stack=\(bridge.stacks.last ?? []))"
      )
      if let bottom = animChain.first {
        d.close(bottom)
        _ = await waitUntil(timeoutMs: 3000) { rootVC.presentedViewController == nil }
      }
      await clearRoot()
    }

    if shouldRun("reentrant_cascading_close") {
      // Double close(50) and activate(command=2, target=50) during in-flight animated cascading
      // dismissal [50 -> 51] must NOT fall through to the single-dialog path, steal presented[50],
      // duplicate reportStack(), or invert [51, 50] into [50, 51].
      registerSheet(50, kind: 1)
      registerSheet(51, kind: 1)
      s.nodes[205] = ExactSceneNode(
        node: 205, generation: 1, kind: SceneKind.button.rawValue, flags: 0, width: 80, height: 40)
      s.invocations[205] = ExactSceneInvocation(target: 50, command: 2)
      d.refresh(replaced: [], animated: false)
      d.show(50, animated: false)
      await waitShown(50)
      d.show(51, animated: false)
      await waitShown(51)
      host.events.removeAll()
      bridge.stacks.removeAll()

      d.close(50)
      check(
        d.controllers[50]?.isBeingDismissed == true,
        "reentrant_cascading_close: expected vc50 dismissing on first close(50)"
      )
      d.close(50)
      _ = d.activate(205)
      d.close(51)

      let settled = await waitUntil(timeoutMs: 3000) {
        d.controllers[50]?.presentingViewController == nil
          && d.controllers[51]?.presentingViewController == nil
          && rootVC.presentedViewController == nil && !d.moving
      }
      await drain()
      let closes = host.events.filter { $0.1 == .close }.map(\.0)
      check(
        settled && closes == [51, 50],
        "reentrant_cascading_close: duplicate close on [50 -> 51] corrupted Close order (expected [51, 50], got \(closes))"
      )
      check(
        bridge.stacks == [[]],
        "reentrant_cascading_close: duplicate close on [50 -> 51] duplicated reportStack() (stacks=\(bridge.stacks))"
      )
    }

    if shouldRun("pending_shows_no_queue_jump") {
      // Queueing [55, 56] behind an animated dismissal and calling show(57) directly inside
      // UIKit's dismissal completion callback (BEFORE dispatched retryPendingShows() runs) MUST
      // present [55, 56, 57] in FIFO order, never jumping 57 ahead to [57, 55, 56].
      for id: UInt32 in [55, 56, 57] { registerSheet(id, kind: 1) }
      d.refresh(replaced: [], animated: false)
      func presentedTags() -> [UInt32] {
        guard let first = rootVC.presentedViewController else { return [] }
        return sequence(first: first, next: \.presentedViewController).map { UInt32($0.view.tag) }
      }
      for animatedMode in [false, true] {
        let blocker = UIViewController()
        blocker.view.backgroundColor = .systemBackground
        blocker.modalPresentationStyle = .pageSheet
        rootVC.present(blocker, animated: false)
        _ = await waitUntil {
          blocker.presentingViewController === rootVC && blocker.viewIfLoaded?.window != nil
            && !blocker.isBeingPresented && blocker.transitionCoordinator == nil
        }
        await drain()
        bridge.stacks.removeAll()
        withAnimationsEnabled {
          rootVC.dismiss(animated: true) {
            // Fires synchronously on UIKit transition completion BEFORE async retryPendingShows().
            d.show(57, animated: animatedMode)
          }
        }
        check(
          blocker.isBeingDismissed,
          "pending_shows_no_queue_jump(\(animatedMode)): expected blocker dismissing"
        )
        d.show(55, animated: animatedMode)
        d.show(56, animated: animatedMode)
        let settled = await waitUntil(timeoutMs: 4500) {
          presentedTags().count == 3 && !d.moving
        }
        await drain()
        let chain = presentedTags()
        check(
          settled && chain == [55, 56, 57] && bridge.stacks.last == [55, 56, 57],
          "pending_shows_no_queue_jump(\(animatedMode)): fresh show(57) jumped FIFO queue (chain=\(chain), stack=\(bridge.stacks.last ?? []))"
        )
        if let bottom = chain.first {
          d.close(bottom)
          _ = await waitUntil(timeoutMs: 3000) { rootVC.presentedViewController == nil }
        }
        await clearRoot()
      }
    }

    if shouldRun("retire_parent_keeps_cascade_guard") {
      // 1. Present [61, 62, 63], close(61) starts animated cascade, refresh() retires 61 while
      //    dismissing, then close(62) runs immediately and on a posted turn before 61 finishes:
      //    dismissEpochs[61] must survive removeController(61) so close(62) stays guarded and
      //    Close emits [63, 62, 61] with a single empty reportStack().
      for id: UInt32 in [61, 62, 63] { registerSheet(id, kind: 1) }
      d.refresh(replaced: [], animated: false)
      for id: UInt32 in [61, 62, 63] {
        d.show(id, animated: false)
        await waitShown(id)
      }
      host.events.removeAll()
      bridge.stacks.removeAll()
      d.close(61)
      check(
        d.controllers[61]?.isBeingDismissed == true,
        "retire_parent_keeps_cascade_guard: expected vc61 dismissing"
      )
      s.all.removeAll { $0 == 61 }
      UIView.performWithoutAnimation { d.refresh(replaced: [], animated: true) }
      d.close(62)
      DispatchQueue.main.async { d.close(62) }
      let settled1 = await waitUntil(timeoutMs: 3500) {
        rootVC.presentedViewController == nil && !d.moving
          && host.events.filter({ $0.1 == .close }).count >= 3
      }
      await drain()
      let closes1 = host.events.filter { $0.1 == .close }.map(\.0)
      check(
        settled1 && closes1 == [63, 62, 61],
        "retire_parent_keeps_cascade_guard: close(62) after parent retirement corrupted Close order (expected [63, 62, 61], got \(closes1))"
      )
      check(
        bridge.stacks == [[]],
        "retire_parent_keeps_cascade_guard: close(62) after parent retirement duplicated reportStack() (stacks=\(bridge.stacks))"
      )
      s.all.removeAll { $0 == 62 || $0 == 63 }
      d.refresh(replaced: [], animated: false)

      // 2. Retiring 61 then retiring 62 in a second refresh() while 61's cascade is still
      //    in flight must still see 61's dismissEpochs and emit [63, 62, 61].
      for id: UInt32 in [61, 62, 63] { registerSheet(id, kind: 1) }
      d.refresh(replaced: [], animated: false)
      for id: UInt32 in [61, 62, 63] {
        d.show(id, animated: false)
        await waitShown(id)
      }
      host.events.removeAll()
      bridge.stacks.removeAll()
      d.close(61)
      s.all.removeAll { $0 == 61 }
      UIView.performWithoutAnimation { d.refresh(replaced: [], animated: true) }
      s.all.removeAll { $0 == 62 }
      UIView.performWithoutAnimation { d.refresh(replaced: [], animated: true) }
      check(
        host.events.isEmpty,
        "retire_parent_keeps_cascade_guard: sequential retire(61)+retire(62) prematurely fired Close before dismissal settled (events=\(host.events))"
      )
      let settled2 = await waitUntil(timeoutMs: 3500) {
        rootVC.presentedViewController == nil && !d.moving
          && host.events.filter({ $0.1 == .close }).count >= 3
      }
      await drain()
      let closes2 = host.events.filter { $0.1 == .close }.map(\.0)
      check(
        settled2 && closes2 == [63, 62, 61] && bridge.stacks == [[]],
        "retire_parent_keeps_cascade_guard: sequential retire(61)+retire(62) corrupted Close/stacks (closes=\(closes2), stacks=\(bridge.stacks))"
      )
      s.all.removeAll { $0 == 63 }
      d.refresh(replaced: [], animated: false)
    }

    func presentTriple(_ ids: [UInt32]) async {
      for id in ids { registerSheet(id, kind: 1) }
      d.refresh(replaced: [], animated: false)
      for id in ids {
        d.show(id, animated: false)
        _ = await waitUntil {
          d.controllers[id]?.viewIfLoaded?.window != nil
            && d.controllers[id]?.isBeingPresented == false
            && d.controllers[id]?.transitionCoordinator == nil
        }
      }
      await drain()
      host.events.removeAll()
      bridge.stacks.removeAll()
    }

    if shouldRun("pending_middle_request_cascade_order") {
      // 1. Present [71, 72, 73], requestClose(72) pending, retire 71 before decision completes:
      //    completeRequest MUST flush 73 above 72 before posting 72, then flush 71 -> [73, 72, 71].
      await presentTriple([71, 72, 73])
      d.requestClose(72)
      s.all.removeAll { $0 == 71 }
      d.refresh(replaced: [], animated: false)
      let settled1 = await waitUntil(timeoutMs: 3000) {
        rootVC.presentedViewController == nil && !d.moving
          && host.events.filter({ $0.1 == .close }).count >= 3
      }
      await drain()
      let closes1 = host.events.filter { $0.1 == .close }.map(\.0)
      check(
        settled1 && closes1 == [73, 72, 71],
        "pending_middle_request_cascade_order: pending middle request reversed cascading Close order (expected [73, 72, 71], got \(closes1))"
      )
      s.all.removeAll { $0 == 72 || $0 == 73 }
      d.refresh(replaced: [], animated: false)

      // 2. Present [71, 72, 73], requestClose(72) pending, retire 71 then retire 72 before
      //    completeRequest runs: clearPending(72) must flush 73 above 72, retire 72, then flush 71
      //    -> [73, 72, 71] instead of [73, 71, 72].
      await presentTriple([71, 72, 73])
      d.requestClose(72)
      s.all.removeAll { $0 == 71 }
      d.refresh(replaced: [], animated: false)
      s.all.removeAll { $0 == 72 }
      d.refresh(replaced: [], animated: false)
      let settled2 = await waitUntil(timeoutMs: 3000) {
        rootVC.presentedViewController == nil && !d.moving
          && host.events.filter({ $0.1 == .close }).count >= 3
      }
      await drain()
      let closes2 = host.events.filter { $0.1 == .close }.map(\.0)
      check(
        settled2 && closes2 == [73, 72, 71],
        "pending_middle_request_cascade_order: retiring pending middle dialog reversed Close order (expected [73, 72, 71], got \(closes2))"
      )
      s.all.removeAll { $0 == 73 }
      d.refresh(replaced: [], animated: false)
    }

    if shouldRun("pending_middle_inflight_upper_close") {
      // Scenarios A-E: [71, 72, 73], requestClose(72), ack Close(73|71|72) dismissing animated,
      // then retire(71) [and optionally retire(72)]: must emit [73, 72, 71] and single [[]].
      for (label, closeId, alsoRetire72) in [
        ("A", UInt32(73), false), ("B", UInt32(73), true), ("C", UInt32(71), false),
        ("D", UInt32(71), true), ("E", UInt32(72), false),
      ] {
        await presentTriple([71, 72, 73])
        d.requestClose(72)
        bridge.queued = [(closeId, false)]
        var ack = ExactSceneAcknowledgement()
        _ = d.acknowledge(host.session!, &ack)
        check(
          d.controllers[closeId]?.isBeingDismissed == true,
          "pending_middle_inflight_upper_close: expected vc\(closeId) dismissing (Scenario \(label))"
        )
        s.all.removeAll { $0 == 71 }
        UIView.performWithoutAnimation { d.refresh(replaced: [], animated: true) }
        if alsoRetire72 {
          s.all.removeAll { $0 == 72 }
          UIView.performWithoutAnimation { d.refresh(replaced: [], animated: true) }
        }
        let settled = await waitUntil(timeoutMs: 4000) {
          rootVC.presentedViewController == nil && !d.moving
            && host.events.filter({ $0.1 == .close }).count >= 3
        }
        await drain()
        let closes = host.events.filter { $0.1 == .close }.map(\.0)
        check(
          settled && closes == [73, 72, 71],
          "pending_middle_inflight_upper_close: Scenario \(label) Close order broken (expected [73, 72, 71], got \(closes))"
        )
        check(
          bridge.stacks == [[]],
          "pending_middle_inflight_upper_close: Scenario \(label) expected single empty stack publication (stacks=\(bridge.stacks))"
        )
        s.all.removeAll { $0 == 72 || $0 == 73 }
        d.refresh(replaced: [], animated: false)
        await clearRoot()
      }

      // Scenario F: non-cascading .afterPostedTurn close (e.g. alert dismissed by UIKit before action)
      // records its barrierSeq and defers a lower .immediate close so Close emits [75, 74].
      await presentTriple([74, 75])
      d.controllers[75]?.presentingViewController?.dismiss(animated: false)
      _ = await waitUntil {
        d.controllers[75]?.presentingViewController == nil
          && d.controllers[74]?.presentedViewController == nil
      }
      d.close(75, timing: .afterPostedTurn)
      UIView.performWithoutAnimation { d.close(74, timing: .immediate) }
      let settledF = await waitUntil(timeoutMs: 3000) {
        rootVC.presentedViewController == nil && host.events.filter({ $0.1 == .close }).count >= 2
      }
      await drain()
      let closesF = host.events.filter { $0.1 == .close }.map(\.0)
      check(
        settledF && closesF == [75, 74],
        "pending_middle_inflight_upper_close: Scenario F non-cascading posted close overtaken by immediate lower close (expected [75, 74], got \(closesF))"
      )
      s.all.removeAll { $0 == 74 || $0 == 75 }
      d.refresh(replaced: [], animated: false)
    }

    _ = window
    writeReport(failures: failures)
  }
}
