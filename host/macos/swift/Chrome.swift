import AppKit
import Foundation

/// Native macOS window chrome, toolbar projection, workspace installation, drag regions,
/// and translucent/Liquid Glass material surfaces (`Trap 24`) (`LLP 1115.002`, `LLP 1252` Slice 2).

/// Native macOS toolbar delegate minting fresh `NSToolbarItem` instances per toolbar so multi-window
/// apps never collide on shared toolbar items (`Exact2 Trap 29`).
final class MacToolbarHost: NSObject, NSToolbarDelegate, NSToolbarItemValidation {
  struct ItemSpec: Equatable {
    let identifier: String
    let title: String
    let toolTip: String?
    let symbolName: String?
    let nodeId: UInt32
    let enabled: Bool
    let leading: Bool
  }

  struct Action: Equatable {
    let route: UInt32
    let ordinal: UInt32
    let item: ItemSpec
    var field = false
  }

  var primaryScrolls: [UInt32: UInt32] = [:]
  var actions = MacProjectionIndex<Action>()
  weak var host: SessionView?
  private(set) var toolbar: NSToolbar
  private var items: [ItemSpec] = []
  private(set) var searchItem: NSToolbarItem?
  private var showBackButton = false
  var confirmingField: (id: UInt32, generation: UInt32)?
  var back: (id: UInt32, enabled: Bool)? {
    didSet {
      if oldValue?.enabled != back?.enabled, let item = toolbar.items.first,
        item.itemIdentifier == Self.backId
      {
        item.isEnabled = validateToolbarItem(item)
      }
    }
  }

  // The native header covers the authored button. Only its own cover
  // is expected. Keep the disabled and inert checks on the route to it.
  func bindBack(_ chrome: ExactSceneChrome, in snapshot: Snapshot, dialogOpen: Bool) {
    let id = chrome.back
    var at = Int64(id)
    var enabled = !dialogOpen
    while let key = UInt32(exactly: at), let node = snapshot.node(key) {
      if node.flags & SceneFlag.authoredInert != 0 { enabled = false }
      if key == id {
        let flags = SceneFlag.pressable | SceneFlag.disabled
        enabled = enabled && node.flags & flags == SceneFlag.pressable
      }
      if key == chrome.header {
        let parent = UInt32(exactly: snapshot.parent(key))
        back = (id, enabled && parent.map { !snapshot.inert($0) } == true)
        return
      }
      if key == chrome.node { break }
      at = snapshot.parent(key)
    }
    back = nil
  }

  func validateToolbarItem(_ item: NSToolbarItem) -> Bool {
    item.itemIdentifier == Self.backId ? (back?.enabled ?? true) : item.isEnabled
  }

  init(identifier: String, host: SessionView) {
    self.host = host
    self.toolbar = NSToolbar(identifier: NSToolbar.Identifier(identifier))
    super.init()
    self.toolbar.delegate = self
    self.toolbar.displayMode = .iconOnly
    self.toolbar.allowsUserCustomization = false
  }

  /// Sync `<header>` action buttons and navigation Back button. Honors `navigationHistory="none"`
  /// by omitting Back altogether instead of showing a permanently disabled chevron (`#3903`).
  func sync(items newItems: [ItemSpec], showBack: Bool, search: NSToolbarItem? = nil) {
    guard newItems != items || showBack != showBackButton || search !== searchItem else { return }
    items = newItems
    showBackButton = showBack
    // Leave the live field and its shared editor in the toolbar as actions change.
    let start = showBack && toolbar.items.first?.itemIdentifier == Self.backId ? 1 : 0
    let keptSearch = search != nil && search === searchItem ? 1 : 0
    while toolbar.items.count > start + keptSearch {
      toolbar.removeItem(at: start)
    }
    searchItem = search
    let next = toolbarDefaultItemIdentifiers(toolbar)
    for index in start..<(next.count - keptSearch) {
      toolbar.insertItem(withItemIdentifier: next[index], at: index)
    }
  }

  private var identifiers: [NSToolbarItem.Identifier] {
    items.map { NSToolbarItem.Identifier($0.identifier) }
      + (searchItem.map { [$0.itemIdentifier] } ?? [])
  }

  private static let backId = NSToolbarItem.Identifier("exact.nav.back")

  func toolbarAllowedItemIdentifiers(_ toolbar: NSToolbar) -> [NSToolbarItem.Identifier] {
    [Self.backId] + identifiers
  }

  func toolbarDefaultItemIdentifiers(_ toolbar: NSToolbar) -> [NSToolbarItem.Identifier] {
    (showBackButton ? [Self.backId] : []) + identifiers
  }

