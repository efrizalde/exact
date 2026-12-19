import UIKit

// UIKit owns the live presentation. The scene owns its words, actions and invoker targets.
enum AlertClose {
  case immediate, afterPostedTurn
}
typealias AlertDelivery = (NativeTarget, @escaping (AlertClose) -> Void) -> Bool
final class DialogHost: NSObject, UIAdaptivePresentationControllerDelegate {
  weak var host: SessionView?
  let storage = UIView()
  var controllers: [UInt32: UIViewController] = [:]
  #if DEVELOPMENT || ACCEPTANCE
    var handlerPresentations: [Bool] = []
  #endif
  var handlers: [UInt32: (AlertDelivery) -> Void] = [:]
  #if TEST_IDENTIFIERS
    private var identifierActions: [UInt32: UIAlertAction] = [:]
    func setTestIdentifier(_ node: UInt32, _ identifier: String?) {
      identifierActions[node]?.accessibilityIdentifier = identifier
      guard identifierActions[node] != nil,
        let part: ExactSceneDialogPart = host?.snapshot?.row(node, .dialogpart),
        let alert = controllers[part.owner] as? UIAlertController
      else { return }
      DialogHost.scheduleAlertActionDeduplication(alert)
    }
    private func identifierAction(_ id: UInt32, _ action: UIAlertAction?) {
      identifierActions[id] = action
      if action != nil { setTestIdentifier(id, host?.testIdentifier(id)) }
    }
    private func clearIdentifierActions() { identifierActions.removeAll() }
  #else
    @inline(__always) private func identifierAction(_: UInt32, _: UIAlertAction?) {}
    @inline(__always) private func clearIdentifierActions() {}
  #endif
  var actionShapes: [UInt32: [String]] = [:]
  var pending: (UInt64, UInt32)?, request: UInt64 = 0
  private var pendingCascaded: UInt64?, deferredRetirements: [(UInt64, NativeTarget)] = []
  private var presented: [UInt32: NativeTarget] = [:], presentedSeq: [UInt32: UInt64] = [:]
  private var nextSeq: UInt64 = 0, nextDismissEpoch: UInt64 = 0
  private typealias PendingShow = (
    invoker: UInt32?, invokerGen: UInt32?, generation: UInt32, animated: Bool?, seq: UInt64
  )
  private typealias DismissEntry = (
    epoch: UInt64, controller: () -> UIViewController?, ownsCloseTargets: Bool, maxSeq: UInt64
  )
  private var controllerIDs: [ObjectIdentifier: UInt32] = [:]
  private var dismissEpochs: [ObjectIdentifier: DismissEntry] = [:]
  private var deferredCloseTargets: [ObjectIdentifier: (epoch: UInt64, target: NativeTarget)] = [:]
  private var pendingPostedCloses: [UInt64] = []
  private var pendingShows: [UInt32: PendingShow] = [:], pendingShowOrder: [UInt32] = []
  private var drainingPendingShows = false
  @discardableResult private func removePendingShow(_ id: UInt32) -> PendingShow? {
    pendingShowOrder.removeAll { $0 == id }
    return pendingShows.removeValue(forKey: id)
  }
  private func actionInertDisabled(_ node: UInt32, in s: Snapshot, host: SessionView) -> Bool {
    #if AUTHORED_INERT
      #if RESIDENT && !CANVAS
        let projectsInert = host.authoredInert == true
      #else
        let projectsInert = true
      #endif
      if projectsInert && s.inert(node) { return true }
    #endif
    return false
  }
  private func actionEnabled(_ node: UInt32, in s: Snapshot, host: SessionView) -> Bool {
    guard s.node(node).map({ $0.flags & SceneFlag.disabled == 0 }) == true else { return false }
    return !actionInertDisabled(node, in: s, host: host)
  }
  private func setController(_ id: UInt32, _ vc: UIViewController?) {
    if let old = controllers[id] { controllerIDs.removeValue(forKey: ObjectIdentifier(old)) }
    controllers[id] = vc
    if let vc { controllerIDs[ObjectIdentifier(vc)] = id }
  }
  private func clearDismissEpoch(for key: ObjectIdentifier) {
    guard let old = dismissEpochs.removeValue(forKey: key) else { return }
    if old.ownsCloseTargets {
      deferredCloseTargets = deferredCloseTargets.filter { $0.value.epoch != old.epoch }
      flushRetirements()
    }
  }
  private func dismissBarrierSeq() -> UInt64 {
    dismissEpochs.values.reduce(0) { best, entry in
      entry.ownsCloseTargets && entry.controller() != nil ? max(best, entry.maxSeq) : best
    }
  }
  private func closeBarrierSeq() -> UInt64 {
    max(dismissBarrierSeq(), pendingPostedCloses.max() ?? 0)
  }
  @discardableResult private func removeController(_ id: UInt32) -> UIViewController? {
    guard let old = controllers.removeValue(forKey: id) else { return nil }
    let key = ObjectIdentifier(old)
    controllerIDs.removeValue(forKey: key)
    if !(old.isBeingDismissed && dismissEpochs[key]?.controller() === old) {
      clearDismissEpoch(for: key)
    }
    return old
  }
  @discardableResult private func takePresented(_ id: UInt32) -> NativeTarget? {
    presentedSeq.removeValue(forKey: id)
    return presented.removeValue(forKey: id)
  }
  private func rawChain() -> [(UInt32, UIViewController)] {
    guard let first = hostController()?.presentedViewController else { return [] }
    return sequence(first: first) { $0.presentedViewController }.compactMap { vc in
      controllerIDs[ObjectIdentifier(vc)].map { ($0, vc) }
    }
  }
  private func presentedChain() -> [UInt32] {
    rawChain().compactMap { id, vc in !vc.isBeingDismissed && presented[id] != nil ? id : nil }
  }
  private func reconcilePresented(report: Bool = false) {
    guard !presented.isEmpty else { return }
    let live = Set(rawChain().map(\.0))
    let detached = presented.keys
      .filter {
        !live.contains($0) && pending?.1 != $0 && controllers[$0]?.isBeingPresented != true
      }
      .sorted { (presentedSeq[$0] ?? 0) > (presentedSeq[$1] ?? 0) }
      .compactMap { id -> (UInt64, NativeTarget)? in
        let seq = presentedSeq[id] ?? 0
        sheetInvokers[id] = nil
        return takePresented(id).map { (seq, $0) }
      }
    guard !detached.isEmpty else { return }
    for (seq, target) in detached { retire(target, seq: seq) }
    if report { reportStack() } else { noteRetiredPresentation() }
  }
  #if DIALOG_COMMANDS
    private var retiredPresentation = false
    #if DEVELOPMENT
      private var commandReadings: [[String: Any]] = []
      private var stackReadings: [[Double]] = []
      private var stackReports: [Int]?

      private func writeReadings(_ readings: [Any], _ witness: String) {
        do {
          let documents = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
          let bytes = try JSONSerialization.data(withJSONObject: readings)
          try bytes.write(to: documents.appendingPathComponent(witness), options: .atomic)
        } catch { host?.refuse("dialog command witness could not write its readings: \(error)") }
      }

