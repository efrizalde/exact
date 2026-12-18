import UIKit

/// Map the interface direction independently of the physical device rotation.
/// Landscape right is web landscape-primary (90°) on iPhone.
enum InterfaceDirections {
  private static let rows: [(String, UIInterfaceOrientation, UIInterfaceOrientationMask)] = [
    ("UIInterfaceOrientationPortrait", .portrait, .portrait),
    ("UIInterfaceOrientationPortraitUpsideDown", .portraitUpsideDown, .portraitUpsideDown),
    ("UIInterfaceOrientationLandscapeRight", .landscapeRight, .landscapeRight),
    ("UIInterfaceOrientationLandscapeLeft", .landscapeLeft, .landscapeLeft),
  ]

  static func observed(_ direction: UIInterfaceOrientation) -> UInt8 {
    guard let index = rows.firstIndex(where: { $0.1 == direction }) else { return 0 }
    return 1 << index
  }

  static func bits(_ mask: UIInterfaceOrientationMask) -> UInt8 {
    rows.enumerated().reduce(0) { bits, entry in
      mask.contains(entry.element.2) ? bits | (1 << entry.offset) : bits
    }
  }

  static func mask(_ bits: UInt8) -> UIInterfaceOrientationMask {
    rows.enumerated().reduce(into: UIInterfaceOrientationMask()) { result, entry in
      if bits & (1 << entry.offset) != 0 { result.insert(entry.element.2) }
    }
  }

  static func manifest(_ info: [String: Any], pad: Bool) -> UIInterfaceOrientationMask {
    let key = "UISupportedInterfaceOrientations"
    let tablet = pad ? info[key + "~ipad"] as? [String] : nil
    guard let declared = tablet ?? info[key] as? [String], !declared.isEmpty else {
      return pad ? .all : .allButUpsideDown
    }
    return rows.reduce(into: UIInterfaceOrientationMask()) { result, row in
      if declared.contains(row.0) { result.insert(row.2) }
    }
  }
}

@MainActor private let orientationKey = unsafeBitCast(
  WindowOrientation.self, to: UnsafeRawPointer.self)

/// The window owns the policy. Views remember the previous window's policy so
/// detachment can withdraw even after UIKit clears UIView.window.
@MainActor
private final class WindowOrientation {
  weak var window: UIWindow?
  let manifest: UInt8
  let platform: UInt8
  var policy: OrientationPolicy

  static func declared(_ window: UIWindow?) -> UIInterfaceOrientationMask {
    let idiom = window?.traitCollection.userInterfaceIdiom ?? UIDevice.current.userInterfaceIdiom
    return InterfaceDirections.manifest(Bundle.main.infoDictionary ?? [:], pad: idiom == .pad)
  }

  init(_ window: UIWindow) {
    self.window = window
    manifest = InterfaceDirections.bits(Self.declared(window))
    platform = InterfaceDirections.bits(
      window.rootViewController?.supportedInterfaceOrientations ?? .all)
    policy = OrientationPolicy(base: manifest & platform)
  }

  static func supported(_ window: UIWindow?) -> UIInterfaceOrientationMask {
    guard let window, let host = attached(window), host.policy.mask != 0 else {
      return declared(window)
    }
    return InterfaceDirections.mask(host.policy.mask)
  }

  static func attached(_ owner: UIView) -> WindowOrientation? {
    objc_getAssociatedObject(owner, orientationKey) as? WindowOrientation
  }

