import AppKit
import Foundation

// NSData keeps a stable address for the lifetime of the bundle. A Data
// buffer borrowed through withUnsafeBytes alone ends with the closure.
private let bundledPlan: NSData? = {
  guard let planURL = Bundle.main.url(forResource: "plan", withExtension: "bin") else { return nil }
  guard let raw = try? NSData(contentsOf: planURL, options: .mappedIfSafe) else { return nil }
  return loadBundledPlan(raw)
}()

@_cdecl("exact_mac_bundled_plan")
public func exactMacBundledPlan(_ count: UnsafeMutablePointer<Int>) -> UnsafeRawPointer? {
  count.pointee = bundledPlan?.length ?? 0
  return bundledPlan?.bytes
}

extension ExactWindow {
  static let headless = ProcessInfo.processInfo.arguments.contains("--exact-background")
  private static let options =
    Bundle.main.object(forInfoDictionaryKey: "ExactWindow") as? [String: Any] ?? [:]
  static let openingRect = NSRect(
    x: 0, y: 0, width: options["width"] as? Double ?? 900,
    height: options["height"] as? Double ?? 640)
  private static let minimumContentSize = NSSize(
    width: options["minWidth"] as? Double ?? 320, height: options["minHeight"] as? Double ?? 240)

  convenience init(title: String, contentRect: NSRect, style: StyleMask, named: Bool) {
    self.init(contentRect: contentRect, styleMask: style, backing: .buffered, defer: Self.headless)
    self.title = title
    if named { contentMinSize = Self.minimumContentSize }
    // Automatic restoration can stall scrolling on the window server.
    isRestorable = false
    // ARC owns the window and the session builds its key-view loop on demand.
    isReleasedWhenClosed = false
    autorecalculatesKeyViewLoop = false
    center()
  }
}

@main
final class ExactMacAppDelegate: NSObject, NSApplicationDelegate {
  private var window: ExactWindow?
  private var sessionView: SessionView?
  private(set) var started = false
  private var launchParts = MacLaunchParts()
  var retiringSessions: [ObjectIdentifier: SessionView] = [:]
  private var sigtermSource: DispatchSourceSignal?
  var windowRegistryStorage: AnyObject?
  var keptWindow = MacKeptWindow()
  var appHandle: UnsafeMutableRawPointer?
  var planData: Data = Data()
  var mainMenuControllerStorage: AnyObject?

  @MainActor static func main() {
    let app = NSApplication.shared
    let delegate = ExactMacAppDelegate()
    app.delegate = delegate
    app.setActivationPolicy(ExactWindow.headless || macAccessory ? .accessory : .regular)
    withExtendedLifetime(delegate) {
      if ExactWindow.headless {
        // Offscreen sessions use timers and the main queue. AppKit's event
        // loop can wait on the login session's text services before either.
        delegate.startIfNeeded()
        RunLoop.main.run()
      } else {
        app.run()
      }
    }
  }

  func applicationDidFinishLaunching(_ notification: Notification) {
    startIfNeeded()
  }

  @MainActor func startIfNeeded(at incoming: String? = nil) {
    guard !started else { return }
    started = true
    installSigtermHandler()
    if !macAccessory {
      installStandardMenuBar()
      installMacDocumentCommands()
    }
    let planData: Data
    if macosUsesOrigin {
      planData = Data()
    } else {
      guard let bundledPlan else {
        fputs("exact-macos: cannot read Resources/plan.bin. Rebuild the app.\n", stderr)
        NSApp.terminate(nil)
        return
      }
      planData = loadMacLaunchPlan(self, embedded: Data(referencing: bundledPlan))
    }
    self.planData = planData
    guard launchParts.start() else {
      macDeliveryRefused()
      exit(EXIT_FAILURE)
    }
    if macosHasMultiWindow && !macosUsesOrigin {
      guard let handle = createMacExactApp(planData) else {
        NSLog("Could not create the shared window application")
        NSApp.terminate(nil)
        return
      }
      self.appHandle = handle
    }
    let info = Bundle.main.infoDictionary ?? [:]
    let title =
      (info["CFBundleDisplayName"] as? String) ?? (info["CFBundleName"] as? String) ?? "Exact"
    let startURL = incoming ?? macLaunchLocation(self, (info["ExactStartURL"] as? String) ?? "/")
    func makeView() -> SessionView {
      SessionView(
        planData: planData, startURL: startURL, frame: ExactWindow.openingRect,
        appHandle: appHandle, sessionId: 1, isPrimary: true, rooted: true)
    }
    // The store can open while AppKit builds the window. The engine needs
    // the attached view's backing scale and safe area before it can open.
    let earlyView = macOpensStore ? makeView() : nil
    if let earlyView, !startMacCalls(earlyView, planData) {
      NSApp.terminate(nil)
      return
    }
    let win = ExactWindow(
      title: title, contentRect: ExactWindow.openingRect,
      style: [.titled, .closable, .miniaturizable, .resizable], named: true)
    // Optional `--exact-appearance light|dark` flag so automated screenshots can verify both
    // `light-dark(...)` colour schemes cleanly.
    let cliArgs = ProcessInfo.processInfo.arguments
    if let idx = cliArgs.firstIndex(of: "--exact-appearance"), idx + 1 < cliArgs.count {
      switch cliArgs[idx + 1].lowercased() {
      case "dark": win.appearance = NSAppearance(named: .darkAqua)
      case "light": win.appearance = NSAppearance(named: .aqua)
      default: break
      }
    }
    let view = earlyView ?? makeView()
    view.autoresizingMask = [.width, .height]
    if let explicitAppearance = win.appearance {
      view.appearance = explicitAppearance
    }
    win.contentView = view
    win.sessionView = view
    win.initialFirstResponder = view
    self.window = win
    self.sessionView = view
    registerAppWindow(self, win, sessionId: 1)
    installMacWorkspace(win, view)

    view.bootIfNeeded()
    if ExactWindow.headless || macAccessory || keptWindow.active {
      // Ordering even a background window can clamp its size to the screen.
      win.layoutIfNeeded()
    } else {
      win.makeKeyAndOrderFront(nil)
      NSApp.activate(ignoringOtherApps: true)
    }
  }