      func readCommandWork(
        _ witness: String, _ revision: UInt64, calls: Int, commands: Int = 0,
        checks: Int = 0, reports: [Int] = [], micros: Double = 0
      ) {
        commandReadings.append([
          "applied": host?.snapshot?.header.revision == revision,
          "commands": commands, "acknowledgements": calls, "checks": checks, "reports": reports,
          "micros": micros,
          "back_deliveries": host?.operationWork["back-deliveries"] ?? 0,
          "guard_checks": host?.revisionWork["back-guard-check"]?.count ?? 0,
          "guard_updates": host?.revisionWork["back-guard-update"]?.count ?? 0,
          "guard_rows": host?.operationWork["back-guard-rows"] ?? 0,
          "guard_stack": host?.revisionWork["back-guard-stack"]?.count ?? 0,
          "guard_retained": host?.snapshot?.entries.count ?? 0,
          "guard_micros": Double(host?.operationWork["back-guard-ns"] ?? 0) / 1000,
          "pop_visits": host?.revisionWork["back-pop-visit"]?.count ?? 0,
          "pop_staged": host?.revisionWork["back-pop-staged"]?.count ?? 0,
          "pop_attachments": host?.revisionWork["back-pop-attachment"]?.count ?? 0,
          "pop_removed_attachments": host?.revisionWork["back-pop-removed-attachment"]?.count ?? 0,
          "pop_layer_reads": host?.revisionWork["back-pop-layer-read"]?.count ?? 0,
          "pop_retire_micros": Double(
            host?.revisionWork["back-pop-retire-ns"]?.reduce(0) { $0 + Int($1) } ?? 0) / 1000,
          "guard_pop_ms": host?.revisionWork["back-pop-ms"]?.first ?? 0,
        ])
        writeReadings(commandReadings, witness)
      }
    #endif

    func acknowledge(_ session: UnsafeMutableRawPointer, _ ack: inout ExactSceneAcknowledgement)
      -> Bool
    {
      #if DEVELOPMENT
        let witness = argument("--dialog-command-witness")
        let start = CACurrentMediaTime()
        var checks = 0
        if witness != nil { stackReports = [] }
      #endif
      var commands: [(UInt32, Bool)] = []
      let accepted = withUnsafeMutablePointer(to: &commands) { buffer in
        takeDialogCommands(session, &ack, buffer) { context, node, show in
          context!.assumingMemoryBound(to: [(UInt32, Bool)].self).pointee.append((node, show))
        }
      }
      guard accepted else { return false }
      #if DEVELOPMENT
        defer {
          if let witness, let reports = stackReports {
            readCommandWork(
              witness, ack.revision, calls: 1, commands: commands.count, checks: checks,
              reports: reports, micros: (CACurrentMediaTime() - start) * 1_000_000)
            stackReports = nil
          }
        }
      #endif
      reconcilePresented()
      publishRetiredStack()
      for (node, opens) in commands {
        #if DEVELOPMENT
          checks += 1
        #endif
        guard row(node) != nil else {
          #if DEVELOPMENT
            host?.refuse(
              "\(opens ? "ShowModal" : "Close") target \(node) is not a dialog in the applied revision"
            )
          #endif
          continue
        }
        if opens {
          guard presented[node] == nil || controllers[node].map(isRetiring) == true else {
            continue
          }
          show(node)
        } else {
          removePendingShow(node)
          if presented[node] != nil, controllers[node].map(isRetiring) != true {
            close(node, timing: .afterPostedTurn)
          }
        }
      }
      return true
    }

    private func noteRetiredPresentation() { retiredPresentation = true }

    func publishRetiredStack() {
      if retiredPresentation {
        retiredPresentation = false
        reportStack()
      }
    }

    private func reportStack() {
      retiredPresentation = false
      guard let session = host?.session else { return }
      #if DEVELOPMENT
        let witness = argument("--dialog-stack-witness")
        let started = CACurrentMediaTime()
      #endif
      let open = presentedChain()
      open.withUnsafeBufferPointer { publishDialogStack(session, $0.baseAddress, $0.count) }
      #if DEVELOPMENT
        stackReports?.append(open.count)
        if let witness {
          stackReadings.append([
            Double(open.count), Double(open.count),
            (CACurrentMediaTime() - started) * 1_000_000,
          ])
          writeReadings(stackReadings, witness)
        }
      #endif
    }
  #else
    @inline(__always) private func noteRetiredPresentation() {}
    @inline(__always) func publishRetiredStack() {}
    @inline(__always) private func reportStack() {}
  #endif
  private var sheetInvokers: [UInt32: (UInt32, UInt32)] = [:]
  var moving: Bool { controllers.values.contains { $0.isBeingPresented || $0.isBeingDismissed } }
  init(_ host: SessionView) { self.host = host }
  func row(_ id: UInt32) -> ExactSceneDialog? {
    guard let r: ExactSceneDialog = host?.snapshot?.row(id, .dialog), r.commanded != 0 else {
      return nil
    }
    return r
  }
  func text(_ id: UInt32) -> String {
    guard let s = host?.snapshot else { return "" }
    return stringBytes {
      exact_snapshot_side_text(s.raw, SceneTable.dialog.rawValue, UInt64(id), $0)
    }
  }
  func parts(_ id: UInt32) -> [ExactSceneDialogPart] {
    guard let s = host?.snapshot else { return [] }
    #if DIALOG_COMMANDS
      let nodes = s.subtree([id])
    #else
      let nodes = s.all
    #endif
    return nodes.compactMap { s.row($0, .dialogpart) as ExactSceneDialogPart? }.filter {
      $0.owner == id
    }
  }
  func parent(_ id: UInt32) -> UIView? {
    guard let r = row(id) else { return nil }
    return r.kind == 1 || r.kind == 3 ? controllers[id]?.view ?? storage : storage
  }
  func hostController() -> UIViewController? {
    guard let host = host else { return nil }
    var responder: UIResponder? = host
    while responder != nil && !(responder is UIViewController) { responder = responder?.next }
    return responder as? UIViewController
  }
  func coversAccessibility(of presenter: UIViewController?) -> Bool {
    guard let presented = presenter?.presentedViewController else { return false }
    guard !presented.isBeingDismissed, controllerIDs[ObjectIdentifier(presented)] != nil else {
      return false
    }
    return presented is UIAlertController
      || presented.viewIfLoaded?.accessibilityViewIsModal == true
  }
  private func hasActiveDismiss(_ controller: UIViewController) -> Bool {
    sequence(first: controller, next: \.presentingViewController).contains {
      dismissEpochs[ObjectIdentifier($0)]?.controller() === $0
    }
  }
  func isRetiring(_ controller: UIViewController) -> Bool {
    sequence(first: controller, next: \.presentingViewController).contains {
      $0.isBeingDismissed || dismissEpochs[ObjectIdentifier($0)]?.controller() === $0
    }
  }
  func owner() -> UIViewController? {
    var owner = hostController()
    while let next = owner?.presentedViewController, !isRetiring(next) {
      #if NAVIGATION
        if host?.modals.isRetiring(next) == true { break }
      #endif
      owner = next
    }
    return owner
  }
  private final class SheetController: UIViewController {
    weak var configuredSheet: UISheetPresentationController?
    var heights: String?
  }

