import AppKit
import Foundation

let macAccessory = false
let macosUsesOrigin = false
let macosHasMultiWindow = false
let macOpensStore = false
let readsWindowContent = false
let readsScreen = false
let readsNativeChain = false

private enum FirstLaunch: ExactLaunchPart {
  static func launch() throws -> () -> Void {
    print("launch1.start")
    return { print("launch1.stop") }
  }
}

private enum SecondLaunch: ExactLaunchPart {
  static func launch() throws -> () -> Void {
    print("launch2.start")
    if ProcessInfo.processInfo.arguments.contains("--fail-launch2") {
      throw CocoaError(.userCancelled)
    }
    return { print("launch2.stop") }
  }
}

let macLaunchParts: [ExactLaunchPart.Type] = [FirstLaunch.self, SecondLaunch.self]

struct ExactSafeAreaInsets: Equatable {
  let top, right, bottom, left: Float
}
struct ExactWindowRect {
  let x, y, width, height: Float
}
struct ExactWindowFrames {
  let session, content, display: ExactWindowRect
  let content_safe: ExactSafeAreaInsets
}
struct Revision {
  var header = Header()
  struct Header { var whole = 0 }
  var viewports: [Int] = []
  var removals: [Removal] = []
  struct Removal { var table = 0 }
}
enum SceneTable: Int { case viewportfit }
struct MacKeptWindow { var active: Bool { false } }

final class ExactWindow: NSWindow {
  weak var sessionView: SessionView?
}

@MainActor func openingViewportCover(_ raw: UnsafeMutableRawPointer) -> Bool { false }
@MainActor func exact_session_viewport_cover(_ raw: UnsafeMutableRawPointer) -> Bool { false }
@MainActor func refreshNavigationInsets(_ view: SessionView) {}
@MainActor func installMacDocumentCommands() { print("menu") }
@MainActor func addMacPlainPaste(to menu: NSMenu) {}
@MainActor func closeMacUpdates(_ app: ExactMacAppDelegate) {}
@MainActor func reviewMacQuit() -> NSApplication.TerminateReply { .terminateNow }
@MainActor func clearMacReopen(_ window: ExactWindow) {}
@MainActor func registerAppWindow(
  _ app: ExactMacAppDelegate, _ win: ExactWindow, sessionId: UInt64 = 1
) {}
@MainActor func installMacWorkspace(_ win: ExactWindow, _ view: SessionView) {}
@MainActor func closeAuxiliarySessions(_ app: ExactMacAppDelegate) {}
@MainActor func createMacExactApp(_ plan: Data) -> UnsafeMutableRawPointer? { nil }
@MainActor func destroyMacExactApp(_ app: UnsafeMutableRawPointer) {}
@MainActor func startMacCalls(_ view: SessionView, _ plan: Data) -> Bool { true }

@MainActor func macDeliveryRefused() {
  print("delivery.refused")
}

func loadBundledPlan(_ data: NSData) -> NSData? {
  print("plan.read")
  return data
}

@MainActor func loadMacLaunchPlan(_ app: ExactMacAppDelegate, embedded: Data) -> Data {
  print("plan.load")
  return embedded
}

@MainActor func reportWindowInsets(
  _ raw: UnsafeMutableRawPointer, _ width: Float, _ height: Float, _ font: Float,
  _ insets: ExactSafeAreaInsets, _ hasContent: Bool, _ content: ExactSafeAreaInsets,
  _ hasScreen: Bool, _ screen: ExactSafeAreaInsets, _ frames: UnsafePointer<ExactWindowFrames>?,
  _ hasScheme: Bool, _ dark: Bool
) -> Int32 {
  precondition(hasScheme)
  let view = Unmanaged<SessionView>.fromOpaque(raw).takeUnretainedValue()
  view.schemes.append(dark)
  return 1
}

private func resolvedLuminance(_ color: NSColor, under appearance: NSAppearance) -> CGFloat {
  var value: CGFloat = -1
  appearance.performAsCurrentDrawingAppearance {
    if let srgb = color.usingColorSpace(.sRGB) {
      value = (srgb.redComponent + srgb.greenComponent + srgb.blueComponent) / 3.0
    }
  }
  return value
}

final class SessionView: NSView {
  let viewport = AppViewport()
  let pageZoom = MacPageZoom()
  func updateWindowTextScale() {}
  var routeSheets: SessionView { self }
  func fitChanged() {}
  private var booted = false
  var schemes: [Bool] = []

  init(
    planData: Data, startURL: String, frame: NSRect, appHandle: UnsafeMutableRawPointer?,
    sessionId: UInt64, isPrimary: Bool, rooted: Bool
  ) {
    super.init(frame: frame)
  }

  required init?(coder: NSCoder) { fatalError() }

  private var raw: UnsafeMutableRawPointer { Unmanaged.passUnretained(self).toOpaque() }

  func bootIfNeeded() {
    guard !booted else { return }
    booted = true
    viewport.start(self, raw)
    _ = viewport.resize(self, raw)
  }

  override func layout() {
    super.layout()
    if booted { _ = viewport.resize(self, raw) }
  }

  func finishBoot(_ session: UnsafeMutableRawPointer) {
    precondition(session == raw)
    print("open")
    let args = ProcessInfo.processInfo.arguments
    let systemDark = NSApp.effectiveAppearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
    let dark = args.contains("dark") || (!args.contains("light") && systemDark)
    precondition(schemes == [dark], "pre-open schemes \(schemes), expected [\(dark)]")
    DispatchQueue.main.async {
      guard let win = self.window else { fatalError("missing window") }
      win.layoutIfNeeded()
      precondition(self.schemes == [dark], "redundant reports \(self.schemes)")
      self.checkAppearance(win, dark)
      for next in [!dark, dark] {
        win.appearance = NSAppearance(named: next ? .darkAqua : .aqua)
        self.appearance = win.appearance
        self.checkAppearance(win, next)
      }
      NSApp.terminate(nil)
    }
  }

  private func checkAppearance(_ win: NSWindow, _ dark: Bool) {
    precondition(
      effectiveAppearance.bestMatch(from: [.darkAqua, .aqua]) == (dark ? .darkAqua : .aqua))
    precondition(win.backgroundColor == .windowBackgroundColor)
    let lum = resolvedLuminance(win.backgroundColor, under: win.effectiveAppearance)
    precondition(dark ? (0..<0.35).contains(lum) : lum > 0.75, "background \(lum), dark=\(dark)")
  }

  func teardownForTermination() {
    viewport.stop()
    print("close")
  }
}
