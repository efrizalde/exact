import AppKit
import Foundation

@inline(__always) func refreshNavigationInsets<T: NSView>(_: T, route: UInt32? = nil) {}

/// Flipped, layer-backed AppKit host view owning one Exact 3 session (`LLP 1252` D1/D3, `P12`).
/// Installs strictly ONE viewport-level `NSTrackingArea` (never per-node tracking areas or
/// `resetCursorRects()` overrides).
final class SessionView: NSView {
  var session: UnsafeMutableRawPointer?
  var snapshot: Snapshot?
  lazy var buttonBezels = MacButtonBezels()
  var views: [UInt32: NSView] = [:]
  var testIdSlots: [UInt32: UInt32] = [:]
  var testIds: [UInt32: String] = [:]
  var identifierCursor: OpaquePointer?
  var keyViewLoopDirty = true
  weak var firstContentStop: NSView?
  weak var lastContentStop: NSView?
  var fieldFocus: (node: UInt32, generation: UInt32, ending: Bool)?
  var hoveredNode: UInt32?
  var currentCursor: NSCursor = .arrow
  let pointerInput = MacPointerInput()
  var scrollReportsStorage: AnyObject?
  var fieldStorage: AnyObject?
  var transportStorage: AnyObject?
  var callsStorage: AnyObject?
  private(set) var retired = false
  var wakeStorage: AnyObject?
  var imageLoaderStorage: AnyObject?
  var vectorStoreStorage: AnyObject?
  var fontRegistryStorage: AnyObject?
  var originStartupStorage: AnyObject?
  var toolbarHostStorage: AnyObject?
  var controlServerStorage: AnyObject?
  var menuHostStorage: AnyObject?
  var dialogHostStorage: AnyObject?
  var glassBackdrops = MacGlassBackdrops()
  var fieldMaterials = MacFieldMaterials()
  let routeRoots = AppRouteRoots()
  var routeOwners = AppRouteOwners()
  let scrollGeometry = MacScrollGeometry()
  let routeSheets = AppRouteSheets()
  var windowUpdates = AppWindowUpdates()
  var openingKeys = AppOpeningKeys()
  var shortcutInput = AppShortcutInput()
  let readerPreparation = AppReaderPreparation()
  var externalLinks = AppExternalLinks()
  var dragDropHostStorage: AnyObject?
  var workspaceStorage: AnyObject?
  var boxShadowHostStorage: AnyObject?
  var installedColourScopes: Set<UInt32> = []
  var lastContextMenuItems:
    [(title: String, nodeId: UInt32, enabled: Bool, destructive: Bool, checked: Bool)] = []
  let appHandle: UnsafeMutableRawPointer?
  let sessionId: UInt64
  let isPrimaryWindow: Bool
  let rootedWindow: Bool
  var keyListeners = MacKeyListeners()
  var editorKeys = MacEditorKeys()
  var editorIdle = AppEditorIdle()
  var isWindowKey = false {
    didSet {
      if !isWindowKey {
        editorIdle = AppEditorIdle()
        openingKeys.cancel()
        shortcutInput.cancel()
        if pointerRoot === self {
          pointerInput.end(self)
          leavePointer()
        }
      }
      if isWindowKey && !oldValue { prepareMacShortcutEditor(self) }
      if oldValue != isWindowKey { publishWindowPage(self) }
    }
  }

  // Runtime work-law counters (`W10`).
  var keyLoopRebuildCount = 0
  var createdViewCount = 0
  var recycledViewCount = 0
  var lastApplyPlacementCount = 0
  var lastApplyReorderParentCount = 0
  var firstFrameTime: Double?
  private var localEventMonitor: Any?

  private var rootTrackingArea: NSTrackingArea?
  private var viewport = AppViewport()
  private enum ViewportLayout { case ready, applying, pending }
  private var viewportLayout = ViewportLayout.ready
  private let planData: Data
  private let startURL: String

  init(
    planData: Data, startURL: String, frame: NSRect,
    appHandle: UnsafeMutableRawPointer? = nil, sessionId: UInt64 = 1,
    isPrimary: Bool = true, rooted: Bool = true
  ) {
    self.planData = planData
    self.startURL = startURL
    self.appHandle = appHandle
    self.sessionId = sessionId
    self.isPrimaryWindow = isPrimary
    self.rootedWindow = rooted
    super.init(frame: frame)
    wantsLayer = true
    layerContentsRedrawPolicy = .onSetNeedsDisplay
    initMacOptionalHosts(self)
    installRootTrackingArea()
    installInputMonitor()
  }

  required init?(coder: NSCoder) {
    preconditionFailure("create SessionView programmatically")
  }

  deinit {
    teardownForTermination()
  }

  private func retirePointerAndSheets() {
    if let area = rootTrackingArea {
      pointerRoot.removeTrackingArea(area)
      rootTrackingArea = nil
    }
    routeSheets.retire()
  }

  // A close intent can arrive inside take(). Finish that borrow before freeing the engine.
  func retireWindow() {
    guard !retired else { return }
    retired = true
    retirePointerAndSheets()
    retireMacStatusItems(self)
    callsStorage = nil
    let app = NSApp.delegate as? ExactMacAppDelegate
    let id = ObjectIdentifier(self)
    app?.retiringSessions[id] = self
    DispatchQueue.main.async { [self] in
      if let app, app.retiringSessions.removeValue(forKey: id) == nil { return }
      teardownForTermination()
    }
  }