  static func sync(_ view: SessionView) {
    var window = view.window
    #if NAVIGATION
      window = window ?? view.modals.presentedWindow
    #endif
    let previous = attached(view)
    if previous?.window !== window { closeOrientationLock(view) }
    guard let window, let scene = window.windowScene, let session = view.session else { return }
    let host = attached(window) ?? WindowOrientation(window)
    guard host.policy.mask != 0 else {
      NSLog("orientationlock: no declared orientation is supported by this window")
      return
    }
    if previous !== host {
      objc_setAssociatedObject(window, orientationKey, host, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
      objc_setAssociatedObject(view, orientationKey, host, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
    }
    let sample = ExactOrientationSample(
      manifest: host.manifest,
      platform: host.platform,
      natural: InterfaceDirections.observed(.portrait),
      observed: InterfaceDirections.observed(scene.effectiveGeometry.interfaceOrientation))
    var record = ExactOrientationRecord()
    guard observeOrientation(session, sample, &record) else { return }
    let delivery = OrientationPolicy.Delivery(
      incarnation: record.incarnation, revision: record.revision, mask: record.mask)
    host.apply(host.policy.receive(view.identity, delivery))
  }

  func apply(_ bits: UInt8?) {
    guard let bits, let window, let scene = window.windowScene else { return }
    let mask = InterfaceDirections.mask(bits)
    window.rootViewController?.setNeedsUpdateOfSupportedInterfaceOrientations()
    guard bits & InterfaceDirections.observed(scene.effectiveGeometry.interfaceOrientation) == 0
    else { return }
    scene.requestGeometryUpdate(.iOS(interfaceOrientations: mask)) { error in
      NSLog("UIKit declined orientationlock: %@", error.localizedDescription)
    }
  }
}

@MainActor
func syncOrientationLock(_ view: SessionView) {
  WindowOrientation.sync(view)
}

@MainActor
func closeOrientationLock(_ view: SessionView) {
  guard let host = WindowOrientation.attached(view) else { return }
  objc_setAssociatedObject(view, orientationKey, nil, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
  host.apply(host.policy.receive(view.identity, nil))
}

extension ScreenController {
  override var supportedInterfaceOrientations: UIInterfaceOrientationMask {
    guard let window = viewIfLoaded?.window, let host = WindowOrientation.attached(window) else {
      return super.supportedInterfaceOrientations
    }
    return InterfaceDirections.mask(host.policy.mask)
  }
}

extension AppDelegate {
  func application(
    _ application: UIApplication, supportedInterfaceOrientationsFor window: UIWindow?
  ) -> UIInterfaceOrientationMask {
    WindowOrientation.supported(window)
  }
}

extension SceneDelegate {
  @available(iOS 27.0, *)
  func supportedInterfaceOrientations(for windowScene: UIWindowScene) -> UIInterfaceOrientationMask
  {
    WindowOrientation.supported(window)
  }

  @available(iOS 26.0, *)
  func windowScene(
    _ windowScene: UIWindowScene,
    didUpdateEffectiveGeometry previousEffectiveGeometry: UIWindowScene.Geometry
  ) {
    resampleOrientation()
  }

  func windowScene(
    _ windowScene: UIWindowScene, didUpdate previousCoordinateSpace: UICoordinateSpace,
    interfaceOrientation previousInterfaceOrientation: UIInterfaceOrientation,
    traitCollection previousTraitCollection: UITraitCollection
  ) {
    resampleOrientation()
  }

  private func resampleOrientation() {
    guard let screen = window?.rootViewController as? ScreenController else { return }
    screen.sessions.forEach(syncOrientationLock)
  }
}

#if OBSERVATION
  /// Read the policy UIKit exposes and the orientation it actually presented.
  @MainActor
  func probeOrientation(_ screen: ScreenController, write: ([String: Any]) -> Void) -> Bool {
    guard CommandLine.arguments.contains("--orientation-probe") else { return false }
    guard let window = screen.view.window, let scene = window.windowScene,
      let host = WindowOrientation.attached(window), screen.transitionCoordinator == nil
    else { return true }
    let direction = scene.effectiveGeometry.interfaceOrientation
    let observed = InterfaceDirections.observed(direction)
    guard observed & host.policy.mask != 0 else { return true }
    let supported: UIInterfaceOrientationMask
    if #available(iOS 27.0, *), let delegate = scene.delegate as? SceneDelegate {
      supported = delegate.supportedInterfaceOrientations(for: scene)
    } else {
      supported = UIApplication.shared.supportedInterfaceOrientations(for: window)
    }
    let controller = screen.supportedInterfaceOrientations
    write([
      "manifest": host.manifest,
      "platform": host.platform,
      "mask": host.policy.mask,
      "controller": InterfaceDirections.bits(controller),
      "supported": InterfaceDirections.bits(supported.intersection(controller)),
      "observed": observed,
      "right": direction == .landscapeRight,
      "left": direction == .landscapeLeft,
    ])
    return true
  }
#endif