  func toolbar(
    _ toolbar: NSToolbar, itemForItemIdentifier itemIdentifier: NSToolbarItem.Identifier,
    willBeInsertedIntoToolbar flag: Bool
  ) -> NSToolbarItem? {
    if itemIdentifier == searchItem?.itemIdentifier { return searchItem }
    if itemIdentifier == Self.backId {
      let item = NSToolbarItem(itemIdentifier: itemIdentifier)
      item.label = "Back"
      item.isNavigational = true
      item.image = NSImage(systemSymbolName: "chevron.left", accessibilityDescription: "Back")
      item.target = self
      item.action = #selector(handleBack(_:))
      item.isEnabled = validateToolbarItem(item)
      return item
    }
    guard let spec = items.first(where: { $0.identifier == itemIdentifier.rawValue }) else {
      return nil
    }
    // Always mint a fresh `NSToolbarItem` per toolbar (`Exact2 Trap 29`).
    let item = NSToolbarItem(itemIdentifier: itemIdentifier)
    item.label = spec.title
    item.isNavigational = spec.leading
    item.toolTip = spec.toolTip ?? spec.title
    item.isEnabled = spec.enabled
    item.tag = Int(spec.nodeId)
    if let sym = spec.symbolName,
      let img = NSImage(systemSymbolName: sym, accessibilityDescription: spec.title)
    {
      item.image = img
    } else {
      let btn = NSButton(title: spec.title, target: self, action: #selector(handleItem(_:)))
      btn.bezelStyle = .texturedRounded
      btn.tag = Int(spec.nodeId)
      btn.isEnabled = spec.enabled
      btn.toolTip = item.toolTip
      item.view = btn
    }
    item.target = self
    item.action = #selector(handleItem(_:))
    return item
  }

  @objc private func handleBack(_ sender: Any?) {
    guard let host, !host.routeSheets.transitioning, macInputWindow(host)?.toolbar === toolbar,
      let item = sender as? NSToolbarItem, item === toolbar.items.first, item.isEnabled
    else { return }
    _ = host.performNavigationBack()
  }

  @objc private func handleItem(_ sender: AnyObject?) {
    let tag: Int
    if let item = sender as? NSToolbarItem {
      tag = item.tag
    } else if let ctrl = sender as? NSControl {
      tag = ctrl.tag
    } else {
      return
    }
    guard let host, !host.routeSheets.transitioning, macInputWindow(host)?.toolbar === toolbar,
      toolbar.items.contains(where: { $0.isEnabled && ($0 === sender || $0.view === sender) })
    else { return }
    _ = host.performAccessiblePress(UInt32(clamping: tag))
  }
}

/// Multi-window manager for `ExactApp` + `exact_session_take_window_intent` (`LLP 1212.000`,
/// `LLP 1252` Slice 2, `LLP 1258.001` D2/D3). Owns zero process-wide globals (`P12`), sets
/// `isReleasedWhenClosed = false`, reuses windows by `targetId`, and syncs app-level scheme
/// across all live windows.
final class MacWindowRegistry: NSObject, NSWindowDelegate {
  private var windows: [UInt64: ExactWindow] = [:]
  // A link can request reuse even when the route has no window policy.
  private var requests: [UInt64: (target: String?, url: String, epoch: UInt64)] = [:]
  private var lastSettings: (root: String, pane: String, frame: NSRect, epoch: UInt64)?
  private var nextId: UInt64 = 1
  var appHandle: UnsafeMutableRawPointer?

  func register(_ window: ExactWindow, sessionId: UInt64 = 0) -> UInt64 {
    let id = sessionId != 0 ? sessionId : nextId
    nextId = max(nextId, id + 1)
    window.isReleasedWhenClosed = false
    window.delegate = self
    windows[id] = window
    return id
  }

  func windowName(_ sessionId: UInt64) -> String {
    let prefix = "exact:window:"
    guard let target = requests[sessionId]?.target, target.hasPrefix(prefix) else { return "" }
    return String(target.dropFirst(prefix.count))
  }

  func findWindow(sessionId: UInt64, targetId: String?) -> ExactWindow? {
    if let window = windows[sessionId] { return window }
    guard let targetId else { return nil }
    if targetId == "exact:window:main" {
      return windows.values.first { $0.sessionView?.isPrimaryWindow == true }
    }
    for (id, request) in requests where request.target == targetId {
      guard let win = windows[id], let host = win.sessionView else { continue }
      if host.snapshot == nil || targetId.hasPrefix("exact:window:") { return win }
      if let session = host.session, stringBytes({ exact_session_url(session, $0) }) == request.url
      {
        return win
      }
    }
    return nil
  }

  func checkOpening(_ host: SessionView, epoch: UInt64) -> Bool {
    guard host.firstFrameTime == nil, let request = requests[host.sessionId] else { return true }
    if request.epoch != epoch {
      host.window?.close()
      return false
    }
    return true
  }