  private func configure(
    _ controller: SheetController, _ row: ExactSceneDialog, resized: Bool = false
  ) {
    guard let sheet = controller.sheetPresentationController else { return }
    let id = row.node
    let heights = row.has_detents == 0 ? "" : text(id)
    // Replacing detents on an unrelated revision can reset the user's selected height.
    if controller.configuredSheet !== sheet || controller.heights != heights {
      var detents: [UISheetPresentationController.Detent] = []
      for word in (heights.isEmpty ? "fit-content" : heights).split(separator: " ") {
        switch word {
        case "medium": detents.append(.medium())
        case "large": detents.append(.large())
        case "fit-content":
          detents.append(
            .custom(identifier: .init("exact.dialog")) { [weak self] context in
              let height =
                self?.host?.snapshot?.node(id).map { CGFloat($0.height) }
                ?? context.maximumDetentValue
              return min(max(1, height.rounded(.up)), context.maximumDetentValue)
            })
        default:
          let percent = word.hasSuffix("%")
          guard let value = Double(percent ? word.dropLast() : word), value.isFinite,
            value > 0, !percent || value <= 100
          else {
            host?.refuse("invalid sheet height; publish the admitted navigationDetent")
            return
          }
          detents.append(
            .custom(identifier: .init("exact.dialog.\(word)")) { context in
              let maximum = context.maximumDetentValue
              return percent
                ? max(1, maximum * CGFloat(value / 100)) : min(max(1, CGFloat(value)), maximum)
            })
        }
      }
      sheet.detents = detents
      controller.configuredSheet = sheet
      controller.heights = heights
    } else if resized, controller.presentingViewController != nil, !controller.isBeingDismissed,
      heights.isEmpty || heights.contains("fit-content")
    {
      sheet.invalidateDetents()
    }
    let visible = row.grabber == 1 || (row.grabber == 0 && sheet.detents.count > 1)
    if sheet.prefersGrabberVisible != visible { sheet.prefersGrabberVisible = visible }
  }

