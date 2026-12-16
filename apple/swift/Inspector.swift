import UIKit

// UIKit can make room for an inspector by hiding an adjacent sidebar.
// A physical gap confines the split to the detail's own region.
@available(iOS 26.0, *)
@MainActor
private final class DetailSplit: UISplitViewController, UISplitViewControllerDelegate {
  weak var host: SessionView?
  var entry: ExactSceneEntry?
  private var generation: UInt32 = 0
  lazy var panel = UINavigationController()
  private var sheetBackground: (content: UIView, color: UIColor?, opaque: Bool)?

  init(_ host: SessionView, _ detail: UINavigationController) {
    self.host = host
    super.init(style: .doubleColumn)
    preferredDisplayMode = .secondaryOnly
    displayModeButtonVisibility = .never
    presentsWithGesture = false
    setViewController(detail, for: .secondary)
    // The outer split already moves the stack. Letting UIKit merge it
    // again can report a pop while the viewport is still expanded.
    setViewController(detail, for: .compact)
    delegate = self
  }

  required init?(coder: NSCoder) { nil }

  private weak var sidebar: UINavigationController?

  func share(_ primary: UINavigationController, frames: [CGRect]) -> Bool {
    guard adjacentSplitColumns(frames), let parent, let host,
      sidebar === primary || (primary.parent === parent && primary.view.superview === host)
    else {
      releaseSidebar()
      return false
    }
    let frame = frames[0].union(frames[1])
    if traitCollection.horizontalSizeClass != .regular {
      // UIKit can publish compact traits before it collapses or the columns resize.
      if sidebar === primary && (!isCollapsed || frame.width > host.bounds.width.rounded(.up)) {
        return true
      }
      releaseSidebar()
      return false
    }
    if sidebar === primary, view.frame == frame, preferredPrimaryColumnWidth == frames[0].width {
      return true
    }
    if view.frame != frame { view.frame = frame }
    if preferredPrimaryColumnWidth != frames[0].width {
      preferredPrimaryColumnWidth = frames[0].width
    }
    if sidebar !== primary {
      releaseSidebar()
      preserveSidebarEdit(primary)
      primary.willMove(toParent: nil)
      primary.view.removeFromSuperview()
      primary.removeFromParent()
      sidebar = primary
      preferredDisplayMode = .automatic
      displayModeButtonVisibility = .automatic
      presentsWithGesture = true
      setViewController(primary, for: .primary)
    }
    view.layoutIfNeeded()
    return true
  }

  private func releaseSidebar() {
    guard let primary = sidebar, let parent, let host else { return }
    preserveSidebarEdit(primary)
    refreshSidebar(host, primary, nil, force: false)
    sidebar = nil
    setViewController(nil, for: .primary)
    preferredDisplayMode = .secondaryOnly
    displayModeButtonVisibility = .never
    presentsWithGesture = false
    parent.addChild(primary)
    host.addSubview(primary.view)
    primary.didMove(toParent: parent)
  }

  override func willMove(toParent parent: UIViewController?) {
    if parent == nil {
      clear()
      releaseSidebar()
    }
    super.willMove(toParent: parent)
  }

  func clear() {
    guard entry != nil else { return }
    entry = nil
    if let host { refreshInspectorPaint(host, panel, nil) }
    if let saved = sheetBackground {
      saved.content.backgroundColor = saved.color
      saved.content.isOpaque = saved.opaque
    }
    sheetBackground = nil
    panel.setViewControllers([], animated: false)
    setViewController(nil, for: .inspector)
  }

  func showInfo(_ next: ExactSceneEntry) -> Bool {
    guard let host, let stamp = host.snapshot?.node(next.node)?.generation else { return false }
    view.layoutIfNeeded()
    guard !isCollapsed else {
      if next.column == 3 { settle(next, stamp, attached: false) }
      clear()
      return false
    }
    if entry?.visit == next.visit, generation == stamp, entry?.node == next.node {
      if next.column != 3 { settle(next, stamp, attached: true) }
      return true
    }
    clear()
    if let sheet = host.modals.navigation[next.modal_group] {
      // The dismissal delegate settles a drag before moving this visit.
      if sheet.isBeingDismissed || sheet.transitionCoordinator?.isInteractive == true {
        return false
      }
      host.modals.retire(keeping: [])
    }
    entry = next
    generation = stamp
    // UIKit supplies the column material. Keep the route's own paint above it.
    let controller = host.modalEntryController(next)
    // A replacement split can request the same visit before the old split leaves.
    // Release its navigation item and restore its sheet backing before taking either.
    if let previous = controller.navigationController?.splitViewController as? DetailSplit,
      previous !== self, previous.panel === controller.navigationController
    {
      previous.clear()
    }
    let content = controller.view!
    sheetBackground = (content, content.backgroundColor, content.isOpaque)
    content.backgroundColor = .clear
    content.isOpaque = false
    panel.setViewControllers([controller], animated: false)
    setViewController(panel, for: .inspector)
    show(.inspector)
    view.layoutIfNeeded()
    let attached = isShowing(.inspector)
    if attached {
      refreshInspectorPaint(host, panel, next)
    } else {
      clear()
    }
    if attached || next.column == 3 { settle(next, stamp, attached: attached) }
    return attached
  }