  func teardownForTermination() {
    retired = true
    retirePointerAndSheets()
    openingKeys.stop()
    shortcutInput.cancel()
    pointerInput.cancel()
    retireMacStatusItems(self)
    cancelAppScrollReports(self)
    fieldStorage = nil
    glassBackdrops = MacGlassBackdrops()
    fieldMaterials = MacFieldMaterials()
    closeClipboardWriter(self)
    cancelAppClock(self)
    callsStorage = nil
    closeAppTransport(self)
    stopMacControlServer(self)
    if let mon = localEventMonitor { NSEvent.removeMonitor(mon) }
    localEventMonitor = nil
    freeTestIdentifierCursor(identifierCursor)
    identifierCursor = nil
    if let s = session {
      closeMacVideos(self)
      closeMacReaders(self)
      closeMacNativeViews(self)
      MacImageResults.detach(from: self)
      closeMacWorldViews(self)
      exact_session_free(s)
      session = nil
    }
  }

  private func installInputMonitor() {
    // Flush any deferred `focusout` at the top of AppKit's event queue before the next key/mouse
    // event runs so blur -> keystroke sequences never drop keys (`Exact2 Trap 11`).
    localEventMonitor = NSEvent.addLocalMonitorForEvents(
      matching: [.keyDown, .leftMouseDown, .rightMouseDown]
    ) { [weak self] event in
      guard let self else { return event }
      if event.window === window { editorIdle.activity() }
      flushPendingFocusOut()
      // Only AppKit-supplied windows lack our sendEvent override.
      if let owner = event.window, owner !== window, owner !== routeSheets.front,
        routeAppEditorKey(self, owner, event)
      {
        return nil
      }
      return event
    }
  }

  override var isFlipped: Bool { true }
  override var acceptsFirstResponder: Bool { true }

  /// Resolves the live light/dark appearance synchronously even right after `window.appearance = ...`
  /// before AppKit's next display pass propagates `effectiveAppearance` (`Wave 2 B1`).
  var isDarkAppearance: Bool {
    let ap = window?.appearance ?? appearance ?? effectiveAppearance
    return ap.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
  }

  override func draggingEntered(_ sender: NSDraggingInfo) -> NSDragOperation {
    draggingUpdated(sender)
  }

  override func draggingUpdated(_ sender: NSDraggingInfo) -> NSDragOperation {
    if let accepted = localLinkDrop(sender, commit: false) { return accepted ? .copy : [] }
    return validateAppDrag(self, sender)
  }

  override func draggingExited(_ sender: NSDraggingInfo?) {
    exitLocalDrag(sender)
    super.draggingExited(sender)
  }

  override func performDragOperation(_ sender: NSDraggingInfo) -> Bool {
    localLinkDrop(sender, commit: true) ?? performAppDrop(self, sender)
  }

  override func performKeyEquivalent(with event: NSEvent) -> Bool {
    editorIdle.activity()
    flushPendingFocusOut()
    if dispatchAppMenuKeyEquivalent(self, event) { return true }
    // Standard macOS Back shortcut `⌘[` when router is active.
    if macosHasRouter,
      event.modifierFlags.intersection(.deviceIndependentFlagsMask) == .command,
      event.charactersIgnoringModifiers == "[", appMenuAllowsBack(self)
    {
      if performNavigationBack() { return true }
    }
    return super.performKeyEquivalent(with: event)
  }

  private func installRootTrackingArea() {
    let area = NSTrackingArea(
      rect: .zero,
      options: [
        .mouseMoved, .mouseEnteredAndExited, .cursorUpdate, .activeInKeyWindow, .inVisibleRect,
      ],
      owner: self,
      userInfo: nil)
    addTrackingArea(area)
    rootTrackingArea = area
  }

  var pointerRoot: NSView { routeSheets.front?.contentView ?? self }

  func activePointerRoot(in window: NSWindow?) -> NSView? {
    guard let window, !retired, !routeSheets.transitioning,
      macInputWindow(self) === window
    else { return nil }
    let root = pointerRoot
    return root.window === window ? root : nil
  }

  func movePointerTracking(from previous: NSView) {
    let root = pointerRoot
    guard root !== previous else { return }
    pointerInput.cancel()
    leavePointer()
    guard let area = rootTrackingArea else { return }
    previous.removeTrackingArea(area)
    root.addTrackingArea(area)
  }

  func bootIfNeeded() {
    guard !retired, session == nil else { return }
    if macosUsesOrigin {
      if originStartupStorage == nil {
        startAppOriginSession(self)
      }
      return
    }
    let w = Float(max(1, bounds.width))
    let h = Float(max(1, bounds.height))
    let font = Float(NSFont.systemFontSize)
    let raw: UnsafeMutableRawPointer?
    if let appHandle {
      raw = createAppSessionInApp(
        self, appHandle, sessionId, isPrimaryWindow, rootedWindow, w, h, font, startURL)
    } else {
      raw = planData.withUnsafeBytes { buf -> UnsafeMutableRawPointer? in
        let ptr = buf.bindMemory(to: UInt8.self).baseAddress
        return createAppSession(ptr, buf.count, sessionId, w, h, font, false)
      }
    }
    guard let raw else {
      presentRefusal("exact_session_create returned null")
      return
    }
    session = raw
    updateWindowTextScale()
    guard startMacCalls(self, planData) else { return }
    applyAppFixturesIfRequested(raw)
    if !installAppInputs(raw) {
      presentRefusal(sessionError())
      return
    }
    viewport.start(self, raw)
    if viewport.opening {
      resizeViewport(raw)
    } else {
      finishBoot(raw)
    }
  }

