@MainActor func appSearchField(_ host: SessionView, _ id: UInt32) -> NSTextField? {
  guard !host.retired, !host.routeSheets.transitioning,
    let window = macInputWindow(host), let scene = host.snapshot,
    let item = window.toolbar?.items.last as? NSSearchToolbarItem,
    let field = item.searchField as? MacHeaderSearch, field.nodeId == id,
    field.owner === host, field.isEnabled,
    scene.acceptsTarget(id, generation: field.generation)
  else { return nil }
  return field
}

@MainActor func focusAppSearchField(_ host: SessionView, _ id: UInt32, _ notifyEngine: Bool)
  -> Bool?
{
  guard let field = appSearchField(host, id) as? MacHeaderSearch,
    let item = macInputWindow(host)?.toolbar?.items.last as? NSSearchToolbarItem
  else { return nil }
  // At compact widths the item starts as a button. AppKit expands it and owns focus.
  if host.activeFocusedMacNodeId() != id { item.beginSearchInteraction() }
  guard field.host === host, host.activeFocusedMacNodeId() == id else {
    return false
  }
  // The toolbar can install the shared editor before the field's editing delegate is called.
  if notifyEngine { host.deliverFieldFocus(nodeId: id, focused: true) }
  return true
}

@MainActor func macToolbarSearch(
  _ host: SessionView, _ scene: Snapshot, _ window: NSWindow, _ toolbar: MacToolbarHost,
  _ routes: Set<UInt32>, _ actions: [MacToolbarHost.Action]
) -> NSToolbarItem? {
  // Prefer the active page. A visible sidebar can supply search when the detail only supplies Back.
  let current = toolbar.searchItem as? NSSearchToolbarItem
  let previous = current?.searchField as? MacHeaderSearch
  let action =
    actions.first { $0.field && routes.contains($0.route) }
    ?? actions.first { action in
      action.field && window === host.window && host.routeRoots.visible.contains(action.route)
        && scene.entries.contains { $0.node == action.route && $0.modal_group == 0 }
    }
  guard let spec = action?.item, let node = scene.node(spec.nodeId) else {
    previous?.retireFocus(detaching: true)
    return nil
  }
  let identifier = NSToolbarItem.Identifier(spec.identifier)
  let item: NSSearchToolbarItem
  let field: MacHeaderSearch
  if let current, current.itemIdentifier == identifier, let previous {
    item = current
    field = previous
  } else {
    previous?.retireFocus(detaching: true)
    item = NSSearchToolbarItem(itemIdentifier: identifier)
    field = MacHeaderSearch(host, node)
    item.searchField = field
  }
  let hints = snapshotFieldHints(scene, spec.nodeId)
  let label = spec.title.isEmpty ? hints?.placeholder ?? "" : spec.title
  if item.label != label {
    item.label = label
    field.setAccessibilityLabel(label)
  }
  if field.placeholderString != hints?.placeholder {
    field.placeholderString = hints?.placeholder
  }
  let flags = node.flags
  let policy = flags & SceneFlag.fieldPolicy != 0
  let enabled = spec.enabled && appOpenDialogsCount(host) == 0
  let editable =
    enabled && flags & SceneFlag.fieldReadonly == 0
    && (!policy
      || flags & (SceneFlag.fieldEditable | SceneFlag.fieldInput | SceneFlag.fieldChange) != 0)
  if field.isEnabled != enabled {
    field.isEnabled = enabled
    if !enabled { field.retireFocus() }
  }
  if field.isEditable != editable { field.isEditable = editable }
  field.changeOnly =
    policy && flags & SceneFlag.fieldInput == 0 && flags & SceneFlag.fieldChange != 0
  if macFieldSettled(host, node) { field.applyControlledValue(scene.text(spec.nodeId)) }
  return item
}

final class MacHeaderSearch: NSSearchField, NSSearchFieldDelegate, MacSingleLine {
  let selectionWatch = MacFieldSelection()
  weak var owner: SessionView?
  let nodeId: UInt32
  let generation: UInt32
  var writingValue = false
  var leavingFocus = false
  var pendingValue: String?
  var lastAuthoredValue = ""
  var changeOnly = false

  var host: SessionView? {
    guard let owner, appSearchField(owner, nodeId) === self else { return nil }
    // A preceding blur may replace this field before the new input is sent.
    if owner.fieldFocus?.ending == true {
      owner.flushPendingFocusOut()
      guard appSearchField(owner, nodeId) === self else { return nil }
    }
    return owner
  }

  init(_ owner: SessionView, _ node: ExactSceneNode) {
    self.owner = owner
    nodeId = node.node
    generation = node.generation
    super.init(frame: .zero)
    delegate = self
    setAccessibilityIdentifier(owner.testIds[nodeId] ?? "")
  }

  required init?(coder: NSCoder) { preconditionFailure("create MacHeaderSearch programmatically") }

  // Revoking a target also revokes its focus visit. A late delegate call from a detached
  // field must never end the replacement editor's visit.
  func retireFocus(detaching: Bool = false) {
    clearVisit()
    // Revise ownership before aborting. AppKit can synchronously call the delegate
    // while this item is still in the toolbar and the node remains valid inline.
    if detaching { owner = nil }
    if currentEditor() != nil { _ = abortEditing() }
  }

  private func clearVisit() {
    if owner?.fieldFocus?.node == nodeId, owner?.fieldFocus?.generation == generation {
      owner?.fieldFocus = nil
    }
  }

  override func becomeFirstResponder() -> Bool {
    guard super.becomeFirstResponder() else { return false }
    lineFocused()
    return true
  }

  func controlTextDidBeginEditing(_ obj: Notification) {
    host?.deliverFieldFocus(nodeId: nodeId, focused: true)
  }

  func controlTextDidChange(_ obj: Notification) { lineChanged() }
  func controlTextDidEndEditing(_ obj: Notification) {
    if host == nil {
      if (window?.toolbar?.items.last as? NSSearchToolbarItem)?.searchField === self {
        clearVisit()
      }
      return
    }
    lineEnded()
  }

  func control(_ control: NSControl, textView: NSTextView, doCommandBy sel: Selector) -> Bool {
    host != nil && handleLineCommand(sel, in: textView)
  }
}
