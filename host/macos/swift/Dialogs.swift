import AppKit
import Foundation

/// Serialize presentations on each window outside CATransaction. A child sheet
/// can present its own dialog while its parent waits for it to close (LLP 1252).
final class MacSheetTransitions {
  typealias Transition = (@escaping () -> Void) -> Void
  private var queues: [ObjectIdentifier: [Transition]] = [:]
  private var onIdle: (() -> Void)?

  // The logical dialog can disappear a turn before AppKit releases its presenter.
  func waitForDismissal(_ resume: @escaping () -> Void) -> Bool {
    guard !queues.isEmpty else { return false }
    onIdle = resume
    return true
  }

  func enqueue(on presenter: NSWindow, _ op: @escaping Transition) {
    let key = ObjectIdentifier(presenter)
    if queues[key] != nil {
      queues[key]?.append(op)
    } else {
      queues[key] = []
      performImmediate(key, op)
    }
  }

  private func performImmediate(_ key: ObjectIdentifier, _ op: @escaping Transition) {
    CFRunLoopPerformBlock(CFRunLoopGetMain(), CFRunLoopMode.commonModes.rawValue) { [weak self] in
      op {
        guard let self else { return }
        if let next = self.queues[key]?.first {
          self.queues[key]?.removeFirst()
          self.performImmediate(key, next)
          return
        }
        self.queues[key] = nil
        if self.queues.isEmpty, let resume = self.onIdle {
          self.onIdle = nil
          DispatchQueue.main.async { resume() }
        }
      }
    }
    CFRunLoopWakeUp(CFRunLoopGetMain())
  }

