import ObjectiveC
import UIKit

// The list stays in its authored session and keeps its node identity. Only
// its mounting view and the controller that supplies its bounds change.
@MainActor
private final class ResultPane: UIViewController {
  weak var host: SessionView?
  weak var source: UIViewController?
  weak var search: UISearchController?
  let outlet: UInt32
  let route: UInt32
  var root: UInt32 = 0
  var generation: UInt32 = 0
  private var pending = false
  var base: UInt64?
  private weak var obscured: UIView?
  private var priorBar: (large: Bool, hidden: Bool)?
  private var blank: UIViewController?

  var visible: Bool {
    if let nav = parent as? UINavigationController { return nav.topViewController === self }
    return parent != nil && viewIfLoaded?.isHidden == false
  }

  init(
    _ host: SessionView, _ source: UIViewController, _ search: UISearchController,
    _ entry: ExactSceneEntry
  ) {
    self.host = host
    self.source = source
    self.search = search
    self.outlet = entry.outlet
    self.route = entry.node
    super.init(nibName: nil, bundle: nil)
  }

  required init?(coder: NSCoder) { nil }

  override func loadView() {
    view = UIView()
    view.backgroundColor = .systemBackground
    view.clipsToBounds = true
    view.isHidden = true
  }

  override func viewDidLayoutSubviews() {
    super.viewDidLayoutSubviews()
    report()
  }

  override func viewLayoutMarginsDidChange() {
    super.viewLayoutMarginsDidChange()
    report()
  }

  override func viewSafeAreaInsetsDidChange() {
    super.viewSafeAreaInsetsDidChange()
    report()
  }

  func report() {
    guard !pending, root != 0, viewIfLoaded?.window != nil else { return }
    pending = true
    DispatchQueue.main.async { [weak self] in
      guard let self else { return }
      self.pending = false
      guard let host = self.host, let session = host.session,
        self.view.window != nil, host.snapshot?.node(self.root)?.generation == self.generation,
        resultParent(host, self.root) === self.view
      else { return }
      host.reportContentOwner(
        self.view, rect: self.view.safeAreaLayoutGuide.layoutFrame,
        node: self.root, generation: self.generation, session: session)
    }
  }

  func retire() {
    detach()
    guard root != 0, let host else { return }
    let id = ExactContentOwnerId(node: root, generation: generation)
    DispatchQueue.main.async { [weak host] in
      guard let host, let session = host.session,
        host.snapshot?.node(id.node)?.generation == id.generation,
        resultParent(host, id.node) == nil
      else { return }
      if exact_session_update_owner(session, id, nil) > 0 { host.take() }
    }
  }

  func detach() {
    obscured?.accessibilityElementsHidden = false
    obscured = nil
    if let nav = parent as? UINavigationController {
      let pages =
        host?.snapshot?.entries.compactMap { entry -> UIViewController? in
          guard entry.outlet == outlet, entry.column == 1, entry.modal_group == 0 else {
            return nil
          }
          return host?.controllers[entry.visit]
        } ?? []
      let stack = pages.isEmpty ? blank.map { [$0] } ?? [] : pages
      let front = nav.topViewController === self
      nav.setViewControllers(stack, animated: false)
      if front, let priorBar {
        nav.navigationBar.prefersLargeTitles = priorBar.large
        nav.setNavigationBarHidden(priorBar.hidden, animated: false)
      }
      priorBar = nil
      blank = nil
      return
    }
    guard parent != nil else { return }
    willMove(toParent: nil)
    view.removeFromSuperview()
    removeFromParent()
  }

  var detail: ExactSceneEntry? {
    host?.snapshot?.entries.last {
      $0.outlet == outlet && $0.column == 1 && $0.modal_group == 0
    }
  }

