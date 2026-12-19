import Foundation
import UIKit

enum SceneTable: UInt32 {
  case chrome = 1
  case chromeitem = 2
  case covered = 3
  case tabbar = 4
  case tabbaritem = 5
}

enum SceneRole: UInt32 {
  case none = 0
  case button = 1
  case list, listitem, group
}
enum SceneKind: UInt32 { case button, field }

struct ExactSceneEntry {
  var visit: UInt64
  var node: UInt32
  var outlet: UInt32
  var presented_stack: UInt32 = 1
  var column: UInt32
}

@MainActor func barMenu(_ host: SessionView, _ id: UInt32, _ item: UIBarButtonItem) -> UIMenu? {
  nil
}

struct ExactSceneChrome {
  var node: UInt32
  var bar: UInt32
  var mode: UInt32
  var large: UInt32
  var scroll: UInt32
  var header: UInt32
  var back: UInt32
  var title_weight: UInt32 = 0
  var subtitle: UInt32 = 0
}

struct ExactSceneChromeItem {
  var node: UInt32
  var route: UInt32
  var header: UInt32
  var ordinal: UInt32
  var flags: UInt32
}

struct ExactSceneCovered {
  var node: UInt32
  var whole: UInt32
}

struct ExactSceneTabBar {
  var node: UInt32
  var outlet: UInt32
  var accessory: UInt32
  var hidden: UInt32
  var selected_index: UInt32
  var minimize: UInt32 = 0
  var count: UInt32
}

struct ExactSceneTabBarItem {
  var node: UInt32
  var bar: UInt32
  var ordinal: UInt32
  var flags: UInt32
}

enum SceneFlag { static let disabled: UInt32 = 2 }
struct ExactSceneNode {
  var flags: UInt32 = 0
  var kind = SceneKind.button.rawValue
  var node: UInt32
  var generation: UInt32
}

typealias ExactIdentifierReceive =
  @convention(c) (
    UnsafeMutableRawPointer?, UInt32, UInt32, UnsafePointer<UInt8>?, Int
  ) -> Void

func exact_session_identifiers(
  _ session: UnsafeMutableRawPointer?,
  _ cursor: OpaquePointer?,
  _ context: UnsafeMutableRawPointer?,
  _ receive: ExactIdentifierReceive
) -> OpaquePointer? {
  receive(context, 70, 70, nil, 0)
  return cursor
}

final class TextStore {
  var texts: [UInt64: String] = [:]
  var buffer = NSData()
}

func exact_snapshot_side_text(
  _ raw: UnsafeMutableRawPointer, _ table: UInt32, _ key: UInt64,
  _ count: UnsafeMutablePointer<Int>
) -> UnsafePointer<UInt8>? {
  let store = Unmanaged<TextStore>.fromOpaque(raw).takeUnretainedValue()
  let combined = (UInt64(table) << 32) | key
  guard let s = store.texts[combined] else {
    count.pointee = 0
    return nil
  }
  store.buffer = Data(s.utf8) as NSData
  count.pointee = store.buffer.length
  return store.buffer.bytes.assumingMemoryBound(to: UInt8.self)
}

func stringBytes(_ read: (UnsafeMutablePointer<Int>) -> UnsafePointer<UInt8>?) -> String {
  var count = 0
  guard let ptr = read(&count), count > 0 else { return "" }
  return String(decoding: UnsafeBufferPointer(start: ptr, count: count), as: UTF8.self)
}

final class Snapshot {
  func text(_ id: UInt32) -> String { "" }
  let store = TextStore()
  var raw: UnsafeMutableRawPointer { Unmanaged.passUnretained(store).toOpaque() }
  var chromes: [UInt32: ExactSceneChrome] = [:]
  var chromeItems: [UInt32: ExactSceneChromeItem] = [:]
  var covered: [UInt32: ExactSceneCovered] = [:]
  var tabBars: [UInt32: ExactSceneTabBar] = [:]
  var tabBarItems: [UInt32: ExactSceneTabBarItem] = [:]
  var kids: [UInt32: [UInt32]] = [:]
  var nodes: [UInt32: ExactSceneNode] = [:]
  var all: [UInt32] { Array(nodes.keys).sorted() }

  func row<T>(_ id: UInt32, _ table: SceneTable) -> T? {
    switch table {
    case .chrome: return chromes[id] as? T
    case .chromeitem: return chromeItems[id] as? T
    case .covered: return covered[id] as? T
    case .tabbar: return tabBars[id] as? T
    case .tabbaritem: return tabBarItems[id] as? T
    }
  }
  func children(_ id: UInt32) -> [UInt32] { kids[id] ?? [] }
  func node(_ id: UInt32) -> ExactSceneNode? { nodes[id] }
  func parent(_ id: UInt32) -> Int32 { -1 }
  func role(_ id: UInt32) -> SceneRole { .button }
  func acceptsTarget(_ node: UInt32, generation: UInt32) -> Bool { true }
}