  func finishBoot(_ raw: UnsafeMutableRawPointer) {
    // Opening can arm mount timers. Anchor them to the live host clock.
    installAppClock(self, raw)
    attachAppTransport(self, raw)
    if appHandle == nil || macCoreOffMain {
      let opened = openAppSession(self, raw, startURL)
      if !opened {
        presentRefusal(sessionError())
        return
      }
    } else {
      _ = exact_session_run(raw)
    }
    if isWindowKey { publishWindowPage(self) }
    if isPrimaryWindow {
      startMacControlServerIfRequested(self)
    }
    take()
  }

  func mountPreparedOriginSession(_ raw: UnsafeMutableRawPointer) {
    session = raw
    updateWindowTextScale()
    viewport.start(self, raw)
    installAppClock(self, raw)
    let urlBytes = Array(startURL.utf8)
    let opened = urlBytes.withUnsafeBufferPointer {
      exact_session_open(raw, $0.baseAddress, $0.count)
    }
    if !opened {
      presentRefusal(sessionError())
      return
    }
    if isWindowKey { publishWindowPage(self) }
    startMacControlServerIfRequested(self)
    take()
  }

  override func layout() {
    super.layout()
    guard let session else {
      bootIfNeeded()
      return
    }
    resizeViewport(session)
  }

  private func resizeViewport(_ session: UnsafeMutableRawPointer) {
    // Installing a toolbar can lay out the content view inside apply().
    // A direct session cannot take the new frame until this one is acknowledged.
    guard viewportLayout == .ready else {
      viewportLayout = .pending
      return
    }
    let result = viewport.resize(self, session)
    if result < 0 { presentRefusal(sessionError()) }
    if result > 0 { take() }
  }

  override func viewDidChangeEffectiveAppearance() {
    super.viewDidChangeEffectiveAppearance()
    refreshAllAppearances()
  }

  private(set) var textScale: CGFloat = 1
  let sharing = MacShare()
  let fades = MacFades()
  var layoutViewport = MacLayoutViewport()
  var placementScale: CGFloat = 1

  private func updateWindowTextScale() {
    guard let window, let macSetTextScale else { return }
    let scale = window.backingScaleFactor
    guard let session, !retired, scale.isFinite, scale > 0, scale != textScale else { return }
    switch macSetTextScale(session, Float(scale)) {
    case 1:
      textScale = scale
      if snapshot != nil { take() }
    case -1:
      DispatchQueue.main.async { [weak self] in self?.updateWindowTextScale() }
    default:
      presentRefusal(sessionError())
    }
  }

  override func viewDidChangeBackingProperties() {
    super.viewDidChangeBackingProperties()
    updateWindowTextScale()
  }

  override func viewDidMoveToWindow() {
    super.viewDidMoveToWindow()
    updateWindowTextScale()
    if session != nil {
      rearmAppClock(self)
    }
  }

  func sessionError() -> String {
    guard let session else { return "" }
    return stringBytes { exact_session_error(session, $0) }
  }

  func take() {
    guard !retired, let session, !routeSheets.deferTake() else { return }
    // Always re-arm the repeating clock before checking whether this turn produced a visible
    // scene revision (`Wave 3b Bug #2`, matching iOS `ApplierTake.swift`): a tick whose state
    // update produces no visual delta returns `nil` from `exact_session_take`, and returning
    // before `rearmAppClock` permanently kills repeating `every(...)` timers!
    guard windowUpdates.drain(self, session) else { return }
    pumpMacCalls(self)
    defer {
      if macCoreOffMain {
        if !retired, self.session == session {
          routeOwners.retry(self)
          scrollGeometry.retry(self)
        }
        pumpAppTransport(self)
        openingKeys.resume(self)
      }
    }
    rearmAppClock(self)
    // Host commands wait for acknowledgement only when their turn has a new scene.
    // A window intent can retire this session before either path (LLP 1258.001 D2/D3).
    drainMacWorldCommands(self)
    drainAppWindowIntents(self)
    guard !retired else { return }
    guard let raw = exact_session_take(session) else {
      drainAppHostCommands(self, session)
      drainClipboardWrites(self)
      let err = sessionError()
      completeModuleCommands(self, err.isEmpty)
      if err.isEmpty {
        if macCoreOffMain && !retired { flushAppScrollReports(self) }
        refreshNavigationInsets(self)
      } else {
        presentRefusal(err)
      }
      return
    }
    let revision = Revision(raw)
    var ack = ExactSceneAcknowledgement(
      session: revision.header.session,
      revision: revision.header.revision,
      generation: revision.header.generation)
    do {
      // Caption measurements and hover can take another scene synchronously
      // after acknowledgement. Only the outer call owns the pending layout.
      let outermost = viewportLayout == .ready
      if outermost { viewportLayout = .applying }
      defer {
        if outermost {
          let pending = viewportLayout == .pending
          viewportLayout = .ready
          if pending && !retired { needsLayout = true }
        }
      }
      MacImageResults.begin(self)
      // Commit the selected row and its immediate scroll in the same frame.
      do {
        CATransaction.begin()
        defer { CATransaction.commit() }
        try apply(revision)
        let accepted = acknowledgeAppRevision(self, session, &ack)
        MacImageResults.finish(self, accepted)
        completeModuleCommands(self, accepted)
        settleMacAccessory(self)
        viewport.applied(self, session, revision)
        routeSheets.settle(self)
        pointerInput.revalidate(self)
        if accepted {
          scrollGeometry.schedule(self)
          acknowledgeAppHostCommands(self, session, &ack)
        }
      }
      drainClipboardWrites(self)
      drainAppWindowIntents(self)
      guard !retired else { return }
      rearmAppClock(self)
      // A measured list can publish a larger window once this revision is acknowledged.
      flushMacButtonSizes(self)
      flushAppScrollReports(self)
      // Refresh hover/cursor AFTER `exact_session_acknowledge` so hover events never re-enter
      // `take()` while a revision is still in flight under the one-in-flight rule.
      refreshPointerTarget()
      if firstFrameTime == nil {
        if isPrimaryWindow { macDeliveryFirstFrame() }
        firstFrameTime = CFAbsoluteTimeGetCurrent() + kCFAbsoluteTimeIntervalSince1970
        openingKeys.ready(self)
        prepareMacShortcutEditor(self)
        readerPreparation.start()
        // Let take() unwind before delivering any probe events.
        let delay = max(0, probeArgument("--exact-probe-wait-ms").flatMap(Int.init) ?? 0)
        DispatchQueue.main.asyncAfter(deadline: .now() + .milliseconds(delay)) { [weak self] in
          self?.emitProbeIfRequested()
        }
      }
    } catch {
      MacImageResults.finish(self, false)
      completeModuleCommands(self, false)
      // Other factories in this revision may already have queued events.
      for view in views.values { retireMacNativeView(view) }
      let refused = exact_session_refuse(session, &ack)
      if revision.header.whole == 0 && refused {
        take()
        return
      }
      presentRefusal(String(describing: error))
    }
  }