  private func settle(_ next: ExactSceneEntry, _ stamp: UInt32, attached: Bool) {
    DispatchQueue.main.async { [weak self] in
      guard let self, let host = self.host, let session = host.session,
        self.view.window != nil, self.parent != nil,
        host.entryByNode[next.node]?.visit == next.visit,
        host.snapshot?.node(next.node)?.generation == stamp
      else { return }
      if attached {
        guard self.entry?.visit == next.visit, self.generation == stamp,
          self.isShowing(.inspector), !self.isCollapsed,
          host.controllers[next.visit]?.navigationController === self.panel
        else { return }
      } else if self.entry != nil {
        return
      }
      let id = ExactContentOwnerId(node: next.node, generation: stamp)
      let result = exact_session_attach_inspector(session, next.visit, id, attached)
      if result > 0 { host.take() }
      if result < 0 { host.refuse(host.sessionError()) }
    }
  }

  private func reconcile() {
    DispatchQueue.main.async { [weak self] in
      guard let self, self.parent != nil, self.view.window != nil,
        let host = self.host, let snapshot = host.snapshot
      else { return }
      // A trait-only collapse need not trigger another host resize.
      if self.isCollapsed, let primary = self.sidebar,
        let outlet = host.navigation.first(where: { $0.value === primary })?.key
      {
        host.layoutSplitColumns(outlet)
      }
      // An expansion can move an already presented sheet. If UIKit
      // declines the inspector the same visit must remain on screen.
      if syncInspector(host, snapshot.entries) == nil { host.presentWaitingModals() }
    }
  }

  override func viewDidAppear(_ animated: Bool) {
    super.viewDidAppear(animated)
    if entry != nil { reconcile() }
  }

  func splitViewController(
    _ svc: UISplitViewController,
    topColumnForCollapsingToProposedTopColumn proposed: UISplitViewController.Column
  ) -> UISplitViewController.Column {
    // Release the panel before UIKit can present it over the route's sheet.
    clear()
    return proposed
  }

  func splitViewControllerDidCollapse(_ svc: UISplitViewController) { reconcile() }
  func splitViewControllerDidExpand(_ svc: UISplitViewController) { reconcile() }

  func splitViewController(
    _ svc: UISplitViewController, willHide column: UISplitViewController.Column
  ) {
    guard column == .inspector, let entry else { return }
    let stamp = generation
    let finish = { [weak self] in
      guard let self, let host = self.host, self.view.window != nil, !self.isCollapsed,
        !self.isShowing(.inspector), self.entry?.visit == entry.visit,
        host.entryByNode[entry.node]?.visit == entry.visit,
        host.snapshot?.node(entry.node)?.generation == stamp,
        host.controllers[entry.visit]?.navigationController === self.panel
      else { return }
      if host.entryByNode[entry.node]?.backGuarded == true {
        self.show(.inspector)
        host.postBack(entry.outlet)
      } else {
        host.postBack(entry.outlet, dismissModal: (entry.visit, 1))
      }
    }
    if let transitionCoordinator,
      transitionCoordinator.animate(
        alongsideTransition: nil,
        completion: { context in
          if !context.isCancelled { DispatchQueue.main.async { finish() } }
        })
    {
      return
    }
    DispatchQueue.main.async { finish() }
  }
}

private func adjacentSplitColumns(_ frames: [CGRect]) -> Bool {
  guard frames.count == 2,
    !frames[0].isEmpty, !frames[1].isEmpty
  else { return false }
  return frames[0].maxX == frames[1].minX || frames[1].maxX == frames[0].minX
}

