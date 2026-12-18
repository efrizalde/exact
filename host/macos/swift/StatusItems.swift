// Status items belong to the primary session, including while its window is ordered out.
func hasMacStatusItems(_ host: SessionView) -> Bool {
  guard let status = (host.menuHostStorage as? MacMenuHost)?.statusStorage as? MacStatusItems
  else { return false }
  return macAccessory ? status.reachable : !status.items.isEmpty
}

func macStatusButton(_ host: SessionView, _ id: UInt32) -> NSStatusBarButton? {
  let status = (host.menuHostStorage as? MacMenuHost)?.statusStorage as? MacStatusItems
  return status?.items[id]?.button
}

func retireMacStatusItems(_ host: SessionView) {
  guard let menus = host.menuHostStorage as? MacMenuHost,
    let status = menus.statusStorage as? MacStatusItems
  else { return }
  status.remove(except: [])
  menus.statusStorage = nil
}

func syncMacStatusItems(
  _ menus: MacMenuHost, _ host: SessionView, _ snapshot: Snapshot, _ refresh: Bool,
  _ changed: Set<UInt32>, _ removed: [UInt32]
) {
  guard host.isPrimaryWindow, !host.retired else { return }
  let status = menus.statusStorage as? MacStatusItems
  guard
    refresh || status?.observed.isDisjoint(with: changed) == false
      || status?.observed.isDisjoint(with: removed) == false
  else { return }
  let commands = menus.commands.values.compactMap(\.item).filter(\.inStatusBar)
  guard !commands.isEmpty else {
    retireMacStatusItems(host)
    return
  }
  let owner = status ?? MacStatusItems()
  menus.statusStorage = owner
  owner.sync(host, snapshot, commands)
}

final class MacStatusItems: NSObject {
  private weak var host: SessionView?
  private(set) var reachable = false
  private let quitTitle: String? = {
    guard macAccessory else { return nil }
    let info = Bundle.main
    let removed = info.object(forInfoDictionaryKey: "ExactMenuRemove") as? String ?? ""
    guard !removed.split(whereSeparator: \.isWhitespace).contains("status-quit") else { return nil }
    let name =
      info.object(forInfoDictionaryKey: "CFBundleDisplayName") as? String
      ?? ProcessInfo.processInfo.processName
    return "Quit \(name)"
  }()
  private(set) var items: [UInt32: NSStatusItem] = [:]
  private(set) var observed = Set<UInt32>()
  private var sources: [UInt32: NSView] = [:]
  private var generations: [UInt32: UInt32] = [:]

  func remove(except keep: Set<UInt32>) {
    for (id, item) in items where !keep.contains(id) {
      item.menu = nil
      item.button?.target = nil
      item.button?.action = nil
      NSStatusBar.system.removeStatusItem(item)
      if let source = sources.removeValue(forKey: id), host?.views[id] === source {
        source.isHidden = false
        host?.keyViewLoopDirty = true
      }
      items[id] = nil
      generations[id] = nil
    }
  }

  func sync(_ host: SessionView, _ snapshot: Snapshot, _ commands: [MacProjectedMenuItem]) {
    self.host = host
    reachable = false
    observed.removeAll(keepingCapacity: true)
    var keep = Set<UInt32>()
    for command in commands {
      let id = command.nodeId
      observed.formUnion(snapshot.subtree([id]))
      guard let node = snapshot.node(id), node.width > 0 || node.height > 0 else { continue }
      keep.insert(id)
      if let source = host.views[id], !source.isHidden {
        source.isHidden = true
        sources[id] = source
        host.keyViewLoopDirty = true
      }
      if items[id] == nil {
        let background = ProcessInfo.processInfo.arguments.contains("--exact-background")
        let item = NSStatusBar.system.statusItem(
          withLength: background ? 0 : NSStatusItem.variableLength)
        if background { item.isVisible = false }
        items[id] = item
      }
      guard let item = items[id], let button = item.button else { continue }
      generations[id] = command.generation
      button.tag = Int(id)
      button.image = macStatusImage(host, snapshot, id)
      button.title = button.image == nil ? command.title : ""
      button.imagePosition = button.image == nil ? .noImage : .imageOnly
      button.setAccessibilityLabel(command.title)
      button.toolTip = command.toolTip ?? command.title
      button.state = command.checked ? .on : .off
      let menu = command.enabled ? makeMenu(snapshot, id) : nil
      item.menu = menu
      button.isEnabled = command.enabled
      if command.enabled { reachable = true }
      if menu == nil {
        button.target = self
        button.action = #selector(press(_:))
      }
    }
    remove(except: keep)
  }

  private func makeMenu(_ snapshot: Snapshot, _ id: UInt32) -> NSMenu? {
    guard let inv: ExactSceneInvocation = snapshot.row(id, .invocation),
      inv.command == 4 || inv.command == 6, snapshot.role(inv.target) == .menu
    else { return nil }
    observed.formUnion(snapshot.subtree([inv.target]))
    let rows = collectAppContextMenuItems(snapshot, inv.target)
    guard quitTitle != nil || !rows.isEmpty else { return nil }
    let menu = NSMenu()
    menu.autoenablesItems = false
    for row in rows {
      if row.nodeId == 0 {
        menu.addItem(.separator())
        continue
      }
      guard let node = snapshot.node(row.nodeId) else { continue }
      let item = menu.addItem(
        withTitle: row.title, action: #selector(selectRow(_:)), keyEquivalent: "")
      item.target = self
      item.representedObject = (id, row.nodeId, node.generation)
      item.state = row.checked ? .on : .off
      item.isEnabled = row.enabled
    }
    if let quitTitle {
      if menu.items.last?.isSeparatorItem == false { menu.addItem(.separator()) }
      let item = menu.addItem(
        withTitle: quitTitle, action: #selector(NSApplication.terminate(_:)),
        keyEquivalent: "q")
      item.target = NSApp
    }
    return menu
  }

  @objc private func press(_ sender: NSStatusBarButton) {
    guard let host, let id = UInt32(exactly: sender.tag) else { return }
    host.flushPendingFocusOut()
    guard !host.retired, let item = items[id], item.button === sender, item.menu == nil,
      sender.isEnabled, let generation = generations[id],
      host.snapshot?.acceptsTarget(id, generation: generation) == true
    else { return }
    _ = host.performAccessiblePress(id)
  }

  @objc private func selectRow(_ sender: NSMenuItem) {
    guard let host,
      let (id, row, generation) = sender.representedObject as? (UInt32, UInt32, UInt32)
    else { return }
    host.flushPendingFocusOut()
    guard !host.retired, let item = items[id], let menu = item.menu, sender.menu === menu,
      item.button?.isEnabled == true, sender.isEnabled,
      host.snapshot?.acceptsTarget(row, generation: generation) == true
    else { return }
    _ = host.performAccessiblePress(row)
  }
}