  /// Apply host commands in action order after their scene is accepted (LLP 1258.001 D3).
  func applyMacHostCommands(_ commands: [(UInt32, UInt32)]) {
    var reveal = MacReveal()
    var url = MacURLCommand()
    var replacement = MacTextReplacement()
    var ranges = FieldRangeCommands()
    for (kind, arg) in commands {
      if replacement.consume(self, kind, arg) { continue }
      if !ranges.consume(self, kind, arg) && !url.consume(self, kind, arg) {
        applyMacHostCommand(kind, arg, &reveal)
      }
    }
  }

  func applyMacHostCommand(_ kind: UInt32, _ arg: UInt32, _ reveal: inout MacReveal) {
    guard !retired else { return }
    switch kind {
    case 1:
      let scheme = UInt8(truncatingIfNeeded: arg)
      if let appDel = NSApp.delegate as? ExactMacAppDelegate,
        applyAppSchemeToRegistry(appDel, scheme)
      {
        break
      }
      let nextAp: NSAppearance? =
        scheme == 2
        ? NSAppearance(named: .darkAqua)
        : (scheme == 1 ? NSAppearance(named: .aqua) : nil)
      window?.appearance = nextAp
      self.appearance = nextAp
      refreshAllAppearances()
    case 10...15, 53:
      sharing.apply(self, kind, arg)
    case 16...52, 54...56, Float.leastNormalMagnitude.bitPattern...:
      reveal.apply(self, arg, kind)
    case 2:
      focusMacNodeById(arg, notifyEngine: true)
    case 60:
      selectMacFieldText(self, arg)
    case 3:
      let prevId = activeFocusedMacNodeId()
      let owner = macInputWindow(self)
      _ = owner?.makeFirstResponder(owner === window ? self : nil)
      if let prevId { deliverMacNodeFocus(prevId, focused: false) }
    default:
      applyMacWindowCommand(self, kind, arg)
    }
  }

  /// Resolves the currently focused AppKit responder back to a scene node id, if any.
  func activeFocusedMacNodeId() -> UInt32? {
    guard let responder = macInputWindow(self)?.firstResponder as? NSView else { return nil }
    var cur: NSView? = responder
    while let v = cur {
      if let fid = macFieldNodeId(v) { return fid }
      if let cid = macFormControlNodeId(v) { return cid }
      if let tab = macTabFocusNode(v) { return tab }
      if let box = v as? SceneBoxView { return box.nodeId }
      cur = v.superview
    }
    return nil
  }

  func acceptsMacEditor(_ node: ExactSceneNode, _ scene: Snapshot) -> Bool {
    guard node.flags & SceneFlag.disabled == 0 else { return false }
    if !scene.inert(node.node) { return true }
    return node.kind == SceneKind.field.rawValue && appSearchField(self, node.node) != nil
  }

  /// Focuses `nodeId` in AppKit (and optionally dispatches `NativeEvent.focus (4)` to the engine).
  @discardableResult func focusMacNodeById(_ nodeId: UInt32, notifyEngine: Bool) -> Bool {
    if let focused = focusAppSearchField(self, nodeId, notifyEngine) { return focused }
    guard let snapshot, let node = snapshot.node(nodeId),
      acceptsMacEditor(node, snapshot), let v = views[nodeId]
    else { return false }
    let responderView = macTabKeyView(v.superview) ?? macFocusTargetView(v)
    guard !responderView.isHiddenOrHasHiddenAncestor,
      let owner = responderView.window, owner === macInputWindow(self)
    else { return false }
    if owner !== window && owner.initialFirstResponder == nil {
      owner.initialFirstResponder = responderView
    }
    if node.kind == SceneKind.field.rawValue, activeFocusedMacNodeId() == nodeId { return true }
    let ok = owner.makeFirstResponder(responderView)
    if notifyEngine && (ok || ProcessInfo.processInfo.arguments.contains("--exact-background")) {
      deliverMacNodeFocus(nodeId, focused: true)
    }
    return ok
  }