@MainActor
final class SessionView: UIView {
  var snapshot: Snapshot?
  var testIdentifiers = TestIdentifiers()
  private var stack: [UInt64: UIViewController] = [:]
  var stackReads = 0
  var controllers: [UInt64: UIViewController] {
    get {
      stackReads += 1
      return stack
    }
    set { stack = newValue }
  }
  var navigation: [UInt32: UINavigationController] = [:]
  var acknowledgement: AnyObject?
  func makePrimaryNavigationController(outlet: UInt32) -> UINavigationController {
    UINavigationController()
  }
  func switchPrimaryNavigation(outlet: UInt32, to nav: UINavigationController) {
    navigation[outlet] = nav
  }
  var views: [UInt32: UIView] = [:]
  var groups: [UInt32: [ExactSceneEntry]] = [:]
  var pressed: [(UInt32, UInt32)] = []
  weak var ownerVC: UIViewController?

  struct ModalState { var navigation: [UInt32: UINavigationController] = [:] }
  struct ModalGroup {
    let group: UInt32
    let entries: [ExactSceneEntry]
  }
  var modals = ModalState()

  var viewportOutlet: UInt32? { 1 }
  func symbolImage(_ key: String, points: CGFloat) -> UIImage? {
    key.isEmpty ? nil : UIImage(systemName: key)
  }
  func entryGroups() -> [UInt32: [ExactSceneEntry]] {
    stackReads += 1
    return groups
  }
  func modalEntryGroups() -> [ModalGroup] { [] }
  func splitColumnNav(_ outlet: UInt32, _ col: UInt32) -> UINavigationController? { nil }
  func splitColumnCount(_ outlet: UInt32) -> Int { 1 }
  func splitColumnNavs() -> [UINavigationController] { [] }
  func splitColumnOwner(_ nav: UINavigationController) -> (outlet: UInt32, column: UInt32)? { nil }
  func layoutSplitColumns(_ outlet: UInt32) {}
  func layoutEntries() {}
  func placement(_ id: UInt32) -> (UIView, CGRect)? { (self, bounds) }
  func mount(_ id: UInt32, ordering: Bool, framing: Bool) {}
  func frameView(_ view: UIView, _ frame: CGRect) { view.frame = frame }
  func hostViewController() -> UIViewController? { ownerVC }
  func worked(_ name: String, _ id: UInt32) {}
  func allowZeroScrollSeed() -> Bool { false }
  func dispatchPress(_ node: UInt32, generation: UInt32, snapshot: Snapshot) {
    pressed.append((node, generation))
  }
}

// The identifier fixture has no painted boxes. Match the generated fallback.
@MainActor
func projectChromeBadge(_ host: SessionView, _ id: UInt32, _ item: UIBarButtonItem) {}

@MainActor
func updateTabBarTestIdentifierHook(_ view: SessionView, _ id: UInt32, _ identifier: String?) {
  view.updateTabBarTestIdentifier(id, identifier)
}

func fail(_ message: String) -> Never {
  fputs("FAIL: \(message)\n", stderr)
  exit(2)
}

func check(_ cond: Bool, _ msg: String) {
  if !cond { fail(msg) }
}

@MainActor
final class TabFrames: NSObject {
  let window: UIWindow
  var sampled = 0
  var gaps = 0

  init(_ window: UIWindow) { self.window = window }