  func applyAppSchemeToAllWindows(_ scheme: UInt8) {
    let nextAp: NSAppearance? =
      scheme == 2
      ? NSAppearance(named: .darkAqua)
      : (scheme == 1 ? NSAppearance(named: .aqua) : nil)
    for win in windows.values {
      win.appearance = nextAp
      win.sessionView?.appearance = nextAp
      win.sessionView?.refreshAllAppearances()
    }
  }

  func openAuxiliaryWindow(
    planData: Data, url: String, title: String, size: NSSize, targetId: String? = nil,
    reuse: Bool, epoch: UInt64
  ) -> ExactWindow {
    let settings = targetId == "exact:window:settings"
    if reuse, let targetId, !targetId.isEmpty {
      let existingSid = findAppWindowByTarget(appHandle, targetId)
      if let existing = findWindow(sessionId: existingSid, targetId: targetId) {
        if targetId.hasPrefix("exact:window:"), let host = existing.sessionView,
          let session = host.session, !(settings && requests[host.sessionId]?.url == url),
          stringBytes({ exact_session_url(session, $0) }) != url
        {
          let opened = Array(url.utf8).withUnsafeBufferPointer {
            exact_session_open(session, $0.baseAddress, $0.count)
          }
          if opened { host.take() }
        }
        if !ProcessInfo.processInfo.arguments.contains("--exact-background") {
          existing.makeKeyAndOrderFront(nil)
          NSApp.activate(ignoringOtherApps: true)
        }
        return existing
      }
    }
    let sessionId = nextId
    nextId += 1
    let rect = NSRect(origin: .zero, size: size)
    let win = ExactWindow(
      contentRect: rect,
      styleMask: settings
        ? [.titled, .closable, .resizable] : [.titled, .closable, .miniaturizable, .resizable],
      backing: .buffered,
      defer: ProcessInfo.processInfo.arguments.contains("--exact-background"))
    win.title = title
    win.isRestorable = false
    win.isReleasedWhenClosed = false
    win.autorecalculatesKeyViewLoop = false
    win.center()
    var startURL = url
    if settings {
      win.tabbingMode = .disallowed
      win.collectionBehavior.insert(.fullScreenNone)
      win.standardWindowButton(.zoomButton)?.isEnabled = false
      if let saved = lastSettings, saved.epoch == epoch, saved.root == url {
        startURL = saved.pane
        win.setFrame(saved.frame, display: false)
      }
    }
    let view = SessionView(
      planData: planData, startURL: startURL, frame: settings ? win.contentLayoutRect : rect,
      appHandle: appHandle,
      sessionId: sessionId,
      isPrimary: false, rooted: true)
    view.autoresizingMask = [.width, .height]
    if let firstWin = windows.values.first, let ap = firstWin.appearance {
      win.appearance = ap
      view.appearance = ap
    }
    win.contentView = view
    win.sessionView = view
    win.initialFirstResponder = view
    _ = register(win, sessionId: sessionId)
    requests[sessionId] = (targetId, url, epoch)
    MainActor.assumeIsolated { installMacWorkspace(win, view) }
    view.bootIfNeeded()
    if windows[sessionId] != nil
      && !ProcessInfo.processInfo.arguments.contains("--exact-background")
    {
      win.makeKeyAndOrderFront(nil)
    }
    return win
  }

  func windowShouldClose(_ sender: NSWindow) -> Bool {
    guard let window = sender as? ExactWindow else { return true }
    return !hideMacWindowIfKept(window) && canCloseMacWorkspace(window)
  }

  func windowWillClose(_ notification: Notification) {
    guard let win = notification.object as? ExactWindow else { return }
    if let sv = win.sessionView {
      if let request = requests[sv.sessionId], request.target == "exact:window:settings",
        let session = sv.session, sv.snapshot != nil
      {
        let pane = stringBytes { exact_session_url(session, $0) }
        lastSettings = (request.url, pane, win.frame, request.epoch)
      }
      deactivateAppWindowMenus(sv)
      sv.retireWindow()
      (NSApp.delegate as? ExactMacAppDelegate)?.releasePrimaryWindow(win)
    }
    // Re-resolve key safely without retaining a stale array index (`Exact2 Trap 27`).
    if let pair = windows.first(where: { $0.value === win }) {
      windows.removeValue(forKey: pair.key)
      requests.removeValue(forKey: pair.key)
    }
  }

  func teardownAuxiliarySessions() {
    // A module can close a window while it releases its resources.
    let sessions = windows.values.compactMap(\.sessionView)
    for session in sessions where !session.isPrimaryWindow {
      session.teardownForTermination()
    }
  }

  var liveCount: Int { windows.count }
}
