import UIKit

// Work in tab coordinates throughout. A clipping ancestor can hide part
// of the bar or keep one column from reaching the edge of the content.
@MainActor
private func visibleRect(_ view: UIView, in root: UIView) -> CGRect {
  var rect = view.convert(view.bounds, to: root).intersection(root.bounds)
  var next: UIView? = view
  while let parent = next {
    if parent.isHidden || parent.alpha <= 0 { return .null }
    if parent.clipsToBounds || parent is UIWindow {
      rect = rect.intersection(parent.convert(parent.bounds, to: root))
    }
    next = parent.superview
  }
  return rect
}

func adjoiningSide(page: CGRect, content: CGRect, rail: CGRect, pixel: CGFloat) -> UInt32 {
  let shared = page.intersection(content)
  guard !shared.isEmpty, !rail.isEmpty, rail.minY < shared.maxY, rail.maxY > shared.minY else {
    return 1
  }
  if rail.midX < content.midX {
    return rail.minX < content.minX && page.minX <= content.minX + pixel ? 2 : 1
  }
  return rail.maxX > content.maxX && page.maxX >= content.maxX - pixel ? 3 : 1
}

// UIKit can shift the selected controller, reserve space inside it, or
// combine both. Count only the extra reservation beyond the tab safe area.
func sidebarSplit(
  _ bounds: CGRect, child: CGRect, inherited: UIEdgeInsets, safe: UIEdgeInsets, extra: UIEdgeInsets
) -> (slice: CGRect, remainder: CGRect) {
  func width(_ offset: CGFloat, _ edge: KeyPath<UIEdgeInsets, CGFloat>) -> CGFloat {
    let added = safe[keyPath: edge] - extra[keyPath: edge]
    return max(0, offset) + max(0, added - max(0, inherited[keyPath: edge] - offset))
  }
  // A local writing direction override need not move UIKit's sidebar.
  let left = width(child.minX - bounds.minX, \.left)
  let right = width(bounds.maxX - child.maxX, \.right)
  return bounds.divided(atDistance: max(left, right), from: left > right ? .minXEdge : .maxXEdge)
}

@MainActor
func readAdjacentBar(_ owner: UIViewController, _ band: inout ExactNativeBand) {
  guard #available(iOS 18.0, *), let view = owner.viewIfLoaded, let window = view.window else {
    return
  }
  band.available = 1
  band.bar_side = 1
  guard let tabs = owner.tabBarController, let root = tabs.viewIfLoaded, root.window === window,
    let selected = tabs.selectedViewController, let child = selected.viewIfLoaded,
    view.isDescendant(of: child)
  else { return }

  let content: CGRect
  let rail: CGRect
  if root.traitCollection.userInterfaceIdiom == .pad, tabs.mode != .tabBar, !tabs.sidebar.isHidden {
    let split = sidebarSplit(
      root.bounds, child: child.convert(child.bounds, to: root),
      inherited: root.safeAreaInsets, safe: child.safeAreaInsets,
      extra: selected.additionalSafeAreaInsets)
    content = split.remainder
    rail = split.slice.intersection(visibleRect(root, in: root))
  } else if #available(iOS 27.1, *), root.traitCollection.userInterfaceIdiom == .phone,
    !tabs.isTabBarHidden
  {
    let bar = tabs.tabBar
    guard bar.window === window, FoldHost.verticalBarEdgeCode(of: bar) >= 2,
      bar.bounds.height > bar.bounds.width
    else { return }
    content = tabs.contentLayoutGuide.layoutFrame
    rail = visibleRect(bar, in: root)
  } else {
    return
  }
  band.bar_side = adjoiningSide(
    page: visibleRect(view, in: root), content: content, rail: rail,
    pixel: 1 / root.traitCollection.displayScale)
  if band.bar_side > 1 { band.bar_width = Float(rail.width) }
}
