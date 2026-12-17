import AppKit
import Foundation

/// Serialized `NSAlert` and modal `NSWindow.beginSheet` presenter for macOS (`LLP 1252` Slice 2,
/// `Exact2 Trap 27`):
/// - Drives dialogs through real `ExactSceneInvocation` (`show-modal`, `close`, `request-close`,
///   `toggle-popover`) AND `ExactSceneDialogPart` action buttons (`apps/apple-alerts`).
/// - Posts `SceneNativeEvent.activate` (`0`), `close` (`1`), and `request-close` (`2`) with
///   a matching cancel decision before dismissal.
/// - Runs all `beginSheet` / `endSheet` / `NSAlert.beginSheetModal` transitions through a FIFO
///   `MacSheetTransitions` queue outside `CATransaction` and sets `isReleasedWhenClosed = false`.
final class MacSheetTransitions {
  private var busy = false
  private var queue: [(@escaping () -> Void) -> Void] = []
  private var onIdle: (() -> Void)?

  // The logical dialog can disappear a turn before AppKit releases its presenter.
  func waitForDismissal(_ resume: @escaping () -> Void) -> Bool {
    guard busy else { return false }
    onIdle = resume
    return true
  }

  func enqueue(_ op: @escaping (@escaping () -> Void) -> Void) {
    queue.append(op)
    drain()
  }

  /// Run an immediate sheet teardown on the main CFRunLoop outside `CATransaction`
  /// without waiting behind the currently-presented sheet's `beginSheet` completion token.
  func performImmediate(_ op: @escaping () -> Void) {
    CFRunLoopPerformBlock(CFRunLoopGetMain(), CFRunLoopMode.commonModes.rawValue) {
      op()
    }
    CFRunLoopWakeUp(CFRunLoopGetMain())
  }

  private func drain() {
    guard !busy, !queue.isEmpty else { return }
    busy = true
    let next = queue.removeFirst()
    CFRunLoopPerformBlock(CFRunLoopGetMain(), CFRunLoopMode.commonModes.rawValue) { [weak self] in
      next {
        guard let self else { return }
        self.busy = false
        self.drain()
        if !self.busy, let resume = self.onIdle {
          self.onIdle = nil
          DispatchQueue.main.async { resume() }
        }
      }
    }
    CFRunLoopWakeUp(CFRunLoopGetMain())
  }
}

struct MacDialogActionSpec: Equatable {
  let node: UInt32
  let generation: UInt32
  let title: String
  let enabled: Bool
  let destructive: Bool
}

struct MacDialogSpec {
  let node: UInt32
  let kind: UInt32  // 0=alert, 1=sheet, 2=actionSheet, 3=popover
  let closedBy: UInt32
  let title: String
  let message: String
  let width: CGFloat
  let height: CGFloat
  let actions: [MacDialogActionSpec]
}

final class MacAlertPresentation {
  let target: ExactSceneTarget
  let actions: [MacDialogActionSpec]
  weak var window: NSWindow?

  init(target: ExactSceneTarget, actions: [MacDialogActionSpec]) {
    self.target = target
    self.actions = actions
  }
}

final class MacDialogOpening {
  let node: UInt32
  let generation: UInt32
  let kind: UInt32

  init(node: UInt32, generation: UInt32, kind: UInt32) {
    self.node = node
    self.generation = generation
    self.kind = kind
  }

  func matches(_ snapshot: Snapshot) -> Bool {
    guard snapshot.node(node)?.generation == generation,
      let row: ExactSceneDialog = snapshot.row(node, .dialog)
    else { return false }
    return row.commanded != 0 && row.kind == kind
  }
}

final class MacDialogHost {
  weak var host: SessionView?
  let transitions = MacSheetTransitions()
  private let background: Bool

  init(background: Bool = ProcessInfo.processInfo.arguments.contains("--exact-background")) {
    self.background = background
  }

