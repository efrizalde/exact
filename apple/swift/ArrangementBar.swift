import UIKit

struct ArrangementSettings: Decodable {
  let layout: String
  let title: String?
  let minimization: String?
  let adjustment: String?
  let scroll: String?

  enum CodingKeys: String, CodingKey {
    case layout = "pane-layout"
    case title = "title-display"
    case minimization = "bar-minimization"
    case adjustment = "safe-area-adjustment"
    case scroll = "content-scroll"
  }
}

@available(iOS 27.1, *)
@MainActor
final class ArrangementBar {
  private(set) var settings: ArrangementSettings?
  private weak var selected: UIScrollView?
  private var original: (UINavigationItem.LargeTitleDisplayMode, UIBarMinimization)?

  func apply(
    _ next: ArrangementSettings, to owner: UIViewController,
    primary: UIScrollView?, secondary: UIScrollView?
  ) {
    defer { settings = next }
    guard let title = next.title else {
      release(owner)
      return
    }
    let item = owner.navigationItem
    if original == nil { original = (item.largeTitleDisplayMode, item.navigationBarMinimization) }
    if next.title != settings?.title {
      switch title {
      case "large":
        owner.navigationController?.navigationBar.prefersLargeTitles = true
        item.largeTitleDisplayMode = .always
      case "inline": item.largeTitleDisplayMode = .never
      default: item.largeTitleDisplayMode = .automatic
      }
    }
    if next.minimization != settings?.minimization || next.adjustment != settings?.adjustment {
      var bar = item.navigationBarMinimization
      switch next.minimization {
      case "never": bar.minimizationBehavior = .never
      case "on-scroll-down": bar.minimizationBehavior = .onScrollDown
      case "on-scroll-up": bar.minimizationBehavior = .onScrollUp
      default: bar.minimizationBehavior = .automatic
      }
      switch next.adjustment {
      case "enabled": bar.safeAreaAdjustment = .enabled
      case "disabled": bar.safeAreaAdjustment = .disabled
      default: bar.safeAreaAdjustment = .automatic
      }
      if bar != item.navigationBarMinimization { item.navigationBarMinimization = bar }
    }
    let scroll: UIScrollView?
    switch next.scroll {
    case "primary": scroll = primary
    case "secondary": scroll = secondary
    default: scroll = nil
    }
    if scroll !== selected || next.scroll != settings?.scroll {
      owner.setContentScrollView(scroll, for: .top)
      selected = scroll
    }
  }

  func release(_ owner: UIViewController) {
    guard let original else { return }
    owner.navigationItem.largeTitleDisplayMode = original.0
    owner.navigationItem.navigationBarMinimization = original.1
    if selected != nil { owner.setContentScrollView(nil, for: .top) }
    selected = nil
    self.original = nil
  }
}