  func deliverMacNodeFocus(_ nodeId: UInt32, focused: Bool) {
    guard let session, let snapshot, let node = snapshot.node(nodeId) else { return }
    let allowed = acceptsMacEditor(node, snapshot)
    if node.kind == SceneKind.field.rawValue {
      // A host command, first responder change and first keystroke can all
      // report the same visit to the shared AppKit editor.
      let same = fieldFocus?.node == nodeId && fieldFocus?.generation == node.generation
      if focused {
        guard allowed, !same else { return }
        if node.flags & SceneFlag.fieldPolicy != 0
          && node.flags & (SceneFlag.fieldFocus | SceneFlag.fieldBlur) == 0
        {
          return
        }
        fieldFocus = (nodeId, node.generation, false)
      } else {
        guard same else { return }
        fieldFocus = nil
      }
    }
    guard allowed else { return }
    if (node.flags & SceneFlag.fieldPolicy) != 0 {
      let wanted = focused ? SceneFlag.fieldFocus : SceneFlag.fieldBlur
      if (node.flags & wanted) == 0 { return }
    }
    let target = ExactSceneTarget(
      revision: snapshot.header.revision, node: nodeId, generation: node.generation)
    let wire: UInt32 = focused ? 4 : 5
    if postAppNativeEvent(session, target, wire, "", snapshot) {
      take()
    }
  }

  func presentRefusal(_ message: String) {
    routeSheets.retire()
    openingKeys.stop()
    shortcutInput.cancel()
    if isPrimaryWindow, firstFrameTime == nil { macDeliveryRefused() }
    fputs("exact-macos refusal: \(message)\n", stderr)
    // In headless/scripted probe runs, fail loudly and exit non-zero instead of hanging
    // indefinitely when session creation or opening is refused (`Wave 2 B2`).
    if ProcessInfo.processInfo.arguments.contains("--exact-exit-after-probe") {
      stopMacControlServer(self)
      fflush(stderr)
      exit(1)
    }
  }

  private func probeArgument(_ flag: String) -> String? {
    let args = ProcessInfo.processInfo.arguments
    return args.firstIndex(of: flag).flatMap { args.dropFirst($0 + 1).first }
  }

  /// Optional outside-process verification probe (`--exact-probe <path>`), emitting launch time,
  /// work-law counters, and mounted node summary once the first frame has presented (`P16`).
  /// Supports optional `--exact-script <ops>` (semicolon-separated: `press:<testId>`,
  /// `type:<testId>:<val>`, `scroll:<testId>:<y>`, `scroll-settle:<testId>`, `hover:<testId>`,
  /// `scheme:light|dark`, `resize:<w>:<h>`, `wait:<ms>`, `tab`, `key:<chars>:<keyCode>`,
  /// `request-close:<testId>`, `bench-press:<testId>:<count>`) executed asynchronously across
  /// main-queue turns so `URLCarrier` deliveries and timers dispatch naturally (`Wave 4c B6`).
  private func emitProbeIfRequested() {
    guard isPrimaryWindow else { return }
    let args = ProcessInfo.processInfo.arguments
    guard
      args.contains("--exact-probe") || args.contains("--exact-exit-after-probe")
        || args.contains("--exact-snapshot-png")
    else { return }
    func destination(_ flag: String) -> URL? {
      guard let path = probeArgument(flag), !path.isEmpty, !path.hasPrefix("--") else { return nil }
      return URL(fileURLWithPath: path)
    }
    guard let report = destination("--exact-probe") else {
      return presentRefusal("provide --exact-probe <report.json>")
    }
    let png = destination("--exact-snapshot-png")
    if args.contains("--exact-snapshot-png") {
      guard let png else {
        return presentRefusal("provide --exact-snapshot-png <image.png>")
      }
      let directory = report.deletingLastPathComponent()
      let volume = try? directory.resourceValues(forKeys: [.volumeSupportsCaseSensitiveNamesKey])
      // Resolving the full path can leave directory aliases intact until the file exists.
      func outputPath(_ url: URL) -> String {
        let parent = url.deletingLastPathComponent().resolvingSymlinksInPath()
        return parent.appendingPathComponent(url.lastPathComponent).path
      }
      let reportPath = outputPath(report)
      let imagePath = outputPath(png)
      if reportPath == imagePath
        || (volume?.volumeSupportsCaseSensitiveNames != true
          && reportPath.caseInsensitiveCompare(imagePath) == .orderedSame)
      {
        return presentRefusal("provide distinct --exact-probe and --exact-snapshot-png paths")
      }
    }
    let script = probeArgument("--exact-script")
    if script != nil || routeSheets.front != nil || routeSheets.transitioning {
      runProbeScriptAsync(script ?? "") { [weak self] scriptMetrics in
        self?.finishProbeEmission(
          report: report, png: png, scriptMetrics: script == nil ? [:] : scriptMetrics)
      }
    } else {
      finishProbeEmission(report: report, png: png, scriptMetrics: [:])
    }
  }

