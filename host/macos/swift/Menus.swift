import AppKit
import Foundation

/// Menu key equivalents and event dispatch use the same logical key and modifiers (LLP 1253.001).
struct MacKeyChord: Hashable {
  static let settings = MacKeyChord(key: ",", modifiers: .command)
  let key: String
  let modifiers: NSEvent.ModifierFlags

  // AppKit matches the resulting printable character. Only the authored
  // spelling needs translation. An event already carries the layout's glyph.
  private static let shifted = Dictionary(
    uniqueKeysWithValues: zip(
      "`1234567890-=[]\\;',./".map(String.init), "~!@#$%^&*()_+{}|:\"<>?".map(String.init)))

  private init(key: String, modifiers: NSEvent.ModifierFlags) {
    if modifiers.contains(.shift), let character = key.first,
      (33...126).contains(character.asciiValue ?? 0) || character.isLowercase,
      key.uppercased().count == 1
    {
      self.key = key.uppercased()
      self.modifiers = modifiers.subtracting(.shift)
    } else {
      self.key = key
      self.modifiers = modifiers
    }
  }

  var belongsToEditor: Bool {
    if modifiers.intersection([.command, .control]).isEmpty { return true }
    if modifiers == [.command, .option] && key == "V" { return true }
    return modifiers == .command && ["a", "c", "v", "x", "z", "Z"].contains(key)
  }

  var formatsMarkdown: Bool {
    modifiers == .command && macMarkdownCommand(key) != nil
  }

  func hash(into hasher: inout Hasher) {
    hasher.combine(key)
    hasher.combine(modifiers.rawValue)
  }

  static func from(_ event: NSEvent) -> MacKeyChord? {
    let modifiers = event.modifierFlags.intersection([.shift, .control, .option, .command])
    // AppKit supplies the logical key with Shift preserved. Translating the physical
    // key again can change it across layouts and initializes keyboard services here.
    let raw =
      event.charactersIgnoringModifiers
      ?? event.characters(byApplyingModifiers: modifiers.contains(.shift) ? [.shift] : []) ?? ""
    // AppKit gives keypad Enter a different character from Return.
    if event.keyCode == 76 && raw == "\u{3}" { return MacKeyChord(key: "\r", modifiers: modifiers) }
    guard !raw.isEmpty else { return nil }
    return MacKeyChord(key: raw.lowercased(), modifiers: modifiers)
  }

  /// Parse an authored `aria-keyshortcuts` token such as `"Meta+,"`, `"Meta+Shift+K"`,
  /// `"Control+S"`, `"Alt+Enter"` into a normalized `MacKeyChord` (`LLP 1258.001` D2).
  static func parse(_ spec: String) -> MacKeyChord? {
    var token = spec.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
    if token == "+" { token = "plus" }
    if token.hasSuffix("++") { token = String(token.dropLast()) + "plus" }
    let parts = token.split(separator: "+", omittingEmptySubsequences: false)
    guard let last = parts.last, let key = logicalKey(last) else { return nil }
    var modifiers: NSEvent.ModifierFlags = []
    for part in parts.dropLast() {
      switch part {
      case "meta", "cmd", "command": modifiers.insert(.command)
      case "shift": modifiers.insert(.shift)
      case "alt", "option": modifiers.insert(.option)
      case "control", "ctrl": modifiers.insert(.control)
      default: return nil
      }
    }
    let glyph = modifiers.contains(.shift) ? shifted[key] ?? key : key
    return MacKeyChord(key: glyph, modifiers: modifiers)
  }

  private static func logicalKey(_ name: Substring) -> String? {
    if name.count == 1 { return String(name) }
    let code: Int
    switch name {
    case "space", "spacebar": return " "
    case "enter", "return": return "\r"
    case "escape", "esc": return "\u{1B}"
    case "tab": return "\t"
    case "backspace": return "\u{7F}"
    case "plus": return "+"
    case "comma": return ","
    case "delete": code = NSDeleteFunctionKey
    case "insert": code = NSInsertFunctionKey
    case "arrowup": code = NSUpArrowFunctionKey
    case "arrowdown": code = NSDownArrowFunctionKey
    case "arrowleft": code = NSLeftArrowFunctionKey
    case "arrowright": code = NSRightArrowFunctionKey
    case "home": code = NSHomeFunctionKey
    case "end": code = NSEndFunctionKey
    case "pageup": code = NSPageUpFunctionKey
    case "pagedown": code = NSPageDownFunctionKey
    default:
      guard name.first == "f", let n = Int(name.dropFirst()), (1...35).contains(n),
        name == "f\(n)"
      else { return nil }
      code = NSF1FunctionKey + n - 1
    }
    return UnicodeScalar(code).map(String.init)
  }

}

