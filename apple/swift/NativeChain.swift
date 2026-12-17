import UIKit

// Selected only by a native chain resource. Snapshot the hierarchy at the
// same point as the allocation, without loading offscreen controllers.
@MainActor
func reportController(
  _ host: SessionView, _ controller: UIViewController, _ session: UnsafeMutableRawPointer,
  _ id: ExactContentOwnerId, _ sample: UnsafePointer<ExactOwnerSample>, _ left: Float,
  _ right: Float,
  _ keyboard: UnsafePointer<Float>?, _ regions: UnsafePointer<ExactLayoutRegions>?
) -> Int32 {
  var entries: [ExactNativeBand] = []
  var current: UIViewController? = controller
  var tab: UITabBarController?
  while let owner = current {
    var kinds: UInt32 = 0
    if owner is UINavigationController { kinds |= 1 }
    if let tabs = owner as? UITabBarController {
      kinds |= 2
      if tab == nil { tab = tabs }
    }
    if owner is UISplitViewController { kinds |= 4 }
    if owner.parent is UISplitViewController { kinds |= 8 }
    entries.append(nativeBand(owner.viewIfLoaded, kinds: kinds))
    current = owner.parent
  }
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