  private func finishProbeEmission(
    report: URL, png: URL?, scriptMetrics: [String: Any], deadline: DispatchTime = .now() + 1.5
  ) {
    // Image completions need the main queue. A nested run loop cannot drain it.
    if png != nil, DispatchTime.now() < deadline,
      macImagesPending(self) || macWorldsPendingSnapshot(self)
    {
      DispatchQueue.main.asyncAfter(deadline: .now() + 0.02) { [weak self] in
        self?.finishProbeEmission(
          report: report, png: png, scriptMetrics: scriptMetrics, deadline: deadline)
      }
      return
    }
    let start = exact_process_start()
    let now = firstFrameTime ?? (CFAbsoluteTimeGetCurrent() + kCFAbsoluteTimeIntervalSince1970)
    let launchMs = start > 0 ? max(0, (now - start) * 1000.0) : -1
    var trackingAreas = 0
    var appOwnedTrackingAreas = 0
    func countTracking(_ v: NSView) {
      trackingAreas += v.trackingAreas.count
      for area in v.trackingAreas {
        let owner = area.owner
        if owner is SessionView || owner is SceneBoxView || owner is SceneTextView {
          appOwnedTrackingAreas += 1
        }
      }
      for c in v.subviews { countTracking(c) }
    }
    countTracking(pointerRoot)
    var payload: [String: Any] = [
      "launch_ms": launchMs,
      "node_count": snapshot?.all.count ?? 0,
      "view_count": views.count,
      "created_views": createdViewCount,
      "recycled_views": recycledViewCount,
      "scroll_quiet_hits": appScrollQuietHits(self),
      "scroll_posted": appScrollPostedCount(self),
      "dialogs_presented": appDialogsPresentedCount(self),
      "dialogs_open": appOpenDialogsCount(self),
      "tracking_areas": appOwnedTrackingAreas,
      "total_tracking_areas": trackingAreas,
      "key_loop_rebuilds": keyLoopRebuildCount,
      "last_apply_placements": lastApplyPlacementCount,
      "last_apply_reorder_parents": lastApplyReorderParentCount,
      "window_width": bounds.width,
      "window_height": bounds.height,
      "window_count": appLiveWindowCount(NSApp.delegate as? ExactMacAppDelegate),
      "is_dark": isDarkAppearance,
      "focused_test_id": activeFocusedMacNodeId().flatMap { testIds[$0] } ?? "",
      "last_context_menu": lastContextMenuItems.map(\.title),
      "texts": (snapshot?.all ?? []).compactMap { id -> String? in
        guard let node = snapshot?.node(id) else { return nil }
        // Exclude `display: none` nodes (`frame.width == 0 && frame.height == 0`) from probe
        // `texts` (`Wave 6e B6`), while preserving zero-sized native button caption children
        // whose parent button has non-zero bounds.
        if node.width <= 0 && node.height <= 0 {
          let pid = snapshot?.parent(id) ?? -1
          let parentVisible =
            pid >= 0 && (snapshot?.node(UInt32(pid)).map { $0.width > 0 || $0.height > 0 } ?? false)
          if !parentVisible { return nil }
        }
        guard let t = snapshot?.text(id), !t.isEmpty else { return nil }
        return t
      },
    ]
    if !scriptMetrics.isEmpty {
      payload["script"] = scriptMetrics
    }
    if let transportMetrics = appTransportProbeMetrics(self) {
      payload["transport"] = transportMetrics
    }
    if let png {
      let worldCaptured: Bool
      do {
        worldCaptured = try captureSnapshotPNG(to: png)
      } catch {
        return presentRefusal("could not save --exact-snapshot-png, choose a writable PNG path")
      }
      if macWorldsMounted(self) {
        payload["world_snapshot_captured"] = worldCaptured
        if !worldCaptured {
          fputs(
            "exact-macos: Metal world framebuffer snapshot unavailable in this build flavor (build without --release for GPU readback)\n",
            stderr)
        }
      }
    }
    // A reader can use the report as the signal that the requested PNG is ready.
    do {
      let data = try JSONSerialization.data(withJSONObject: payload, options: [.sortedKeys])
      try data.write(to: report, options: .atomic)
    } catch {
      return presentRefusal("could not save --exact-probe, choose a writable JSON path")
    }
    if ProcessInfo.processInfo.arguments.contains("--exact-exit-after-probe") {
      DispatchQueue.main.asyncAfter(deadline: .now() + 0.05) {
        // Dismiss any active foreground modal sheet before terminating so `NSApp.terminate`
        // cannot stall waiting on a modal sheet run loop (`B7`).
        if let win = self.window {
          for sheet in win.sheets { win.endSheet(sheet) }
        }
        NSApp.terminate(nil)
      }
    }
  }