/// Contract validates the placement. Keep the title literal, including spaces and case.
func macMenuPlacement(_ raw: String) -> (title: String?, startsSection: Bool, dock: Bool)? {
  var tokens = raw
  var custom: String?
  if let open = raw.range(of: "menu("), let close = raw.firstIndex(of: ")"), close > open.upperBound
  {
    custom = String(raw[open.upperBound..<close])
    tokens.removeSubrange(open.lowerBound...close)
  }
  let parts = tokens.split(whereSeparator: \.isWhitespace)
  let separator = parts.contains("separator")
  let dock = parts.contains("dock")
  if let custom { return (custom, separator, dock) }
  let id = parts.first { $0 != "dock" && $0 != "separator" } ?? ""
  switch id {
  case "status": return (nil, false, false)
  case "app", "about": return ("", separator, dock)
  case "file", "edit", "view", "go", "window", "help": return (id.capitalized, separator, dock)
  default: return dock ? (nil, false, true) : nil
  }
}

/// Projected menu or Dock item owned by one `SessionView` (`LLP 1253.001` D2, `P12`).
struct MacProjectedMenuItem: Equatable {
  let menuTitle: String?
  let title: String
  let nodeId: UInt32
  let generation: UInt32
  let chord: MacKeyChord?
  let enabled: Bool
  let checked: Bool
  let startsSection: Bool
  let toolTip: String?
  var inDock = false
  var inStatusBar: Bool { menuTitle == nil && !inDock }
  var isDefaultSettings = false

  func sameCommand(as other: Self) -> Bool {
    nodeId == other.nodeId && generation == other.generation
      && menuTitle == other.menuTitle && startsSection == other.startsSection
      && chord == other.chord && isDefaultSettings == other.isDefaultSettings
  }
}

/// The delegate owns one menu bar. Only the key session can dispatch its commands.
@MainActor
final class MacMainMenuController: NSObject {
  private weak var activeHost: MacMenuHost?
  private weak var bar: NSMenu?
  private let standard = MacStandardMenus()
  private var deactivating = false
  var dockStorage: AnyObject?

  override init() {
    super.init()
    for name in [
      NSApplication.willHideNotification, NSApplication.willResignActiveNotification,
      NSApplication.didBecomeActiveNotification, NSWindow.didBecomeKeyNotification,
      NSWindow.didResignKeyNotification, NSWindow.willCloseNotification,
    ] {
      NotificationCenter.default.addObserver(
        self, selector: #selector(changed), name: name, object: nil)
    }
  }

  @objc private func changed(_ note: Notification) {
    switch note.name {
    case NSWindow.didResignKeyNotification:
      guard !deactivating, let host = activeHost?.host, let window = host.window,
        note.object as? NSWindow === window
      else { return }
      if let next = NSApp.keyWindow as? ExactWindow, next !== window { return }
      let kept =
        host.isPrimaryWindow && (NSApp.delegate as? ExactMacAppDelegate)?.keptWindow.active == true
      if !NSApp.isActive && (window.isMiniaturized || kept) { return }
      clear()
    case NSWindow.willCloseNotification:
      if note.object as? NSWindow === activeHost?.host?.window { clear() }
    case NSWindow.didBecomeKeyNotification:
      if (note.object as? ExactWindow)?.sessionView?.menuHostStorage == nil { clear() }
    case NSApplication.didBecomeActiveNotification:
      deactivating = false
      if activeHost?.host?.isWindowKey != true { clear() }
    default: deactivating = true
    }
  }

  func activate(_ menuHost: MacMenuHost) {
    deactivating = false
    guard let main = NSApp.mainMenu else { return }
    if bar !== main {
      clear()
      standard.install(on: main)
      bar = main
    }
    if activeHost !== menuHost {
      activeHost?.removeProjectedMenusFromMainMenu()
      activeHost = menuHost
      activateMacDock(self, menuHost)
    }
    menuHost.syncMountedProjection()
  }

  private func clear() {
    activeHost?.removeProjectedMenusFromMainMenu()
    activeHost = nil
    standard.restore()
    bar = nil
  }
}

private final class MacStandardMenus {
  static let omissions =
    (Bundle.main.object(forInfoDictionaryKey: "ExactMenuRemove") as? String ?? "")
    .split(whereSeparator: \.isWhitespace)
  private let removed = Set(omissions.flatMap { selectors[$0] ?? [] })
  private let closeKey =
    (Bundle.main.object(forInfoDictionaryKey: "ExactMenuKeys") as? String ?? "")
    .split(whereSeparator: \.isWhitespace).first { $0.hasPrefix("close-window=") }
    .map { String($0.dropFirst("close-window=".count)) }
  private var originalKey: (NSMenuItem, String, NSEvent.ModifierFlags)?
  private var detached: [(NSMenu, Int, NSMenuItem)] = []

