import UIKit

@main
struct ArrangementChecks {
  @MainActor static func main() {
    guard #available(iOS 27.1, *) else {
      print("Requires iOS 27.1")
      return
    }
    let page = UIViewController()
    let nav = UINavigationController(rootViewController: page)
    let item = page.navigationItem
    let primary = UIScrollView()
    let secondary = UIScrollView()
    page.view.addSubview(primary)
    page.view.addSubview(secondary)
    let bar = ArrangementBar()
    item.largeTitleDisplayMode = .never
    let initial = item.navigationBarMinimization
    func change(_ title: String, _ minimize: String, _ area: String, _ scroll: String) {
      let settings = ArrangementSettings(
        layout: "split", title: title, minimization: minimize, adjustment: area, scroll: scroll)
      bar.apply(settings, to: page, primary: primary, secondary: secondary)
    }
    change("automatic", "automatic", "automatic", "automatic")
    precondition(!nav.navigationBar.prefersLargeTitles && item.largeTitleDisplayMode == .automatic)
    change("large", "on-scroll-down", "disabled", "secondary")
    precondition(
      nav.navigationBar.prefersLargeTitles && item.largeTitleDisplayMode == .always, "large title")
    precondition(
      item.navigationBarMinimization.minimizationBehavior == .onScrollDown, "minimization")
    precondition(item.navigationBarMinimization.safeAreaAdjustment == .disabled, "safe area")
    precondition(page.contentScrollView(for: .top) === secondary, "secondary scroll")
    change("inline", "on-scroll-up", "enabled", "primary")
    precondition(item.largeTitleDisplayMode == .never)
    precondition(item.navigationBarMinimization.minimizationBehavior == .onScrollUp)
    precondition(item.navigationBarMinimization.safeAreaAdjustment == .enabled)
    precondition(page.contentScrollView(for: .top) === primary)
    change("automatic", "never", "automatic", "automatic")
    precondition(item.navigationBarMinimization.minimizationBehavior == .never)
    precondition(item.navigationBarMinimization.safeAreaAdjustment == .automatic)
    precondition(item.largeTitleDisplayMode == .automatic)
    change("large", "on-scroll-down", "disabled", "secondary")
    bar.release(page)
    precondition(item.largeTitleDisplayMode == .never && item.navigationBarMinimization == initial)
    precondition(page.contentScrollView(for: .top) !== secondary)
    print("Arrangement settings passed")
  }
}