  /// Renders the live AppKit view hierarchy (`cacheDisplay`) to a PNG file for automated
  /// visual/pixel verification (`P16`). Flushes every `wantsUpdateLayer` descendant first so
  /// cached CoreText `CGImage`s, `CAShapeLayer`s, `fillLayer`s, and dev Metal world still layers
  /// are populated before capture. Returns whether mounted Metal worlds supplied pixels.
  func captureSnapshotPNG(to url: URL) throws -> Bool {
    let content = routeSheets.front?.contentView ?? self
    content.layoutSubtreeIfNeeded()
    content.displayIfNeeded()
    var materials = MacMaterialCapture()
    var preparedWorlds: [NSView] = []
    var anyWorldFound = false
    var allWorldsCaptured = true
    func flushLayers(_ v: NSView) {
      if v.wantsUpdateLayer && v.layer != nil && (v is SceneTextView || v is SceneBoxView) {
        v.updateLayer()
      }
      materials.prepare(v)
      prepareMacVideoSnapshot(v)
      if isMacWorldView(v) {
        anyWorldFound = true
        if prepareMacWorldSnapshot(v) {
          preparedWorlds.append(v)
        } else {
          allWorldsCaptured = false
        }
      }
      for c in v.subviews { flushLayers(c) }
    }
    flushLayers(content)
    CATransaction.flush()
    let prevBg = content.layer?.backgroundColor
    if prevBg == nil {
      let ap = content.effectiveAppearance
      ap.performAsCurrentDrawingAppearance {
        content.layer?.backgroundColor = NSColor.windowBackgroundColor.cgColor
      }
    }
    defer {
      materials.restore()
      for w in preparedWorlds { cleanupMacWorldSnapshot(w) }
      if prevBg == nil { content.layer?.backgroundColor = nil }
    }
    guard let rep = content.bitmapImageRepForCachingDisplay(in: content.bounds) else {
      throw CocoaError(.fileWriteUnknown)
    }
    content.cacheDisplay(in: content.bounds, to: rep)
    guard let png = rep.representation(using: .png, properties: [:]) else {
      throw CocoaError(.fileWriteUnknown)
    }
    try png.write(to: url, options: .atomic)
    return anyWorldFound && allWorldsCaptured && macWorldSnapshotSupported()
  }

  private func nodeByTestId(_ tid: String) -> UInt32? {
    for (id, value) in testIds where value == tid {
      if views[id] != nil || appSearchField(self, id) != nil { return id }
    }
    return nil
  }

