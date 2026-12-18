import ObjectiveC
import UIKit

@inline(__always)
private func applyControllerMinimum<T: UIView>(_: T, _: UInt32, _: UIViewController) -> Bool {
  false
}

@MainActor
func arrangementCapability(_ host: SessionView) -> UInt32 {
  if #available(iOS 27.1, *) { return 1 << 31 }
  return 0
}

@MainActor
func arrangedParent(_ host: SessionView, _ id: UInt32) -> UIView? {
  if #available(iOS 27.1, *) { return Arrangements.installed(host)?.roots[id]?.view }
  return nil
}

@MainActor
func coveredArrangementRoots(_ host: SessionView) -> Set<UInt32>? {
  if #available(iOS 27.1, *) { return Arrangements.installed(host)?.covered() }
  return nil
}

@MainActor
func closeArrangements(_ host: SessionView) {
  if #available(iOS 27.1, *) { Arrangements.installed(host)?.close(host) }
}

@MainActor
func arrangementOwnsBar(_ host: SessionView, _ controller: UIViewController) -> Bool {
  if #available(iOS 27.1, *) {
    return Arrangements.installed(host)?.ownsBar(controller) == true
  }
  return false
}

@MainActor
func syncArrangements(_ host: SessionView, _ revision: Revision) {
  if #available(iOS 27.1, *), let scene = host.snapshot {
    Arrangements.sync(host, scene, revision)
  }
}

@MainActor
private final class MeasuredPane: UIViewController {
  weak var host: SessionView?
  let node: UInt32
  let generation: UInt32
  private var pending = false

  init(_ host: SessionView, _ id: UInt32, _ generation: UInt32) {
    self.host = host
    self.node = id
    self.generation = generation
    super.init(nibName: nil, bundle: nil)
  }

  required init?(coder: NSCoder) { nil }

  override func loadView() {
    view = UIView()
    view.clipsToBounds = true
    view.backgroundColor = .systemBackground
  }

  override func viewDidLayoutSubviews() {
    super.viewDidLayoutSubviews()
    report()
  }

  override func viewSafeAreaInsetsDidChange() {
    super.viewSafeAreaInsetsDidChange()
    report()
  }

  override func viewLayoutMarginsDidChange() {
    super.viewLayoutMarginsDidChange()
    report()
  }

  override func viewDidAppear(_ animated: Bool) {
    super.viewDidAppear(animated)
    report()
  }

  // UIKit can change bounds and insets in the same layout pass.
  func report() {
    guard !pending, viewIfLoaded?.window != nil else { return }
    pending = true
    DispatchQueue.main.async { [weak self] in
      guard let self else { return }
      self.pending = false
      guard let host = self.host, let session = host.session,
        self.view.window != nil, host.snapshot?.node(self.node)?.generation == self.generation,
        arrangedParent(host, self.node) === self.view
      else { return }
      host.reportContentOwner(
        self.view, rect: self.view.safeAreaLayoutGuide.layoutFrame,
        node: self.node, generation: self.generation, session: session)
    }
  }

  func releaseOwner() {
    let id = ExactContentOwnerId(node: node, generation: generation)
    DispatchQueue.main.async { [weak host] in
      guard let host, let session = host.session,
        host.snapshot?.node(id.node)?.generation == id.generation,
        arrangedParent(host, id.node) == nil
      else { return }
      if exact_session_update_owner(session, id, nil) > 0 { host.take() }
    }
  }
}

@available(iOS 27.1, *)
@MainActor
private final class Arrangements {
  private static let key = unsafeBitCast(Arrangements.self, to: UnsafeRawPointer.self)
  var roots: [UInt32: MeasuredPane] = [:]

  @MainActor
  private final class Pair {
    let controller = UIArrangementViewController()
    let panes: [MeasuredPane]
    let bar = ArrangementBar()
    var ownerNode: UInt32 = 0

    init(_ panes: [MeasuredPane]) {
      self.panes = panes
      controller.setViewController(panes[0], for: .primary)
      controller.setViewController(panes[1], for: .secondary)
    }
  }
  private var pairs: [UInt32: Pair] = [:]

  static func installed(_ host: SessionView) -> Arrangements? {
    objc_getAssociatedObject(host, key) as? Arrangements
  }

  func ownsBar(_ controller: UIViewController) -> Bool {
    pairs.values.contains { pair in
      guard pair.bar.settings?.title != nil, let owner = pair.controller.parent else {
        return false
      }
      return owner === controller || owner.navigationController === controller
    }
  }

