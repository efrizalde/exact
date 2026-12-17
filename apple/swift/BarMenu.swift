import UIKit

@MainActor
private func menuState(_ snapshot: Snapshot, _ id: UInt32) -> UInt32 {
  let role: ExactSceneAuthored? = snapshot.row(id, .authored)
  return role?.state ?? 0
}

// Read the current checkmarks when UIKit opens the menu. A change to a
// collection does not replace the bar button or interrupt its presentation.
@MainActor
func barMenu(_ host: SessionView, _ id: UInt32, _ item: UIBarButtonItem) -> UIMenu? {
  guard let invocation: ExactSceneInvocation = host.snapshot?.row(id, .invocation),
    invocation.command == 6
  else { return nil }
  let deferred = UIDeferredMenuElement.uncached { [weak host, weak item] complete in
    guard let host, let item, let window = host.window,
      host.sharingBarItem(id, in: window)?.1 === item,
      let snapshot = host.snapshot, let parent = snapshot.node(id),
      let current: ExactSceneInvocation = snapshot.row(id, .invocation),
      current.command == 6, let menu = snapshot.node(current.target)
    else {
      complete([])
      return
    }
    let actions = menuElements(host, snapshot, menu) { [weak host, weak item] live in
      guard let host, let item, item.isEnabled, let window = host.window,
        host.sharingBarItem(id, in: window)?.1 === item,
        live.acceptsTarget(id, generation: parent.generation),
        let binding: ExactSceneInvocation = live.row(id, .invocation)
      else { return false }
      return binding.target == menu.node && binding.command == 6
    }
    complete(actions)
  }
  return UIMenu(children: [deferred])
}

@MainActor
func menuElements(
  _ host: SessionView, _ snapshot: Snapshot, _ menu: ExactSceneNode,
  allowsGroup: Bool = true, valid: @escaping @MainActor (Snapshot) -> Bool
) -> [UIMenuElement] {
  snapshot.children(menu.node).compactMap { child -> UIMenuElement? in
    guard let row = snapshot.node(child),
      let part: ExactSceneDialogPart = snapshot.row(child, .dialogpart),
      part.owner == menu.node, part.part == 4
    else { return nil }
    let state = menuState(snapshot, child)
    if state & SceneState.displayNone != 0 { return nil }
    let enabled =
      row.flags & SceneFlag.disabled == 0
      && snapshot.acceptsTarget(child, generation: row.generation)
    let title = snapshot.name(child)
    let image = menuSymbol(host, snapshot, child)
    @MainActor func current(_ live: Snapshot) -> Bool {
      guard let owner: ExactSceneDialogPart = live.row(child, .dialogpart),
        owner.owner == menu.node, owner.part == 4, owner.style == part.style,
        live.node(menu.node)?.generation == menu.generation,
        live.parent(child) == Int64(menu.node),
        live.acceptsTarget(child, generation: row.generation),
        let node = live.node(child), node.flags & SceneFlag.disabled == 0,
        menuState(live, child) & (SceneState.displayNone | SceneState.checked) == state
          & SceneState.checked,
        live.name(child) == title
      else { return false }
      return true
    }
    if let binding: ExactSceneInvocation = snapshot.row(child, .invocation) {
      guard allowsGroup, binding.command == 6, let inner = snapshot.node(binding.target)
      else { return nil }
      // A link nests its group. A bar can own sibling popovers in the same visit.
      let owner = snapshot.parent(menu.node)
      let groupOwner = snapshot.parent(inner.node)
      guard groupOwner == Int64(menu.node) || (owner >= 0 && groupOwner == owner)
      else { return nil }
      let items =
        enabled
        ? menuElements(host, snapshot, inner, allowsGroup: false) { live in
          guard valid(live), current(live), live.parent(menu.node) == owner,
            live.parent(inner.node) == groupOwner,
            let opener: ExactSceneInvocation = live.row(child, .invocation)
          else { return false }
          return opener.command == 6 && opener.target == inner.node
        } : []
      return UIMenu(title: title, image: image, children: items)
    }
    var attributes: UIMenuElement.Attributes = []
    if part.style == 2 { attributes.insert(.destructive) }
    if !enabled { attributes.insert(.disabled) }
    let checked = state & SceneState.checked != 0
    return UIAction(title: title, image: image, attributes: attributes, state: checked ? .on : .off)
    {
      [weak host] _ in
      guard let host, let live = host.snapshot, valid(live),
        current(live),
        live.row(child, .invocation) as ExactSceneInvocation? == nil,
        let target = live.nativeTarget(child)
      else { return }
      host.nativeInput(target, .activate)
    }
  }
}