  // Match native actions before adding authored items. Titles can be localized
  // and an authored command can have exactly the same name.
  @MainActor func install(on bar: NSMenu) {
    guard closeKey != nil || !removed.isEmpty else { return }
    for menu in bar.items.compactMap(\.submenu) {
      for (index, item) in menu.items.enumerated() {
        guard let action = item.action else { continue }
        if action == #selector(NSWindow.performClose(_:)), let closeKey, originalKey == nil {
          originalKey = (item, item.keyEquivalent, item.keyEquivalentModifierMask)
          let chord = MacKeyChord.parse(closeKey)
          item.keyEquivalent = chord?.key ?? ""
          item.keyEquivalentModifierMask = chord?.modifiers ?? []
        } else if removed.contains(action) {
          detached.append((menu, index, item))
          menu.removeItem(item)
        }
      }
    }
  }

  @MainActor func restore() {
    if let (item, key, flags) = originalKey {
      item.keyEquivalent = key
      item.keyEquivalentModifierMask = flags
      originalKey = nil
    }
    for (menu, index, item) in detached where item.menu == nil {
      menu.insertItem(item, at: min(index, menu.numberOfItems))
    }
    detached.removeAll(keepingCapacity: true)
  }

  private static let selectors: [Substring: [Selector]] = [
    "minimize": [#selector(NSWindow.performMiniaturize(_:))],
    "zoom": [#selector(NSWindow.performZoom(_:)), #selector(NSWindow.zoom(_:))],
    "bring-all-to-front": [#selector(NSApplication.arrangeInFront(_:))],
    "enter-full-screen": [#selector(NSWindow.toggleFullScreen(_:))],
    "show-tab-bar": [#selector(NSWindow.toggleTabBar(_:))],
    "show-all-tabs": [#selector(NSWindow.toggleTabOverview(_:))],
    "show-previous-tab": [#selector(NSWindow.selectPreviousTab(_:))],
    "show-next-tab": [#selector(NSWindow.selectNextTab(_:))],
    "move-tab-to-new-window": [#selector(NSWindow.moveTabToNewWindow(_:))],
    "merge-all-windows": [#selector(NSWindow.mergeAllWindows(_:))],
    "paste-and-match-style": [#selector(NSTextView.pasteAsPlainText(_:))],
    "app-help": [#selector(NSApplication.showHelp(_:))],
  ]
}

final class MacMenuHost: NSObject, NSMenuDelegate {
  let allowsBack = !MacStandardMenus.omissions.contains("back")
  weak var host: SessionView?
  struct Command: Equatable {
    let nodeId: UInt32
    let item: MacProjectedMenuItem?
    let chords: [MacKeyChord]
  }

  // Apply already includes every descendant affected by inertness or a cover.
  var commands = MacProjectionIndex<Command>(inheritedChangesIncluded: true)
  var statusStorage: AnyObject?
  private(set) var shortcutIndex: [MacKeyChord: [UInt32]] = [:]
  private(set) var projectedItems: [MacProjectedMenuItem] = []
  // The first change while inactive saves the mounted state. Later changes only replace the target.
  private var mountedBeforeChanges: [MacProjectedMenuItem]?
  private var mounted: [UInt32: NSMenuItem] = [:]
  private var inserted: [NSMenuItem] = []
  private var documentCommands: [(NSMenu, NSMenuItem)] = []
  private struct KeyItems {
    var commands: [NSMenuItem] = []
    var standard: NSMenuItem?
  }
  private var keyItems: [MacKeyChord: KeyItems] = [:]
  private var editorKeys: [MacKeyChord] = []
  private var editorOwnsKeys = true
  private var markdownOwnsKeys = true
  private(set) var activeContextMenu: NSMenu?
  var locatingOwner = false
  private var menuRequest: UInt64 = 0
  private var context: (owner: UInt32, generation: UInt32, menu: UInt32, point: NSPoint)?

  @MainActor
  func setProjectedMenuItems(_ items: [MacProjectedMenuItem]) {
    guard items != projectedItems else { return }
    if mountedBeforeChanges == nil { mountedBeforeChanges = projectedItems }
    projectedItems = items
    if host?.isWindowKey == true { syncMountedProjection() }
  }

  @MainActor func syncMountedProjection() {
    guard let previous = mountedBeforeChanges else { return syncEditorKeys() }
    defer { mountedBeforeChanges = nil }
    let items = projectedItems
    // Keep AppKit's tracking and accessibility objects when only command state changes.
    guard previous.count == items.count, mounted.count == items.count,
      zip(previous, items).allSatisfy({ $0.sameCommand(as: $1) })
    else { return installProjectionOnMainMenu() }
    for (old, entry) in zip(previous, items) where old != entry {
      guard let item = mounted[entry.nodeId], item.menu?.supermenu === NSApp.mainMenu
      else { return installProjectionOnMainMenu() }
      if old.title != entry.title { item.title = entry.title }
      if old.toolTip != entry.toolTip { item.toolTip = entry.toolTip }
      if old.checked != entry.checked { item.state = entry.checked ? .on : .off }
      if old.enabled != entry.enabled { item.isEnabled = entry.enabled }
    }
    syncEditorKeys()
  }

  @MainActor private func installProjectionOnMainMenu() {
    guard let mainMenu = NSApp?.mainMenu else { return }
    removeProjectedMenusFromMainMenu()
    guard !projectedItems.isEmpty else { return }
    let edit = mainMenu.items.first { $0.submenu?.title == "Edit" }?.submenu?.items ?? []
    let sections = Dictionary(grouping: projectedItems, by: \.menuTitle)
    var seen = Set<String>()
    let positions = ["File": 1, "Edit": 2, "View": 3, "Go": 4, "Window": 6, "Help": 7]
    for entry in projectedItems {
      guard let title = entry.menuTitle, seen.insert(title).inserted, let entries = sections[title]
      else { continue }
      // The application menu occupies the first slot regardless of the process name.
      let shared =
        title.isEmpty
        ? mainMenu.items.first?.submenu
        : mainMenu.items.dropFirst().first { $0.submenu?.title == title }?.submenu
      let submenu = shared ?? NSMenu(title: title)
      var index = 0
      func insert(_ item: NSMenuItem) {
        submenu.insertItem(item, at: index)
        index += 1
        if shared != nil { inserted.append(item) }
      }
      if shared == nil {
        submenu.autoenablesItems = false
        submenu.delegate = self
      } else {
        // While the library owns File, only its authored command owns ⌘S.
        if title == "File" {
          for item in submenu.items
          where item.action == #selector(NSDocument.save(_:))
            || item.action == #selector(NSDocument.saveAs(_:))
          {
            documentCommands.append((submenu, item))
            submenu.removeItem(item)
          }
        }
        if !title.isEmpty {
          index = submenu.numberOfItems
          if index > 0 { insert(.separator()) }
        }
      }
      for (offset, entry) in entries.enumerated() {
        if offset > 0 && entry.startsSection { insert(.separator()) }
        let item = NSMenuItem(
          title: entry.title, action: #selector(handleProjectedMenuItem(_:)),
          keyEquivalent: "")
        item.keyEquivalentModifierMask = entry.chord?.modifiers ?? []
        item.target = self
        item.tag = Int(entry.nodeId)
        item.isEnabled = entry.enabled
        item.state = entry.checked ? .on : .off
        item.toolTip = entry.toolTip
        mounted[entry.nodeId] = item
        insert(item)
      }
      if title.isEmpty && index < submenu.numberOfItems { insert(.separator()) }
      if shared != nil { continue }
      let topItem = NSMenuItem(title: title, action: nil, keyEquivalent: "")
      topItem.submenu = submenu
      let slot = mainMenu.items.dropFirst().firstIndex {
        (positions[$0.submenu?.title ?? ""] ?? 5) > (positions[title] ?? 5)
      }
      mainMenu.insertItem(topItem, at: slot ?? mainMenu.numberOfItems)
      inserted.append(topItem)
    }
    for entry in projectedItems {
      guard let chord = entry.chord, let item = mounted[entry.nodeId] else { continue }
      if keyItems[chord] == nil, chord.belongsToEditor || chord.formatsMarkdown {
        editorKeys.append(chord)
        keyItems[chord] = KeyItems(
          standard: edit.first {
            $0.keyEquivalent == chord.key && $0.keyEquivalentModifierMask == chord.modifiers
          })
      }
      keyItems[chord, default: KeyItems()].commands.append(item)
    }
    syncEditorKeys(refresh: true)
  }

  // AppKit visits menus in menu-bar order. Only the first live owner in
  // document order may take the key, even when its binding is an alternate.
  @MainActor private func syncKey(_ chord: MacKeyChord) {
    guard let items = keyItems[chord] else { return }
    let reserved =
      (editorOwnsKeys && chord.belongsToEditor)
      || (markdownOwnsKeys && chord.formatsMarkdown)
    let owner = shortcutIndex[chord]?.first
    // Retain one disabled hint only when no native command needs the key.
    for item in items.commands {
      let chosen =
        owner.map { Int($0) == item.tag }
        ?? (items.standard == nil && item === items.commands.first)
      let key = !reserved && chosen ? chord.key : ""
      if item.keyEquivalent != key { item.keyEquivalent = key }
    }
    if let standard = items.standard {
      let key = reserved || owner == nil ? chord.key : ""
      if standard.keyEquivalent != key { standard.keyEquivalent = key }
    }
  }

  // AppKit also tries the menu after the window declines a keystroke.
  // Remove the equivalent while editing, keeping the action clickable.
  @MainActor
  func syncEditorKeys(restoring: Bool = false, refresh: Bool = false) {
    let editor = host.flatMap(macInputWindow)?.firstResponder as? NSTextView
    let native = restoring || editor != nil
    let markdown = restoring || macEditsMarkdown(editor)
    guard refresh || native != editorOwnsKeys || markdown != markdownOwnsKeys else { return }
    editorOwnsKeys = native
    markdownOwnsKeys = markdown
    if refresh {
      for chord in keyItems.keys { syncKey(chord) }
    } else {
      for chord in editorKeys { syncKey(chord) }
    }
  }

  @MainActor
  func removeProjectedMenusFromMainMenu() {
    mountedBeforeChanges = []
    syncEditorKeys(restoring: true)
    editorKeys.removeAll(keepingCapacity: true)
    keyItems.removeAll(keepingCapacity: true)
    mounted.removeAll(keepingCapacity: true)
    for item in inserted { item.menu?.removeItem(item) }
    inserted.removeAll(keepingCapacity: true)
    for (menu, item) in documentCommands { menu.addItem(item) }
    documentCommands.removeAll(keepingCapacity: true)
  }

  func menuDidClose(_ menu: NSMenu) {
    if activeContextMenu === menu {
      activeContextMenu = nil
    }
  }

  /// Each owner contributes at most once to each chord, even if both side tables
  /// describe it. Publish the empty index too when the final command disappears.
  @MainActor
  func publishCommands() {
    let ordered = commands.values
    var next: [MacKeyChord: [UInt32]] = [:]
    for command in ordered {
      for chord in Set(command.chords) {
        next[chord, default: []].append(command.nodeId)
      }
    }
    if next != shortcutIndex {
      let previous = shortcutIndex
      shortcutIndex = next
      // A shortcut-only owner can change without changing any visible item.
      for chord in keyItems.keys where previous[chord]?.first != next[chord]?.first {
        syncKey(chord)
      }
    }
    // Keep one standard Settings slot for the first eligible owner of ⌘,.
    // When all owners are disabled, leave the first one visible but disabled.
    let activeSettings = next[.settings]?.first
    var items: [MacProjectedMenuItem] = []
    var settings: MacProjectedMenuItem?
    for command in ordered {
      guard let item = command.item, item.menuTitle != nil else { continue }
      if !item.isDefaultSettings {
        items.append(item)
      } else if settings == nil && (activeSettings == nil || activeSettings == item.nodeId) {
        settings = item
      }
    }
    if let settings { items.append(settings) }
    setProjectedMenuItems(items)
  }

  func dispatchKeyEquivalent(_ event: NSEvent) -> Bool {
    guard let host, host.isWindowKey, event.window == nil || event.window === host.window,
      let chord = MacKeyChord.from(event)
    else { return false }
    return dispatchShortcut(chord)
  }

  func dispatchShortcut(_ chord: MacKeyChord) -> Bool {
    guard let nodes = shortcutIndex[chord], let host, let snapshot = host.snapshot else {
      return false
    }
    if let editor = macInputWindow(host)?.firstResponder as? NSTextView,
      chord.belongsToEditor || (chord.formatsMarkdown && macEditsMarkdown(editor))
    {
      return false
    }
    for id in nodes {
      guard let node = snapshot.node(id), !snapshot.inert(id),
        (node.flags & SceneFlag.disabled) == 0
      else { continue }
      if host.performAccessiblePress(id, shortcut: host.isWindowKey) { return true }
    }
    return false
  }

  func requestMenu(for id: UInt32, at point: NSPoint) -> Bool {
    guard let host, let session = host.session, let snapshot = host.snapshot else { return false }
    menuRequest += 1
    let request = menuRequest
    context = nil
    host.lastContextMenuItems.removeAll()
    activeContextMenu?.cancelTracking()
    activeContextMenu = nil

    var at = Int64(id)
    var listener: UInt32?
    while at >= 0 {
      let owner = UInt32(at)
      if let node = snapshot.node(owner), !snapshot.inert(owner),
        node.flags & SceneFlag.disabled == 0
      {
        if listener == nil && node.flags & SceneFlag.nativeContextMenu != 0 { listener = owner }
        if let menu = snapshotContextMenuTarget(snapshot, owner) {
          context = (owner, node.generation, menu, point)
          break
        }
      }
      at = snapshot.parent(owner)
    }
    guard let target = context?.owner ?? listener, let node = snapshot.node(target) else {
      return false
    }
    let shown = ExactSceneTarget(
      revision: snapshot.header.revision, node: target, generation: node.generation)
    let ticket = macCoreOffMain && context != nil ? request : 0
    guard postAppNativeEventWithRequest(session, shown, 18, ticket, "", snapshot) else {
      context = nil
      return false
    }
    host.take()
    if !macCoreOffMain { resolveMenu(request) }
    return true
  }

  private func liveContext(_ request: UInt64) -> Snapshot? {
    guard request == menuRequest, let context, let host, !host.retired,
      let snapshot = host.snapshot, let owner = snapshot.node(context.owner),
      owner.generation == context.generation, owner.flags & SceneFlag.disabled == 0,
      !snapshot.inert(context.owner),
      snapshotContextMenuTarget(snapshot, context.owner) == context.menu
    else { return nil }
    return snapshot
  }

  func resolveMenu(_ request: UInt64) {
    guard let snapshot = liveContext(request), let context, let host else { return }
    let items = collectAppContextMenuItems(snapshot, context.menu)
    host.lastContextMenuItems = items
    guard !items.isEmpty else { return }
    let menu = NSMenu(title: "")
    menu.autoenablesItems = false
    menu.delegate = self
    for entry in items {
      if entry.title == "-" && entry.nodeId == 0 {
        menu.addItem(.separator())
        continue
      }
      guard let node = snapshot.node(entry.nodeId) else { continue }
      let item = NSMenuItem(
        title: entry.title, action: #selector(handleContextMenuItem(_:)), keyEquivalent: "")
      item.target = self
      item.tag = Int(entry.nodeId)
      item.representedObject = (request, node.generation)
      item.isEnabled = entry.enabled
      if entry.checked {
        item.state = .on
      }
      menu.addItem(item)
    }
    activeContextMenu = menu
    guard !ProcessInfo.processInfo.arguments.contains("--exact-background") else { return }
    // Menu tracking can start before the main dispatch queue runs again.
    CFRunLoopPerformBlock(CFRunLoopGetMain(), CFRunLoopMode.commonModes.rawValue) { [weak self] in
      guard let self, self.liveContext(request) != nil, let view = self.host,
        view.window != nil, view.isWindowKey
      else { return }
      menu.popUp(positioning: nil, at: context.point, in: view)
    }
    CFRunLoopWakeUp(CFRunLoopGetMain())
  }

  @objc private func handleProjectedMenuItem(_ sender: NSMenuItem) {
    guard validateMenuItem(sender) else { return }
    _ = host?.performAccessiblePress(
      UInt32(clamping: sender.tag), shortcut: !sender.keyEquivalent.isEmpty)
  }

  @objc func validateMenuItem(_ item: NSMenuItem) -> Bool {
    guard let host, host.isWindowKey, let snapshot = host.snapshot,
      let id = UInt32(exactly: item.tag), let node = snapshot.node(id)
    else { return false }
    if item.action == #selector(handleProjectedMenuItem(_:)) {
      guard let main = NSApp.mainMenu, item.menu?.supermenu === main,
        host.hasCommandLayout(node, in: snapshot)
      else { return false }
    }
    return (node.flags & SceneFlag.disabled) == 0 && !snapshot.inert(id)
  }

  @objc private func handleContextMenuItem(_ sender: NSMenuItem) {
    guard let (request, generation) = sender.representedObject as? (UInt64, UInt32),
      let snapshot = liveContext(request), let context, let id = UInt32(exactly: sender.tag),
      let node = snapshot.node(id), node.generation == generation, sender.isEnabled,
      node.flags & SceneFlag.disabled == 0, !snapshot.inert(id),
      snapshot.subtree([context.menu]).contains(id)
    else { return }
    self.context = nil
    _ = host?.performAccessiblePress(id)
  }
}

/// Only the current native popover may report a transient dismissal.
final class MacPopoverHost: NSObject, NSPopoverDelegate {
  private var active: [UInt32: (popover: NSPopover, onClose: (UInt32) -> Void)] = [:]

  typealias Anchor = (view: NSView, rect: NSRect)
  func show(_ id: UInt32, content: NSView, anchor: Anchor, onClose: @escaping (UInt32) -> Void)
    -> Bool
  {
    close(id)
    content.removeFromSuperview()
    let vc = NSViewController()
    vc.view = content
    let pop = NSPopover()
    pop.behavior = .transient
    pop.delegate = self
    pop.contentViewController = vc
    pop.show(relativeTo: anchor.rect, of: anchor.view, preferredEdge: .maxY)
    guard pop.isShown else { return false }
    active[id] = (pop, onClose)
    return true
  }

  var popovers: [NSPopover] { active.values.map(\.popover) }

  func resize(_ id: UInt32, to size: NSSize) {
    guard let pop = active[id]?.popover, let view = pop.contentViewController?.view,
      size.width > 0, size.height > 0
    else { return }
    // A page-zoomed container keeps its bounds in session points.
    let points = view.convert(NSRect(origin: .zero, size: size), to: nil).size
    guard pop.contentSize != points else { return }
    pop.contentSize = points
  }

  func close(_ id: UInt32) {
    active.removeValue(forKey: id)?.popover.performClose(nil)
  }

  func popoverDidClose(_ notification: Notification) {
    guard let pop = notification.object as? NSPopover,
      let id = active.first(where: { $0.value.popover === pop })?.key
    else { return }
    active.removeValue(forKey: id)?.onClose(id)
  }
}