  private var openSheets: [UInt32: NSWindow] = [:]
  private var openBackgroundOverlays: [UInt32: NSView] = [:]
  private(set) var openAlerts: [UInt32: MacAlertPresentation] = [:]
  private struct Popover: Equatable {
    let dialog: UInt32
    let generation: UInt32
    let invoker: UInt32?
    let invokerGeneration: UInt32?
  }
  private let nativePopovers = MacPopoverHost()
  private var openPopovers: [UInt32: Popover] = [:]
  private var lastDismissal: (popover: Popover, time: TimeInterval)?
  private var stack: [MacDialogOpening] = []
  private var requestSeq: UInt64 = 0
  private var pendingClose: [UInt32: UInt64] = [:]
  private(set) var presentedCount = 0

  var openDialogIds: Set<UInt32> {
    Set(openSheets.keys).union(openAlerts.keys).union(openPopovers.keys)
  }

  var inputWindow: NSWindow? {
    guard let id = stack.last?.node else { return nil }
    return openAlerts[id]?.window ?? host?.views[id]?.window
  }

  func requestCloseTopmost() {
    guard let top = stack.last else { return }
    requestCloseDialog(top.node)
  }

  func containsDescendant(_ nodeId: UInt32, in snapshot: Snapshot) -> Bool {
    let open = openDialogIds
    guard !open.isEmpty else { return false }
    var at = Int64(nodeId)
    while at >= 0 {
      if open.contains(UInt32(at)) { return true }
      at = snapshot.parent(UInt32(at))
    }
    return false
  }

  /// Whether `dialogId` is currently hosted in an external modal sheet or popover container
  /// so `Applier.apply()` must preserve its superview instead of reparenting it into `SessionView`.
  func isExternallyHostedDialog(_ dialogId: UInt32) -> Bool {
    openSheets[dialogId] != nil || openPopovers[dialogId] != nil
  }

  /// Resolve the owning `SessionView` when a view lives inside a hosted modal sheet or popover window.
  func ownsWindow(_ window: NSWindow) -> Bool {
    if openSheets.values.contains(where: { $0 === window }) { return true }
    return openPopovers.keys.contains { id in host?.views[id]?.window === window }
  }

  /// Apply imperative `showModal(...)` / `close(...)` dialog commands returned by
  /// `exact_clock_shown_acknowledge_dialogs` (`Wave 4a B7`).
  func applyDialogCommands(_ commands: [(UInt32, Bool)]) {
    for (nodeId, opens) in commands {
      if opens {
        showDialog(nodeId, invoker: nil)
      } else {
        dismissDialog(nodeId, notifyClose: true)
      }
    }
  }

  // A native presentation can cover a pressed row without publishing a new scene.
  private func cancelPointer() {
    MainActor.assumeIsolated { host?.pointerInput.cancel() }
  }

  private func present(_ opening: MacDialogOpening) {
    cancelPointer()
    presentedCount += 1
    stack.append(opening)
    reportPresentedStack()
  }

  private func reportPresentedStack() {
    let open = openDialogIds
    stack.removeAll { !open.contains($0.node) }
    host?.keyViewLoopDirty = true
    guard let session = host?.session else { return }
    pendingClose = pendingClose.filter { open.contains($0.key) }
    if !publishAppDialogStack(session, stack.map(\.node)) {
      // Retry with the current stack if input filled the worker queue.
      DispatchQueue.main.asyncAfter(deadline: .now() + .milliseconds(1)) { [weak self] in
        self?.reportPresentedStack()
      }
    }
  }

  /// Release the old container before the applier configures or reuses its view.
  func syncDialogs(in snapshot: Snapshot) {
    for opening in stack {
      if !opening.matches(snapshot) {
        dismissDialog(opening.node, notifyClose: false, retiring: true)
      } else if opening.kind == 3, let node = snapshot.node(opening.node) {
        // The scene applier skips externally hosted views.
        nativePopovers.resize(opening.node, to: node.frame.size)
      }
    }
  }