  func make(_ id: UInt32) -> UIViewController? {
    guard let host = host, let s = host.snapshot, let r = row(id) else { return nil }
    if r.kind == 0 || r.kind == 2 {
      let message = parts(id).filter {
        $0.part == 2 && s.node($0.node)?.kind == SceneKind.text.rawValue
      }.map { s.text($0.node) }.filter { !$0.isEmpty }.joined(separator: "\n")
      let alert = UIAlertController(
        title: text(id),
        message: message,
        preferredStyle: r.kind == 0 ? .alert : .actionSheet)
      for part in parts(id) where part.part == 4 {
        let style = UIAlertAction.Style(rawValue: Int(part.style)) ?? .default
        guard let captured = s.nativeTarget(part.node) else {
          host.refuse("alert action disappeared; publish a whole revision")
          return nil
        }
        let target = captured.target
        let handler: (AlertDelivery) -> Void = { [weak self, weak alert] deliver in
          guard let self, let host = self.host else { return }
          let current = host.snapshot
          let validTarget =
            alert != nil && self.controllers[part.owner] === alert
            && current?.node(target.node).map {
              $0.generation == target.generation && $0.flags & SceneFlag.disabled == 0
            } == true && current?.inert(target.node) == false
          #if CAPTURED_SHOWN || CANVAS_FIELD_EVENTS
            let valid =
              validTarget
              && current?.authority.map {
                $0.same(as: captured.authority)
              } == true
          #else
            let valid = validTarget
          #endif
          guard valid || self.allowsRetiredAlertHandler() else { return }
          #if DEVELOPMENT || ACCEPTANCE
            self.handlerPresentations.append(alert?.presentingViewController != nil)
          #endif
          let close = { [weak self, weak alert] (timing: AlertClose) in
            guard let self, let alert, self.controllers[part.owner] === alert else { return }
            self.close(part.owner, timing: timing)
          }
          _ = deliver(captured, close)
        }
        handlers[part.node] = handler
        let action = UIAlertAction(title: s.name(part.node), style: style) { [weak self] _ in
          handler { target, close in self?.deliverAlert(target, then: close) == true }
        }
        action.isEnabled = actionEnabled(part.node, in: s, host: host)
        identifierAction(part.node, action)
        alert.addAction(action)
      }
      #if FIELD
        if let fieldID = s.subtree([id]).first(where: {
          s.node($0)?.kind == SceneKind.field.rawValue
        }) {
          alert.addTextField { host.adoptPromptField(fieldID, $0) }
        }
      #endif
      if r.kind == 2 {
        configurePopoverAnchor(for: alert, invoker: nil, invokerGen: nil, in: host, container: host)
      }
      return alert
    }
    let controller = r.kind == 1 ? SheetController() : UIViewController()
    let content = SceneContent()
    content.host = host
    content.tag = Int(id)
    content.backgroundColor = .systemBackground
    content.accessibilityViewIsModal = r.kind == 1
    if r.kind == 1 { content.accessibilityLabel = s.name(id) }
    controller.view = content
    controller.modalPresentationStyle = r.kind == 3 ? .popover : .pageSheet
    if let sheet = controller as? SheetController {
      configure(sheet, r)
    } else if r.kind == 4 {
      controller.sheetPresentationController?.detents = [.medium(), .large()]
      controller.sheetPresentationController?.prefersGrabberVisible = true
    }
    if r.kind == 3 {
      configurePopoverAnchor(
        for: controller, invoker: nil, invokerGen: nil, in: host, container: host)
    }
    controller.preferredContentSize =
      s.node(id).map { CGSize(width: CGFloat($0.width), height: CGFloat($0.height)) } ?? .zero
    return controller
  }
  /// Configure a popover anchor on action sheets (`kind == 2`) and popovers (`kind == 3`)
  /// in `container` coordinates using the invoker's visible clipped rect when live in the same
  /// window, or a centered `1x1` rect with `permittedArrowDirections = []` so UIKit never
  /// collapses the popover off-screen on wide regular-width screens. Never called for `.alert`
  /// (`kind == 0`).
  private func configurePopoverAnchor(
    for controller: UIViewController, invoker: UInt32?, invokerGen: UInt32?, in host: SessionView,
    container: UIView
  ) {
    guard let popover = controller.popoverPresentationController else { return }
    let invokerValid =
      invoker.map { id in
        invokerGen == nil || host.snapshot?.node(id)?.generation == invokerGen
      } ?? false
    if invokerValid, let invoker, let anchor = host.views[invoker],
      anchor.window != nil, anchor.window === container.window,
      !anchor.isHidden, anchor.alpha > 0, anchor.bounds.width > 0, anchor.bounds.height > 0
    {
      var visible = anchor.bounds
      var cur: UIView? = anchor
      while let view = cur, !visible.isEmpty {
        if view.isHidden || view.alpha <= 0 {
          visible = .null
          break
        }
        if view.clipsToBounds || view is UIScrollView {
          visible = visible.intersection(view.bounds)
        }
        if view === container { break }
        guard let parent = view.superview else { break }
        visible = view.convert(visible, to: parent)
        cur = parent
      }
      if !visible.isNull, !visible.isEmpty {
        let rectInContainer =
          cur === container ? visible : anchor.convert(anchor.bounds, to: container)
        let clipped = rectInContainer.intersection(container.bounds)
        if !clipped.isNull, !clipped.isEmpty {
          popover.sourceView = container
          popover.sourceRect = clipped
          popover.permittedArrowDirections = .any
          return
        }
      }
    }
    popover.sourceView = container
    popover.sourceRect = CGRect(
      x: container.bounds.midX, y: container.bounds.midY, width: 1, height: 1)
    popover.permittedArrowDirections = []
  }
  func deliverAlert(_ target: NativeTarget, then close: @escaping (AlertClose) -> Void) -> Bool {
    guard let host else { return false }
    let queued = host.nativeInput(target, .activate)
    // UIKit dismisses before it invokes the alert action. Report that dismissal
    // after the activation in the input queue, including when its commit aborts.
    close(.afterPostedTurn)
    return queued
  }
  private func activeDialogIDs(in s: Snapshot, host: SessionView) -> [UInt32] {
    #if NAVIGATION
      let ids = s.all.filter { row($0) != nil && !s.inert($0) }
    #else
      let ids = s.all.filter { row($0) != nil }
    #endif
    return ids
  }
  func retainDepartingLayers(replaced: [UInt32], animated: Bool) {
    guard let host = host, let s = host.snapshot, !controllers.isEmpty else { return }
    let active = Set(activeDialogIDs(in: s, host: host)).subtracting(replaced)
    for (id, controller) in controllers where !active.contains(id) {
      guard let view = controller.viewIfLoaded, view is SceneContent,
        controller.presentingViewController != nil, view.window != nil,
        controller.isBeingDismissed || shouldAnimateTransition(animated, in: view)
      else { continue }
      host.departingLayers.insert(view.layer)
    }
  }
  func refresh(replaced: Set<UInt32>, reframed: Set<UInt32> = [], animated: Bool? = nil) {
    guard let host = host, let s = host.snapshot else { return }
    let ids = activeDialogIDs(in: s, host: host)
    handlers = handlers.filter { key, _ in
      let part: ExactSceneDialogPart? = s.row(key, .dialogpart)
      let live = part?.part == 4
      if !live { identifierAction(key, nil) }
      return live
    }
    reconcilePresented()
    let active = Set(ids).subtracting(replaced)
    let retired = Set(controllers.keys.filter { !active.contains($0) })
    let order = retired.isEmpty ? [] : rawChain().map(\.0)
    let cascade =
      order.firstIndex(where: { retired.contains($0) }).map {
        Array(order[$0...].reversed())
      } ?? []
    let closing = Dictionary(
      uniqueKeysWithValues: cascade.compactMap { id -> (UInt32, NativeTarget)? in
        guard let controller = controllers[id], let target = presented[id],
          controller.presentingViewController != nil, !controller.isBeingDismissed
        else { return nil }
        return (id, target)
      })
    let cascadeSet = Set(cascade)
    let lowestDismissed = cascade.reversed().first { id in
      retired.contains(id) && controllers[id]?.presentingViewController != nil
        && controllers[id]?.isBeingDismissed == false
    }
    let dropPresented: (UInt32) -> (seq: UInt64, target: NativeTarget)? = { id in
      let seq = self.presentedSeq[id] ?? 0
      guard let target = self.takePresented(id) else { return nil }
      self.noteRetiredPresentation()
      return (seq, target)
    }
    let clearPending: (UInt32) -> Void = { id in
      guard self.pending?.1 == id else { return }
      let seq = self.presentedSeq[id] ?? 0
      (self.pending, self.pendingCascaded) = (nil, nil)
      if seq > 0 { self.flushRetirements(above: seq) }
    }
    let clearRetiredContent: ([UIViewController]) -> Void = { list in
      for vc in list where vc.presentingViewController == nil {
        for subview in vc.viewIfLoaded?.subviews ?? [] { subview.removeFromSuperview() }
        for sublayer in vc.viewIfLoaded?.layer.sublayers ?? [] { sublayer.removeFromSuperlayer() }
      }
    }
    let inFlightDismissEpoch: (UIViewController) -> UInt64? = { vc in
      for ancestor in sequence(first: vc, next: \.presentingViewController)
      where ancestor.isBeingDismissed {
        if let entry = self.dismissEpochs[ObjectIdentifier(ancestor)],
          entry.ownsCloseTargets, entry.controller() === ancestor
        {
          return entry.epoch
        }
      }
      return nil
    }
    var retiredContent: [UIViewController] = []
    var skippedDismissingChild = false
    for id in cascade {
      if !retired.contains(id) {
        if controllers[id].flatMap(inFlightDismissEpoch) != nil {
          skippedDismissingChild = true
          continue
        }
        if let pending, pending.1 == id {
          pendingCascaded = pending.0
          continue
        }
        let dropped = dropPresented(id)
        sheetInvokers[id] = nil
        if let dropped { retire(dropped.target, seq: dropped.seq) }
        continue
      }
      clearPending(id)
      let retiringDismissEpoch = controllers[id].flatMap(inFlightDismissEpoch)
      let controller = removeController(id)!
      removePendingShow(id)
      let retiredTarget = dropPresented(id)
      host.worked("dialog-retirement", id)
      if closing[id] != nil { auditDialogDetached(host) }
      if controller.viewIfLoaded is SceneContent { retiredContent.append(controller) }
      if id == lowestDismissed {
        let toClear = retiredContent
        retiredContent.removeAll()
        if let retiredTarget { retire(retiredTarget.target, seq: retiredTarget.seq) }
        dismiss(id, controller, throughPresenter: true, animated: animated) { _ in
          clearRetiredContent(toClear)
        }
      } else {
        sheetInvokers[id] = nil
        if let retiredTarget {
          if let retiringDismissEpoch, skippedDismissingChild || id == cascade.first {
            deferredCloseTargets[ObjectIdentifier(controller)] = (
              epoch: retiringDismissEpoch, target: retiredTarget.target
            )
          } else {
            retire(retiredTarget.target, seq: retiredTarget.seq)
          }
        }
      }
      actionShapes[id] = nil
    }
    for vc in retiredContent {
      if vc.presentingViewController == nil {
        clearRetiredContent([vc])
      } else {
        vc.transitionCoordinator?.animate(alongsideTransition: nil) { _ in
          DispatchQueue.main.async { clearRetiredContent([vc]) }
        }
      }
    }
    for id in retired.filter({ !cascadeSet.contains($0) }).sorted(by: {
      (presentedSeq[$0] ?? 0) > (presentedSeq[$1] ?? 0)
    }) {
      clearPending(id)
      let controller = removeController(id)!
      removePendingShow(id)
      let dropped = dropPresented(id)
      host.worked("dialog-retirement", id)
      let toClear = controller.viewIfLoaded is SceneContent ? [controller] : []
      dismiss(id, controller, throughPresenter: true, animated: animated) { _ in
        clearRetiredContent(toClear)
      }
      if let dropped { retire(dropped.target, seq: dropped.seq) }
      actionShapes[id] = nil
    }
    flushRetirements()
    for id in ids {
      let actionParts = (row(id)?.kind == 0 || row(id)?.kind == 2 ? parts(id) : []).filter {
        $0.part == 4
      }
      let shape = actionParts.map {
        let structuralFlags = (s.node($0.node)?.flags ?? 0) & ~SceneFlag.disabled
        return
          "\($0.node):\(s.node($0.node)?.generation ?? 0):\(structuralFlags):\($0.style):\(s.name($0.node))"
      }
      if let old = actionShapes[id], old != shape {
        if controllers[id]?.presentingViewController != nil {
          host.refuse("open alert action list changed; close the alert before changing its actions")
          return
        }
        removeController(id)
      }
      let fresh = controllers[id] == nil
      if fresh {
        setController(id, make(id))
        actionShapes[id] = shape
      }
      if let held = presented[id], let target = s.nativeTarget(id),
        target.target.generation == held.target.generation
      {
        presented[id] = target
      }
      if let root = host.views[id], let parent = parent(id), root.superview !== parent {
        #if NAVIGATION
          for (outlet, nav) in host.navigation where nav.view.isDescendant(of: root) {
            if let target = nav.view.superview, let owner = controllers[id], nav.parent !== owner {
              host.worked("navigation-insert", outlet)
              host.attachStack(nav, to: target, owner: owner)
            }
          }
        #endif
        root.removeFromSuperview()
        parent.addSubview(root)
        root.frame.origin = .zero
      }
      if let alert = controllers[id] as? UIAlertController {
        alert.title = text(id)
        alert.message = parts(id).filter {
          $0.part == 2 && s.node($0.node)?.kind == SceneKind.text.rawValue
        }.map { s.text($0.node) }.filter { !$0.isEmpty }.joined(separator: "\n")
        if alert.actions.count == actionParts.count {
          for (action, part) in zip(alert.actions, actionParts) {
            let enabled = actionEnabled(part.node, in: s, host: host)
            if action.isEnabled != enabled { action.isEnabled = enabled }
          }
        }
        DialogHost.scheduleAlertActionDeduplication(alert)
      } else if let sheet = controllers[id] as? SheetController, let r = row(id), r.kind == 1 {
        sheet.viewIfLoaded?.accessibilityLabel = s.name(id)
        if !fresh { configure(sheet, r, resized: reframed.contains(id)) }
      }
      if fresh && row(id)?.commanded == 0 { show(id, animated: animated) }
    }
  }
  private func scheduleShowRetry(
    _ id: UInt32, invoker: UInt32?, invokerGen: UInt32?, generation: UInt32,
    animated: Bool? = nil, owner: UIViewController, controller: UIViewController,
    forceRearm: Bool = false
  ) {
    let alreadyQueued = !forceRearm && pendingShows[id]?.generation == generation
    let seq: UInt64
    if let existing = pendingShows[id], alreadyQueued {
      seq = existing.seq
    } else {
      nextSeq += 1
      seq = nextSeq
      if pendingShows[id] == nil { pendingShowOrder.append(id) }
    }
    pendingShows[id] = (invoker, invokerGen, generation, animated, seq)
    guard !alreadyQueued else { return }
    let retry: () -> Void = { [weak self] in
      guard let self, self.pendingShows[id]?.seq == seq else { return }
      self.retryPendingShows()
    }
    let chain = Array(sequence(first: owner, next: \.presentedViewController))
    let coordinator =
      chain.compactMap(\.transitionCoordinator).first ?? controller.transitionCoordinator
    if let coordinator,
      coordinator.animate(
        alongsideTransition: nil, completion: { _ in DispatchQueue.main.async { retry() } })
    {
      return
    }
    if coordinator != nil || controller.isBeingPresented || controller.isBeingDismissed
      || chain.contains(where: { $0.isBeingPresented || $0.isBeingDismissed })
    {
      DispatchQueue.main.asyncAfter(deadline: .now() + modalRetryDelay) { retry() }
    }
  }
  func retryPendingShows() {
    guard !drainingPendingShows else { return }
    drainingPendingShows = true
    defer { drainingPendingShows = false }
    while let id = pendingShowOrder.first {
      guard let queued = pendingShows[id],
        host?.snapshot?.node(id)?.generation == queued.generation
      else {
        removePendingShow(id)
        continue
      }
      show(
        id, invoker: queued.invoker, invokerGen: queued.invokerGen, animated: queued.animated,
        fromQueue: true)
      if pendingShowOrder.first == id { break }
    }
  }
  func show(
    _ id: UInt32, invoker: UInt32? = nil, invokerGen: UInt32? = nil, animated: Bool? = nil
  ) {
    show(id, invoker: invoker, invokerGen: invokerGen, animated: animated, fromQueue: false)
  }
  private func show(
    _ id: UInt32, invoker: UInt32?, invokerGen: UInt32?, animated: Bool?, fromQueue: Bool
  ) {
    reconcilePresented()
    let requestedAnimated = animated ?? UIView.areAnimationsEnabled
    let capturedInvokerGen = invokerGen ?? invoker.flatMap { host?.snapshot?.node($0)?.generation }
    guard var controller = controllers[id],
      controller.presentingViewController == nil || isRetiring(controller)
        || presented[id] == nil,
      let presentedTarget = host?.snapshot?.nativeTarget(id)
    else {
      removePendingShow(id)
      publishRetiredStack()
      return
    }
    guard let owner = owner() else {
      publishRetiredStack()
      return
    }
    let ownerReady =
      owner.viewIfLoaded?.window != nil && !owner.isBeingPresented && !owner.isBeingDismissed
      && owner.presentedViewController == nil
    let blockedByQueue = !fromQueue && !pendingShowOrder.isEmpty && pendingShowOrder.first != id
    guard !blockedByQueue, ownerReady, controller.presentingViewController == nil else {
      scheduleShowRetry(
        id, invoker: invoker, invokerGen: capturedInvokerGen,
        generation: presentedTarget.target.generation, animated: requestedAnimated, owner: owner,
        controller: controller, forceRearm: fromQueue)
      if blockedByQueue && ownerReady && controller.presentingViewController == nil {
        retryPendingShows()
      }
      return
    }
    if controller is UIAlertController, let replacement = make(id) {
      setController(id, replacement)
      controller = replacement
    }
    let dialog = row(id)
    // Dismissal can clear the modal flag and replace the presentation controller.
    if let sheet = controller as? SheetController, let dialog {
      sheet.view.accessibilityViewIsModal = true
      configure(sheet, dialog)
    }
    let dialogKind = dialog?.kind
    if let host, let dialogKind, dialogKind == 2 || dialogKind == 3 {
      configurePopoverAnchor(
        for: controller, invoker: invoker, invokerGen: capturedInvokerGen, in: host,
        container: owner.viewIfLoaded ?? host)
    }
    controller.view.tag = Int(id)
    clearDismissEpoch(for: ObjectIdentifier(controller))
    let animate = shouldAnimateTransition(requestedAnimated, in: owner.viewIfLoaded)
    if dialogKind == 1 {
      let target = invoker.flatMap { node in
        host?.snapshot?.node(node).map { (node, $0.generation) }
      }
      withAnimationsEnabled(animate) {
        owner.present(controller, animated: animate) { [weak self, weak controller, weak owner] in
          guard let self, let controller, self.controllers[id] === controller,
            controller.presentingViewController != nil, !controller.isBeingDismissed
          else { return }
          self.sheetInvokers[id] = target
          self.focusSheet("show", controller.view)
          if let content = owner?.viewIfLoaded as? SceneContent {
            self.auditDialogInnerCover(content)
          }
        }
      }
    } else if let alert = controller as? UIAlertController {
      owner.present(alert, animated: false) { [weak alert] in
        if let alert { DialogHost.scheduleAlertActionDeduplication(alert) }
      }
      DialogHost.scheduleAlertActionDeduplication(alert)
    } else {
      withAnimationsEnabled(animate) {
        owner.present(controller, animated: animate)
      }
    }
    if controller.presentingViewController != nil {
      removePendingShow(id)
      if pending?.1 == id { pendingCascaded = nil }
      nextSeq += 1
      presented[id] = presentedTarget
      presentedSeq[id] = nextSeq
      reportStack()
      if !(controller is UIAlertController) { controller.presentationController?.delegate = self }
      if !fromQueue && !pendingShowOrder.isEmpty { retryPendingShows() }
    } else {
      scheduleShowRetry(
        id, invoker: invoker, invokerGen: capturedInvokerGen,
        generation: presentedTarget.target.generation, animated: requestedAnimated, owner: owner,
        controller: controller, forceRearm: fromQueue)
      if !(controller is UIAlertController) { controller.presentationController?.delegate = self }
    }
  }
  private static func scheduleAlertActionDeduplication(_ alert: UIAlertController) {
    guard #available(iOS 17.0, *), alert.presentingViewController != nil, !alert.isBeingDismissed
    else { return }
    deduplicateAlertActionViews(alert)
    DispatchQueue.main.async { [weak alert] in
      if let alert, alert.presentingViewController != nil, !alert.isBeingDismissed {
        deduplicateAlertActionViews(alert)
      }
    }
  }
  /// On iOS 27 an alert action can have two nested buttons in the automation tree.
  /// Keep the accessible outer button and leave VoiceOver's hierarchy intact.
  @available(iOS 17.0, *)
  static func deduplicateAlertActionViews(_ alert: UIAlertController) {
    guard let root = alert.viewIfLoaded else { return }
    var pending = root.subviews
    while let sub = pending.popLast() {
      if sub is UITextInput { continue }
      if sub.isAccessibilityElement, sub.accessibilityTraits.contains(.button) {
        let id = sub.accessibilityIdentifier.flatMap { $0.isEmpty ? nil : $0 }
        let label = sub.accessibilityLabel.flatMap { $0.isEmpty ? nil : $0 }
        if id != nil || label != nil {
          var hasDuplicate = false
          var hasOtherControl = false
          var stack = sub.subviews
          while let child = stack.popLast() {
            if child is UITextInput {
              hasOtherControl = true
              break
            }
            if child.accessibilityTraits.contains(.button) {
              if let id, let childId = child.accessibilityIdentifier, !childId.isEmpty {
                hasOtherControl = id != childId
              } else {
                hasOtherControl = label == nil || child.accessibilityLabel != label
              }
              if hasOtherControl { break }
              hasDuplicate = true
            }
            stack.append(contentsOf: child.subviews)
          }
          if hasDuplicate && !hasOtherControl {
            sub.automationElements = []
            continue
          }
        }
      }
      pending.append(contentsOf: sub.subviews)
    }
  }
  private func focusSheet(_ phase: String, _ target: UIView?) {
    UIAccessibility.post(notification: .screenChanged, argument: target)
    auditDialogFocus(phase, target?.accessibilityLabel.map { [$0] } ?? [])
  }
  private func dismiss(
    _ id: UInt32, _ controller: UIViewController, throughPresenter: Bool = false,
    animated: Bool? = nil, ownsCloseTargets: Bool = false, closeMaxSeq: UInt64 = 0,
    attemptsLeft: Int = modalRetryLimit, epoch: UInt64? = nil,
    completed: ((UInt64) -> Void)? = nil
  ) {
    let controllerId = ObjectIdentifier(controller)
    let activeEpoch: UInt64
    if let epoch {
      guard dismissEpochs[controllerId]?.epoch == epoch else { return }
      activeEpoch = epoch
    } else {
      clearDismissEpoch(for: controllerId)
      nextDismissEpoch &+= 1
      activeEpoch = nextDismissEpoch
      dismissEpochs[controllerId] = (
        epoch: activeEpoch, controller: { [weak controller] in controller },
        ownsCloseTargets: ownsCloseTargets, maxSeq: closeMaxSeq
      )
    }
    var finished = false
    let finishOnce: @MainActor () -> Void = { [weak self] in
      guard !finished else { return }
      finished = true
      if self?.dismissEpochs[controllerId]?.epoch == activeEpoch {
        self?.dismissEpochs.removeValue(forKey: controllerId)
      }
      completed?(activeEpoch)
      if ownsCloseTargets, let self {
        self.deferredCloseTargets = self.deferredCloseTargets.filter {
          $0.value.epoch != activeEpoch
        }
        self.flushRetirements()
      }
      self?.retryPendingShows()
      #if NAVIGATION
        self?.host?.presentWaitingModals()
      #endif
    }
    let requestedAnimated = animated ?? UIView.areAnimationsEnabled
    let dismisser = throughPresenter ? controller.presentingViewController : controller
    if controller.isBeingDismissed {
      let coordinator = controller.transitionCoordinator ?? dismisser?.transitionCoordinator
      if coordinator?.animate(
        alongsideTransition: nil, completion: { _ in DispatchQueue.main.async { finishOnce() } })
        != true
      {
        finishOnce()
      }
      return
    }
    let isPresented: () -> Bool = {
      controller.presentingViewController != nil
        || (!throughPresenter && controller.presentedViewController != nil)
    }
    guard let dismisser, isPresented() else {
      sheetInvokers.removeValue(forKey: id)
      finishOnce()
      return
    }
    let chain = Array(sequence(first: controller, next: \.presentedViewController))
    let childDismissing =
      throughPresenter ? chain.dropFirst().first(where: \.isBeingDismissed) : nil
    func waitAndRetry(_ coordinator: UIViewControllerTransitionCoordinator?) {
      waitForTransitionRetry(
        coordinator: coordinator,
        attemptsLeft: attemptsLeft,
        exhaustedMessage:
          "dialog dismissal transition did not settle after \(modalRetryLimit) retries; inspect stuck presentation",
        onExhausted: { [weak self, weak controller] in
          guard let self, let controller, self.dismissEpochs[controllerId]?.epoch == activeEpoch
          else { return }
          self.sheetInvokers.removeValue(forKey: id)
          let activeDismisser = throughPresenter ? controller.presentingViewController : controller
          if let activeDismisser, isPresented() {
            activeDismisser.dismiss(animated: false) { finishOnce() }
            if isPresented() { finishOnce() }
          } else {
            finishOnce()
          }
        },
        retry: { [weak self, weak controller] _ in
          guard let self, self.dismissEpochs[controllerId]?.epoch == activeEpoch else { return }
          guard let controller else { return finishOnce() }
          self.dismiss(
            id, controller, throughPresenter: throughPresenter, animated: requestedAnimated,
            ownsCloseTargets: ownsCloseTargets, closeMaxSeq: closeMaxSeq,
            attemptsLeft: attemptsLeft - 1, epoch: activeEpoch, completed: completed)
        })
    }
    if dismisser.isBeingPresented || chain.contains(where: \.isBeingPresented)
      || childDismissing != nil
    {
      let coordinator =
        childDismissing?.transitionCoordinator ?? chain.compactMap(\.transitionCoordinator).first
        ?? dismisser.transitionCoordinator
      waitAndRetry(coordinator)
      return
    }
    let invoker = sheetInvokers.removeValue(forKey: id)
    let visibleView =
      chain.last(where: { $0.viewIfLoaded?.window != nil })?.viewIfLoaded ?? controller.viewIfLoaded
    let animate = shouldAnimateTransition(requestedAnimated, in: visibleView)
    let restoreFocus =
      controller.viewIfLoaded is SceneContent
      && controller.viewIfLoaded?.accessibilityViewIsModal == true
      && controller.presentingViewController != nil
    withAnimationsEnabled(animate) {
      dismisser.dismiss(animated: animate) { [weak self] in
        if restoreFocus {
          let target = invoker.flatMap { (node, generation) -> UIView? in
            guard let host = self?.host, host.snapshot?.node(node)?.generation == generation,
              let view = host.views[node], view.window != nil
            else { return nil }
            return view
          }
          self?.focusSheet("close", target)
        }
        finishOnce()
      }
    }
    let stillPresented = isPresented()
    if stillPresented && !controller.isBeingDismissed {
      waitAndRetry(controller.transitionCoordinator ?? dismisser.transitionCoordinator)
    }
  }
  func close(_ id: UInt32, timing: AlertClose = .immediate) {
    removePendingShow(id)
    guard let controller = controllers[id], !hasActiveDismiss(controller) else { return }
    let raw = rawChain()
    let start = raw.last?.0 == id ? raw.count - 1 : raw.firstIndex { $0.0 == id }
    if let start, raw.count > 1 || controller.presentedViewController != nil,
      controller.presentingViewController != nil, !controller.isBeingDismissed
    {
      let closing = raw[start...].reversed().map { ($0.0, $0.1, presentedSeq[$0.0] ?? 0) }
      let closeMaxSeq = closing.map(\.2).max() ?? 0
      dismiss(
        id, controller, throughPresenter: true, ownsCloseTargets: true, closeMaxSeq: closeMaxSeq
      ) { [weak self] activeEpoch in
        guard let self else { return }
        // UIKit can retain a child's presenter after detaching both controllers.
        // Only the live presentation chain can still own that child's Close.
        let live = self.rawChain()
        let closed = closing.compactMap { node, controller, seq -> (UInt64, NativeTarget)? in
          guard !live.contains(where: { $0.1 === controller }) else { return nil }
          let key = ObjectIdentifier(controller)
          if let deferred = self.deferredCloseTargets[key], deferred.epoch == activeEpoch {
            self.deferredCloseTargets.removeValue(forKey: key)
            return (seq, deferred.target)
          }
          guard self.controllers[node] === controller else { return nil }
          self.sheetInvokers[node] = nil
          return self.takePresented(node).map { (seq, $0) }
        }
        if !closed.isEmpty {
          self.reportStack()
          self.postClosedTargets(closed, timing: timing, barrierSeq: closeMaxSeq)
        }
      }
      return
    }
    let seq = presentedSeq[id] ?? 0
    let target = takePresented(id)
    dismiss(id, controller, throughPresenter: controller.presentedViewController != nil)
    if let target {
      reportStack()
      postClosedTargets([(seq, target)], timing: timing, barrierSeq: seq)
    }
  }

