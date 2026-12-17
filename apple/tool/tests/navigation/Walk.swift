import UIKit

#if FIELD
  private final class FieldWriteProbe {
    private static let key = unsafeBitCast(FieldWriteProbe.self, to: UnsafeRawPointer.self)
    private var observation: NSKeyValueObservation?
    var writes = 0

    init(_ field: UITextField) {
      observation = field.observe(\.text) { [weak self] _, _ in self?.writes += 1 }
      objc_setAssociatedObject(field, Self.key, self, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
    }

    static func attached(to field: UITextField) -> FieldWriteProbe? {
      objc_getAssociatedObject(field, key) as? FieldWriteProbe
    }
  }
#endif

final class WalkKeyboard {
  private var observers = [NSObjectProtocol]()
  private(set) var shows = 0, hides = 0
  init() {
    let center = NotificationCenter.default
    observers = [
      center.addObserver(
        forName: UIResponder.keyboardDidShowNotification, object: nil, queue: .main
      ) { [weak self] _ in self?.shows += 1 },
      center.addObserver(
        forName: UIResponder.keyboardWillHideNotification, object: nil, queue: .main
      ) { [weak self] _ in self?.hides += 1 },
    ]
  }
  deinit { observers.forEach(NotificationCenter.default.removeObserver) }
}

#if APPEARANCE && DEVELOPMENT
  extension SessionView {
    func observePaintCommit() {
      guard argument("--navigation-walk") != nil,
        let colour = navigation.values.first?.topViewController?.view.backgroundColor
      else { return }
      operationWork["mounted-backing"] = Int(colour.cgColor.alpha)
    }
  }
#endif

// Simulator acceptance calls the handlers below URL delivery and touch dispatch.
extension FrameObserver {
  func navigationWalk(_ controller: ScreenController) -> Bool {
    guard let file = argument("--navigation-walk"), let name = argument("--tree"),
      let h = controller.sessions.first
    else { return false }
    do {
      let bytes = try Data(contentsOf: Bundle.main.bundleURL.appendingPathComponent(file))
      guard let steps = try JSONSerialization.jsonObject(with: bytes) as? [[String: String]] else {
        throw NSError(domain: "navigation walk needs steps with string values", code: 1)
      }
      guard let window = h.window else { return true }
      #if REPORTS
        if walk.isEmpty, steps.contains(where: { $0["rotate"] != nil }),
          h.viewport.width > h.viewport.height
        {
          guard CACurrentMediaTime() - walkStart < 5, let scene = window.windowScene else {
            throw NSError(domain: "walk never presented a portrait viewport", code: 1)
          }
          if scene.interfaceOrientation != .portrait {
            scene.requestGeometryUpdate(.iOS(interfaceOrientations: .portrait))
          }
          return true
        }
      #endif
      if walk.count > walkNext {
        let permit = document("\(name).\(walkNext).advance")
        guard FileManager.default.fileExists(atPath: permit.path) else { return true }
        try FileManager.default.removeItem(at: permit)
        let step = steps[walkNext]
        walkNext += 1
        walkStart = CACurrentMediaTime()
        try drive(step, controller, h, window)
        ticks = 0
        return true
      }
      if walkNext > 0, let sample = steps[walkNext - 1]["sample-handoff"] {
        let marker = document("\(name).\(walkNext).handoff")
        let permit = document("\(name).\(walkNext).resume")
        if !FileManager.default.fileExists(atPath: marker.path), let session = h.session {
          let url = stringBytes { exact_session_url(session, $0) }
          if sample == "covered" { holdPaint(in: window, until: permit) }
          let layer = window.layer
          let now = layer.convertTime(CACurrentMediaTime(), from: nil)
          layer.speed = 0
          layer.timeOffset = now
          CATransaction.flush()
          try JSONSerialization.data(withJSONObject: ["url": url]).write(
            to: marker, options: .atomic)
          return true
        }
        guard FileManager.default.fileExists(atPath: permit.path) else { return true }
        if window.layer.speed == 0 {
          let held = window.layer.timeOffset
          window.layer.speed = 1
          window.layer.timeOffset = 0
          window.layer.beginTime = window.layer.convertTime(CACurrentMediaTime(), from: nil) - held
        }
      }
      // The URL can change before UIKit mounts the destination and starts its transition.
      if walkNext > 0, let label = steps[walkNext - 1]["wait-for-label"],
        !h.views.values.contains(where: { $0.window === window && $0.accessibilityLabel == label })
      {
        if CACurrentMediaTime() - walkStart < 5 { return true }
        throw NSError(domain: "walk label did not appear: \(label)", code: 1)
      }
      // Drive the next operation only after UIKit hands control back to the new top.
      if walkNext > 0, CACurrentMediaTime() - walkStart < 3,
        h.navigation.values.contains(where: { $0.transitionCoordinator?.isAnimated == true })
      {
        return true
      }
      if steps.contains(where: { $0["focus"] != nil }) {
        if walkKeyboard == nil { walkKeyboard = WalkKeyboard() }
        if walk.count > 0 && CACurrentMediaTime() - walkStart < 0.5 { return true }
        if walk.count > 0 && steps[walk.count - 1]["focus"] != nil,
          walkKeyboard?.shows == 0 && CACurrentMediaTime() - walkStart < 4
        {
          return true
        }
      }
      if walk.count > 0
        && (steps[walk.count - 1]["retire"] != nil || steps[walk.count - 1]["fill"] != nil
          || steps[walk.count - 1]["animated-edits"] != nil
          || steps[walk.count - 1]["reopen-sheet"] != nil)
        && CACurrentMediaTime() - walkStart < 1.5
      {
        return true
      }
      if walk.count > 0 && steps[walk.count - 1]["back"] != nil
        && CACurrentMediaTime() - walkStart < 0.6
      {
        return true
      }
      if walk.count > 0 && steps[walk.count - 1]["wait-for-clock"] != nil
        && CACurrentMediaTime() - walkStart < 0.65
      {
        return true
      }
      #if CLOCK
        if walkNext > 0, steps[walkNext - 1]["observe-wake-pair"] != nil,
          let before = walk[walkNext - 1]["clockWakes"] as? Int
        {
          let checkpoint = walkNext - 1
          let wakes = h.wake.wakes - before
          if wakes == 1 && walk[checkpoint]["quietWakeRevision"] == nil,
            let snapshot = h.snapshot
          {
            walk[checkpoint]["quietWakeRevision"] = snapshot.header.revision
            walk[checkpoint]["quietWakeMilliseconds"] = (CACurrentMediaTime() - walkStart) * 1000
          }
          if (wakes < 2 || h.acknowledgement != nil) && CACurrentMediaTime() - walkStart < 4 {
            return true
          }
        }
      #endif
      #if REPORTS
        if walk.count > 0, steps[walk.count - 1]["scroll-batch"] != nil {
          let checkpoint = walk.count - 1
          let before = walk[checkpoint]["postedBefore"] as! Int
          walk[checkpoint]["batchSent"] = h.reports.posted - before
          walk[checkpoint]["batchRemaining"] = h.views.values.filter { $0 is UIScrollView }.count
        }
        if walk.count > 0, steps[walk.count - 1]["scroll-identity"] != nil {
          if h.acknowledgement != nil { return true }
          let checkpoint = walk.count - 1
          let before = walk[checkpoint]["postedBefore"] as! Int
          walk[checkpoint]["identitySent"] = h.reports.posted - before
          walk[checkpoint]["retainedReports"] = h.reports.pending.count
          #if DEVELOPMENT
            let previous = walk[checkpoint]["turnsBefore"] as! Int
            walk[checkpoint]["identityTurns"] = Array(try turns(h).dropFirst(previous))
          #endif
        }
        if walk.count > 0, steps[walk.count - 1]["rotate"] != nil {
          let checkpoint = walk.count - 1
          if let report = walk[checkpoint]["rotationReport"] as? [String: Any] {
            if try !finishRotationReport(h, checkpoint, report) { return true }
          } else {
            if let error = walk[checkpoint]["rotationError"] as? String {
              throw NSError(domain: error, code: 1)
            }
            if h.viewport.width <= h.viewport.height || h.acknowledgement != nil {
              guard CACurrentMediaTime() - walkStart < 5 else {
                throw NSError(domain: "walk never presented a landscape viewport", code: 1)
              }
              return true
            }
            try startRotationReport(h, checkpoint)
            return true
          }
        }
      #endif
      #if ALERTS
        if h.dialogues.moving || controller.presentedViewController?.isBeingDismissed == true {
          return true
        }
      #endif
      #if NAV_POP_ACCEPTANCE
        if walkNext > 0, var pop = walk[walk.count - 1]["retiredPop"] as? [String: Any] {
          pop["turns"] = try turns(h).count - (pop["turnsBefore"] as! Int)
          pop["publications"] = h.snapshot!.header.revision - (pop["revisionBefore"] as! UInt64)
          pop["url"] = h.session.map { session in stringBytes { exact_session_url(session, $0) } }
          walk[walk.count - 1]["retiredPop"] = pop
        }
      #endif
      #if NATIVE_CALLBACK_ACCEPTANCE || NAV_POP_ACCEPTANCE
        if walkNext > 0 {
          let checkpoint = walk.count - 1
          if let before = walk[checkpoint].removeValue(forKey: "nativeTurnsBefore") as? Int {
            walk[checkpoint]["nativeTurns"] = Array(try turns(h).dropFirst(before))
          }
        }
      #endif
      #if NATIVE_CALLBACK_ACCEPTANCE
        if walkNext > 0, steps[walkNext - 1]["native-request-ui"] != nil {
          let checkpoint = walk.count - 1
          if var request = walk[checkpoint]["nativeRequest"] as? [String: Any] {
            request["turns"] = try turns(h).count - (request["turnsBefore"] as! Int)
            request["publications"] =
              h.snapshot!.header.revision - (request["revisionBefore"] as! UInt64)
            request["pending"] = h.dialogues.pending != nil
            request["presented"] =
              h.dialogues.controllers[request["node"] as! UInt32]?.presentingViewController != nil
            walk[checkpoint]["nativeRequest"] = request
          }
        }
      #endif
      let labels = h.views.compactMap { id, v -> [String: Any]? in
        guard v is UILabel || v is UIButton else { return nil }
        let text = (v as? UILabel)?.text ?? (v as? UIButton)?.title(for: .normal) ?? ""
        let frame = v.convert(v.bounds, to: window).intersection(window.bounds)
        var at: UIView? = v
        var shown = v.window === window && !frame.isNull && !frame.isEmpty
        while let a = at {
          shown = shown && !a.isHidden && a.alpha > 0.01
          at = a.superview
        }
        return [
          "node": id, "text": text, "frame": rect(frame.isNull ? .zero : frame),
          "shown": shown, "selected": v.accessibilityTraits.contains(.selected),
        ]
      }
      var reading: [String: Any] = [
        "statusStyle": controller.preferredStatusBarStyle.rawValue,
        "barsHidden": controller.prefersStatusBarHidden,
        "milliseconds": (CACurrentMediaTime() - walkStart) * 1000,
      ]
      reading["labels"] = labels
      reading["refusal"] = h.failure?.text ?? ""
      reading["sheetBarsHidden"] = controller.presentedViewController?.prefersStatusBarHidden
      reading["url"] = h.session.map { session in stringBytes { exact_session_url(session, $0) } }
      #if CLOCK
        if steps.contains(where: { $0["observe-wake-pair"] != nil }), let snapshot = h.snapshot {
          reading["clockWakes"] = h.wake.wakes
          reading["clockRevision"] = snapshot.header.revision
        }
      #endif
      if argument("--viewport-cover-work") != nil { reading["outlets"] = h.navigation.count }
      #if ALERTS
        reading["modal"] = controller.presentedViewController != nil
        reading["alert"] = controller.presentedViewController is UIAlertController
        var modalDepth = 0
        var modal = controller.presentedViewController
        while let presented = modal {
          modalDepth += 1
          modal = presented.presentedViewController
        }
        reading["modalDepth"] = modalDepth
        if walk.count > 0, steps[walk.count - 1]["dismiss-sheet"] != nil {
          reading["dismissalPending"] = h.dialogues.pending != nil
        }
        if let snapshot = h.snapshot {
          reading["dialogCoverage"] = snapshot.all.compactMap { id -> [String: Any]? in
            guard let _: ExactSceneDialog = snapshot.row(id, .dialog) else { return nil }
            return [
              "node": id, "parent": snapshot.parent(id), "inert": snapshot.inert(id),
              "controller": h.dialogues.controllers[id] != nil,
            ]
          }
        }
      #endif
      if let nav = h.navigation.values.first(where: {
        $0.view.window === window && !$0.view.isHidden
      }),
        let parent = nav.view.superview, let top = nav.topViewController?.view
      {
        let presented = controller.presentedViewController?.view
        reading["stack"] = [
          "parent": String(describing: type(of: parent)),
          "frame": rect(top.convert(top.bounds, to: window)),
          "bar": rect(nav.navigationBar.convert(nav.navigationBar.bounds, to: window)),
          "barHidden": nav.isNavigationBarHidden,
          "contentFrame": rect(top.convert(top.safeAreaLayoutGuide.layoutFrame, to: window)),
          "navigationFrame": rect(nav.view.convert(nav.view.bounds, to: window)),
          "backing": top.backgroundColor?.resolvedColor(with: top.traitCollection).cgColor.alpha
            ?? -1,
          "entryBackings": nav.viewControllers.map { $0.view.backgroundColor?.cgColor.alpha ?? -1 },
          "opaque": nav.view.isOpaque,
          "insidePresentedController": presented.map { nav.view.isDescendant(of: $0) } ?? false,
          "ownedByPresentedController": nav.parent != nil
            && nav.parent === controller.presentedViewController,
        ]
      }
      if let scroll = h.views.values.compactMap({ $0 as? UIScrollView }).first {
        reading["scroll"] = rect(scroll.convert(scroll.bounds, to: window))
      }
      if let field = h.views.values.compactMap({ $0 as? UITextField }).first(where: {
        $0.window === window
      }) {
        let owner = h.navigation.first { field.isDescendant(of: $0.value.view) }
        let shows = walkKeyboard?.shows ?? 0
        let hides = walkKeyboard?.hides ?? 0
        reading["field"] = [
          "focused": field.isFirstResponder, "outlet": owner?.key ?? 0,
          "ownerBranch": owner?.value.view.superview.map { String(describing: type(of: $0)) } ?? "",
          "keyboard": shows > hides, "keyboardShows": shows, "keyboardHides": hides,
        ]
      }
      #if FIELD
        if let edit = editField(h) {
          reading["edit"] = [
            "text": edit.text ?? "", "marked": edit.markedTextRange != nil,
            "selection": selection(edit), "enabled": edit.isEnabled,
            "focused": edit.isFirstResponder, "secure": edit.isSecureTextEntry,
          ]
          if let probe = FieldWriteProbe.attached(to: edit) {
            reading["fieldWrites"] = probe.writes
            if walkNext > 0 && steps[walkNext - 1]["probe-field-writes"] != nil {
              reading["retainedFields"] = h.views.values.filter { $0 is UITextField }.count
            }
          }
          reading["editNode"] = edit.tag
          if let node = h.snapshot?.node(edit.tag) {
            reading["editGeneration"] = node.generation
            reading["editReadonly"] = node.flags & SceneFlag.fieldReadonly != 0
          }
          #if FIELD_CHANGE && (CAPTURED_SHOWN || CANVAS_FIELD_EVENTS)
            if walkNext > 0, steps[walkNext - 1]["refocus-before-ack"] != nil {
              reading["refocusedDraftRetained"] =
                h.changeDrafts[UInt32(clamping: edit.tag)]?.original == edit.text
            }
          #endif
          if walkNext > 0, steps[walkNext - 1]["reconcile-selection"] != nil {
            reading["compositionStillHeld"] = h.composingFields[UInt32(clamping: edit.tag)] != nil
          }
          reading["mirroredEdit"] = h.views.values.first(where: {
            $0.accessibilityLabel == "Mirror"
          })
          .flatMap { ($0 as? UITextField)?.text }
        }
      #endif
      #if DEVELOPMENT
        if walkNext > 0, steps[walkNext - 1]["field-turns"] != nil {
          reading["fieldTurns"] = try turns(h)
        }
        if walkNext > 0, let secret = steps[walkNext - 1]["edit-secure-field"] {
          let rows = try turns(h)
          let encoded = try JSONSerialization.data(withJSONObject: rows)
          let captured = String(decoding: encoded, as: UTF8.self)
          let octets = secret.utf8.map(String.init).joined(separator: ",")
          reading["secureCapture"] =
            !rows.isEmpty && !captured.contains(secret) && !captured.contains(octets)
        }
        if walk.count > 0, steps[walk.count - 1]["field-generation"] != nil {
          let previous = walk[walk.count - 1]["turnsBefore"] as! Int
          reading["editTurns"] = Array(try turns(h).dropFirst(previous))
        }
      #endif
      reading["hits"] = Dictionary(
        h.views.values.compactMap { view -> (String, String)? in
          guard let c = view as? UIControl, let name = c.accessibilityLabel, c.window === window
          else { return nil }
          let r = c.convert(c.bounds, to: window)
          var hit = window.hitTest(CGPoint(x: r.midX, y: r.midY), with: nil)
          while let view = hit, !(view is UIControl) { hit = view.superview }
          return (name, hit?.accessibilityLabel ?? "")
        }, uniquingKeysWith: { first, _ in first })
      #if DEVELOPMENT
        if walkNext > 0,
          let size = steps[walkNext - 1]["measure-viewport-outlets"].flatMap(Int.init)
        {
          reading["viewport-work"] = try measureViewportWork(h, size)
        }
        reading["work"] = h.operationWork
        h.operationWork = [:]
      #endif
      #if TABS_ACCEPTANCE
        reading["queries"] = Dictionary(
          uniqueKeysWithValues: h.views.compactMap { id, view -> (String, [String])? in
            guard let label = view as? UILabel,
              ["first", "second", "detail"].contains(label.text ?? "")
            else { return nil }
            return (label.text!, (try? h.observedTexts(id)) ?? [])
          })
      #endif
      if walk.isEmpty && CommandLine.arguments.contains("--paint-references") {
        reading["paintReferences"] = installPaintReferences(in: window)
      }
      if argument("--delay-paint-at").flatMap(Int.init) == walkNext {
        holdPaint(in: window, until: document("\(name).\(walkNext).paint-ready"))
      }
      walk.append(reading)
      if walkNext < steps.count {
        write("\(name).\(walkNext)", controller)
        return true
      }
      return false
    } catch {
      h.refuse("navigation walk: \(error)")
      walk.append(["labels": [], "refusal": h.failure?.text ?? String(describing: error)])
      write("\(name).\(walkNext)", controller)
      return false
    }
  }

  #if DEVELOPMENT
    private func measureViewportWork(_ host: SessionView, _ size: Int) throws -> [String: Any] {
      guard let snapshot = host.snapshot, size == 1 || size == 8 else {
        throw NSError(
          domain: "viewport work needs a presented snapshot and 1 or 8 outlets", code: 1)
      }
      let entryNodes = Set(snapshot.entries.map(\.node))
      let outlets = snapshot.all.filter { !entryNodes.contains($0) }.prefix(size)
      guard outlets.count == size else {
        throw NSError(domain: "viewport work has fewer than \(size) placed nodes", code: 1)
      }
      let navigation = host.navigation
      let work = host.operationWork
      #if ROUTED_PAINT
        let ancestors = host.navigationAncestors
      #endif
      host.navigation = Dictionary(
        uniqueKeysWithValues: outlets.map {
          ($0, UINavigationController(rootViewController: UIViewController()))
        })
      defer {
        for controller in host.navigation.values { controller.view.removeFromSuperview() }
        host.navigation = navigation
        #if ROUTED_PAINT
          host.navigationAncestors = ancestors
        #endif
        host.layoutEntries()
        host.operationWork = work
      }
      host.operationWork = [:]
      let start = CACurrentMediaTime()
      host.layoutEntries()
      return [
        "placed-outlets": host.operationWork["placed-outlets", default: 0],
        "cover-flag-reads": host.operationWork["cover-flag-reads", default: 0],
        "milliseconds": (CACurrentMediaTime() - start) * 1000,
      ]
    }

  #endif
  #if DEVELOPMENT || NATIVE_CALLBACK_ACCEPTANCE || NAV_POP_ACCEPTANCE
    func turns(_ h: SessionView) throws -> [[String: Any]] {
      guard let session = h.session else {
        throw NSError(domain: "walk has no session to inspect", code: 1)
      }
      let bytes = Array(#"{"inspect":true}"#.utf8)
      let response = bytes.withUnsafeBufferPointer { bytes in
        stringBytes { exact_session_drive(session, bytes.baseAddress, bytes.count, $0) }
      }
      let record = try JSONSerialization.jsonObject(with: Data(response.utf8)) as? [String: Any]
      guard let turns = record?["turns"] as? [[String: Any]] else {
        throw NSError(domain: "walk did not read the engine turns", code: 1)
      }
      return turns
    }
  #endif

  #if REPORTS
    private func scrollBeforeChange(_ h: SessionView, _ mode: String, _ checkpoint: Int) throws {
      guard let session = h.session, let snapshot = h.snapshot,
        let scroll = h.views.values.compactMap({ $0 as? UIScrollView }).first,
        let node = snapshot.node(scroll.tag), mainAxis(scroll).maximum > 0
      else {
        throw NSError(domain: "walk has no scrollable target", code: 1)
      }
      walk[checkpoint]["postedBefore"] = h.reports.posted
      #if DEVELOPMENT
        walk[checkpoint]["turnsBefore"] = try turns(h).count
      #endif
      let capture = {
        scroll.setContentOffset(CGPoint(x: 0, y: mainAxis(scroll).maximum), animated: false)
      }
      let inFlight = mode == "in-flight"
      if !inFlight { capture() }
      if mode == "replace" {
        guard let delayed = h.reports.pending[node.node] else {
          throw NSError(domain: "missing scroll report before replacement", code: 1)
        }
        h.remove(node.node)
        guard h.reports.pending[node.node] == nil else {
          throw NSError(domain: "removal retained a pending scroll report", code: 1)
        }
        h.update(node.node)
        // Simulate an already captured callback arriving after retirement.
        h.reports.pending[node.node] = delayed
        guard let replacement = h.views[node.node] as? UIScrollView, replacement !== scroll else {
          throw NSError(domain: "walk did not replace the scroller under its node", code: 1)
        }
        // Keep the old view alive through the flush so the identity check, not deallocation, drops it.
        DispatchQueue.main.asyncAfter(deadline: .now() + .milliseconds(250)) {
          withExtendedLifetime(scroll) {}
        }
      } else {
        guard
          exact_session_resize(
            session, Float(h.viewport.width - 1), Float(h.viewport.height), h.font)
        else {
          throw NSError(domain: h.sessionError(), code: 1)
        }
        h.take()
        guard h.views[node.node] === scroll, snapshot.node(node.node)?.generation == node.generation
        else {
          throw NSError(domain: "walk resize replaced the scroller", code: 1)
        }
      }
      if inFlight {
        guard h.acknowledgement != nil else {
          throw NSError(
            domain: "walk did not leave a publication awaiting acknowledgement", code: 1)
        }
        capture()
        walk[checkpoint]["capturedBeforeAck"] = h.acknowledgement != nil
      }
      guard let captured = h.reports.pending[node.node] else {
        throw NSError(domain: "UIKit did not capture the scroll report", code: 1)
      }
      walk[checkpoint]["scrollRevision"] = captured.target.revision
      walk[checkpoint]["scrollSession"] = captured.session
      walk[checkpoint]["scrollNode"] = captured.target.node
      walk[checkpoint]["scrollGeneration"] = captured.target.generation
      walk[checkpoint]["laterRevision"] = h.snapshot?.header.revision
      #if DEVELOPMENT
        if inFlight && h.seeded("rotation-cancels-scroll-observer") {
          h.reports.cancel()
        }
      #endif
    }

    private func startRotationReport(_ h: SessionView, _ checkpoint: Int) throws {
      guard let scroll = h.views.values.compactMap({ $0 as? UIScrollView }).first,
        let snapshot = h.snapshot, let port = snapshot.node(scroll.tag),
        let edges = h.views.values.compactMap({ ($0 as? UILabel)?.text })
          .first(where: { $0.hasPrefix("Edges: ") })
      else {
        throw NSError(
          domain: "walk needs a published scroller and edge count after rotation", code: 1)
      }
      let axis = mainAxis(scroll)
      var report: [String: Any] = [
        "postedBefore": h.reports.posted,
        "edgesBefore": edges,
        "revision": snapshot.header.revision,
        "session": snapshot.header.session,
        "node": port.node,
        "generation": port.generation,
        "viewport": [h.viewport.width, h.viewport.height],
        "port": [port.width, port.height],
        "scrollBounds": [scroll.bounds.width, scroll.bounds.height],
        "maximum": axis.maximum,
      ]
      #if DEVELOPMENT
        report["turnsBefore"] = try turns(h).count
        #if FIELD
          report["takesBefore"] = h.operationWork["publication-attempt", default: 0]
        #endif
      #endif
      let insets = scroll.adjustedContentInset
      let offset =
        axis.across
        ? CGPoint(x: axis.maximum - insets.left, y: scroll.contentOffset.y)
        : CGPoint(x: scroll.contentOffset.x, y: axis.maximum - insets.top)
      report["started"] = CACurrentMediaTime()
      scroll.setContentOffset(offset, animated: false)
      guard let captured = h.reports.pending[port.node] else {
        throw NSError(domain: "UIKit did not capture the landscape scroll", code: 1)
      }
      report["callbackRevision"] = captured.target.revision
      report["offset"] = mainAxis(scroll).offset
      #if DEVELOPMENT
        if h.seeded("rotation-cancels-scroll-observer"), let observer = h.reports.observer {
          CFRunLoopObserverInvalidate(observer)
        }
      #endif
      walk[checkpoint]["rotationReport"] = report
      // Sample after the report observer's take and before the queued acknowledgement follow-up.
      let witness = CFRunLoopObserverCreateWithHandler(
        nil, CFRunLoopActivity.beforeWaiting.rawValue, false, CFIndex.max
      ) {
        [weak self, weak h] _, _ in
        guard let h else { return }
        self?.walk[checkpoint]["afterFirstTake"] = h.snapshot?.header.revision
        #if DEVELOPMENT
          if h.seeded("scroll-republishes-after-ack"), let session = h.session {
            _ = exact_session_resize(
              session, Float(h.viewport.width - 1), Float(h.viewport.height), h.font)
          }
        #endif
      }
      CFRunLoopAddObserver(CFRunLoopGetMain(), witness, .commonModes)
    }

    private func finishRotationReport(_ h: SessionView, _ checkpoint: Int, _ started: [String: Any])
      throws -> Bool
    {
      let sent = h.reports.posted - (started["postedBefore"] as! Int)
      let elapsed = CACurrentMediaTime() - (started["started"] as! Double)
      guard sent > 0 else {
        if elapsed >= 4 {
          throw NSError(domain: "walk did not post the scroll before the deadline", code: 1)
        }
        return false
      }
      guard h.acknowledgement == nil,
        let firstTake = walk[checkpoint]["afterFirstTake"] as? UInt64
      else {
        if elapsed >= 4 {
          throw NSError(domain: "walk did not present the scroll before the deadline", code: 1)
        }
        return false
      }
      #if FIELD && DEVELOPMENT
        let takes =
          h.operationWork["publication-attempt", default: 0] - (started["takesBefore"] as! Int)
        if firstTake > (started["revision"] as! UInt64), takes < 2 {
          if elapsed >= 4 {
            throw NSError(domain: "walk did not run the acknowledgement follow-up", code: 1)
          }
          return false
        }
      #endif
      guard let scroll = h.views[started["node"] as! UInt32] as? UIScrollView else {
        throw NSError(domain: "walk lost the scroller after posting its offset", code: 1)
      }
      var report = started
      report["sent"] = sent
      report["after"] = h.snapshot?.header.revision
      report["settledOffset"] = mainAxis(scroll).offset
      report["milliseconds"] = elapsed * 1000
      #if VECTORS
        report["vectors"] =
          h.views.values.compactMap { $0 as? SceneVectorView }
          .filter { $0.window != nil && !$0.isHidden && $0.vector != nil }.count
      #else
        report["vectors"] = 0
      #endif
      #if DEVELOPMENT
        walk[checkpoint]["rotationTurns"] = Array(
          try turns(h).dropFirst(started["turnsBefore"] as! Int))
        #if FIELD
          report["takes"] = takes
        #endif
      #endif
      walk[checkpoint]["rotationReport"] = report
      return true
    }
  #endif

  private func holdPaint(in window: UIWindow, until permit: URL) {
    let cover = CALayer()
    cover.frame = window.bounds
    cover.backgroundColor = UIColor.magenta.cgColor
    cover.zPosition = 2
    window.layer.addSublayer(cover)
    _ = Timer.scheduledTimer(withTimeInterval: 0.075, repeats: true) { timer in
      guard FileManager.default.fileExists(atPath: permit.path) else { return }
      cover.removeFromSuperlayer()
      timer.invalidate()
    }
  }

  private func installPaintReferences(in window: UIWindow) -> [[Double]] {
    let points = [CGPoint(x: 16, y: 220), CGPoint(x: 40, y: 220)]
    CATransaction.begin()
    CATransaction.setDisableActions(true)
    defer { CATransaction.commit() }
    for (point, colour) in zip(points, [UIColor.black, .white]) {
      let swatch = CALayer()
      swatch.frame = CGRect(x: point.x - 6, y: point.y - 6, width: 12, height: 12)
      swatch.backgroundColor = colour.cgColor
      swatch.zPosition = 1
      window.layer.addSublayer(swatch)
    }
    if argument("--applier-seed") == "holds-launch-dissolve" {
      let launch = CALayer()
      launch.frame = window.bounds
      launch.backgroundColor =
        UIColor.systemBackground
        .resolvedColor(with: window.traitCollection).cgColor
      launch.opacity = 0.02
      launch.zPosition = 2
      window.layer.addSublayer(launch)
    }
    return points.map { [Double($0.x), Double($0.y)] }
  }

  #if NAV_POP_ACCEPTANCE
    private func deliverRetiredPop(_ h: SessionView) throws -> [String: Any] {
      guard let retired = retiredNavigation, let snapshot = h.snapshot,
        h.navigation.count == 1, let live = h.navigation.values.first, live !== retired,
        let previous = live.viewControllers.dropLast().last, live.topViewController !== previous
      else {
        throw NSError(
          domain: "the tab switch must retire the outlet and present a previous entry", code: 1)
      }
      let turnsBefore = try turns(h).count
      let start = CACurrentMediaTime()
      let revisionBefore = snapshot.header.revision
      #if DEVELOPMENT
        let postsBefore = h.navigationTrace.count
      #endif
      #if BACK_GUARDS
        // UIKit announces a destination before it reports it shown, and a guarded
        // controller posts Back only for the destination it announced.
        h.navigationController(retired, willShow: previous, animated: true)
      #endif
      h.navigationController(retired, didShow: previous, animated: true)
      var sample: [String: Any] = [
        "turnsBefore": turnsBefore, "revisionBefore": revisionBefore,
        "milliseconds": (CACurrentMediaTime() - start) * 1000,
      ]
      #if DEVELOPMENT
        sample["posts"] = h.navigationTrace.count - postsBefore
      #endif
      return sample
    }
  #endif

  private func drive(
    _ step: [String: String], _ controller: ScreenController, _ h: SessionView, _ window: UIWindow
  ) throws {
    #if NAV_POP_ACCEPTANCE
      if step["remember-navigation"] != nil {
        guard h.navigation.count == 1, let nav = h.navigation.values.first,
          nav.viewControllers.count == 2
        else {
          throw NSError(domain: "retired pop needs one outlet with a previous entry", code: 1)
        }
        retiredNavigation = nav
      }
      if step["retired-pop"] != nil {
        walk[walk.count - 1]["retiredPop"] = try deliverRetiredPop(h)
      }
    #endif
    #if NATIVE_CALLBACK_ACCEPTANCE || NAV_POP_ACCEPTANCE
      if step["record-native-turns"] != nil {
        walk[walk.count - 1]["nativeTurnsBefore"] = try turns(h).count
      }
    #endif
    #if NATIVE_CALLBACK_ACCEPTANCE
      if let step = step["native-request-setup"] { try prepareNativeRequest(h, step) }
      if let name = step["native-capture"] {
        let fixture = try NativeCallbackFixture.named(name)
        let previous = try fixture.target(h)
        let retired = SessionView(
          frame: h.frame, identity: h.identity, openAtCreation: name != "back")
        defer { retired.dispose() }
        if name == "back" { retired.open("/detail") } else { retired.take() }
        nativeCallbackCapture = (previous, try fixture.target(retired))
      }
      if let name = step["native-callback"] {
        guard let capture = nativeCallbackCapture else {
          throw NSError(domain: "native callback comparison needs a captured publication", code: 1)
        }
        walk[walk.count - 1]["nativeCallbacks"] = try checkNativeCallback(
          h, name, capture.shown, capture.retired)
      }
      if let mode = step["native-request-ui"], let capture = nativeCallbackCapture {
        walk[walk.count - 1]["nativeRequest"] = try startNativeRequest(h, capture.shown, mode: mode)
      }
      if step["native-abort"] != nil {
        walk[walk.count - 1]["nativeAbort"] = try checkNativeAbort(h)
      }
      if let name = step["alert-action"] {
        guard let snapshot = h.snapshot,
          let id = snapshot.all.first(where: { snapshot.name($0) == name })
        else {
          throw NSError(domain: "walk alert action absent: \(name)", code: 1)
        }
        walk[walk.count - 1]["nativeTurnsBefore"] = try turns(h).count
        let checkpoint = walk.count - 1
        let deliver: AlertDelivery?
        if let count = step["alert-queue-fill"].flatMap(Int.init) {
          deliver = { target, close in
            self.walk[checkpoint]["alertQueueFill"] = self.fillAlertQueue(h, count: count)
            let queued = h.dialogues.deliverAlert(target, then: close)
            self.walk[checkpoint]["alertActivateQueued"] = queued
            self.walk[checkpoint]["alertPostError"] = h.failure?.text ?? ""
            return queued
          }
        } else if step["alert-replace-action"] != nil {
          deliver = { target, close in
            let step = self.replaceAlertAction(h, target: target, close: close)
            self.walk[checkpoint]["alertReplacement"] = step
            return step["activateQueued"] as? Bool == true
          }
        } else {
          deliver =
            h.seeded("alert-skips-close")
            ? { target, _ in h.nativeInput(target, .activate) } : nil
        }
        guard try h.dialogues.press(id, deliver: deliver) else {
          throw NSError(domain: "walk alert action was not presented: \(name)", code: 1)
        }
      }
    #endif
    if let url = step["open"] { controller.open(url) }
    if step["back"] != nil {
      guard let nav = h.navigation.values.first, let entering = nav.viewControllers.dropLast().last
      else {
        throw NSError(domain: "walk Back requires two entries", code: 1)
      }
      walk[walk.count - 1]["enteringBacking"] = entering.view.backgroundColor?.cgColor.alpha ?? -1
      nav.popViewController(animated: true)
    }
    if let style = step["appearance"] {
      window.overrideUserInterfaceStyle = style == "dark" ? .dark : .light
    }
    if let offset = step["scroll"].flatMap(Double.init),
      let scroll = h.views.values.compactMap({ $0 as? UIScrollView }).first
    {
      scroll.setContentOffset(CGPoint(x: 0, y: offset), animated: false)
    }
    #if REPORTS
      if let batch = step["scroll-batch"] {
        let scrolls = h.views.values.compactMap { $0 as? UIScrollView }.sorted { $0.tag < $1.tag }
        guard scrolls.count == 2, scrolls.allSatisfy({ mainAxis($0).maximum > 0 }) else {
          throw NSError(domain: "walk needs two scrollable lists", code: 1)
        }
        walk[walk.count - 1]["postedBefore"] = h.reports.posted
        var reporting = scrolls[...]
        if batch == "queued" {
          let controls = h.views.values.compactMap { $0 as? UIControl }
          guard let button = controls.first(where: { $0.accessibilityLabel == "Remove" }),
            let snapshot = h.snapshot, let node = snapshot.node(button.tag), let session = h.session
          else {
            throw NSError(domain: "walk needs the presented Remove action", code: 1)
          }
          var target = ExactSceneTarget(
            revision: snapshot.header.revision, node: node.node, generation: node.generation)
          #if CAPTURED_SHOWN
            guard let shown = snapshot.shown(target) else {
              throw NSError(domain: "missing shown identity", code: 1)
            }
            var queued = false
            guard exact_session_press(session, &target, shown.authority.raw, &queued), queued
            else { throw NSError(domain: h.sessionError(), code: 1) }
          #elseif !CAPTURED_SESSION
            guard exact_session_press(session, &target) else {
              throw NSError(domain: h.sessionError(), code: 1)
            }
          #else
            throw NSError(domain: "this product has no shown press receiver", code: 1)
          #endif
          reporting = reporting.dropFirst()
        }
        for scroll in reporting {
          scroll.setContentOffset(CGPoint(x: 0, y: mainAxis(scroll).maximum), animated: false)
        }
      }
      if let identity = step["scroll-identity"] {
        try scrollBeforeChange(h, identity, walk.count - 1)
      }
      if step["rotate"] != nil {
        guard let scene = window.windowScene else {
          throw NSError(domain: "walk cannot rotate without a window scene", code: 1)
        }
        let checkpoint = walk.count - 1
        walk[checkpoint]["portraitViewport"] = [h.viewport.width, h.viewport.height]
        walk[checkpoint]["portraitRevision"] = h.snapshot?.header.revision
        scene.requestGeometryUpdate(.iOS(interfaceOrientations: .landscapeRight)) { error in
          self.walk[checkpoint]["rotationError"] = error.localizedDescription
        }
      }
    #endif
    #if DEVELOPMENT && FIELD_CHANGE && CAPTURED_SHOWN
      if step["drop-draft-capture"] != nil {
        guard let field = editField(h), field.isFirstResponder,
          let draft = h.changeDrafts.removeValue(forKey: UInt32(clamping: field.tag)),
          let shown = draft.owner, let text = field.text,
          h.deliverText(shown, text, capture: FieldCapture())
        else { throw NSError(domain: "the seed needs one held draft to post", code: 1) }
      }
      if step["resample-held-capture"] != nil {
        guard let field = editField(h), field.isSecureTextEntry else {
          throw NSError(domain: "the Return seed needs a secure editor", code: 1)
        }
        let id = UInt32(clamping: field.tag)
        guard let draft = h.changeDrafts[id], draft.owner != nil, !draft.capture.isSecure else {
          throw NSError(domain: "the Return seed needs an ordinary draft", code: 1)
        }
        h.changeDrafts[id]?.capture = draft.capture.extending(field)
      }
    #endif
    if let name = step["focus"] {
      guard
        let field = h.views.values.compactMap({ $0 as? UITextField }).first(where: {
          $0.accessibilityLabel == name
        }),
        field.becomeFirstResponder()
      else { throw NSError(domain: "walk cannot focus \(name)", code: 1) }
    }
    #if CLOCK
      func wakeClock() {
        #if CAPTURED_CLOCK
          if let arm = h.wake.arm { h.wake.fire(h, arm, now: hostNow() + 60_000) }
        #else
          guard let session = h.session else { return }
          if !exact_session_wake(session, hostNow() + 60_000) { h.refuse(h.sessionError()) }
          h.take()
        #endif
      }
      if step["wake-before-edit"] != nil { wakeClock() }
    #endif
    #if NATIVE_HINTS && CAPTURED_SESSION && !CAPTURED_SHOWN
      if step["fill"].flatMap(Int.init) != nil {
        throw NSError(domain: "queue fill needs a shown native input receiver", code: 1)
      }
    #elseif NATIVE_HINTS
      if let count = step["fill"].flatMap(Int.init) {
        let useLabel = h.seeded("field-fills-label")
        guard
          let control = h.views.values.first(where: {
            $0.accessibilityLabel == "Fill queue" && (useLabel ? $0 is UILabel : $0 is UIButton)
          }),
          let snapshot = h.snapshot, let node = snapshot.node(control.tag), let session = h.session
        else {
          throw NSError(domain: "queue fill control is absent", code: 1)
        }
        var target = ExactSceneTarget(
          revision: snapshot.header.revision, node: node.node, generation: node.generation)
        for _ in 0..<count {
          guard postActivation(h, session, &target) else {
            throw NSError(domain: h.sessionError(), code: 1)
          }
          #if CAPTURED_SHOWN || CANVAS_FIELD_EVENTS
            h.runPosted(shown: true)
          #else
            h.runPosted()
          #endif
        }
        walk[walk.count - 1]["fillTarget"] = [
          "accepted": count, "button": control is UIButton, "node": node.node,
        ]
      }
    #endif
    #if FIELD && IMAGES && CAPTURED_SHOWN && !CANVAS
      if let turn = step["image-field-turn"] {
        guard let edit = editField(h), let session = h.session, let snapshot = h.snapshot,
          let node = snapshot.node(edit.tag), let shown = snapshot.authority,
          h.acknowledgement == nil
        else {
          throw NSError(domain: "image field needs an acknowledged target", code: 1)
        }
        if turn == "post" {
          var target = ExactSceneTarget(
            revision: snapshot.header.revision, node: node.node, generation: node.generation)
          for text in ["a", "ab"] {
            edit.text = text
            h.dirtyFields[node.node] = text
            var queued = false
            let accepted = Array(text.utf8).withUnsafeBufferPointer {
              exact_session_text(session, &target, shown.raw, $0.baseAddress, $0.count, &queued)
            }
            guard accepted && queued else {
              throw NSError(domain: "image field text did not queue", code: 1)
            }
          }
        }
        var ran = false
        guard exact_session_run_shown(session, &ran) && ran else {
          throw NSError(domain: "image field text did not run", code: 1)
        }
        h.take()
        walk[walk.count - 1]["imageFieldTurn"] = [
          "queued": exact_session_field_edit_queued(session, node.node, node.generation),
          "editor": edit.text ?? "",
        ]
      }
    #endif
    #if FIELD
      if step["probe-field-writes"] != nil {
        guard let field = editField(h) else {
          throw NSError(domain: "field write probe needs a mounted editor", code: 1)
        }
        _ = FieldWriteProbe(field)
      }
      if let edit = editField(h, named: step["editor"] ?? "Edit") {
        if step["secure-editor-trait"] != nil {
          let action = #selector(SessionView.edit(_:))
          edit.removeTarget(h, action: action, for: .editingChanged)
          edit.isSecureTextEntry = true
          edit.addTarget(h, action: action, for: .editingChanged)
        }
        if let text = step["append-text"], let probe = FieldWriteProbe.attached(to: edit) {
          guard edit.isFirstResponder || edit.becomeFirstResponder() else {
            throw NSError(domain: "echo walk needs a focused editor", code: 1)
          }
          let action = #selector(SessionView.edit(_:))
          edit.removeTarget(h, action: action, for: .editingChanged)
          edit.insertText(text)
          edit.addTarget(h, action: action, for: .editingChanged)
          edit.sendActions(for: .editingChanged)
          if let held = step["type-before-answer"] {
            let checkpoint = walk.count - 1
            edit.removeTarget(h, action: action, for: .editingChanged)
            edit.insertText(held)
            edit.addTarget(h, action: action, for: .editingChanged)
            if step["deliver-held"] != nil { edit.sendActions(for: .editingChanged) }
            if step["refocus-before-answer"] != nil {
              guard edit.resignFirstResponder(), edit.becomeFirstResponder() else {
                throw NSError(domain: "echo walk could not refocus the editor", code: 1)
              }
              edit.selectedTextRange = edit.textRange(
                from: edit.endOfDocument, to: edit.endOfDocument)
            }
            walk[checkpoint]["beforeEcho"] = edit.text
            walk[checkpoint]["postedBeforeEcho"] = h.postedRuns
            DispatchQueue.main.async {
              self.walk[checkpoint]["firstAnswerEditor"] = edit.text
              self.walk[checkpoint]["firstAnswerModel"] = h.views.values.compactMap {
                ($0 as? UILabel)?.text
              }
              .first { $0.hasPrefix("Model:") }
            }
          }
          if step["blur-before-answer"] != nil && !edit.resignFirstResponder() {
            throw NSError(domain: "echo walk could not blur the editor", code: 1)
          }
          probe.writes = 0
          if let route = step["leave-before-answer"] { controller.open(route) }
        }
        if let value = step["field-generation"] {
          #if DEVELOPMENT
            walk[walk.count - 1]["turnsBefore"] = try turns(h).count
          #endif
          edit.text = value
          edit.sendActions(for: .editingChanged)
        }
        if let values = step["edits"] {
          for value in values.split(separator: ",") {
            edit.text = String(value)
            edit.sendActions(for: .editingChanged)
          }
        }
        if let value = step["buffer-before-ack"] {
          let checkpoint = walk.count - 1
          DispatchQueue.main.async {
            self.walk[checkpoint]["ackBeforeBuffer"] = h.acknowledgement != nil
            self.walk[checkpoint]["textBeforeBuffer"] = edit.text
            self.walk[checkpoint]["modelBeforeBuffer"] = h.views.values.compactMap {
              ($0 as? UILabel)?.text
            }
            .first { $0.hasPrefix("Model:") }
            edit.text = value
          }
        }
        if let count = step["animated-edits"].flatMap(Int.init),
          let nav = h.navigation.values.first
        {
          let frame = h.frame
          _ = h.resize(frame.insetBy(dx: 1, dy: 0))
          let fade = CABasicAnimation(keyPath: "opacity")
          fade.fromValue = 0.4
          fade.toValue = 1
          fade.duration = 1
          nav.navigationBar.layer.add(fade, forKey: "field-bar-test")
          let checkpoint = walk.count - 1
          for index in 1...count {
            DispatchQueue.main.asyncAfter(deadline: .now() + .milliseconds(50 + index * 25)) {
              if h.acknowledgement != nil && h.barsMoving() {
                let moving = self.walk[checkpoint]["editsDuringBar"] as? Int ?? 0
                self.walk[checkpoint]["editsDuringBar"] = moving + 1
              }
              edit.text = "Moving \(index)"
              edit.sendActions(for: .editingChanged)
              if h.failure?.text?.contains("QueueFull") == true {
                self.walk[checkpoint]["barRefusal"] = h.failure?.text
              }
            }
          }
        }
        if let value = step["candidate"] {
          let action = #selector(SessionView.edit(_:))
          edit.removeTarget(h, action: action, for: .editingChanged)
          edit.setMarkedText(value, selectedRange: NSRange(location: 1, length: 0))
          edit.unmarkText()
          edit.selectedTextRange = edit.textRange(from: edit.endOfDocument, to: edit.endOfDocument)
          edit.addTarget(h, action: action, for: .editingChanged)
          edit.sendActions(for: .editingChanged)
        }
        if let value = step["edit"] {
          guard edit.isFirstResponder || edit.becomeFirstResponder() else {
            throw NSError(domain: "walk cannot become first responder for an edit", code: 1)
          }
          if let replacement = step["rewrite-reference"] {
            let reference = UITextField(frame: edit.frame)
            reference.text = value
            reference.selectedTextRange = reference.textRange(
              from: reference.endOfDocument, to: reference.endOfDocument)
            reference.text = replacement
            walk[walk.count - 1]["rewriteSelection"] = selection(reference)
          }
          edit.text = value
          edit.selectedTextRange = edit.textRange(from: edit.endOfDocument, to: edit.endOfDocument)
          edit.sendActions(for: .editingChanged)
          if step["completion-seed"] == "each-edit" { h.fieldCompletion(edit, .end) }
          if step["complete-before-ack"] != nil || step["return-before-ack"] != nil {
            let checkpoint = walk.count - 1
            DispatchQueue.main.async {
              if h.acknowledgement != nil {
                self.walk[checkpoint]["completionInFlight"] = h.snapshot?.header.revision
              }
              if let next = step["edit-before-ack"], let ack = h.acknowledgement {
                let loop = CFRunLoopGetMain()
                CFRunLoopRemoveObserver(loop, ack, .commonModes)
                if step["return-before-ack"] != nil {
                  self.walk[checkpoint]["returnBeforeAck"] =
                    edit.delegate?.textFieldShouldReturn?(edit) == false
                }
                edit.text = next
                edit.sendActions(for: .editingChanged)
                self.completeField(edit, h, seed: nil)
                DispatchQueue.main.async {
                  self.walk[checkpoint]["secondEditRanBeforeAck"] =
                    h.acknowledgement != nil && h.postedRuns == 0
                  CFRunLoopAddObserver(loop, ack, .commonModes)
                }
                return
              }
              self.completeField(edit, h, seed: step["completion-seed"])
              if step["refocus-before-ack"] != nil {
                self.walk[checkpoint]["refocusedBeforeAck"] =
                  !edit.isFirstResponder && edit.becomeFirstResponder() && h.acknowledgement != nil
              }
            }
          }
          if step["fill"].flatMap(Int.init) != nil {
            let checkpoint = walk.count - 1
            walk[checkpoint]["afterRefusedEdit"] = edit.text
            walk[checkpoint]["editRefusal"] = h.failure?.text
          }
        }
        if let value = step["compose"] ?? step["compose-undelivered"] {
          guard edit.becomeFirstResponder() else {
            throw NSError(domain: "walk cannot compose", code: 1)
          }
          if step["continue-readonly"] != nil {
            guard let node = h.snapshot?.node(edit.tag), node.flags & SceneFlag.fieldReadonly != 0,
              edit.markedTextRange != nil,
              edit.delegate?.textField?(
                edit, shouldChangeCharactersIn: NSRange(location: 0, length: 0),
                replacementString: value) == true
            else { throw NSError(domain: "UIKit must permit the marked readonly edit", code: 1) }
          }
          let action = #selector(SessionView.edit(_:))
          if step["compose-undelivered"] != nil {
            edit.removeTarget(h, action: action, for: .editingChanged)
          }
          if step["replace-composition"] != nil {
            edit.selectedTextRange = edit.textRange(
              from: edit.beginningOfDocument, to: edit.endOfDocument)
          }
          edit.setMarkedText(value, selectedRange: NSRange(location: 1, length: 0))
          if step["compose-undelivered"] != nil {
            edit.addTarget(h, action: action, for: .editingChanged)
          }
        }
        if step["deliver-marked"] != nil { edit.sendActions(for: .editingChanged) }
        if step["drop-composition-capture"] != nil {
          let id = UInt32(clamping: edit.tag)
          guard h.compositionCapture(id, extending: FieldCapture()).isSecure else {
            throw NSError(domain: "the seed needs a secure composition to post", code: 1)
          }
          h.clearCompositionCapture(id)
        }
        if step["unmark"] != nil || step["commit-marked"] != nil {
          // Ending composition need not deliver another edit.
          let action = #selector(SessionView.edit(_:))
          edit.removeTarget(h, action: action, for: .editingChanged)
          edit.unmarkText()
          edit.addTarget(h, action: action, for: .editingChanged)
          if step["reconcile-selection"] != nil {
            edit.delegate?.textFieldDidChangeSelection?(edit)
          }
          if step["commit-marked"] != nil {
            let id = UInt32(clamping: edit.tag)
            let restore = step["restore-completion-capture"] != nil
            let held =
              restore ? h.compositionCapture(id, extending: FieldCapture()) : FieldCapture()
            walk[walk.count - 1]["committedBuffer"] = edit.text
            edit.sendActions(for: .editingChanged)
            if let fresh = step["fresh-edit-after-completion"] {
              walk[walk.count - 1]["reconciliationPending"] = h.composingFields[id] != nil
              if restore {
                guard held.isSecure, h.composingFields[id] != nil,
                  !h.compositionCapture(id, extending: FieldCapture()).isSecure
                else {
                  throw NSError(domain: "the seed needs a consumed completion capture", code: 1)
                }
                h.retainCompositionCapture(id, held)
              }
              edit.text = fresh
              edit.sendActions(for: .editingChanged)
            }
          }
        }
        if let value = step["undelivered"] {
          guard edit.markedTextRange == nil else {
            throw NSError(domain: "walk edit has marked text", code: 1)
          }
          edit.text = value
        }
        if step["complete-field"] != nil { completeField(edit, h, seed: step["completion-seed"]) }
      }
      if let secret = step["edit-secure-field"] {
        guard
          let field = h.views.values.compactMap({ $0 as? UITextField })
            .first(where: { $0.accessibilityLabel == "Secret" }),
          field.isSecureTextEntry, field.becomeFirstResponder()
        else {
          throw NSError(domain: "capture walk needs a focused secure field", code: 1)
        }
        field.text = secret
        field.sendActions(for: .editingChanged)
      }
      if let name = step["keyboard-return"] { try walkFieldReturn(name, step, h) }
    #endif
    #if CLOCK
      if step["wake"] != nil { wakeClock() }
    #endif
    #if ALERTS
      if let name = step["show-dialog"] {
        guard let snapshot = h.snapshot,
          let id = h.dialogues.controllers.keys.first(where: { snapshot.name($0) == name })
        else {
          throw NSError(domain: "walk dialog absent: \(name)", code: 1)
        }
        h.dialogues.show(id)
      }
      if let attempt = step["dismiss-sheet"] {
        guard let sheet = h.dialogues.owner(), let presenter = sheet.presentingViewController,
          let presentation = sheet.presentationController, let session = h.session
        else {
          throw NSError(domain: "dismissal walk needs a presented session sheet", code: 1)
        }
        let checkpoint = walk.count - 1
        let previous = h.dialogues.request
        h.dialogues.presentationControllerDidAttemptToDismiss(presentation)
        walk[checkpoint]["dismissalPosted"] =
          h.dialogues.request == previous ? 0 : h.dialogues.request
        if attempt == "retire" {
          let visit = UInt32(clamping: presenter.view.tag)
          let viewport = h.viewport
          guard h.dialogues.controllers[visit] === presenter else {
            throw NSError(
              domain: "dismissal walk needs a visit presenter below the session sheet", code: 1)
          }
          h.open("/second")
          walk[checkpoint]["visitRetired"] = h.dialogues.controllers[visit] == nil
          _ = h.resize(h.frame.insetBy(dx: 12, dy: 0))
          walk[checkpoint]["dismissalResized"] = h.viewport != viewport
          var decision = ExactSceneNativeDecision()
          if exact_session_native_decision(session, &decision) {
            walk[checkpoint]["decisionAtResize"] = decision.request
          }
        }
      }
    #endif
    #if ALERTS
      if let source = step["replace-dialog-generation"] {
        guard let held = h.snapshot, let owner = h.dialogues.owner(),
          owner.presentingViewController != nil, let node = held.node(owner.view.tag),
          var fixture = try JSONSerialization.jsonObject(with: Data(source.utf8)) as? [String: Any]
        else {
          throw NSError(domain: "generation check needs a presented dialog", code: 1)
        }
        let header = held.header
        fixture["header"] = [
          "session": header.session, "revision": header.revision + 1, "base": 0,
          "schema": header.schema, "generation": header.generation, "whole": 1,
          "tables": header.tables, "roots": 1,
        ]
        fixture["nodes"] = [
          [
            "node": node.node, "generation": node.generation + 1, "kind": node.kind,
            "flags": node.flags, "x": node.x, "y": node.y, "width": node.width,
            "height": node.height, "children_offset": 1, "children_count": 0,
          ]
        ]
        fixture["children"] = [node.node]
        let data = try JSONSerialization.data(withJSONObject: fixture)
        guard
          let raw = data.withUnsafeBytes({ b in
            exact_revision_fixture(b.bindMemory(to: UInt8.self).baseAddress, b.count)
          })
        else {
          throw NSError(domain: "replacement generation fixture did not decode", code: 1)
        }
        let replacement = Snapshot()
        try replacement.apply(Revision(raw))
        guard replacement.node(node.node)?.generation == node.generation + 1 else {
          throw NSError(domain: "replacement generation did not apply", code: 1)
        }
        #if CAPTURED_SHOWN
          replacement.authority = held.authority
        #endif
        h.snapshot = replacement
        h.dialogues.close(node.node)
        h.snapshot = held
      }
    #endif
    #if FIELD && ALERTS
      if step["retire"] != nil || step["reopen-sheet"] != nil {
        try retireVisitSheet(reopen: step["reopen-sheet"], h)
      }
    #endif
    #if FIELD
      if step["dispose-secure-field"] != nil {
        guard let field = editField(h), field.isSecureTextEntry else {
          throw NSError(domain: "dispose check needs a mounted secure field", code: 1)
        }
        field.text = "Pending"
        field.sendActions(for: .editingChanged)
        h.dispose()
        walk[walk.count - 1]["disposedField"] =
          h.session == nil && (field.text ?? "").isEmpty
      }
    #endif
    if let name = step["press"] {
      guard
        let c = h.views.values.compactMap({ $0 as? UIControl }).first(where: {
          $0.accessibilityLabel == name
        })
      else { throw NSError(domain: "walk control absent: \(name)", code: 1) }
      let r = c.convert(c.bounds, to: window)
      guard window.hitTest(CGPoint(x: r.midX, y: r.midY), with: nil) === c else {
        throw NSError(domain: "walk control covered: \(name)", code: 1)
      }
      c.sendActions(for: .touchUpInside)
      #if FIELD
        if let waiting = step["press-before-ack"] {
          guard
            let button = h.views.values.compactMap({ $0 as? UIControl }).first(where: {
              $0.accessibilityLabel == waiting
            }), let editor = editField(h), editor.isFirstResponder
          else {
            throw NSError(
              domain: "the waiting publication needs a button and focused editor", code: 1)
          }
          let checkpoint = walk.count - 1
          DispatchQueue.main.async {
            guard let ack = h.acknowledgement else { return }
            let loop = CFRunLoopGetMain()
            CFRunLoopRemoveObserver(loop, ack, .commonModes)
            self.walk[checkpoint]["pressHeldRevision"] = h.snapshot?.header.revision
            let returns = step["return-before-waiting-press"] != nil
            if returns {
              self.walk[checkpoint]["returnBeforeWaitingPress"] =
                editor.delegate?.textFieldShouldReturn?(editor) == false
            }
            button.sendActions(for: .touchUpInside)
            if !returns { self.completeField(editor, h, seed: nil) }
            DispatchQueue.main.async {
              self.walk[checkpoint]["pressRanBeforeAck"] =
                h.acknowledgement != nil && h.postedRuns == 0
              CFRunLoopAddObserver(loop, ack, .commonModes)
            }
          }
        }
      #endif
    }
  }
  #if NATIVE_HINTS && (!CAPTURED_SESSION || CAPTURED_SHOWN)
    private func postActivation(
      _ h: SessionView, _ session: UnsafeMutableRawPointer, _ target: inout ExactSceneTarget
    ) -> Bool {
      #if CAPTURED_SHOWN || CANVAS_FIELD_EVENTS
        guard let authority = h.snapshot?.authority else { return false }
        var queued = false
        #if CANVAS_FIELD_EVENTS
          return exact_canvas_post_native(
            session, &target, authority.raw, SceneNativeEvent.activate.rawValue, 0, nil, 0, &queued)
            && queued
        #else
          return exact_session_native(
            session, &target, authority.raw, SceneNativeEvent.activate.rawValue, 0, nil, 0, &queued)
            && queued
        #endif
      #else
        var empty: UInt8 = 0
        return exact_session_native(
          session, &target, SceneNativeEvent.activate.rawValue, 0, &empty, 0)
      #endif
    }
  #endif
  #if FIELD && ALERTS
    private func retireVisitSheet(reopen draft: String?, _ h: SessionView) throws {
      guard let session = h.session, let snapshot = h.snapshot, let field = editField(h),
        let node = snapshot.node(field.tag), let sheet = h.dialogues.owner(),
        sheet.presentingViewController != nil, let dialog = snapshot.node(sheet.view.tag)
      else {
        throw NSError(domain: "reopen check needs a presented sheet with a draft", code: 1)
      }
      var target = ExactSceneTarget(
        revision: snapshot.header.revision, node: node.node, generation: node.generation)
      for _ in 0..<16 {
        guard postActivation(h, session, &target) else {
          throw NSError(domain: h.sessionError(), code: 1)
        }
      }
      // Hold the real queue until the tab switch, or until the sheet is presented again.
      let checkpoint = walk.count - 1
      walk[checkpoint]["fullAtRetirement"] =
        !postActivation(h, session, &target) && h.sessionError().contains("QueueFull")
      h.open("/second")
      walk[checkpoint]["retirementRefusal"] = h.failure?.text
      guard draft != nil else {
        for _ in 0..<16 { h.runPosted() }
        return
      }
      DispatchQueue.main.asyncAfter(deadline: .now() + .milliseconds(400)) {
        h.open("/")
        self.walk[checkpoint]["sameSheet"] =
          h.snapshot?.node(dialog.node)?.generation == dialog.generation
        var probe = ExactSceneTarget(
          revision: snapshot.header.revision, node: node.node, generation: node.generation)
        self.walk[checkpoint]["fullAtReopen"] =
          !self.postActivation(h, session, &probe) && h.sessionError().contains("QueueFull")
        h.dialogues.show(dialog.node)
        self.walk[checkpoint]["reopened"] =
          h.dialogues.controllers[dialog.node]?.presentingViewController != nil
        for _ in 0..<16 { h.runPosted() }
        #if DEVELOPMENT
          if h.seeded("dialog-retries-refused-retirement") {
            if let retired = snapshot.nativeTarget(dialog.node) {
              DispatchQueue.main.async { h.nativeInput(retired, .close) }
            }
          }
        #endif
      }
    }
  #endif
  #if FIELD
    private func completeField(_ field: UITextField, _ host: SessionView, seed: String?) {
      if seed == "omit" {
        field.removeTarget(host, action: nil, for: .editingDidEnd)
      }
      #if FIELD_CHANGE && (CAPTURED_SHOWN || CANVAS_FIELD_EVENTS)
        if seed == "capture" {
          let id = UInt32(clamping: field.tag)
          let hadCapture = host.changeDrafts[id]?.capture.isSecure == true
          walk[walk.count - 1]["completionCaptureSeed"] = hadCapture && !field.isSecureTextEntry
          host.changeDrafts[id]?.capture = FieldCapture()
        }
      #endif
      field.resignFirstResponder()
    }
    private func editField(_ host: SessionView, named label: String = "Edit") -> UITextField? {
      host.views.values.first { $0.accessibilityLabel == label } as? UITextField
    }
    private func selection(_ field: UITextField) -> [Int] {
      guard let range = field.selectedTextRange else { return [] }
      return [
        field.offset(from: field.beginningOfDocument, to: range.start),
        field.offset(from: field.beginningOfDocument, to: range.end),
      ]
    }
  #endif
}

#if NAV_POP_ACCEPTANCE
  private final class RetiredNavigationBox {
    var controller: UINavigationController?
  }

  extension FrameObserver {
    var retiredNavigation: UINavigationController? {
      get {
        acceptanceObject(RetiredNavigationBox.self, create: RetiredNavigationBox.init).controller
      }
      set {
        acceptanceObject(RetiredNavigationBox.self, create: RetiredNavigationBox.init).controller =
          newValue
      }
    }
  }
#endif