  // Let UIKit commit the change and present it before reading the last frame.
  private var nextFrame: CheckedContinuation<Void, Never>?
  func presented() async {
    let link = CADisplayLink(target: self, selector: #selector(tick))
    link.add(to: .main, forMode: .common)
    for _ in 0..<2 {
      await withCheckedContinuation { nextFrame = $0 }
    }
    link.invalidate()
  }

  @objc private func tick() {
    let next = nextFrame
    nextFrame = nil
    next?.resume()
  }

  func colour(at point: CGPoint) -> [UInt8] {
    var pixel = [UInt8](repeating: 0, count: 4)
    pixel.withUnsafeMutableBytes { bytes in
      let context = CGContext(
        data: bytes.baseAddress, width: 1, height: 1, bitsPerComponent: 8, bytesPerRow: 4,
        space: CGColorSpace(name: CGColorSpace.sRGB)!,
        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
          | CGBitmapInfo.byteOrder32Big.rawValue)!
      context.translateBy(x: 0.5 - point.x, y: 0.5 - point.y)
      UIGraphicsPushContext(context)
      defer { UIGraphicsPopContext() }
      check(
        window.drawHierarchy(in: window.bounds, afterScreenUpdates: false),
        "UIKit could not capture the active window")
    }
    return pixel
  }

  // Both pages are green. A crossfade can dim the colour while the pages overlap.
  func pageVisible() -> Bool {
    let point = CGPoint(x: window.bounds.midX, y: window.bounds.midY)
    let rgba = colour(at: point)
    return rgba[1] > max(rgba[0], rgba[2])
  }

  // The first display ticks can precede the scene's first committed page.
  func waitForInitialPage() async {
    let deadline = CACurrentMediaTime() + 5
    repeat {
      await presented()
      if pageVisible() { return }
    } while CACurrentMediaTime() < deadline
    fail("the outgoing tab must be visible before selection")
  }

  @objc func sample() {
    sampled += 1
    if !pageVisible() { gaps += 1 }
  }

  func checkStack(
    _ stack: UINavigationController, page: UIView, in controller: UITabBarController,
    _ reason: String
  ) async {
    check(
      window.windowScene?.activationState == .foregroundActive,
      "tab visibility requires an active scene")
    // The destination must show a new mark that no outgoing frame can contain.
    let marker = UIView(frame: CGRect(x: 0, y: 0, width: 8, height: 8))
    marker.backgroundColor = .magenta
    marker.center = CGPoint(x: page.bounds.midX, y: page.bounds.midY)
    page.addSubview(marker)
    func showsStack() async -> Bool {
      await self.presented()
      let point = page.convert(marker.center, to: window)
      return marker.window === window && marker.isDescendant(of: stack.view)
        && stack.view.isDescendant(of: controller.view) && window.bounds.contains(point)
        && self.colour(at: point) == [255, 0, 255, 255]
    }
    check(await showsStack(), reason)
    check(
      gaps == 0, "a tab change must keep page content visible throughout the transition")
    let slot = controller.selectedViewController!.view!
    slot.isHidden = true
    check(await !showsStack(), "a hidden tab must not count as visible")
    slot.isHidden = false
    let alpha = stack.view.alpha
    stack.view.alpha = 0
    check(await !showsStack(), "a transparent stack must not count as visible")
    stack.view.alpha = alpha
    let transform = stack.view.transform
    stack.view.transform = CGAffineTransform(translationX: 2 * window.bounds.width, y: 0)
    check(await !showsStack(), "an offscreen stack must not count as visible")
    stack.view.transform = transform
    let cover = UIView(frame: slot.bounds)
    cover.backgroundColor = .black
    slot.addSubview(cover)
    check(await !showsStack(), "an opaque sibling must hide the selected stack")
    cover.removeFromSuperview()
    check(await showsStack(), "the visibility controls must restore the selected stack")
    marker.removeFromSuperview()
  }

  func finish(_ controller: UITabBarController, from: UIViewController, to: UIViewController) async
  {
    sampled = 0
    gaps = 0
    guard let transition = controller.transitionCoordinator else {
      check(
        UIAccessibility.isReduceMotionEnabled, "the active tab change needs a native transition")
      return
    }
    check(
      transition.viewController(forKey: .from) === from
        && transition.viewController(forKey: .to) === to,
      "UIKit must transition between the two tab slots")
    check(
      transition.isAnimated || UIAccessibility.isReduceMotionEnabled,
      "the active tab change must animate with motion enabled")
    await withCheckedContinuation { done in
      let link = CADisplayLink(target: self, selector: #selector(sample))
      link.add(to: .main, forMode: .common)
      let registered = transition.animate(alongsideTransition: nil) { context in
        link.invalidate()
        check(!context.isCancelled, "the tab transition was cancelled")
        done.resume()
      }
      check(registered, "UIKit declined the tab completion callback")
    }
    print("Tab transition sampled \(sampled) frames with \(gaps) blank frames")
    check(
      sampled > 0 || UIAccessibility.isReduceMotionEnabled,
      "the tab change must present an intermediate frame")
  }
}

final class BarApp: UIResponder, UIApplicationDelegate {
  func application(
    _ app: UIApplication, configurationForConnecting session: UISceneSession,
    options: UIScene.ConnectionOptions
  ) -> UISceneConfiguration {
    let configuration = UISceneConfiguration(name: "Bars", sessionRole: session.role)
    configuration.delegateClass = BarScene.self
    return configuration
  }
}

final class BarScene: UIResponder, UIWindowSceneDelegate {
  var window: UIWindow?
  func sceneDidBecomeActive(_ scene: UIScene) {
    guard window == nil, let scene = scene as? UIWindowScene else { return }
    let window = UIWindow(windowScene: scene)
    self.window = window
    Task { @MainActor in await Main.run(in: window, hosted: true) }
  }
}

@main
@MainActor
enum Main {
  static func main() async {
    if CommandLine.arguments.last?.hasPrefix("hosted") == true {
      exit(
        UIApplicationMain(
          CommandLine.argc, CommandLine.unsafeArgv, nil, NSStringFromClass(BarApp.self)))
    }
    await run(in: UIWindow(frame: UIScreen.main.bounds), hosted: false)
  }

  static func run(in window: UIWindow, hosted: Bool) async {
    let rootVC = UIViewController()
    let session = SessionView(frame: window.bounds)
    session.ownerVC = rootVC
    rootVC.view.addSubview(session)
    window.rootViewController = rootVC
    window.makeKeyAndVisible()

    let snap = Snapshot()
    session.snapshot = snap

    if #available(iOS 17.0, *) {
      snap.nodes[70] = ExactSceneNode(node: 70, generation: 1)
      session.testIdentifiers.names[70] = (70, "page")
      session.testIdentifiers.slots[70] = 70
      func page() -> UIAccessibilityElement? {
        session.identifiedContainer(70, forAutomation: true, children: { [] })?.first
          as? UIAccessibilityElement
      }
      let first = page()
      check(first != nil && first === page(), "page must keep its element between reads")
      snap.nodes[70]?.generation = 2
      weak var second = page()
      check(second != nil && second !== first, "a new generation must replace the page element")
      session.views[70] = UIView()
      check(page() == nil && second == nil, "a mounted view must retire the page element")
      session.views[70] = nil
      weak var restored = page()
      check(restored != nil, "a viewless page must regain its element")
      session.syncTestIdentifiers(Unmanaged.passUnretained(session).toOpaque())
      check(restored == nil && page() == nil, "clearing an identifier must release its element")
      snap.nodes[70] = nil
    }

    let homeVC = UIViewController()
    let detailVC = UIViewController()
    let nav = UINavigationController(rootViewController: homeVC)
    nav.pushViewController(detailVC, animated: false)
    var backActionHits = 0
    detailVC.navigationItem.backAction = UIAction { _ in backActionHits += 1 }
    session.navigation[1] = nav
    session.controllers[100] = homeVC
    session.controllers[200] = detailVC
    session.groups[1] = [
      ExactSceneEntry(visit: 100, node: 10, outlet: 1, column: 0),
      ExactSceneEntry(visit: 200, node: 20, outlet: 1, column: 0),
    ]

    let backBtn = UIButton(type: .system)
    backBtn.accessibilityIdentifier = "authored-back"
    session.views[30] = backBtn
    snap.nodes[10] = ExactSceneNode(node: 10, generation: 1)
    snap.nodes[20] = ExactSceneNode(node: 20, generation: 1)
    snap.nodes[30] = ExactSceneNode(node: 30, generation: 1)
    snap.nodes[40] = ExactSceneNode(node: 40, generation: 1)
    snap.nodes[41] = ExactSceneNode(node: 41, generation: 2)
    snap.nodes[42] = ExactSceneNode(node: 42, generation: 3)
    snap.chromes[10] = ExactSceneChrome(
      node: 10, bar: 2, mode: 1, large: 0, scroll: 0, header: 0, back: 0)
    snap.chromes[20] = ExactSceneChrome(
      node: 20, bar: 0, mode: 0, large: 0, scroll: 0, header: 0, back: 30)
    snap.tabBars[40] = ExactSceneTabBar(
      node: 40, outlet: 1, accessory: 0, hidden: 0, selected_index: 0, count: 2)
    snap.kids[40] = [41, 42]
    snap.tabBarItems[41] = ExactSceneTabBarItem(node: 41, bar: 40, ordinal: 0, flags: 1)
    snap.tabBarItems[42] = ExactSceneTabBarItem(node: 42, bar: 40, ordinal: 1, flags: 0)
    snap.store.texts[(UInt64(SceneTable.tabbaritem.rawValue) << 32) | 41] = "8:Home tab4:book0:"
    snap.store.texts[(UInt64(SceneTable.tabbaritem.rawValue) << 32) | 42] = "9:Other tab6:layers0:"

    // The applier mounts both bars before it receives the identifier table.
    session.applyNavigationChrome(changed: true, coverage: [])
    session.syncTabBarHost()
    nav.view.layoutIfNeeded()

    session.testIdentifiers.names[30] = (slot: 1, value: "authored-back")
    session.updateTestIdentifier(30)
    session.testIdentifiers.names[41] = (slot: 2, value: "home-tab")
    session.updateTestIdentifier(41)
    nav.view.layoutIfNeeded()

    check(
      detailVC.navigationItem.hidesBackButton,
      "bound native Back must hide the stock Back button"
    )
    check(
      !detailVC.navigationItem.leftItemsSupplementBackButton,
      "bound native Back must not supplement the stock Back button"
    )
    let initialBackItem = detailVC.navigationItem.leftBarButtonItems?.first
    check(
      initialBackItem?.accessibilityIdentifier == "authored-back",
      "native Back item must bind authored-back; got \(String(describing: initialBackItem?.accessibilityIdentifier))"
    )
    check(
      initialBackItem?.accessibilityLabel == "Back",
      "native Back item must preserve Back label; got \(String(describing: initialBackItem?.accessibilityLabel))"
    )
    check(initialBackItem?.image != nil, "guarded Back must show its chevron")
    check(
      detailVC.navigationItem.backAction == nil,
      "a second UIKit Back action must not synthesize a duplicate")
    initialBackItem?.primaryAction?.performWithSender(nil, target: nil)
    check(
      backActionHits == 1,
      "tapping bound native Back item must invoke backAction; got \(backActionHits)"
    )
    check(
      backBtn.accessibilityIdentifier == nil,
      "body back button must not duplicate authored-back while native Back owns it; got \(String(describing: backBtn.accessibilityIdentifier))"
    )

    let initialTbc = rootVC.children.compactMap { $0 as? UITabBarController }.first
    check(initialTbc != nil, "UITabBarController must be attached")
    // UIKit may put Back and tabs in a shared strip outside the selected page.
    let container = initialTbc!.view!
    let strip = UIToolbar()
    let hiddenStrip = UIToolbar()
    hiddenStrip.isHidden = true
    container.addSubview(strip)
    container.addSubview(hiddenStrip)
    let initialTabBar = initialTbc?.tabBar
    let roots = session.tabBarAccessibleViews()
    check(
      roots.filter { initialTabBar!.isDescendant(of: $0) }.count == 1,
      "TabBarHost must expose the visible tab bar once")
    check(
      roots.filter { strip.isDescendant(of: $0) }.count == 1,
      "publish the tab controller's separate strip exactly once")
    check(
      !roots.contains { hiddenStrip.isDescendant(of: $0) || nav.view.isDescendant(of: $0) },
      "leave hidden controls and the separately published page out of the strip")
    strip.removeFromSuperview()
    hiddenStrip.removeFromSuperview()
    if #available(iOS 18.0, *) {
      check(
        initialTbc!.tabs[0].accessibilityIdentifier == "home-tab",
        "UITab[0] must bind home-tab; got \(String(describing: initialTbc!.tabs[0].accessibilityIdentifier))"
      )
    }
    check(
      initialTabBar!.items?[0].accessibilityIdentifier == "home-tab",
      "UITabBarItem[0] must bind home-tab; got \(String(describing: initialTabBar!.items?[0].accessibilityIdentifier))"
    )

    if #available(iOS 26.0, *), let tabs = initialTbc {
      check(tabs.tabBarMinimizeBehavior == .automatic, "omitted policy uses UIKit default")
      let policies: [UITabBarController.MinimizeBehavior] = [
        .automatic, .never, .onScrollDown, .onScrollUp,
      ]
      for index in [1, 2, 3, 0] {
        snap.tabBars[40]?.minimize = UInt32(index)
        session.syncTabBarHost()
        check(tabs.tabBarMinimizeBehavior == policies[index], "tab minimization must follow state")
      }
      tabs.tabBarMinimizeBehavior = .never
      session.syncTabBarHost()
      check(tabs.tabBarMinimizeBehavior == .never, "unchanged policy must preserve native override")
    }