  /// Handle pressing an invoker (`commandfor` / `command`) or a dialog action part (`part == 4`).
  /// Matches `apple/swift/Dialogs.swift` lines 720-749.
  func handleInvokerOrPart(
    buttonId: UInt32,
    invTarget: UInt32?, invCommand: UInt32?,
    partOwner: UInt32?, partKind: UInt32?, mouseValue: String,
    snapshot: Snapshot
  ) -> Bool {
    guard let host, let session = host.session, let node = snapshot.node(buttonId) else {
      return false
    }
    let hasPart = partKind == 4 && partOwner != nil
    let hasInv = invTarget != nil && invCommand != nil
    guard hasPart || hasInv else { return false }

    let target = ExactSceneTarget(
      revision: snapshot.header.revision, node: buttonId, generation: node.generation)
    let opening = partOwner.flatMap { id in stack.first { $0.node == id } }
    // Native event wire: activate = 0.
    if postAppNativeEvent(session, target, 0, mouseValue, snapshot) {
      host.take()
    }
    if hasPart, let owner = partOwner {
      // Taking the action can close and reopen this dialog.
      if let opening, stack.contains(where: { $0 === opening }) {
        dismissDialog(owner, notifyClose: true)
      }
      return true
    }
    if let tgt = invTarget, let cmd = invCommand {
      switch cmd {
      case 1, 4:  // show-modal / show-popover
        showDialog(tgt, invoker: buttonId)
      case 2, 5:  // close / hide-popover
        dismissDialog(tgt, notifyClose: true)
      case 3:  // request-close (checks `cancel` / `preventDefault()`)
        requestCloseDialog(tgt)
      case 6:  // toggle-popover
        if openDialogIds.contains(tgt) {
          dismissDialog(tgt, notifyClose: true)
        } else {
          showDialog(tgt, invoker: buttonId)
        }
      default:
        break
      }
      return true
    }
    return false
  }

  func ownsAlert(_ presentation: MacAlertPresentation) -> Bool {
    openAlerts[presentation.target.node] === presentation
  }

  func finishAlert(_ presentation: MacAlertPresentation, _ response: NSApplication.ModalResponse) {
    guard ownsAlert(presentation) else { return }
    presentation.window = nil
    let index = response.rawValue - NSApplication.ModalResponse.alertFirstButtonReturn.rawValue
    let id = presentation.target.node
    if presentation.actions.indices.contains(index), let host {
      let action = presentation.actions[index]
      _ = host.performAccessiblePress(action.node) {
        guard action.enabled, self.ownsAlert(presentation), let snapshot = host.snapshot else {
          return false
        }
        return snapshotDialogSpec(snapshot, id)?.actions.contains(action) == true
      }
    }
    // AppKit already closed the sheet even if its action became unavailable.
    if ownsAlert(presentation) {
      dismissDialog(id, notifyClose: true)
    }
  }