@MainActor func emptyDetailFrames(
  _ host: SessionView, outlet: UInt32, projected: () -> [CGRect]
) -> [CGRect]? {
  guard #available(iOS 26.0, *), host.traitCollection.horizontalSizeClass == .regular,
    let primary = host.navigation[outlet], primary.viewControllers.count == 1,
    let tag = primary.topViewController?.viewIfLoaded?.tag, let id = UInt32(exactly: tag),
    let entry = host.entryByNode[id], entry.outlet == outlet,
    host.routeSplitWidths()[entry.route] != nil
  else { return nil }
  let frames = projected()
  return adjacentSplitColumns(frames) ? frames : nil
}

@MainActor func shareSplitColumns(
  _ primary: UINavigationController, _ secondary: UINavigationController, _ frames: [CGRect]
) -> Bool {
  guard #available(iOS 26.0, *), let split = secondary.splitViewController as? DetailSplit else {
    return false
  }
  let shared = split.share(primary, frames: frames)
  if shared, let host = split.host { refreshSidebar(host, primary, secondary, force: false) }
  return shared
}

@inline(__always) private func preserveSidebarEdit<T: UIViewController>(_ primary: T) {}

@inline(__always) private func refreshSidebar<T: UIView>(
  _: T, _: UINavigationController, _: UINavigationController?, force: Bool
) {}

@MainActor func makeColumnContainer(_ host: SessionView, _ nav: UINavigationController)
  -> UIViewController
{
  if #available(iOS 26.0, *) { return DetailSplit(host, nav) }
  return nav
}

@MainActor func columnContainer(_ nav: UINavigationController) -> UIViewController {
  if #available(iOS 26.0, *), let split = nav.splitViewController as? DetailSplit { return split }
  return nav
}

@MainActor func inspectorGuardsDetail(_ host: SessionView, _ nav: UINavigationController) -> Bool {
  guard #available(iOS 26.0, *), let split = nav.splitViewController as? DetailSplit,
    let info = split.entry, let current = host.entryByNode[info.node], current.visit == info.visit
  else { return false }
  return current.backGuarded
}

@MainActor func mountedInspector(_ host: SessionView) -> UInt64? {
  inspectorChrome(host)?.1.visit
}

@MainActor func inspectorChrome(_ host: SessionView) -> (UINavigationController, ExactSceneEntry)? {
  if #available(iOS 26.0, *) {
    for nav in host.splitColumnNavs() {
      if let split = nav.splitViewController as? DetailSplit, let entry = split.entry {
        return (split.panel, entry)
      }
    }
  }
  return nil
}

// The detail scroller can extend behind the inspector. Let UIKit traverse
// the inspector first, keeping the native bars ahead of both columns.
@MainActor func inspectorAutomation(
  _ host: SessionView, _ content: [Any], container: @MainActor (NSObject) -> UIView?
) -> [Any] {
  // A modal can scope the list to a single element. Keep it scoped.
  guard content.count > 1, let (nav, entry) = inspectorChrome(host),
    host.entryByNode[entry.node]?.visit == entry.visit,
    let panel = nav.viewIfLoaded, panel.window != nil,
    content.contains(where: {
      ($0 as? NSObject).flatMap(container)?.isDescendant(of: panel) == true
    })
  else { return content }
  var ancestor: UIView? = panel
  while let view = ancestor, view !== host {
    if view.isHidden || view.accessibilityElementsHidden || view.alpha <= 0.01 { return content }
    ancestor = view.superview
  }
  guard ancestor === host else { return content }
  return [panel] + content
}

@MainActor func syncInspector(_ host: SessionView, _ entries: [ExactSceneEntry]) -> UInt64? {
  guard #available(iOS 26.0, *) else { return nil }
  let info = entries.first { $0.presentation == ScenePresentation.inspector.rawValue }
  var mounted: UInt64?
  for nav in host.splitColumnNavs() {
    guard let split = nav.splitViewController as? DetailSplit else { continue }
    // Orders restart in each column and each modal group on a tabbed stack.
    // The selected detail is the last occupied non-placeholder column.
    if let info, let owner = host.splitColumnOwner(nav),
      owner.outlet == info.outlet || info.outlet == 0,
      host.entriesForPop(owner.outlet).map(\.column).max() == owner.column,
      split.showInfo(info)
    {
      mounted = info.visit
    } else {
      split.clear()
    }
    #if BACK_GUARDS
      // The inspector can veto Back without a change to the detail row.
      if let top = nav.topViewController, let node = UInt32(exactly: top.view.tag),
        let detail = host.entryByNode[node]
      {
        host.updateBackGuard(detail)
      }
    #endif
  }
  return mounted
}

@inline(__always)
private func refreshInspectorPaint<T: UIView>(_: T, _: UINavigationController, _: ExactSceneEntry?)
{}