  func runProbeScriptAsync(
    _ spec: String, completion: @escaping ([String: Any]) -> Void
  ) {
    let rawSteps = spec.split(separator: ";").map(String.init)
    var timingsMs: [Double] = []
    var stepsRun = 0
    var missedSteps: [String] = []

    func executeNext(_ index: Int, deadline: DispatchTime? = nil) {
      var i = index
      while true {
        // Both the next target and the final report depend on the last local turn.
        // Worker wakes and app replies need the main queue to make progress.
        if routeSheets.probePending || !macLocalTurnsSettled(self) {
          let limit = (i == index ? deadline : nil) ?? (.now() + 5)
          guard !retired, DispatchTime.now() < limit else {
            return presentRefusal("probe could not finish local work after step \(i)")
          }
          let resumeIndex = i
          DispatchQueue.main.asyncAfter(deadline: .now() + .milliseconds(2)) {
            executeNext(resumeIndex, deadline: limit)
          }
          return
        }
        guard i < rawSteps.count else { break }
        let rawStep = rawSteps[i]
        i += 1
        // `omittingEmptySubsequences: false` preserves trailing empty arguments such as `type:search:`.
        let parts = rawStep.split(separator: ":", maxSplits: 2, omittingEmptySubsequences: false)
          .map(String.init)
        guard let op = parts.first, !op.isEmpty else { continue }
        switch op {
        case "wait":
          if parts.count >= 2, let ms = Double(parts[1]), ms > 0 {
            // Yield back to the top-level main run loop via `asyncAfter` instead of nesting
            // `RunLoop.main.run`, so `DispatchQueue.main` transport deliveries (`URLCarrier`)
            // and `CFRunLoopObserver(.beforeWaiting)` fire cleanly (`Wave 4c B6`).
            pumpAppTransport(self)
            stepsRun += 1
            let resumeIndex = i
            DispatchQueue.main.asyncAfter(deadline: .now() + .milliseconds(Int(ms.rounded()))) {
              [weak self] in
              guard self != nil else { return }
              executeNext(resumeIndex)
            }
            return
          }
        case "press":
          if parts.count >= 2, let id = nodeByTestId(parts[1]) {
            let t0 = CFAbsoluteTimeGetCurrent()
            _ = performAccessiblePress(id)
            timingsMs.append((CFAbsoluteTimeGetCurrent() - t0) * 1000.0)
            stepsRun += 1
          } else {
            missedSteps.append(rawStep)
          }
        case "bench-press":
          if parts.count >= 3, let count = Int(parts[2]) {
            for _ in 0..<count {
              if let id = nodeByTestId(parts[1]) {
                let t0 = CFAbsoluteTimeGetCurrent()
                _ = performAccessiblePress(id)
                timingsMs.append((CFAbsoluteTimeGetCurrent() - t0) * 1000.0)
                stepsRun += 1
              }
            }
          }
        case "type":
          if parts.count >= 2, let id = nodeByTestId(parts[1]),
            let session, let snapshot, let node = snapshot.node(id)
          {
            // Allow empty value (`type:<testId>:`) so scripts can clear fields and verify
            // empty-state transitions (`B16`).
            let val = parts.count >= 3 ? parts[2] : ""
            let t0 = CFAbsoluteTimeGetCurrent()
            let target = ExactSceneTarget(
              revision: snapshot.header.revision, node: id, generation: node.generation)
            if postAppText(session, target, val, snapshot) { take() }
            timingsMs.append((CFAbsoluteTimeGetCurrent() - t0) * 1000.0)
            stepsRun += 1
          } else {
            missedSteps.append(rawStep)
          }
        case "resize":
          if parts.count >= 3, let w = Double(parts[1]), let h = Double(parts[2]), w > 0, h > 0,
            let win = window
          {
            win.setContentSize(NSSize(width: w, height: h))
            layoutSubtreeIfNeeded()
            stepsRun += 1
          }
        case "scheme":
          if parts.count >= 2 {
            let name = parts[1].lowercased()
            let nextAp: NSAppearance? =
              name == "dark"
              ? NSAppearance(named: .darkAqua)
              : (name == "light" ? NSAppearance(named: .aqua) : nil)
            window?.appearance = nextAp
            self.appearance = nextAp
            refreshAllAppearances()
            stepsRun += 1
          }
        case "scroll":
          if parts.count >= 3, let id = nodeByTestId(parts[1]), let y = Double(parts[2]) {
            let t0 = CFAbsoluteTimeGetCurrent()
            if scriptAppScroll(self, id, y) {
              timingsMs.append((CFAbsoluteTimeGetCurrent() - t0) * 1000.0)
              stepsRun += 1
            }
          }
        case "scroll-settle":
          if parts.count >= 2, let id = nodeByTestId(parts[1]) {
            if scriptAppScrollSettle(self, id) {
              stepsRun += 1
            }
          }
        case "hover":
          if parts.count >= 2, let id = nodeByTestId(parts[1]), let v = views[id],
            v.window === pointerRoot.window
          {
            let mid = v.convert(NSPoint(x: v.bounds.midX, y: v.bounds.midY), to: nil)
            updatePointerTarget(windowPoint: mid)
            stepsRun += 1
          }
        case "key":
          if parts.count >= 2 {
            let chars = parts[1]
            let code: UInt16 = parts.count >= 3 ? (UInt16(parts[2]) ?? 0) : 0
            if let ev = NSEvent.keyEvent(
              with: .keyDown, location: .zero, modifierFlags: [],
              timestamp: ProcessInfo.processInfo.systemUptime,
              windowNumber: window?.windowNumber ?? 0, context: nil, characters: chars,
              charactersIgnoringModifiers: chars, isARepeat: false, keyCode: code)
            {
              let t0 = CFAbsoluteTimeGetCurrent()
              _ = dispatchMacKeyEvent(ev)
              timingsMs.append((CFAbsoluteTimeGetCurrent() - t0) * 1000.0)
              stepsRun += 1
            }
          }
        case "submit":
          if parts.count >= 2, let id = nodeByTestId(parts[1]) {
            let t0 = CFAbsoluteTimeGetCurrent()
            deliverAppFieldSubmit(self, id)
            timingsMs.append((CFAbsoluteTimeGetCurrent() - t0) * 1000.0)
            stepsRun += 1
          } else {
            missedSteps.append(rawStep)
          }
        case "focus":
          if parts.count >= 2, let id = nodeByTestId(parts[1]) {
            focusMacNodeById(id, notifyEngine: true)
            stepsRun += 1
          } else {
            missedSteps.append(rawStep)
          }
        case "blur":
          if parts.count >= 2, let id = nodeByTestId(parts[1]) {
            _ = window?.makeFirstResponder(self)
            deliverMacNodeFocus(id, focused: false)
            stepsRun += 1
          } else {
            missedSteps.append(rawStep)
          }
        case "select":
          if parts.count >= 3, let id = nodeByTestId(parts[1]),
            let v = views[id], scriptMacSelectControl(v, parts[2])
          {
            stepsRun += 1
          } else {
            missedSteps.append(rawStep)
          }
        case "toggle":
          if parts.count >= 2, let id = nodeByTestId(parts[1]),
            let v = views[id], scriptMacToggleControl(v)
          {
            stepsRun += 1
          } else {
            missedSteps.append(rawStep)
          }
        case "range":
          if parts.count >= 3, let id = nodeByTestId(parts[1]),
            let v = views[id], scriptMacRangeControl(v, parts[2])
          {
            stepsRun += 1
          } else {
            missedSteps.append(rawStep)
          }
        case "contextmenu":
          if parts.count >= 2, let id = nodeByTestId(parts[1]), let v = views[id] {
            let pt = v.convert(NSPoint(x: v.bounds.midX, y: v.bounds.midY), to: self)
            _ = triggerContextMenu(for: id, at: pt)
            stepsRun += 1
          } else {
            missedSteps.append(rawStep)
          }
        case "shortcut":
          if parts.count >= 2, dispatchAppShortcutSpec(self, parts[1]) {
            stepsRun += 1
          } else {
            missedSteps.append(rawStep)
          }
        case "request-close":
          if parts.count >= 2, let id = nodeByTestId(parts[1]) {
            requestCloseAppDialog(self, id)
            stepsRun += 1
          } else {
            missedSteps.append(rawStep)
          }
        case "tab":
          window?.selectNextKeyView(nil)
          stepsRun += 1
        default:
          missedSteps.append(rawStep)
        }
      }

      let sorted = timingsMs.sorted()
      let median = sorted.isEmpty ? 0.0 : sorted[sorted.count / 2]
      let p95 = sorted.isEmpty ? 0.0 : sorted[min(sorted.count - 1, (sorted.count * 95) / 100)]
      completion([
        "steps": stepsRun,
        "missed": missedSteps,
        "median_ms": median,
        "p95_ms": p95,
        "max_ms": sorted.last ?? 0.0,
        "glyph_views": views.values.filter { isMacGlyphTextView($0) }.count,
        "scroll_views": views.values.filter { isMacScrollView($0) }.count,
        "field_views": views.values.filter { macFieldNodeId($0) != nil }.count,
        "image_views": views.values.filter { isMacImageView($0) }.count,
        "vector_views": views.values.filter { isMacVectorView($0) }.count,
      ])
    }

    executeNext(0)
  }
}