  func showDialog(_ dialogId: UInt32, invoker: UInt32?) {
    guard let host, let snapshot = host.snapshot,
      let spec = snapshotDialogSpec(snapshot, dialogId)
    else { return }
    if openSheets[dialogId] != nil || openAlerts[dialogId] != nil
      || openPopovers[dialogId] != nil
    {
      return
    }
    guard let dNode = snapshot.node(dialogId) else { return }
    let dTarget = ExactSceneTarget(
      revision: snapshot.header.revision, node: dialogId, generation: dNode.generation)

    let opening = MacDialogOpening(node: dialogId, generation: dNode.generation, kind: spec.kind)
    if spec.kind == 0 || spec.kind == 2 {
      // Alert / action sheet -> native `NSAlert` sheet (or immediate non-blocking record in headless probe).
      let presentation = MacAlertPresentation(target: dTarget, actions: spec.actions)
      openAlerts[dialogId] = presentation
      present(opening)
      if background {
        // In `--exact-background` probe mode, keep logical alert open so scripted tests can
        // invoke actions or `request-close` without blocking on a modal window sheet.
        return
      }
      guard let window = host.routeSheets.front ?? host.window else { return }
      let alert = NSAlert()
      alert.messageText = spec.title.isEmpty ? "Alert" : spec.title
      alert.informativeText = spec.message
      alert.alertStyle = spec.actions.contains(where: \.destructive) ? .critical : .informational
      for act in spec.actions {
        let btn = alert.addButton(withTitle: act.title)
        btn.isEnabled = act.enabled
        if act.destructive { btn.hasDestructiveAction = true }
      }
      if spec.actions.isEmpty { alert.addButton(withTitle: "OK") }
      presentation.window = alert.window
      transitions.enqueue { [weak self, weak window] done in
        guard let self, let window, self.ownsAlert(presentation) else {
          done()
          return
        }
        alert.beginSheetModal(for: window) { response in
          self.finishAlert(presentation, response)
          done()
        }
      }
      return
    }

    func focusInitialField() {
      if let initial = snapshot.subtree([dialogId]).first(where: { id in
        guard let node = snapshot.node(id) else { return false }
        return node.flags & (SceneFlag.autofocus | SceneFlag.disabled) == SceneFlag.autofocus
          && !snapshot.inert(id)
      }) {
        host.focusMacNodeById(initial, notifyEngine: false)
      }
    }

    let surface = host.routeSheets.front?.contentView ?? host
    if spec.kind == 3, let content = host.views[dialogId] {
      let popover = Popover(
        dialog: dialogId, generation: dNode.generation, invoker: invoker,
        invokerGeneration: invoker.flatMap { snapshot.node($0)?.generation })
      // A transient dismissal can pass the click on to the same invoker.
      // Decline that reopen before exposing the content or publishing the stack.
      if invoker != nil, let lastDismissal, popover == lastDismissal.popover,
        ProcessInfo.processInfo.systemUptime - lastDismissal.time < 0.25
      {
        return
      }
      lastDismissal = nil
      let anchorView = invoker.flatMap { host.views[$0] } ?? surface
      openPopovers[dialogId] = popover
      host.prepareDialogGlass(dialogId)
      content.isHidden = false
      present(opening)
      if background {
        let w = max(180, spec.width > 0 ? spec.width : 280)
        let h = max(80, spec.height > 0 ? spec.height : 180)
        let anchorRect =
          anchorView === surface
          ? NSRect(
            x: floor(max(0, (surface.bounds.width - w) * 0.5)),
            y: floor(max(0, (surface.bounds.height - h) * 0.5)), width: 0, height: 0)
          : anchorView.convert(anchorView.bounds, to: surface)
        let x = floor(max(8, min(surface.bounds.width - w - 8, anchorRect.minX)))
        let y = floor(max(8, min(surface.bounds.height - h - 8, anchorRect.maxY + 6)))
        let cardFrame = NSRect(x: x, y: y, width: w, height: h)
        let overlay = NSView(frame: cardFrame)
        overlay.wantsLayer = true
        overlay.layer?.zPosition = 9_998
        overlay.layer?.shadowColor = NSColor.black.cgColor
        overlay.layer?.shadowOpacity = 0.22
        overlay.layer?.shadowRadius = 12
        overlay.layer?.shadowOffset = CGSize(width: 0, height: -4)
        overlay.layer?.shadowPath = CGPath(
          roundedRect: CGRect(origin: .zero, size: cardFrame.size), cornerWidth: 10,
          cornerHeight: 10, transform: nil)
        content.removeFromSuperview()
        content.isHidden = false
        content.frame = NSRect(origin: .zero, size: cardFrame.size)
        content.layer?.cornerRadius = max(content.layer?.cornerRadius ?? 0, 10)
        content.layer?.cornerCurve = .continuous
        content.layer?.masksToBounds = true
        overlay.addSubview(content)
        surface.addSubview(overlay)
        openBackgroundOverlays[dialogId] = overlay
      } else {
        // A status item's source view stays hidden even when its button is visible.
        let anchor = invoker.flatMap { macStatusButton(host, $0) } ?? anchorView
        content.setFrameSize(dNode.frame.size)
        nativePopovers.show(dialogId, content: content, anchor: anchor) { [weak self] closedId in
          self?.popoverClosedByPlatform(closedId)
        }
      }
      focusInitialField()
      return
    }

    // General modal `<dialog>` sheet (`kind == 1`).
    guard let parentWin = host.routeSheets.front ?? host.window, let content = host.views[dialogId]
    else { return }
    let w = max(240, spec.width > 0 ? spec.width : 360)
    let h = max(120, spec.height > 0 ? spec.height : 240)
    let frame = NSRect(x: 0, y: 0, width: w, height: h)
    let sheetWin: NSWindow
    if let panel = macGlassPanel(self, dialogId, snapshot, frame) {
      sheetWin = panel
    } else {
      sheetWin = NSWindow(
        contentRect: frame, styleMask: [.titled, .closable], backing: .buffered, defer: background)
      sheetWin.isOpaque = true
      sheetWin.backgroundColor = NSColor.windowBackgroundColor
    }
    sheetWin.isReleasedWhenClosed = false
    sheetWin.title = spec.title
    sheetWin.appearance = parentWin.appearance ?? host.appearance ?? parentWin.effectiveAppearance
    openSheets[dialogId] = sheetWin
    host.prepareDialogGlass(dialogId)
    present(opening)
    if background && !(sheetWin is NSPanel) {
      // Present the modal `<dialog>` centered over a dimmed backdrop scrim inside `SessionView`
      // with an outer shadow container and inner clipped card so rounded corners AND elevation
      // shadow both render cleanly in headless PNG captures (`Wave 4b B4`, `Wave 5c P1`).
      let scrim = NSView(frame: surface.bounds)
      scrim.wantsLayer = true
      scrim.autoresizingMask = [.width, .height]
      scrim.layer?.backgroundColor = NSColor(white: 0, alpha: 0.36).cgColor
      scrim.layer?.zPosition = 9_999
      let x = floor(max(0, (surface.bounds.width - w) * 0.5))
      let y = floor(max(0, (surface.bounds.height - h) * 0.5))
      let cardFrame = NSRect(x: x, y: y, width: w, height: h)
      let shadowHost = NSView(frame: cardFrame)
      shadowHost.wantsLayer = true
      shadowHost.layer?.shadowColor = NSColor.black.cgColor
      shadowHost.layer?.shadowOpacity = 0.28
      shadowHost.layer?.shadowRadius = 18
      shadowHost.layer?.shadowOffset = CGSize(width: 0, height: -8)
      shadowHost.layer?.shadowPath = CGPath(
        roundedRect: CGRect(origin: .zero, size: cardFrame.size), cornerWidth: 12,
        cornerHeight: 12, transform: nil)
      content.removeFromSuperview()
      content.isHidden = false
      content.frame = NSRect(origin: .zero, size: cardFrame.size)
      content.layer?.cornerRadius = max(content.layer?.cornerRadius ?? 0, 12)
      content.layer?.cornerCurve = .continuous
      content.layer?.masksToBounds = true
      shadowHost.addSubview(content)
      scrim.addSubview(shadowHost)
      surface.addSubview(scrim)
      openBackgroundOverlays[dialogId] = scrim
      focusInitialField()
      return
    }
    // Host `content` inside a flipped container view rather than assigning the `SceneBoxView`
    // directly as `sheetWin.contentView` so AppKit's sheet chrome never overrides its layer
    // backing, `isFlipped`, or appearance, and force a display refresh once attached (`LLP 1252`).
    let container = MacSheetContainerView(frame: NSRect(x: 0, y: 0, width: w, height: h))
    container.autoresizingMask = [.width, .height]
    content.removeFromSuperview()
    content.isHidden = false
    content.frame = NSRect(x: 0, y: 0, width: w, height: h)
    content.autoresizingMask = [.width, .height]
    container.addSubview(content)
    sheetWin.contentView = container
    refreshSheetSubtreeDisplay(content)
    focusInitialField()
    if background { return }
    transitions.enqueue { [weak self, weak parentWin, weak sheetWin, weak content] done in
      guard let self, let parentWin, let sheetWin else {
        done()
        return
      }
      guard self.openSheets[dialogId] === sheetWin else {
        done()
        return
      }
      parentWin.beginSheet(sheetWin) { _ in
        // An immediate reopen can have a new sheet for the same scene id.
        if self.openSheets[dialogId] === sheetWin {
          self.dismissDialog(dialogId, notifyClose: true)
        }
        done()
      }
      if let content {
        refreshSheetSubtreeDisplay(content)
      }
    }
  }