  func layout(_ frames: [CGRect]) {
    guard let host, let source, let search else {
      detach()
      return
    }
    // Dismissal can finish while UIKit still owns the outgoing view.
    // Keep the subtree offscreen until the next presentation.
    guard search.isActive else {
      base = nil
      detach()
      return
    }
    let top = detail?.visit ?? 0
    if base == nil { base = top }
    guard root != 0, source.navigationController?.topViewController === source else {
      detach()
      return
    }
    let projected = frames.count == 2
    let secondary = projected ? host.splitColumnNav(outlet, 1) : nil
    let show = !projected || base == top
    if let secondary, let split = secondary.parent as? UISplitViewController,
      source.navigationController?.parent === split
    {
      if show {
        if parent !== secondary { detach() }
        if secondary.topViewController !== self {
          blank = top == 0 ? secondary.topViewController : nil
          priorBar = (secondary.navigationBar.prefersLargeTitles, secondary.isNavigationBarHidden)
          navigationItem.title = NSLocalizedString(
            "Search Results", comment: "Title of the search detail column")
          navigationItem.largeTitleDisplayMode = .always
          view.isHidden = false
          view.layer.zPosition = 0
          secondary.navigationBar.prefersLargeTitles = true
          secondary.setViewControllers([self], animated: false)
          secondary.setNavigationBarHidden(false, animated: false)
          report()
        }
        return
      }
      if parent === secondary { return }
    }
    guard let owner = projected ? host.hostViewController() : source else {
      detach()
      return
    }
    let container: UIView = projected ? host : owner.view
    let frame = projected ? frames[1] : container.bounds
    let moved = parent !== owner || view.frame != frame
    if parent !== owner {
      detach()
      // Offscreen navigation can release a controller before removing its view.
      guard parent == nil, transitionCoordinator == nil else { return }
      if view.superview != nil { view.removeFromSuperview() }
      owner.addChild(self)
      view.autoresizingMask = projected ? [] : [.flexibleWidth, .flexibleHeight]
      container.addSubview(view)
      view.frame = frame
      didMove(toParent: owner)
    } else if view.frame != frame {
      view.frame = frame
    }
    let covered = projected ? secondary?.view : host.views[route]
    if obscured !== covered || !show {
      obscured?.accessibilityElementsHidden = false
      obscured = nil
    }
    // The results controller wraps the authored subtree. Match the front sibling's
    // rank so the subview order also decides painting and hit testing.
    let rank =
      projected || !show
      ? 0
      : container.subviews.reduce(CGFloat.zero) {
        $1 === view ? $0 : max($0, $1.layer.zPosition)
      }
    if view.layer.zPosition != rank { view.layer.zPosition = rank }
    if show {
      if let covered, !covered.accessibilityElementsHidden, !view.isDescendant(of: covered) {
        covered.accessibilityElementsHidden = true
        obscured = covered
      }
      if container.subviews.last !== view { container.bringSubviewToFront(view) }
    }
    let visibilityChanged = view.isHidden == show
    if visibilityChanged { view.isHidden = !show }
    if moved || visibilityChanged { report() }
  }
}

@MainActor
private final class SearchPanes {
  private static let key = unsafeBitCast(SearchPanes.self, to: UnsafeRawPointer.self)
  var panes: [UInt64: ResultPane] = [:]
  var roots: [UInt32: ResultPane] = [:]

  static func installed(_ host: SessionView) -> SearchPanes? {
    objc_getAssociatedObject(host, key) as? SearchPanes
  }