  func close(_ host: SessionView) {
    for pair in pairs.values {
      if let owner = pair.controller.parent { pair.bar.release(owner) }
      pair.controller.willMove(toParent: nil)
      pair.controller.view.removeFromSuperview()
      pair.controller.removeFromParent()
    }
    objc_setAssociatedObject(host, Self.key, nil, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
  }

  // UIKit can mark both placements hidden across an animated change.
  // Only suppress a pane when a mounted, opaque sibling covers it.
  func covered() -> Set<UInt32> {
    var hidden = Set<UInt32>()
    for pair in pairs.values {
      let container = pair.controller.viewIfLoaded
      guard let container, container.window != nil else { continue }
      func path(_ pane: MeasuredPane) -> [UIView] {
        var views: [UIView] = []
        var current = pane.viewIfLoaded
        while let view = current, view !== container {
          guard !view.isHidden, view.alpha > 0.01 else { return [] }
          views.append(view)
          current = view.superview
        }
        return current === container ? views : []
      }
      let first = path(pair.panes[0])
      let second = path(pair.panes[1])
      if first.isEmpty { hidden.insert(pair.panes[0].node) }
      if second.isEmpty { hidden.insert(pair.panes[1].node) }
      guard let a = first.first, let b = second.first,
        let (left, right) = zip(first.reversed(), second.reversed()).first(where: { $0 !== $1 }),
        let siblings = left.superview?.subviews,
        let l = siblings.firstIndex(of: left), let r = siblings.firstIndex(of: right)
      else { continue }
      let inFront =
        left.layer.zPosition == right.layer.zPosition
        ? l > r : left.layer.zPosition > right.layer.zPosition
      let (upper, lower) = inFront ? (a, b) : (b, a)
      guard upper.isOpaque, upper.convert(upper.bounds, to: lower).contains(lower.bounds)
      else { continue }
      hidden.insert(pair.panes[inFront ? 1 : 0].node)
    }
    return hidden
  }

  static func sync(_ host: SessionView, _ scene: Snapshot, _ revision: Revision) {
    let current = installed(host)
    guard current != nil || !revision.native_views.isEmpty else { return }
    let state = current ?? Arrangements()
    if current == nil {
      objc_setAssociatedObject(host, key, state, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
    }
    let changed = Set(revision.native_views.map(\.node))
    for id in Set(state.pairs.keys).union(changed) {
      let pair = state.pairs[id]
      let binding: ExactSceneNativeViewData? = scene.row(id, .nativeviewdata)
      let settings = changed.contains(id) ? readSettings(scene, id) : pair?.bar.settings
      let children = scene.children(id)
      guard binding != nil, let settings, children.count == 2,
        children.allSatisfy({ host.views[$0] is UIScrollView }),
        let (owner, ownerNode) = owner(host, scene, id),
        let (target, frame) = host.views[id].map({ ($0, $0.bounds) }) ?? host.placement(id)
      else {
        if let pair { state.remove(host, id, pair) }
        continue
      }
      if let pair,
        pair.controller.parent !== owner
          || !children.elementsEqual(pair.panes.map(\.node))
          || pair.panes.contains(where: { scene.node($0.node)?.generation != $0.generation })
      {
        state.remove(host, id, pair)
      }
      if state.pairs[id] == nil {
        let panes = children.compactMap { child in
          scene.node(child).map { MeasuredPane(host, child, $0.generation) }
        }
        guard panes.count == 2 else { continue }
        let pair = Pair(panes)
        state.pairs[id] = pair
        for pane in panes { state.roots[pane.node] = pane }
        owner.addChild(pair.controller)
      }
      guard let pair = state.pairs[id] else { continue }
      let controller = pair.controller
      for pane in pair.panes where applyControllerMinimum(host, pane.node, pane) {
        pane.report()
      }
      let initial = pair.bar.settings == nil
      if controller.view.superview !== target { target.addSubview(controller.view) }
      if controller.view.frame != frame { controller.view.frame = frame }
      if settings.layout != pair.bar.settings?.layout {
        let animated =
          !initial && controller.view.window != nil && !UIAccessibility.isReduceMotionEnabled
        switch settings.layout {
        case "horizontal":
          controller.updateArrangement(.split.axes(.horizontal), animated: animated)
        case "vertical": controller.updateArrangement(.split.axes(.vertical), animated: animated)
        case "overlay": controller.updateArrangement(.overlay, animated: animated)
        default: controller.updateArrangement(.split, animated: animated)
        }
      }
      if initial {
        controller.didMove(toParent: owner)
        for child in children { host.mount(child, ordering: false) }
      }
      pair.bar.apply(
        settings, to: owner,
        primary: host.views[children[0]] as? UIScrollView,
        secondary: host.views[children[1]] as? UIScrollView)
      pair.ownerNode = ownerNode
      syncBlankLargeTitle(host, owner, ownerNode)
    }
    if state.pairs.isEmpty {
      objc_setAssociatedObject(host, key, nil, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
    }
  }

  private static func owner(_ host: SessionView, _ scene: Snapshot, _ id: UInt32)
    -> (UIViewController, UInt32)?
  {
    var at = Int64(id)
    while at >= 0 {
      if let entry = host.entryByNode[UInt32(at)] {
        return host.controllers[entry.visit].map { ($0, entry.node) }
      }
      at = scene.parent(at)
    }
    return nil
  }

  private static func readSettings(_ scene: Snapshot, _ id: UInt32) -> ArrangementSettings? {
    let payload = stringBytes {
      exact_snapshot_side_text(scene.raw, SceneTable.nativeviewdata.rawValue, UInt64(id), $0)
    }
    let prefix = "arranged-panes\0"
    guard payload.hasPrefix(prefix) else { return nil }
    let data = Data(payload.dropFirst(prefix.count).utf8)
    return try? JSONDecoder().decode(ArrangementSettings.self, from: data)
  }

  private func remove(_ host: SessionView, _ id: UInt32, _ pair: Pair) {
    pairs[id] = nil
    if let owner = pair.controller.parent {
      pair.bar.release(owner)
      if pair.ownerNode != 0, let entry = host.entryByNode[pair.ownerNode],
        host.controllers[entry.visit] === owner
      {
        syncBlankLargeTitle(host, owner, entry.node)
      }
    }
    pair.controller.willMove(toParent: nil)
    for pane in pair.panes where roots[pane.node] === pane {
      roots[pane.node] = nil
      host.mount(pane.node)
      pane.releaseOwner()
    }
    pair.controller.view.removeFromSuperview()
    pair.controller.removeFromParent()
  }
}

@MainActor @inline(__always)
private func syncBlankLargeTitle<T: UIView>(_: T, _: UIViewController, _: UInt32) {}