  /// Called by `MacPopoverHost` when AppKit closes a transient popover externally.
  func popoverClosedByPlatform(_ dialogId: UInt32) {
    guard let popover = openPopovers[dialogId] else { return }
    lastDismissal = (popover, ProcessInfo.processInfo.systemUptime)
    dismissDialog(dialogId, notifyClose: true)
  }

  func requestCloseDialog(_ dialogId: UInt32) {
    guard let host, let session = host.session, let snapshot = host.snapshot,
      let node = snapshot.node(dialogId)
    else { return }
    guard openDialogIds.contains(dialogId) else { return }
    if let spec = snapshotDialogSpec(snapshot, dialogId), spec.closedBy == 0 {
      return
    }
    requestSeq += 1
    let reqId = requestSeq
    let target = ExactSceneTarget(
      revision: snapshot.header.revision, node: dialogId, generation: node.generation)
    // Native event wire: request-close = 2.
    if postAppNativeEventWithRequest(session, target, 2, reqId, "", snapshot) {
      pendingClose[dialogId] = reqId
      host.take()
      if let allowed = queryAppNativeDecisionAllowed(session, reqId, dialogId) {
        resolveClose(dialogId, request: reqId, generation: node.generation, allowed: allowed)
      }
    }
  }

  func resolveClose(_ id: UInt32, request: UInt64, generation: UInt32, allowed: Bool) {
    guard pendingClose[id] == request else { return }
    pendingClose.removeValue(forKey: id)
    if allowed, host?.snapshot?.node(id)?.generation == generation, openDialogIds.contains(id) {
      dismissDialog(id, notifyClose: true)
    }
  }