  func releasePrimaryWindow(_ closed: NSWindow) {
    guard window === closed else { return }
    sessionView = nil
    window = nil
  }

  func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool {
    !keptWindow.active
  }

  func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
    let review = reviewMacQuit()
    guard review == .terminateNow else { return review }
    if let win = window {
      for sheet in win.sheets {
        win.endSheet(sheet)
      }
    }
    return .terminateNow
  }

  func applicationWillTerminate(_ notification: Notification) {
    // `NSApp.terminate(nil)` exits without running `SessionView.deinit`; stop background hosts
    // and unlink `--exact-control-socket` explicitly here (`Wave 5d Bug #2`).
    sessionView?.teardownForTermination()
    closeAuxiliarySessions(self)
    // A closing window can leave the registry before its queued teardown runs.
    while let (_, view) = retiringSessions.popFirst() {
      view.teardownForTermination()
    }
    closeMacUpdates(self)
    if let app = appHandle {
      destroyMacExactApp(app)
      appHandle = nil
    }
    launchParts.stop()
  }

  /// Intercept `SIGTERM` cleanly via `DispatchSource` so teardown finishes instead of leaving
  /// half-closed sessions or sockets (`Exact2 Trap 34`).
  private func installSigtermHandler() {
    signal(SIGTERM, SIG_IGN)
    let src = DispatchSource.makeSignalSource(signal: SIGTERM, queue: .main)
    src.setEventHandler {
      NSApp.terminate(nil)
    }
    src.resume()
    sigtermSource = src
  }

  @MainActor private func installStandardMenuBar() {
    let mainMenu = NSMenu()

    let appItem = NSMenuItem()
    mainMenu.addItem(appItem)
    let appMenu = NSMenu()
    let name = ProcessInfo.processInfo.processName
    appMenu.addItem(
      withTitle: "Quit \(name)", action: #selector(NSApplication.terminate(_:)), keyEquivalent: "q")
    appItem.submenu = appMenu

    let editItem = NSMenuItem()
    mainMenu.addItem(editItem)
    let editMenu = NSMenu(title: "Edit")
    editMenu.addItem(withTitle: "Undo", action: Selector(("undo:")), keyEquivalent: "z")
    editMenu.addItem(withTitle: "Redo", action: Selector(("redo:")), keyEquivalent: "Z")
    editMenu.addItem(.separator())
    editMenu.addItem(withTitle: "Cut", action: #selector(NSText.cut(_:)), keyEquivalent: "x")
    editMenu.addItem(withTitle: "Copy", action: #selector(NSText.copy(_:)), keyEquivalent: "c")
    editMenu.addItem(withTitle: "Paste", action: #selector(NSText.paste(_:)), keyEquivalent: "v")
    addMacPlainPaste(to: editMenu)
    editMenu.addItem(
      withTitle: "Select All", action: #selector(NSText.selectAll(_:)), keyEquivalent: "a")
    editItem.submenu = editMenu

    let windowItem = NSMenuItem()
    mainMenu.addItem(windowItem)
    let windowMenu = NSMenu(title: "Window")
    windowMenu.addItem(
      withTitle: "Close", action: #selector(NSWindow.performClose(_:)), keyEquivalent: "w")
    windowMenu.addItem(
      withTitle: "Minimize", action: #selector(NSWindow.performMiniaturize(_:)), keyEquivalent: "m")
    windowItem.submenu = windowMenu

    NSApp.mainMenu = mainMenu
    NSApp.windowsMenu = windowMenu
  }
}

@MainActor func showMacWindow(_ window: ExactWindow) {
  clearMacReopen(window)
  guard !ExactWindow.headless else { return }
  if window.isMiniaturized { window.deminiaturize(nil) }
  window.makeKeyAndOrderFront(nil)
  if #available(macOS 14, *) {
    NSApp.activate()
  } else {
    NSApp.activate(ignoringOtherApps: true)
  }
}

@inline(__always) private func macLaunchLocation<T: NSObject>(_ app: T, _ raw: String) -> String {
  raw
}