  // End the sheet after any dialog it presents has left the screen.
  func end(_ sheet: NSWindow) {
    enqueue(on: sheet) { done in
      sheet.sheetParent?.endSheet(sheet)
      done()
    }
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
  let kind: UInt32  // 0=alert, 1=sheet, 2=actionSheet, 3=popover
  let closedBy: UInt32
  let title: String
  let detents: String
  let message: String
  let size: NSSize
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

extension Snapshot {
  fileprivate func dialogTarget(_ id: UInt32) -> ExactSceneTarget? {
    node(id).map { .init(revision: header.revision, node: id, generation: $0.generation) }
  }

  func dialogAttributes(_ row: ExactSceneDialog) -> (title: String, detents: String) {
    let text = stringBytes {
      exact_snapshot_side_text(raw, SceneTable.dialog.rawValue, UInt64(row.node), $0)
    }
    if row.has_detents != 0 { return (name(row.node), text) }
    return (text.isEmpty ? name(row.node) : text, "")
  }
}

// AppKit sheets have one resting height and no grabber. Use the first admitted
// height relative to the presenting content, including inside a route sheet.
enum MacSheetHeight {
  case automatic, fit
  case points(CGFloat)
  case share(CGFloat)

  init?(_ detents: String) {
    let first = detents.split(separator: " ", maxSplits: 1).first ?? ""
    switch first {
    case "": self = .automatic
    case "medium": self = .share(0.5)
    case "large": self = .share(1)
    case "fit-content": self = .fit
    default:
      let percent = first.hasSuffix("%")
      guard let value = Double(percent ? first.dropLast() : first), value.isFinite,
        value > 0, !percent || value <= 100
      else { return nil }
      self = percent ? .share(CGFloat(value / 100)) : .points(CGFloat(value))
    }
  }

  func resolve(content: CGFloat, available: CGFloat) -> CGFloat {
    let height: CGFloat
    switch self {
    case .automatic: return max(120, content > 0 ? content : 240)
    case .fit: height = content > 0 ? content : 240
    case .points(let points): height = points
    case .share(let fraction): height = available * fraction
    }
    return max(1, min(available, height))
  }
}

final class MacDialogOpening {
  let node: UInt32
  let generation: UInt32
  let kind: UInt32
  weak var surface: NSView?
  var height: MacSheetHeight = .automatic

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
  private var toggles: [(opening: MacDialogOpening, old: String, new: String)] = []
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

  func applyDialogCommands(_ commands: [MacDialogCommand]) {
    for command in commands {
      guard let host, !host.retired, let snapshot = host.snapshot else { return }
      let id = command.target
      if command.action == 4 || command.action == 5 {
        guard snapshot.node(id)?.generation == command.generation,
          let row: ExactSceneDialog = snapshot.row(id, .dialog), row.kind == 3, row.commanded != 0
        else { continue }
      }
      switch command.action {
      case 1, 4:
        let source = command.action == 4 && command.source != 0 ? command.source : nil
        if let source, snapshot.node(source)?.generation != command.sourceGeneration { continue }
        showDialog(id, invoker: source, explicit: true)
      case 2, 5: dismissDialog(id, notifyClose: true)
      default: break
      }
    }
  }

  func retirePopovers() {
    toggles.removeAll()
    for id in Array(openPopovers.keys) { dismissDialog(id, notifyClose: false, retiring: true) }
    lastDismissal = nil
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
    guard let host, !host.retired, let session = host.session else { return }
    pendingClose = pendingClose.filter { open.contains($0.key) }
    if !publishAppDialogStack(session, stack.map(\.node)) {
      // Retry with the current stack if input filled the worker queue.
      DispatchQueue.main.asyncAfter(deadline: .now() + .milliseconds(1)) { [weak self] in
        self?.reportPresentedStack()
      }
    }
  }

  // A covering content view extends under the title bar. Native sheets start below it.
  private func availableHeight(in surface: NSView) -> CGFloat {
    guard !background, let window = surface.window else { return surface.bounds.height }
    return min(surface.bounds.height, window.contentLayoutRect.height)
  }

  /// Release the old container before the applier configures or reuses its view.
  func syncDialogs(in snapshot: Snapshot, revision: Revision) {
    for opening in stack {
      let id = opening.node
      guard opening.matches(snapshot), let node = snapshot.node(id) else {
        dismissDialog(id, notifyClose: false, retiring: true)
        continue
      }
      if opening.kind == 3 {
        // The scene applier skips externally hosted views.
        nativePopovers.resize(id, to: node.frame.size)
        continue
      }
      guard let sheet = openSheets[id], let surface = opening.surface else { continue }
      if let row = revision.dialogs.first(where: { $0.node == id }) {
        let (title, detents) = snapshot.dialogAttributes(row)
        guard let height = MacSheetHeight(detents) else {
          host?.presentRefusal("Invalid sheet height. Publish the admitted navigationDetent.")
          continue
        }
        if sheet.title != title { sheet.title = title }
        opening.height = height
      } else if case .automatic = opening.height {
        continue
      }
      let height = opening.height.resolve(
        content: CGFloat(node.height), available: availableHeight(in: surface))
      if let scrim = openBackgroundOverlays[id], let content = host?.views[id],
        let card = content.superview
      {
        let frame = sheetCardFrame(scrim.bounds, card.frame.width, height)
        guard card.frame != frame else { continue }
        card.frame = frame
        content.frame = card.bounds
        card.layer?.shadowPath = sheetShadow(card.bounds)
      } else if let size = sheet.contentView?.bounds.size {
        // AppKit aligns window frames to backing pixels.
        let target = PixelGrid(scale: sheet.backingScaleFactor).snap(height)
        if size.height != target {
          sheet.setContentSize(NSSize(width: size.width, height: target))
        }
      }
    }
  }

  /// Handle pressing an invoker (`commandfor` / `command`) or a dialog action part (`part == 4`).
  func handleInvokerOrPart(
    buttonId: UInt32,
    invTarget: UInt32?, invCommand: UInt32?,
    partOwner: UInt32?, partKind: UInt32?, mouseValue: String,
    snapshot: Snapshot
  ) -> Bool {
    let hasPart = partKind == 4 && partOwner != nil
    guard hasPart || (invTarget != nil && invCommand != nil),
      let host, let session = host.session, let target = snapshot.dialogTarget(buttonId)
    else { return false }

    let opening = partOwner.flatMap { id in stack.first { $0.node == id } }
    let targetGeneration = invTarget.flatMap { snapshot.node($0)?.generation }
    // Native event wire: activate = 0.
    if postAppNativeEvent(session, target, 0, mouseValue, snapshot) {
      host.take()
    }
    if hasPart, let owner = partOwner {
      // Taking the action can close and reopen this dialog.
      guard let opening, stack.contains(where: { $0 === opening }) else { return true }
      // A sheet button can edit the open dialog. Only an explicit command closes it.
      if opening.kind != 1 {
        dismissDialog(owner, notifyClose: true)
        return true
      }
    }
    guard let tgt = invTarget, var cmd = invCommand, !host.retired, let current = host.snapshot,
      current.node(buttonId)?.generation == target.generation,
      let targetGeneration, current.node(tgt)?.generation == targetGeneration
    else { return true }
    // Resolve toggle-popover against the stack left by the action.
    if cmd == 6 { cmd = openDialogIds.contains(tgt) ? 5 : 4 }
    switch cmd {
    case 1, 4:  // show-modal / show-popover
      showDialog(tgt, invoker: buttonId)
    case 2, 5:  // close / hide-popover
      dismissDialog(tgt, notifyClose: true)
    case 3:  // request-close (checks `cancel` / `preventDefault()`)
      requestCloseDialog(tgt)
    default:
      break
    }
    return true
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

  func showDialog(_ dialogId: UInt32, invoker: UInt32?, explicit: Bool = false) {
    guard let host, !host.retired, let snapshot = host.snapshot,
      let spec = snapshotDialogSpec(snapshot, dialogId),
      !isExternallyHostedDialog(dialogId), openAlerts[dialogId] == nil,
      let dTarget = snapshot.dialogTarget(dialogId)
    else { return }

    let parent = stack.last { openSheets[$0.node] != nil }
    let sheet = background ? nil : parent.flatMap { openSheets[$0.node] }
    let presenter = sheet ?? host.routeSheets.front ?? host.window
    let opening = MacDialogOpening(node: dialogId, generation: dTarget.generation, kind: spec.kind)
    if spec.kind == 0 || spec.kind == 2 {
      // Alert / action sheet -> native `NSAlert` sheet (or immediate non-blocking record in headless probe).
      let presentation = MacAlertPresentation(target: dTarget, actions: spec.actions)
      openAlerts[dialogId] = presentation
      present(opening)
      // Background probes keep the logical alert open without a modal window.
      guard !background, let window = presenter else { return }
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
      transitions.enqueue(on: window) { [weak self, weak window] done in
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
        // An offscreen popover can accept focus without a field delegate callback.
        host.focusMacNodeById(initial, notifyEngine: spec.kind == 3)
      }
    }

    let surface = presenter?.contentView ?? host
    if spec.kind == 3 {
      guard let content = host.views[dialogId] else { return }
      let popover = Popover(
        dialog: dialogId, generation: dTarget.generation, invoker: invoker,
        invokerGeneration: invoker.flatMap { snapshot.node($0)?.generation })
      // A transient dismissal can pass the click on to the same invoker.
      // Decline that reopen before exposing the content or publishing the stack.
      if !explicit, invoker != nil, let lastDismissal, popover == lastDismissal.popover,
        ProcessInfo.processInfo.systemUptime - lastDismissal.time < 0.25
      {
        return
      }
      var anchor: MacPopoverHost.Anchor = (surface, surface.bounds)
      if let id = invoker {
        let status = background && !explicit ? nil : macStatusButton(host, id)
        if let view = status ?? host.views[id] {
          anchor = (view, view.bounds)
        } else {
          guard let node = snapshot.node(id), snapshot.tier(node) == .nothing else { return }
          let (parent, frame, _) = host.placement(id, in: snapshot)
          anchor = (parent, frame)
        }
        let visible = anchor.view.window != nil && !anchor.view.isHiddenOrHasHiddenAncestor
        guard !explicit || (visible && !anchor.rect.isEmpty && !snapshot.inert(id)) else { return }
      }
      lastDismissal = nil
      openPopovers[dialogId] = popover
      host.prepareDialogGlass(dialogId)
      content.isHidden = false
      if background {
        let w = max(180, spec.size.width > 0 ? spec.size.width : 280)
        let h = max(80, spec.size.height > 0 ? spec.size.height : 180)
        let anchorRect =
          invoker == nil
          ? NSRect(origin: sheetCardFrame(surface.bounds, w, h).origin, size: .zero)
          : anchor.view.convert(anchor.rect, to: surface)
        let x = floor(max(8, min(surface.bounds.width - w - 8, anchorRect.minX)))
        let y = floor(max(8, min(surface.bounds.height - h - 8, anchorRect.maxY + 6)))
        let frame = NSRect(x: x, y: y, width: w, height: h)
        let overlay = backgroundCard(content, cardFrame: frame, popover: true)
        surface.addSubview(overlay)
        openBackgroundOverlays[dialogId] = overlay
      } else {
        content.setFrameSize(spec.size)
        let shown = nativePopovers.show(dialogId, content: content, anchor: anchor) {
          [weak self] id in
          self?.popoverClosedByPlatform(id)
        }
        guard shown else {
          dismissDialog(dialogId, notifyClose: false)
          return
        }
      }
      present(opening)
      notifyToggle(opening, open: true)
      focusInitialField()
      return
    }

    // General modal `<dialog>` sheet (`kind == 1`).
    guard let parentWin = presenter, let content = host.views[dialogId] else { return }
    let w = max(240, spec.size.width > 0 ? spec.size.width : 360)
    guard let height = MacSheetHeight(spec.detents) else {
      host.presentRefusal("Invalid sheet height. Publish the admitted navigationDetent.")
      return
    }
    // A preview draws every scrim over the document, but a nested sheet
    // takes its height from the parent card just as it does in a window.
    let card = background ? parent.flatMap { host.views[$0.node] } : nil
    let sizingSurface = card ?? surface
    opening.surface = sizingSurface
    opening.height = height
    let h = height.resolve(content: spec.size.height, available: availableHeight(in: sizingSurface))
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
      scrim.addSubview(backgroundCard(content, cardFrame: sheetCardFrame(surface.bounds, w, h)))
      surface.addSubview(scrim)
      openBackgroundOverlays[dialogId] = scrim
      focusInitialField()
      return
    }
    // Host `content` inside a flipped container view rather than assigning the `SceneBoxView`
    // directly as `sheetWin.contentView` so AppKit's sheet chrome never overrides its layer
    // backing, `isFlipped`, or appearance, and force a display refresh once attached (`LLP 1252`).
    let container = MacSheetContainerView(frame: frame)
    container.wantsLayer = true
    container.autoresizingMask = [.width, .height]
    content.removeFromSuperview()
    content.isHidden = false
    content.frame = frame
    content.autoresizingMask = [.width, .height]
    container.addSubview(content)
    sheetWin.contentView = container
    refreshSheetSubtreeDisplay(content)
    focusInitialField()
    if background { return }
    transitions.enqueue(on: parentWin) {
      [weak self, weak parentWin, weak sheetWin, weak content] done in
      guard let self, let parentWin, let sheetWin, self.openSheets[dialogId] === sheetWin else {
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
      if let content { refreshSheetSubtreeDisplay(content) }
    }
  }

  func popoverClosedByPlatform(_ dialogId: UInt32) {
    guard let popover = openPopovers[dialogId] else { return }
    lastDismissal = (popover, ProcessInfo.processInfo.systemUptime)
    dismissDialog(dialogId, notifyClose: true)
  }

  func requestCloseDialog(_ dialogId: UInt32) {
    guard let host, let session = host.session, let snapshot = host.snapshot,
      let target = snapshot.dialogTarget(dialogId), openDialogIds.contains(dialogId)
    else { return }
    if let spec = snapshotDialogSpec(snapshot, dialogId), spec.closedBy == 0 { return }
    requestSeq += 1
    let reqId = requestSeq
    // Native event wire: request-close = 2.
    if postAppNativeEventWithRequest(session, target, 2, reqId, "", snapshot) {
      pendingClose[dialogId] = reqId
      host.take()
      if let allowed = queryAppNativeDecisionAllowed(session, reqId, dialogId) {
        resolveClose(dialogId, request: reqId, generation: target.generation, allowed: allowed)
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
    if let index = stack.lastIndex(where: { $0.node == dialogId }) {
      if stack[index].kind == 1 {
        for child in stack[(index + 1)...].reversed() {
          dismissDialog(child.node, notifyClose: false)
        }
      } else if stack[index].kind == 3, !retiring {
        notifyToggle(stack[index], open: false)
      }
    }
    let alert = openAlerts.removeValue(forKey: dialogId)
    let sheetWin = openSheets.removeValue(forKey: dialogId)
    let popover = openPopovers.removeValue(forKey: dialogId)
    if stack.last?.node == dialogId { cancelPointer() }
    guard alert != nil || sheetWin != nil || popover != nil else { return }
    sheetWin?.makeFirstResponder(nil)
    if !background, let window = alert?.window ?? sheetWin { transitions.end(window) }
    if popover != nil { nativePopovers.close(dialogId) }
    if retiring {
      // The new scene decides visibility and placement, even for a former alert.
      host?.views[dialogId]?.isHidden = false
    } else if alert == nil, let host, let content = host.views[dialogId] {
      content.removeFromSuperview()
      content.isHidden = true
      let parent = host.snapshot.map { host.placement(dialogId, in: $0).0 } ?? host
      parent.addSubview(content)
    }
    openBackgroundOverlays.removeValue(forKey: dialogId)?.removeFromSuperview()
    reportPresentedStack()
    if notifyClose { notify(dialogId, .close, "") }
  }

  // A single turn can close and reopen the same mount. Preserve its first
  // old state and final new state, including a round trip (LLP 1021).
  private func notifyToggle(_ opening: MacDialogOpening, open: Bool) {
    guard macosHasToggleEvents else { return }
    let next = open ? "open" : "closed"
    if toggles.isEmpty {
      DispatchQueue.main.async { [weak self] in self?.deliverToggles() }
    } else if let i = toggles.firstIndex(where: {
      $0.opening.node == opening.node && $0.opening.generation == opening.generation
    }) {
      toggles[i].new = next
      return
    }
    toggles.append((opening, open ? "closed" : "open", next))
  }

  private func deliverToggles() {
    let batch = toggles
    toggles.removeAll()
    for (opening, old, new) in batch {
      guard let snapshot = host?.snapshot, opening.matches(snapshot) else { continue }
      notify(opening.node, .toggle, "\(old),\(new)")
    }
  }

  private func notify(_ id: UInt32, _ event: SceneNativeEvent, _ value: String) {
    guard let host, !host.retired, let session = host.session, let snapshot = host.snapshot,
      let target = snapshot.dialogTarget(id)
    else { return }
    if postAppNativeEvent(session, target, event.rawValue, value, snapshot), !macCoreOffMain {
      host.take()
    }
  }
}

/// Flipped root container for modal sheet `NSWindow`s so hosted `SceneBoxView` subtrees keep
/// flipped geometry and never collide with AppKit's sheet content-view layer management.
private final class MacSheetContainerView: NSView {
  override var isFlipped: Bool { true }
}

private func sheetCardFrame(_ bounds: NSRect, _ width: CGFloat, _ height: CGFloat) -> NSRect {
  NSRect(
    x: floor(max(0, (bounds.width - width) * 0.5)),
    y: floor(max(0, (bounds.height - height) * 0.5)), width: width, height: height)
}

private func sheetShadow(_ bounds: NSRect, radius: CGFloat = 12) -> CGPath {
  CGPath(roundedRect: bounds, cornerWidth: radius, cornerHeight: radius, transform: nil)
}

private func backgroundCard(_ content: NSView, cardFrame: NSRect, popover: Bool = false) -> NSView {
  let shadowHost = NSView(frame: cardFrame)
  let radius: CGFloat = popover ? 10 : 12
  shadowHost.wantsLayer = true
  if popover { shadowHost.layer?.zPosition = 9_998 }
  shadowHost.layer?.shadowColor = NSColor.black.cgColor
  shadowHost.layer?.shadowOpacity = popover ? 0.22 : 0.28
  shadowHost.layer?.shadowRadius = popover ? 12 : 18
  shadowHost.layer?.shadowOffset = CGSize(width: 0, height: popover ? -4 : -8)
  shadowHost.layer?.shadowPath = sheetShadow(shadowHost.bounds, radius: radius)
  content.removeFromSuperview()
  content.isHidden = false
  content.frame = shadowHost.bounds
  content.layer?.cornerRadius = max(content.layer?.cornerRadius ?? 0, radius)
  content.layer?.cornerCurve = .continuous
  content.layer?.masksToBounds = true
  shadowHost.addSubview(content)
  return shadowHost
}

private func refreshSheetSubtreeDisplay(_ view: NSView) {
  view.needsLayout = true
  view.needsDisplay = true
  if view is SceneBoxView || view is SceneTextView {
    view.updateLayer()
  }
  view.subviews.forEach(refreshSheetSubtreeDisplay)
}