  private func postClosedTargets(
    _ targets: [(UInt64, NativeTarget)], timing: AlertClose, barrierSeq: UInt64 = 0
  ) {
    guard let host else { return }
    if timing == .afterPostedTurn {
      if barrierSeq > 0 { pendingPostedCloses.append(barrierSeq) }
      // The posted turn frees queue room before Close delivers the dismissed dialog's target.
      DispatchQueue.main.async { [weak self, weak host] in
        for (_, target) in targets { host?.nativeInput(target, .close) }
        if let self, barrierSeq > 0 {
          if let index = self.pendingPostedCloses.firstIndex(of: barrierSeq) {
            self.pendingPostedCloses.remove(at: index)
          }
          self.flushRetirements()
        }
      }
    } else {
      let barrier = closeBarrierSeq()
      for (seq, target) in targets {
        if barrier > seq {
          deferredRetirements.append((seq, target))
        } else {
          host.nativeInput(target, .close)
        }
      }
    }
  }
  @discardableResult func activate(_ id: UInt32) -> Bool {
    guard let host = host, let s = host.snapshot else { return false }
    let part: ExactSceneDialogPart? = s.row(id, .dialogpart)
    let invocation: ExactSceneInvocation? = s.row(id, .invocation)
    if let part = part, row(part.owner) == nil, invocation == nil { return false }
    guard part?.part == 4 || invocation != nil else { return false }
    if let part, part.part == 4, let owner = row(part.owner), owner.kind == 0 || owner.kind == 2 {
      handlers[id]? { [weak self] target, close in self?.deliverAlert(target, then: close) == true }
      return true
    }
    guard let captured = s.nativeTarget(id) else { return false }
    host.nativeInput(captured, .activate)
    if let i = invocation {
      switch i.command {
      case 1, 4: show(i.target, invoker: id)
      case 2, 5:
        removePendingShow(i.target)
        if controllers[i.target].map(isRetiring) != true { close(i.target) }
      case 3: requestClose(i.target)
      case 6:
        if pendingShows[i.target] != nil {
          removePendingShow(i.target)
        } else if controllers[i.target]?.presentingViewController == nil
          || controllers[i.target].map(isRetiring) == true
          || presented[i.target] == nil
        {
          show(i.target, invoker: id)
        } else {
          close(i.target)
        }
      default: host.refuse("unknown invoker command; regenerate scene")
      }
    }
    return true
  }
  func requestClose(_ id: UInt32) {
    reconcilePresented(report: true)
    guard let target = presented[id], controllers[id].map(isRetiring) != true else { return }
    requestClose(target)
  }
  func requestClose(_ target: NativeTarget) {
    let id = target.target.node
    guard pending == nil, row(id)?.closedby != 0, controllers[id].map(isRetiring) != true else {
      return
    }
    let next = request + 1
    if host?.nativeInput(target, .requestclose, request: next) == true {
      request = next
      pending = (next, id)
      pendingCascaded = nil
      DispatchQueue.main.async { [weak self] in self?.completeRequest(next) }
    }
  }
  private func retire(_ target: NativeTarget, seq: UInt64 = 0) {
    let barrier = closeBarrierSeq()
    if pending != nil || (barrier > 0 && seq <= barrier) {
      host?.worked("dialog-retirement-deferred", target.target.node)
      deferredRetirements.append((seq, target))
    } else {
      postRetirement(target)
    }
  }
  private func postRetirement(_ captured: NativeTarget) {
    guard let host else { return }
    host.worked("dialog-retirement-post", captured.target.node)
    #if CAPTURED_SHOWN || CANVAS_FIELD_EVENTS
      // A retained generation can still receive Close after the publication advances.
      let address = captured.target
      guard host.snapshot?.node(address.node)?.generation == address.generation,
        host.snapshot?.inert(address.node) == false
      else { return }
    #endif
    host.nativeInput(captured, .close, reportError: false)
  }
  private func postRetiredTargets(_ targets: [NativeTarget]) {
    for target in targets
    where presented[target.target.node]?.target.generation != target.target.generation {
      postRetirement(target)
    }
  }
  private func flushRetirements(above minSeq: UInt64 = 0) {
    guard pending == nil, !deferredRetirements.isEmpty else { return }
    let floor = max(minSeq, closeBarrierSeq())
    let ready: [(UInt64, NativeTarget)]
    if floor > 0 {
      ready = deferredRetirements.filter { $0.0 > floor }
      deferredRetirements.removeAll { $0.0 > floor }
    } else {
      ready = deferredRetirements
      deferredRetirements.removeAll()
    }
    postRetiredTargets(ready.sorted { $0.0 > $1.0 }.map(\.1))
  }
  func resetRequests() {
    (pending, pendingCascaded) = (nil, nil)
    (pendingShows, pendingShowOrder, deferredRetirements) = ([:], [], [])
    deferredCloseTargets.removeAll()
    pendingPostedCloses.removeAll()
    #if DIALOG_COMMANDS
      retiredPresentation = false
    #endif
  }
  private static func dismissDetached(_ vc: UIViewController, attemptsLeft: Int = modalRetryLimit) {
    guard let presenter = vc.presentingViewController, !vc.isBeingDismissed else { return }
    let chain = Array(sequence(first: vc, next: \.presentedViewController))
    if !presenter.isBeingPresented, !chain.contains(where: \.isBeingPresented),
      !chain.dropFirst().contains(where: \.isBeingDismissed)
    {
      presenter.dismiss(animated: false)
      if vc.presentingViewController == nil || vc.isBeingDismissed { return }
    }
    waitForTransitionRetry(
      coordinator: chain.compactMap(\.transitionCoordinator).first
        ?? presenter.transitionCoordinator,
      attemptsLeft: attemptsLeft,
      exhaustedMessage:
        "disposed dialog dismissal did not settle after \(modalRetryLimit) retries; inspect stuck presentation",
      onExhausted: { vc.presentingViewController?.dismiss(animated: false) },
      retry: { [weak vc] _ in
        if let vc { Self.dismissDetached(vc, attemptsLeft: attemptsLeft - 1) }
      })
  }
  func dispose() {
    resetRequests()
    (handlers, actionShapes, presented, presentedSeq, sheetInvokers) = ([:], [:], [:], [:], [:])
    clearIdentifierActions()
    let active = Array(controllers.values) + dismissEpochs.values.compactMap { $0.controller() }
    (controllers, controllerIDs, dismissEpochs) = ([:], [:], [:])
    var seen = Set<ObjectIdentifier>()
    for controller in active where seen.insert(ObjectIdentifier(controller)).inserted {
      Self.dismissDetached(controller)
    }
  }
  private func completeRequest(_ completed: UInt64) {
    guard let pending, pending.0 == completed else { return }
    let answer = decision(pending.0, pending.1)
    let cascaded = pendingCascaded == completed
    let pendingSeq = presentedSeq[pending.1] ?? 0
    self.pending = nil
    pendingCascaded = nil
    defer { flushRetirements() }
    guard host != nil else { return }
    if cascaded
      || controllers[pending.1].map({ $0.presentingViewController == nil && !$0.isBeingDismissed })
        == true
    {
      if pendingSeq > 0 { flushRetirements(above: pendingSeq) }
      if let target = takePresented(pending.1) {
        sheetInvokers[pending.1] = nil
        let barrier = closeBarrierSeq()
        if barrier > 0 && pendingSeq <= barrier {
          if dismissBarrierSeq() >= pendingSeq { noteRetiredPresentation() } else { reportStack() }
          retire(target, seq: pendingSeq)
        } else {
          reportStack()
          postClosedTargets([(pendingSeq, target)], timing: .immediate, barrierSeq: pendingSeq)
        }
      }
      return
    }
    if pendingSeq > 0 { flushRetirements(above: pendingSeq) }
    guard let answer, answer.generation == presented[pending.1]?.target.generation else { return }
    if answer.allowed != 0 { close(pending.1) }
  }
  private func decision(_ request: UInt64, _ node: UInt32) -> ExactSceneNativeDecision? {
    guard let session = host?.session else { return nil }
    var answer = ExactSceneNativeDecision()
    guard exact_session_native_decision(session, &answer), answer.request == request,
      answer.node == node
    else { return nil }
    return answer
  }
  func presentationControllerShouldDismiss(_ presentationController: UIPresentationController)
    -> Bool
  { false }
  func presentationControllerDidDismiss(_ presentationController: UIPresentationController) {
    reconcilePresented(report: true)
  }
  func presentationControllerDidAttemptToDismiss(_ presentationController: UIPresentationController)
  {
    if let id = controllers.first(where: {
      $0.value === presentationController.presentedViewController
    })?.key {
      requestClose(id)
    }
  }
  #if DEVELOPMENT || ACCEPTANCE
    func texts(_ id: UInt32) -> [String]? {
      if let alert = controllers[id] as? UIAlertController {
        guard alert.presentingViewController != nil else { return [] }
        return [alert.title, alert.message].compactMap { $0 }.filter { !$0.isEmpty }
          + alert.actions.compactMap { $0.title }
      }
      if let part: ExactSceneDialogPart = host?.snapshot?.row(id, .dialogpart),
        let alert = controllers[part.owner] as? UIAlertController
      {
        guard alert.presentingViewController != nil else { return [] }
        let actions = parts(part.owner).filter { $0.part == 4 }
        if let index = actions.firstIndex(where: { $0.node == id }), index < alert.actions.count {
          return [alert.actions[index].title ?? ""]
        }
      }
      return nil
    }
    func press(_ id: UInt32, deliver: AlertDelivery? = nil, finished: @escaping () -> Void = {})
      throws -> Bool
    {
      guard let host = host, let part: ExactSceneDialogPart = host.snapshot?.row(id, .dialogpart),
        part.part == 4,
        let controller = controllers[part.owner], controller.presentingViewController != nil,
        owner() === controller
      else { return false }
      guard controller is UIAlertController else { return false }
      guard host.snapshot?.node(id).map({ $0.flags & SceneFlag.disabled == 0 }) == true,
        let handler = handlers[id]
      else {
        throw NSError(
          domain: "alert action is disabled or retired; inspect the presented action", code: 1)
      }
      let action = { [weak self] in
        handler(deliver ?? { target, close in self?.deliverAlert(target, then: close) == true })
        finished()
      }
      controller.dismiss(animated: false, completion: action)
      return true
    }
  #endif
}
@MainActor @inline(__always)
func retainDepartingDialogLayers(_ view: SessionView, replaced: [UInt32], animated: Bool) {
  view.dialogues.retainDepartingLayers(replaced: replaced, animated: animated)
}
