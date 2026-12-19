import UIKit

@MainActor
func sampleTabSidebar(_ host: SessionView, _ controller: UIViewController) -> UInt8 {
  guard #available(iOS 27.0, *), let window = controller.viewIfLoaded?.window,
    let tabs = controller.tabBarController, tabs.viewIfLoaded?.window === window
  else { return 0 }
  let sidebar = tabs.sidebar
  if sidebar.delegate == nil { sidebar.delegate = host }
  return sidebar.isAvailable ? 2 : 1
}

@available(iOS 27.0, *)
extension SessionView: UITabBarController.Sidebar.Delegate {
  func tabBarController(
    _ tabs: UITabBarController, sidebarAvailabilityDidChange sidebar: UITabBarController.Sidebar
  ) {
    for controller in controllers.values where controller.tabBarController === tabs {
      if let content = controller.viewIfLoaded as? SceneContent, content.window != nil {
        scheduleOwnerReport(content)
      }
    }
  }
}
