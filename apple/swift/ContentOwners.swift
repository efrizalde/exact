import ObjectiveC
import UIKit

// Only mounted owners need a pending report. Keep the mount identity here
// and leave geometry with UIKit until the layout callbacks have settled.
@MainActor
private final class OwnerReport {
  static let key = unsafeBitCast(OwnerReport.self, to: UnsafeRawPointer.self)
  weak var host: SessionView?
  var pending: (node: UInt32, generation: UInt32, visit: UInt64, route: UInt32)?

  func deliver(_ content: SceneContent) {
    guard let mount = pending else { return }
    // Applying a new scene can itself cause the next layout.
    pending = nil
    guard let host, content.host === host,
      let session = host.session, content.window != nil, content.tag == Int(mount.node),
      host.controllers[mount.visit]?.viewIfLoaded === content,
      let current = host.entryByNode[mount.node], current.visit == mount.visit,
      current.route == mount.route, acceptsOwner(host, current.route),
      host.snapshot?.node(mount.node)?.generation == mount.generation
    else { return }
    host.reportContentOwner(
      content, rect: host.entryContent(current), node: mount.node, generation: mount.generation,
      session: session)
  }

  static func forContent(_ content: SceneContent) -> OwnerReport {
    if let report = objc_getAssociatedObject(content, key) as? OwnerReport { return report }
    let report = OwnerReport()
    watchOwnerEdge(content)
    objc_setAssociatedObject(content, key, report, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
    return report
  }
}

// UIKit supplies the animation and the destination size together. A plain
// layout pass still waits for safe-area callbacks to settle.
@MainActor func resizingWindowOwner(_ host: SessionView) -> Bool {
  host.rotatingFrom != nil && host.bounds.size != host.viewport
    && UIView.inheritedAnimationDuration > 0
}

@MainActor func flushWindowOwner(_ host: SessionView) {
  guard resizingWindowOwner(host), host.navigation.count == 1,
    let nav = host.navigation.values.first, nav.viewIfLoaded?.superview === host,
    let content = nav.topViewController?.viewIfLoaded as? SceneContent,
    content.bounds.size == host.bounds.size, content.host === host
  else { return }
  OwnerReport.forContent(content).deliver(content)
}

extension SessionView {
  private func ownerKeyboardDepth(_ content: UIView) -> CGFloat {
    // Test docking against the window host before intersecting a narrow pane.
    guard let window = content.window else { return 0 }
    let host = superview.flatMap { $0.window === window ? $0 : nil } ?? window
    guard let rect = dockedKeyboardFrame(in: host) else { return 0 }
    return content.bounds.intersection(content.convert(rect, from: host)).height
  }

  // UIKit may call both layout and safe-area callbacks during apply. Resolve the
  // mount again after layout, either inside the resize animation or on the next turn.
  func scheduleOwnerReport(_ content: SceneContent) {
    guard content.host === self, let node = UInt32(exactly: content.tag),
      let entry = entryByNode[node],
      acceptsOwner(self, entry.route), let generation = snapshot?.node(node)?.generation
    else { return }
    let report = OwnerReport.forContent(content)
    let idle = report.pending == nil
    report.host = self
    report.pending = (node, generation, entry.visit, entry.route)
    guard idle else { return }
    DispatchQueue.main.async { [weak content] in
      if let content { report.deliver(content) }
    }
  }

  func reportContentOwner(
    _ content: UIView, rect: CGRect, node: UInt32, generation: UInt32,
    session: UnsafeMutableRawPointer
  ) {
    let bounds = content.bounds
    guard bounds.width > 0, bounds.height > 0, rect.width > 0, rect.height > 0 else { return }
    guard let controller = content.next as? UIViewController, controller.viewIfLoaded === content
    else { return }
    // UIKit can supply sheet configuration before anything is presented.
    let nav = controller.navigationController
    let sheet =
      nav?.presentingViewController?.presentedViewController === nav
      && nav?.presentationController is UISheetPresentationController
    let cover = self.viewportCover
    let safe =
      cover || rect == bounds
      ? content.safeAreaInsets
      : UIEdgeInsets(
        top: max(0, rect.minY - bounds.minY), left: max(0, rect.minX - bounds.minX),
        bottom: max(0, bounds.maxY - rect.maxY), right: max(0, bounds.maxX - rect.maxX))
    guard safe.top + safe.bottom < bounds.height, safe.left + safe.right < bounds.width else {
      return
    }
    let id = ExactContentOwnerId(node: node, generation: generation)
    var report = ExactOwnerSample(
      width: Float(bounds.width), height: Float(bounds.height),
      safe_area: ExactSafeAreaInsets(
        top: Float(safe.top), right: Float(safe.right), bottom: Float(safe.bottom),
        left: Float(safe.left)), cover: cover && !sheet ? 1 : 0)
    // The root view’s layout margins already include safe-area clearance.
    let minimum =
      controller.viewRespectsSystemMinimumLayoutMargins
      ? controller.systemMinimumLayoutMargins : .zero
    let rtl = content.effectiveUserInterfaceLayoutDirection == .rightToLeft
    let left = Float(rtl ? minimum.trailing : minimum.leading)
    let right = Float(rtl ? minimum.leading : minimum.trailing)
    func submit(_ keyboard: UnsafePointer<Float>?) -> Int32 {
      if usesOwnerRegions(self) {
        var regions = FoldHost.sampleRegions(of: content)
        return reportController(
          self, controller, session, id, &report, left, right, keyboard, &regions)
      }
      return reportController(self, controller, session, id, &report, left, right, keyboard, nil)
    }
    let result: Int32
    if usesOwnerKeyboard(self) {
      var depth = Float(self.ownerKeyboardDepth(content))
      result = submit(&depth)
    } else {
      result = submit(nil)
    }
    if result < 0 { self.refuse(self.sessionError()) }
    if result >= 0 {
      let measured = sampleViewGeometry(self)
      if result > 0, acknowledgement != nil, isPushing(controller) {
        pendingPushOwner = controller
      }
      if result > 0 || measured { self.take() }
    }
    // Cover can change only the inset terms, with no new scene to take.
    if result == 0 { refreshScrollTerms(self, within: content) }
  }
}

@MainActor
private func reportController<T: UIView>(
  _ host: T, _ controller: UIViewController, _ session: UnsafeMutableRawPointer,
  _ id: ExactContentOwnerId, _ sample: UnsafePointer<ExactOwnerSample>, _ left: Float,
  _ right: Float,
  _ keyboard: UnsafePointer<Float>?, _ regions: UnsafePointer<ExactLayoutRegions>?
) -> Int32 {
  if let regions {
    return exact_session_update_controller_regions(
      session, id, sample, left, right, keyboard, regions)
  }
  return exact_session_update_controller(session, id, sample, left, right, keyboard)
}

@inline(__always) private func watchOwnerEdge<T: UIView>(_: T) {}

@inline(__always) private func usesOwnerRegions<T: UIView>(_: T) -> Bool { false }
@inline(__always) private func usesOwnerKeyboard<T: UIView>(_: T) -> Bool { false }

@inline(__always) private func sampleViewGeometry<T: UIView>(_: T) -> Bool { false }