  func dismissDialog(_ dialogId: UInt32, notifyClose: Bool, retiring: Bool = false) {
    let alert = openAlerts.removeValue(forKey: dialogId)
    let hadAlert = alert != nil
    let alertWin = alert?.window
    let sheetWin = openSheets.removeValue(forKey: dialogId)
    let hadPopover = openPopovers.removeValue(forKey: dialogId) != nil
    if stack.last?.node == dialogId { cancelPointer() }
    if let alertWin, !background {
      if let parentWin = alertWin.sheetParent ?? host?.window {
        transitions.performImmediate {
          if alertWin.sheetParent != nil {
            parentWin.endSheet(alertWin)
          }
        }
      }
    }
    guard hadAlert || sheetWin != nil || hadPopover else { return }
    if let sheetWin {
      sheetWin.makeFirstResponder(nil)
      if !background, let parentWin = sheetWin.sheetParent ?? host?.window {
        transitions.performImmediate {
          if sheetWin.sheetParent != nil {
            parentWin.endSheet(sheetWin)
          }
        }
      }
    }
    if hadPopover { nativePopovers.close(dialogId) }
    if retiring {
      // The new scene decides visibility and placement, even for a former alert.
      host?.views[dialogId]?.isHidden = false
    } else if !hadAlert, let host, let content = host.views[dialogId] {
      content.removeFromSuperview()
      content.isHidden = true
      let parent = host.snapshot.map { host.placement(dialogId, in: $0).0 } ?? host
      parent.addSubview(content)
    }
    openBackgroundOverlays.removeValue(forKey: dialogId)?.removeFromSuperview()
    reportPresentedStack()
    if notifyClose { notifyDialogClosed(dialogId) }
  }

  private func notifyDialogClosed(_ dialogId: UInt32) {
    guard let host, let session = host.session, let snapshot = host.snapshot,
      let node = snapshot.node(dialogId)
    else { return }
    let target = ExactSceneTarget(
      revision: snapshot.header.revision, node: dialogId, generation: node.generation)
    // Native event wire: close = 1.
    if postAppNativeEvent(session, target, 1, "", snapshot), !macCoreOffMain {
      host.take()
    }
  }
}

/// Flipped root container for modal sheet `NSWindow`s so hosted `SceneBoxView` subtrees keep
/// flipped geometry and never collide with AppKit's sheet content-view layer management.
private final class MacSheetContainerView: NSView {
  override init(frame: NSRect) {
    super.init(frame: frame)
    wantsLayer = true
  }

  required init?(coder: NSCoder) {
    preconditionFailure("create MacSheetContainerView programmatically")
  }

  override var isFlipped: Bool { true }
}

private func refreshSheetSubtreeDisplay(_ view: NSView) {
  view.needsLayout = true
  view.needsDisplay = true
  if let box = view as? SceneBoxView {
    box.updateLayer()
  } else if let text = view as? SceneTextView {
    text.updateLayer()
  }
  for child in view.subviews {
    refreshSheetSubtreeDisplay(child)
  }
}

extension SessionView {
  /// Programmatic dialog `request-close` helper (used by Escape key and scripted probe tests).
  func requestCloseDialogById(_ dialogId: UInt32) {
    (dialogHostStorage as? MacDialogHost)?.requestCloseDialog(dialogId)
  }
}
