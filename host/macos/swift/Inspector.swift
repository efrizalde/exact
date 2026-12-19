import AppKit

@MainActor
private final class MacInspector {
  private var size: CGSize?
  private var split: NSSplitViewController?
  private var panes: [AppRoutePane] = []
  private var observations: [NSKeyValueObservation] = []
  private weak var host: SessionView?
  private(set) var measuring = false

  // AppKit keeps a text view's selection and marked text across windows.
  // A single-line field borrows a different editor in the destination.
  static func move(_ page: NSView, to parent: NSView, id: UInt32, in scene: Snapshot) {
    guard let from = page.window, let to = parent.window, from !== to,
      let responder = from.firstResponder as? NSView, responder.isDescendant(of: page),
      let sheet = (from as? MacRouteSheet) ?? (to as? MacRouteSheet),
      scene.entries.contains(where: { $0.node == id && $0.visit == sheet.visit })
    else {
      parent.addSubview(page)
      return
    }
    let editor = responder as? NSTextView
    let field = editor?.isFieldEditor == true ? editor?.delegate as? NSTextField : nil
    let selection = field == nil ? nil : editor?.selectedRange()
    let target = (field as NSView?) ?? responder
    parent.addSubview(page)
    guard target.window === to, !target.isHiddenOrHasHiddenAncestor,
      to.makeFirstResponder(target)
    else { return }
    sheet.previous = nil
    if let selection, let current = field?.currentEditor() as? NSTextView,
      NSMaxRange(selection) <= current.string.utf16.count
    {
      current.setSelectedRange(selection)
    }
  }

  func resized(_ host: SessionView) -> Bool {
    size.map { $0 != host.bounds.size } ?? false
  }

  // The document keeps its viewport. Only the detail column is divided.
  func reconcile(_ host: SessionView, _ snapshot: Snapshot, changed: Bool) -> Bool {
    guard changed || resized(host), let session = host.session, let window = host.window else {
      return false
    }
    let entries = snapshot.entries
    guard
      let info = entries.first(where: { $0.presentation == ScenePresentation.inspector.rawValue }),
      let detail = entries.last(where: {
        $0.modal_group == 0 && $0.column > 0 && $0.column < 3
          && $0.outlet == info.outlet && host.routeRoots.visible.contains($0.node)
      }),
      let stamp = snapshot.node(info.node)?.generation,
      let generation = snapshot.node(detail.node)?.generation
    else {
      retire()
      return false
    }
    let panel = ExactContentOwnerId(node: info.node, generation: stamp)
    let body = ExactContentOwnerId(node: detail.node, generation: generation)
    if !panes.isEmpty
      && (!panes[0].belongs(to: window, owner: body)
        || !panes[1].belongs(to: window, owner: panel))
    {
      retire()
    }
    let row = macInspectorColumn(session)
    let frame = CGRect(
      x: CGFloat(row.x_px), y: 0, width: CGFloat(row.width_px), height: host.bounds.height)
    let fits = row.visible && row.column == detail.column && layout(host, body, panel, frame)
    if !fits { retire() }
    size = host.bounds.size
    if fits != (info.column == 3) {
      let result = exact_session_attach_inspector(session, info.visit, panel, fits)
      if result > 0 { return true }
      if result == -2 {
        host.routeSheets.retryAttachment()
        return false
      }
      retire()
      return false
    }
    guard fits, host.routeSheets.front == nil else { return false }
    for pane in panes {
      if let id = pane.splitOwner, host.routeOwners.pane(id.node, id.generation) !== pane {
        _ = host.attachRoute(id, to: pane)
      }
    }
    // Settlement follows acknowledgement. Publish both panes before the next scene.
    sample()
    return false
  }

  private func layout(
    _ host: SessionView, _ body: ExactContentOwnerId, _ panel: ExactContentOwnerId, _ frame: CGRect
  ) -> Bool {
    guard frame.width > 0 && frame.height > 0 else { return false }
    if split == nil {
      self.host = host
      let controller = NSSplitViewController()
      controller.splitView.isVertical = true
      controller.splitView.dividerStyle = .thin
      controller.view.frame = frame
      for id in [body, panel] {
        let pane = AppRoutePane(frame: controller.view.bounds)
        pane.splitOwner = id
        pane.split = controller.splitView
        let child = NSViewController()
        child.view = pane
        let item =
          panes.isEmpty
          ? NSSplitViewItem(viewController: child)
          : NSSplitViewItem(inspectorWithViewController: child)
        item.canCollapse = false
        controller.addSplitViewItem(item)
        panes.append(pane)
        observations.append(pane.observe(\.safeAreaInsets) { view, _ in view.needsLayout = true })
        pane.onLayout = { [weak self] in
          guard let self, self.host?.routeSheets.transitioning == false else { return }
          self.measure()
        }
      }
      host.addSubview(controller.view)
      split = controller
    }
    guard let split else { return false }
    if split.view.frame != frame { split.view.frame = frame }
    split.view.layoutSubtreeIfNeeded()
    return split.splitViewItems.allSatisfy {
      !$0.isCollapsed && $0.viewController.view.bounds.width > 0
    }
  }

  func measure() {
    guard !measuring, split != nil else { return }
    measuring = true
    DispatchQueue.main.async { [weak self] in
      guard let self else { return }
      self.measuring = false
      self.sample()
    }
  }

  private func sample() {
    guard let host, !host.retired else { return }
    for pane in panes {
      guard let id = pane.splitOwner,
        host.routeOwners.pane(id.node, id.generation) === pane
      else { continue }
      host.reportRoute(id, content: pane)
    }
  }

  func retire() {
    size = nil
    observations.removeAll()
    if let host, let pane = panes.last, let panel = pane.splitOwner,
      host.routeOwners.pane(panel.node, panel.generation) === pane
    {
      saveMacInspectorReader(host, panel)
    }
    for pane in panes {
      pane.onLayout = nil
      if let host, let id = pane.splitOwner, host.detachRoute(id, from: pane) {
        host.reportRoute(id, content: nil)
      }
    }
    panes.removeAll()
    split?.view.removeFromSuperview()
    split = nil
    host = nil
  }
}