    session.testIdentifiers.names[30] = (slot: 1, value: "renamed-back")
    session.updateTestIdentifier(30)
    session.testIdentifiers.names[41] = (slot: 2, value: "renamed-home-tab")
    session.updateTestIdentifier(41)
    nav.view.layoutIfNeeded()

    let renamedBackItem = detailVC.navigationItem.leftBarButtonItems?.first
    check(
      renamedBackItem?.accessibilityIdentifier == "renamed-back",
      "native Back item must live-rename to renamed-back; got \(String(describing: renamedBackItem?.accessibilityIdentifier))"
    )
    initialBackItem?.primaryAction?.performWithSender(nil, target: nil)
    check(
      backActionHits == 1 && nav.topViewController === detailVC,
      "a stale Back item must not pop the active route")
    let renamedTbc = rootVC.children.compactMap { $0 as? UITabBarController }.first
    check(renamedTbc != nil, "UITabBarController must remain attached after live rename")
    if #available(iOS 18.0, *) {
      check(
        renamedTbc !== initialTbc,
        "live tab testId update on iOS 18+ must rebuild UITabBarController before mounting"
      )
      check(
        renamedTbc!.tabs[0].accessibilityIdentifier == "renamed-home-tab",
        "UITab[0] must live-rename to renamed-home-tab; got \(String(describing: renamedTbc!.tabs[0].accessibilityIdentifier))"
      )
      check(
        nav.parent === renamedTbc!.selectedTab?.viewController
          && nav.topViewController === detailVC,
        "rebuilding UITabBarController must preserve adopted navigation stack"
      )
    }

    session.testIdentifiers.names[30] = nil
    session.updateTestIdentifier(30)
    session.testIdentifiers.names[41] = nil
    session.updateTestIdentifier(41)
    nav.view.layoutIfNeeded()

    check(
      !detailVC.navigationItem.hidesBackButton && detailVC.navigationItem.leftBarButtonItems == nil,
      "clearing Back testId must restore the stock untagged Back button"
    )
    check(
      detailVC.navigationItem.backAction != nil, "clearing the identifier must restore the guard")
    session.stackReads = 0
    snap.nodes[30]?.flags = SceneFlag.disabled
    session.applyNavigationChrome(changed: false, coverage: [], gates: [30])
    check(session.stackReads == 0, "a flag change must use the retained Back binding")
    let disabledItem = detailVC.navigationItem.leftBarButtonItem
    check(disabledItem?.image != nil, "disabled Back must show its chevron")
    check(disabledItem?.isEnabled == false, "a disabled Back control must disable the bar item")
    check(detailVC.navigationItem.backAction == nil, "disabled Back must have no second action")
    disabledItem?.primaryAction?.performWithSender(nil, target: nil)
    check(backActionHits == 1, "disabled Back must ignore direct activation")
    snap.nodes[30]?.flags = 0
    session.applyNavigationChrome(changed: false, coverage: [], gates: [30])
    check(
      detailVC.navigationItem.leftBarButtonItem == nil,
      "reenabling untagged Back must use the platform item")
    detailVC.navigationItem.backAction?.performWithSender(nil, target: nil)
    check(backActionHits == 2, "restoring platform Back must preserve its guard")
    let clearedTbc = rootVC.children.compactMap { $0 as? UITabBarController }.first
    check(clearedTbc != nil, "UITabBarController must remain attached after live clear")
    if #available(iOS 18.0, *) {
      check(
        clearedTbc !== renamedTbc,
        "live tab testId clear on iOS 18+ must rebuild UITabBarController"
      )
      check(
        clearedTbc!.tabs[0].accessibilityIdentifier == nil,
        "clearing Tab testId must clear UITab[0].accessibilityIdentifier; got \(String(describing: clearedTbc!.tabs[0].accessibilityIdentifier))"
      )
    }

    if #available(iOS 18.0, *) {
      _ = TabBarHost.attached(to: session)!.tabBarController(
        clearedTbc!, shouldSelectTab: clearedTbc!.tabs[0])
      check(
        session.pressed.last?.0 == 41 && session.pressed.last?.1 == 2,
        "untagged tab selection must still dispatch press on node 41; got \(session.pressed)"
      )
    }

    if #available(iOS 26.0, *), let controller = clearedTbc {
      let host = TabBarHost.attached(to: session)!
      let initial = controller.selectedViewController!
      let count = session.pressed.count
      let allowed = host.tabBarController(controller, shouldSelectTab: controller.tabs[1])
      check(
        session.pressed.count == count + 1 && session.pressed.last?.0 == 42,
        "a tab tap must send one press to the authored control")

      let selected = controller.tabs[1]
      #if NATIVE_HINTS
        check(
          !allowed && controller.selectedViewController === initial && nav.parent === initial,
          "a lazy tab must wait for its stack")
        let originalEntries = session.groups[1]!
        func select(_ index: UInt32, entries: [ExactSceneEntry]) {
          snap.tabBars[40]?.selected_index = index
          snap.tabBarItems[41]?.flags = index == 0 ? 1 : 0
          snap.tabBarItems[42]?.flags = index == 1 ? 1 : 0
          session.groups[1] = entries
          prepareTabStack(session, 1, entries)
        }
        select(1, entries: [ExactSceneEntry(visit: 300, node: 21, outlet: 1, column: 0)])
        guard let other = session.navigation[1], other !== nav else {
          fail("the first visit must install a separate tab stack")
        }
        let root = UIViewController()
        session.controllers[300] = root
        other.setViewControllers([root], animated: false)
        let frames = TabFrames(window)
        detailVC.view.backgroundColor = .green
        root.view.backgroundColor = .green
        if hosted {
          window.layoutIfNeeded()
          await frames.waitForInitialPage()
        }
        var animated: Bool?
        let selection = controller.observe(\.selectedTab, options: [.prior]) { _, change in
          if change.isPrior { animated = UIView.areAnimationsEnabled }
        }
        session.syncTabBarHost()
        selection.invalidate()
        guard let target = controller.selectedViewController else { fail("missing tab") }
        func ownsStacks() -> Bool {
          controller.selectedTab === selected && controller.selectedIndex == 1
            && controller.selectedViewController === target && selected.viewController === target
            && other.parent === target && other.view.superview === target.view
            && other.topViewController === root
            && nav.parent === initial && nav.view.superview === initial.view
            && nav.topViewController === detailVC
        }
        check(ownsStacks(), "the selected and outgoing tabs must keep their own stacks")
        check(
          animated == !UIAccessibility.isReduceMotionEnabled,
          "a visible tab change must respect the system motion preference")
        if hosted {
          await frames.finish(controller, from: initial, to: target)
          check(ownsStacks(), "both tabs must still own their stacks after the transition")
          await frames.checkStack(
            other, page: root.view, in: controller,
            "the navigation stack must be visible when the tab transition finishes")
        }
        let beforeReturn = session.pressed.count
        let realized = host.tabBarController(controller, shouldSelectTab: controller.tabs[0])
        check(
          realized && session.pressed.count == beforeReturn + 1 && session.pressed.last?.0 == 41,
          "a realized tab must select directly and send one press")
        // The engine refuses this tap without publishing another revision.
        let animate = hosted && !UIAccessibility.isReduceMotionEnabled
        if animate {
          controller.selectedTab = controller.tabs[0]
        } else {
          UIView.performWithoutAnimation { controller.selectedTab = controller.tabs[0] }
        }
        check(
          controller.selectedTab === controller.tabs[0]
            && controller.selectedViewController === initial,
          "UIKit must select the requested tab before the host restores it")
        if animate {
          guard let transition = controller.transitionCoordinator, transition.isAnimated,
            transition.viewController(forKey: .from) === target,
            transition.viewController(forKey: .to) === initial
          else { fail("the refused tap must begin a native transition") }
          await withCheckedContinuation { done in
            let registered = transition.animate(alongsideTransition: nil) { _ in done.resume() }
            check(registered, "UIKit declined the refused tap completion callback")
          }
        }
        await withCheckedContinuation { done in
          DispatchQueue.main.async { done.resume() }
        }
        check(
          ownsStacks() && other.view.window === window,
          "a refused press must restore the original tab and its content")
        if hosted {
          await frames.checkStack(
            other, page: root.view, in: controller,
            "the restored stack must be visible after a refused press")
        }
        select(0, entries: originalEntries)
        UIView.performWithoutAnimation { session.syncTabBarHost() }
        if hosted {
          await frames.presented()
          check(frames.pageVisible(), "the returning tab must be visible before another selection")
        }
        check(
          session.navigation[1] === nav && nav.parent === initial && controller.selectedIndex == 0,
          "returning to a realized tab must recover its retained stack")

        // A programmatic change can project the same visits in a different slot.
        select(1, entries: originalEntries)
        func ownsTransfer() -> Bool {
          target.children == [nav] && nav.parent === target && nav.view.superview === target.view
            && other.parent == nil && other.view.superview == nil
        }
        var ownedBeforeSelection: Bool?
        let transfer = controller.observe(\.selectedTab, options: [.prior]) { _, change in
          if change.isPrior && ownedBeforeSelection == nil { ownedBeforeSelection = ownsTransfer() }
        }
        session.syncTabBarHost()
        transfer.invalidate()
      #else
        check(
          allowed == !UIAccessibility.isReduceMotionEnabled,
          "a glass tap must continue the native animation when motion is enabled")
        if allowed { controller.selectedTab = selected }
        await withCheckedContinuation { done in
          DispatchQueue.main.async { done.resume() }
        }
        check(
          controller.selectedViewController === initial && nav.view.window === window,
          "a refused press must restore the original tab and its content")
        var animated: Bool?
        let selection = controller.observe(\.selectedTab, options: [.prior]) { _, change in
          if change.isPrior { animated = UIView.areAnimationsEnabled }
        }
        snap.tabBars[40]?.selected_index = 1
        snap.tabBarItems[41]?.flags = 0
        snap.tabBarItems[42]?.flags = 1
        session.syncTabBarHost()
        selection.invalidate()
        check(
          animated == !UIAccessibility.isReduceMotionEnabled,
          "a visible tab change must respect the system motion preference")
        guard let target = controller.selectedViewController else { fail("missing tab") }
      #endif
      check(
        nav.parent === target && nav.view.superview === target.view
          && controller.selectedTab === selected,
        "the committed tab must immediately own the navigation stack")
      #if NATIVE_HINTS
        check(
          ownedBeforeSelection == true,
          "the destination must own only the live stack before selection")
        check(ownsTransfer(), "selection must preserve sole ownership of the live stack")
      #endif
      func previews() -> [UIView] {
        initial.view.subviews.filter { view in
          view.frame == initial.view.bounds && !view.isHidden && view.alpha == 1
            && !view.isUserInteractionEnabled && view.accessibilityElementsHidden
        }
      }
      let outgoing = previews()
      if nav.view.window !== window || (hosted && !UIAccessibility.isReduceMotionEnabled) {
        guard let transition = controller.transitionCoordinator, transition.isAnimated,
          transition.viewController(forKey: .to) === target,
          let source = transition.viewController(forKey: .from)?.viewIfLoaded,
          source.window === window
        else { fail("the handoff requires a live outgoing tab and a native transition") }
        check(
          source === initial.view && outgoing.count == 1,
          "the visible tab needs one preview during the handoff")
        let children = source.subviews
        session.syncTabBarHost()
        check(source.subviews == children, "an unchanged sync replaced the outgoing preview")
      }
      #if NATIVE_HINTS
        if hosted {
          await frames.finish(controller, from: initial, to: target)
          check(
            controller.selectedViewController === target && ownsTransfer(),
            "the destination must release the displaced stack")
          check(
            outgoing.allSatisfy { $0.superview == nil } && previews().isEmpty,
            "the outgoing tab must release the handoff preview")
          await frames.checkStack(
            nav, page: detailVC.view, in: controller,
            "the transferred stack must be visible after the handoff")
        }
      #endif
    }

    session.testIdentifiers.names[30] = (slot: 1, value: "authored-back")
    session.updateTestIdentifier(30)
    check(backBtn.accessibilityIdentifier == nil, "owned Back still suppresses duplicate body id")
    snap.chromes[20] = ExactSceneChrome(
      node: 20, bar: 2, mode: 1, large: 0, scroll: 0, header: 0, back: 30)
    session.applyNavigationChrome(changed: true, coverage: [])
    check(
      backBtn.accessibilityIdentifier == "authored-back",
      "hiding navigation bar must restore authored-back onto body button; got \(String(describing: backBtn.accessibilityIdentifier))"
    )
    check(
      !detailVC.navigationItem.hidesBackButton && detailVC.navigationItem.leftBarButtonItems == nil,
      "hidden bar must clear custom Back bar button item"
    )

    snap.chromes[20]?.bar = 0
    session.applyNavigationChrome(changed: true, coverage: [])
    check(session.chromeOwnsBackTestIdentifier(30), "restored bar must own the identifier")
    snap.nodes[30] = nil
    session.applyNavigationChrome(changed: false, coverage: [], nodesRemoved: true)
    check(
      !session.chromeOwnsBackTestIdentifier(30), "removed controls must release their Back binding")

    if #available(iOS 18.0, *) {
      session.testIdentifiers.names[45] = (slot: 3, value: "overflow")
      snap.tabBars[40]?.count = 7
      for id: UInt32 in 43...47 {
        snap.nodes[id] = ExactSceneNode(node: id, generation: 1)
        snap.kids[40]?.append(id)
        snap.tabBarItems[id] = ExactSceneTabBarItem(node: id, bar: 40, ordinal: id - 41, flags: 0)
        snap.store.texts[(UInt64(SceneTable.tabbaritem.rawValue) << 32) | UInt64(id)] =
          "5:Extra4:book0:"
      }
      session.syncTabBarHost()
      guard let c = rootVC.children.compactMap({ $0 as? UITabBarController }).first,
        c.tabs.count == 7
      else { fail("missing overflow tabs") }
      c.view.layoutIfNeeded()
      let more = c.moreNavigationController
      if c.tabBar.items?.last === more.tabBarItem {
        check(more.tabBarItem.accessibilityIdentifier != "overflow", "More took a tab identifier")
        c.selectedViewController = more
        c.view.layoutIfNeeded()
        check(session.tabBarAccessibleViews().contains(c.view), "More must expose the list of tabs")
        let before = session.pressed.count
        func list(in view: UIView) -> UITableView? {
          if let table = view as? UITableView { return table }
          for child in view.subviews {
            if let table = list(in: child) { return table }
          }
          return nil
        }
        guard let table = list(in: more.view) else { fail("missing More list") }
        let path = IndexPath(row: 0, section: 0)
        table.selectRow(at: path, animated: false, scrollPosition: .none)
        UIView.performWithoutAnimation {
          table.delegate?.tableView?(table, didSelectRowAt: path)
          more.view.layoutIfNeeded()
        }
        await withCheckedContinuation { done in
          DispatchQueue.main.async { done.resume() }
        }
        check(
          session.pressed.count == before + 1 && session.pressed.last?.0 == 45,
          "a More row must dispatch one press to its own tab")
        snap.tabBars[40]?.selected_index = 4
        snap.tabBarItems[42]?.flags = 0
        snap.tabBarItems[45]?.flags = 1
        session.syncTabBarHost()
        check(
          nav.parent === more.topViewController && session.pressed.count == before + 1,
          "commit must adopt the visible slot without another press")
        check(more.isNavigationBarHidden, "the detail must have a single Back control")
        nav.popViewController(animated: false)
        session.layoutTabBarHost()
        check(!more.isNavigationBarHidden, "the root must restore the way back to More")
      }
    }

    print(hosted ? "NATIVE_BAR_WINDOW_PASSED" : "NATIVE_BAR_IDENTIFIERS_SIM_PASSED")
    exit(0)
  }
}