  static func bind(_ host: SessionView, _ scene: Snapshot, _ geometry: inout [UInt32]) {
    let state = installed(host) ?? SearchPanes()
    var old = state.panes
    state.panes.removeAll(keepingCapacity: true)
    state.roots.removeAll(keepingCapacity: true)
    for entry in scene.entries where entry.column == 0 && entry.modal_group == 0 {
      guard let source = host.controllers[entry.visit],
        let search = source.navigationItem.searchController,
        let chrome: ExactSceneChrome = scene.row(entry.node, .chrome),
        let row = scene.children(chrome.header).compactMap({ id -> ExactSceneChromeItem? in
          guard let item: ExactSceneChromeItem = scene.row(id, .chromeitem),
            item.route == entry.node, item.flags & 4 != 0
          else { return nil }
          return item
        }).first
      else { continue }
      let root = row.results
      let generation = scene.node(root)?.generation ?? 0
      let pane: ResultPane
      if let previous = old[entry.visit], previous.source === source, previous.search === search,
        previous.route == entry.node, previous.outlet == entry.outlet
      {
        old[entry.visit] = nil
        pane = previous
      } else {
        pane = ResultPane(host, source, search, entry)
      }
      // The search owns the selection even while its list is absent or replaced.
      if pane.root != root || pane.generation != generation {
        pane.retire()
        if pane.root != 0 && scene.node(pane.root) != nil { geometry.append(pane.root) }
        pane.root = root
        pane.generation = generation
        if root != 0 { geometry.append(root) }
      }
      state.panes[entry.visit] = pane
      if root != 0 { state.roots[root] = pane }
    }
    for pane in old.values {
      pane.retire()
      if pane.root != 0 && scene.node(pane.root) != nil { geometry.append(pane.root) }
    }
    objc_setAssociatedObject(
      host, key, state.panes.isEmpty ? nil : state, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
    if !state.panes.isEmpty || !old.isEmpty { host.layoutEntries() }
  }

  func frames(_ host: SessionView) -> [CGRect] {
    FoldHost.columnFrames(session: host.session, activeCols: [0, 1], height: host.bounds.height)
  }
}

@MainActor
func searchDetailRoot(_ nav: UINavigationController) -> UIViewController? {
  nav.viewControllers.first as? ResultPane
}

// The router retains the covered visits. Only the segment opened from
// search belongs above the result controller in UIKit.
@MainActor
func searchDetailStack(_ nav: UINavigationController, _ pages: [UIViewController])
  -> [UIViewController]?
{
  guard let pane = nav.viewControllers.first as? ResultPane, let base = pane.base,
    pane.search?.isActive == true
  else { return nil }
  if base == 0 { return [pane] + pages }
  guard let page = pane.host?.controllers[base], let index = pages.firstIndex(of: page) else {
    return nil
  }
  return [pane] + pages.dropFirst(index + 1)
}

@MainActor
func searchDetailBase(_ controller: UIViewController?) -> UInt64? {
  (controller as? ResultPane)?.base
}

// A slot can turn over without changing the field's numeric relation.
@MainActor
func replacedSearchRoot(_ host: SessionView, _ scene: Snapshot) -> Bool {
  guard let state = SearchPanes.installed(host) else { return false }
  return state.roots.values.contains { scene.node($0.root)?.generation != $0.generation }
}

@MainActor
func bindSearchPanes(_ host: SessionView, _ scene: Snapshot, _ geometry: inout [UInt32]) {
  SearchPanes.bind(host, scene, &geometry)
}

@MainActor
func searchScrollRoute(_ view: UIView) -> UInt32? {
  guard let pane = view.next as? ResultPane, pane.viewIfLoaded === view else { return nil }
  return pane.route
}

@MainActor
func resultParent(_ host: SessionView, _ id: UInt32) -> UIView? {
  SearchPanes.installed(host)?.roots[id]?.view
}

// The session publishes a logical tree that can bypass the native view
// hiding a result list or the detail underneath it. Read the installed panes
// once per tree request. In compact layout the route contains its own results.
@MainActor
func coveredSearchRoots(_ host: SessionView) -> Set<UInt32>? {
  guard let state = SearchPanes.installed(host), !state.roots.isEmpty else { return nil }
  var covered = Set<UInt32>()
  for (id, pane) in state.roots {
    if !pane.visible {
      covered.insert(id)
    } else if pane.parent !== pane.source, let detail = pane.detail {
      covered.insert(detail.node)
    }
  }
  return covered
}

@MainActor
func layoutSearchPanes(_ host: SessionView) {
  guard let state = SearchPanes.installed(host) else { return }
  let frames = state.frames(host)
  for pane in state.panes.values { pane.layout(frames) }
}

@MainActor
func reportSearchKeyboards(_ host: SessionView) {
  guard let state = SearchPanes.installed(host) else { return }
  for pane in state.roots.values { pane.report() }
}

@MainActor
func revealSearchResults(_ host: SessionView, _ bar: UISearchBar) {
  guard let state = SearchPanes.installed(host),
    let pane = state.panes.values.first(where: { $0.search?.searchBar === bar }),
    pane.root == 0 || !pane.visible
  else { return }
  pane.base = nil
  pane.layout(state.frames(host))
}

@MainActor
func searchSidebar(_ host: SessionView, _ outlet: UInt32, _ frame: CGRect) -> CGRect {
  guard let state = SearchPanes.installed(host),
    state.panes.values.contains(where: {
      $0.outlet == outlet && $0.source === host.navigation[outlet]?.topViewController
    })
  else { return frame }
  return state.frames(host).first ?? frame
}
