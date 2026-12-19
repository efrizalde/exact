import UIKit

@MainActor
func watchOwnerEdge(_ content: SceneContent) {
  guard readsVerticalBarEdge else { return }
  // The registration ends with this view. Resolve the current mount on delivery.
  _ = FoldHost.observeBarEdge(content) { [weak content] in
    if let content { content.host?.scheduleOwnerReport(content) }
  }
}

@inline(__always) private func sampleTabSidebar<T: UIView>(_: T, _: UIViewController) -> UInt8 { 0 }

@inline(__always) private func readAdjacentBar<T: UIViewController>(_: T, _: inout ExactNativeBand)
{}

// Snapshot the hierarchy with the allocation, without loading offscreen controllers.
@MainActor
func reportController(
  _ host: SessionView, _ controller: UIViewController, _ session: UnsafeMutableRawPointer,
  _ id: ExactContentOwnerId, _ sample: UnsafePointer<ExactOwnerSample>, _ left: Float,
  _ right: Float,
  _ keyboard: UnsafePointer<Float>?, _ regions: UnsafePointer<ExactLayoutRegions>?
) -> Int32 {
  let sidebar = sampleTabSidebar(host, controller)
  guard readsNativeHierarchy else {
    var owner = ownerBand(controller.viewIfLoaded, sidebar: sidebar)
    readAdjacentBar(controller, &owner)
    return exact_session_update_controller_chain(
      session, id, sample, left, right, keyboard, regions, &owner, 1)
  }
  var entries: [ExactNativeBand] = []
  var current: UIViewController? = controller
  var tab: UITabBarController?
  while let owner = current {
    var kinds: UInt16 = 0
    if owner is UINavigationController { kinds |= 1 }
    if let tabs = owner as? UITabBarController {
      kinds |= 2
      if tab == nil { tab = tabs }
    }
    if owner is UISplitViewController { kinds |= 4 }
    if owner.parent is UISplitViewController { kinds |= 8 }
    entries.append(
      owner === controller
        ? ownerBand(owner.viewIfLoaded, kinds: kinds, sidebar: sidebar)
        : nativeBand(owner.viewIfLoaded, kinds: kinds))
    current = owner.parent
  }
  readAdjacentBar(controller, &entries[0])
  if let presenter = controller.presentingViewController {
    entries.append(nativeBand(presenter.viewIfLoaded, relation: 1))
  }
  SessionBands(host, window: controller.viewIfLoaded?.window).append(to: &entries)
  if #available(iOS 26.0, tvOS 26.0, *), let tab, let view = tab.viewIfLoaded {
    entries.append(nativeBand(view, relation: 5, guide: tab.contentLayoutGuide.layoutFrame))
  }
  return entries.withUnsafeBufferPointer { bands in
    exact_session_update_controller_chain(
      session, id, sample, left, right, keyboard, regions,
      bands.baseAddress, bands.count)
  }
}
