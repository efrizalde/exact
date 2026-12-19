import CryptoKit
import Darwin
import UIKit

final class OpenPresentation {
  enum End {
    case presented
    case refused(String)
  }
  private(set) var end: End?
  var attempts = 0
  func finish(_ result: End) {
    if end == nil { end = result }
  }
}

/// Sizes the opening scene before `exact_session_open`: routed plans probe a navigation controller's
/// safe area so the first layout matches the mounted navigation bar, while flat plans use bounds.
func sizeOpeningScene(_ host: SessionView) throws {
  var size = host.bounds.size
  if try loadBundledPlan().withUnsafeBytes({
    exact_host_routes($0.bindMemory(to: UInt8.self).baseAddress, $0.count)
  }) {
    let probe = UINavigationController(rootViewController: UIViewController())
    if let owner = host.window?.rootViewController {
      owner.addChild(probe)
      host.addSubview(probe.view)
      probe.view.frame = host.bounds
      probe.didMove(toParent: owner)
      probe.view.layoutIfNeeded()
    }
    size = probe.topViewController!.view.safeAreaLayoutGuide.layoutFrame.size
    probe.willMove(toParent: nil)
    probe.view.removeFromSuperview()
    probe.removeFromParent()
  }
  host.viewport = size
  guard let session = host.session,
    exact_session_resize(session, Float(size.width), Float(size.height), host.font)
  else { throw NSError(domain: host.sessionError(), code: 1) }
}

extension SessionView {
  /// Interactive human launch on the prebuilt resident host (LLP 1199 D3): sizes the opening
  /// scene, opens the location, enables host presentation, lends the live wall clock after open,
  /// and presents the first frame.
  func openInteractive(_ location: String) {
    guard let session = session else { return }
    do { try sizeOpeningScene(self) } catch {
      refuse(String(describing: error))
      return
    }
    let bytes = Array(location.utf8)
    guard bytes.withUnsafeBufferPointer({ exact_session_open(session, $0.baseAddress, $0.count) })
    else {
      refuse(sessionError())
      return
    }
    if let error = prepareOpeningViewport() {
      refuse(error)
      return
    }
    hostStarted = true
    if !wake.live {
      guard exact_session_live_clock(session, { hostNow() }) else { return refuse(sessionError()) }
      wake.live = true
    }
    pumpAppTransport(self)
    take()
  }
}

final class HostListener {
  let host: SessionView
  let state = exact_host_create()!
  var server: Int32 = -1, client: Int32 = -1
  var accepting: DispatchSourceRead?, reading: DispatchSourceRead?
  var buffer = Data()
  /// Counts clients: a record answers only the connection it arrived on.
  var connection = 0
  private let draftKey =
    argument("--host-draft-key").map { SymmetricKey(data: Data($0.utf8)) }
    ?? SymmetricKey(size: .bits256)

  var seed: String { argument("--host-seed") ?? "" }
  #if CANVAS_DEVELOPMENT
    private var homeRotationError: String?
  #endif
  init(_ host: SessionView, _ path: String) throws {
    self.host = host
    try sizeOpeningScene(host)
    server = socket(AF_UNIX, SOCK_STREAM, 0)
    guard server >= 0 else { throw NSError(domain: "create listener socket", code: Int(errno)) }
    var address = sockaddr_un()
    address.sun_family = sa_family_t(AF_UNIX)
    guard path.utf8.count < MemoryLayout.size(ofValue: address.sun_path) else {
      throw NSError(domain: "shorten the listener socket path", code: 1)
    }
    withUnsafeMutableBytes(of: &address.sun_path) { bytes in
      bytes.copyBytes(from: Array(path.utf8) + [0])
    }
    let bound = withUnsafePointer(to: &address) { p in
      p.withMemoryRebound(to: sockaddr.self, capacity: 1) {
        Darwin.bind(server, $0, socklen_t(MemoryLayout<sockaddr_un>.size))
      }
    }
    guard bound == 0, listen(server, 1) == 0 else {
      throw NSError(domain: "bind listener socket", code: Int(errno))
    }
    accepting = DispatchSource.makeReadSource(fileDescriptor: server, queue: .main)
    accepting?.setEventHandler { [weak self] in self?.acceptConnection() }
    accepting?.resume()
  }
  deinit {
    accepting?.cancel()
    reading?.cancel()
    if client >= 0 { Darwin.close(client) }
    if server >= 0 { Darwin.close(server) }
    exact_host_free(state)
  }
  func settled(_ done: @escaping () -> Void) {
    DispatchQueue.main.async { [self] in
      host.layoutIfNeeded()
      host.take()

      #if ALERTS
        if host.dialogues.moving {
          DispatchQueue.main.asyncAfter(deadline: .now() + 0.01) {
            self.settled(done)
          }
          return
        }
      #endif

      if host.presentationIsSettled {
        done()
      } else {
        host.afterPresentation = { [self] in
          host.afterPresentation = nil
          done()
        }
      }
    }
  }
  func acceptConnection() {
    let accepted = accept(server, nil, nil)
    guard accepted >= 0 else { return }
    // One client at a time: a second connection is closed, so the listen socket stops reading as ready.
    guard client < 0 else {
      Darwin.close(accepted)
      return
    }
    client = accepted
    var noSignal: Int32 = 1
    setsockopt(client, SOL_SOCKET, SO_NOSIGPIPE, &noSignal, socklen_t(MemoryLayout<Int32>.size))
    reading = DispatchSource.makeReadSource(fileDescriptor: client, queue: .main)
    reading?.setEventHandler { [weak self] in self?.receive() }
    reading?.resume()
  }
  func receive() {
    var bytes = [UInt8](repeating: 0, count: 65536)
    let count = Darwin.read(client, &bytes, bytes.count)
    guard count > 0 else {
      disconnect()
      return
    }
    buffer.append(contentsOf: bytes.prefix(count))
    guard buffer.count <= 2_097_152 else {
      disconnect()
      return
    }
    guard let end = buffer.firstIndex(of: 10) else { return }
    let record = Data(buffer[..<end])
    buffer.removeSubrange(...end)
    let receivedOn = connection
    settled { [self] in
      guard connection == receivedOn else { return }
      act(record)
    }
  }
  func disconnect() {
    reading?.cancel()
    reading = nil
    Darwin.close(client)
    client = -1
    buffer.removeAll(keepingCapacity: true)
    connection += 1
  }
  func act(_ bytes: Data) {
    do {
      #if CANVAS_DEVELOPMENT
        var record = bytes
        if seed == "measure-caltrain-home",
          let command = (try? JSONSerialization.jsonObject(with: record) as? [String: String])?[
            "homeRotate"]
        {
          try rotateHome(command)
          record = try JSONSerialization.data(withJSONObject: ["texts": "caltrain-main"])
        }
      #else
        let record = bytes
      #endif
      let actionText = record.withUnsafeBytes { b in
        stringBytes {
          exact_host_begin(
            state, host.session!, b.bindMemory(to: UInt8.self).baseAddress, b.count, $0)
        }
      }
      let action = try JSONSerialization.jsonObject(with: Data(actionText.utf8)) as! [String: Any]
      if let error = action["error"] as? String { throw NSError(domain: error, code: 1) }
      let request = try? JSONSerialization.jsonObject(with: record) as? [String: Any]
      let opening = request?["open"] != nil
      let wasStarted = host.hostStarted
      let startingRevision = host.snapshot?.header.revision ?? 0
      let startingRefusals = host.refusedChanges
      var shown: Any = [String]()
      var tree: [String] = []
      var platform = false
      var scrolled: UIScrollView?
      var secureType: Bool?
      // An answer settled after its client left is dropped, never written to the next client.
      let answering = connection
      func reply(_ value: [String: Any]) { if connection == answering { send(value) } }
      func finish() {
        settled { [self] in
          if let scroll = scrolled {
            let at = mainAxis(scroll)
            shown = ["offset": at.offset, "maximum": at.maximum]
          }
          let data = try! JSONSerialization.data(
            withJSONObject: shown, options: [.fragmentsAllowed])
          let answer = data.withUnsafeBytes { b in
            stringBytes {
              exact_host_end(
                state, host.session!, b.bindMemory(to: UInt8.self).baseAddress, b.count, platform,
                $0)
            }
          }
          guard
            var value = (try? JSONSerialization.jsonObject(with: Data(answer.utf8)))
              as? [String: Any]
          else {
            reply(["error": "the resident engine did not return a record"])
            return
          }
          let result = value["result"] as? [String: Any]
          let ok = result?["Ok"] as? [String: Any]
          let opened = ok?["opened"] as? [String: Any]
          let attempt = opening && opened?["Ok"] != nil ? OpenPresentation() : nil
          if let attempt {
            if let error = host.prepareOpeningViewport() {
              host.refuse(error)
              reply([
                "frameRefusal": error, "editWork": ["open-publication-attempts": attempt.attempts],
              ])
              return
            }
            host.hostStarted = true
            // Seeded: the development host runs on the machine's clock and arms its wake.
            if seed == "live-clock" {
              _ = exact_session_live_clock(host.session!, { hostNow() })
              host.wake.live = true
            }
            let retry = wasStarted && seed.hasSuffix("open-frame-retry")
            if retry { host.seedOverride = "wrong-base" }
            host.takeOpening(attempt)
            if retry { host.seedOverride = nil }
            #if IMAGES
              if wasStarted, seed.hasSuffix("previous-image-report") {
                guard let error = host.releaseHeldImageReport(),
                  error.contains("image size WrongSession")
                else {
                  reply(["error": "the previous page's decoded image report was not refused"])
                  return
                }
                if seed == "misattributes-previous-image-report" {
                  attempt.finish(.refused(error))
                }
              }
            #endif
          }
          settled { [self] in
            do {
              if let attempt {
                guard let end = attempt.end else {
                  reply(["error": "the open frame did not reach a terminal presentation"])
                  return
                }
                if case .refused(let refusal) = end {
                  host.hostStarted = wasStarted
                  if seed != "ignores-open-frame-refusal" {
                    reply([
                      "frameRefusal": refusal,
                      "editWork": ["open-publication-attempts": attempt.attempts],
                    ])
                    return
                  }
                }
                if !seed.isEmpty {
                  value["editWork"] = ["open-publication-attempts": attempt.attempts]
                }
              }
              let revision = host.snapshot?.header.revision ?? 0
              value["at"] = ["applied": revision, "presented": revision]
              if action["applicationState"] as? Bool == true {
                value["background"] = host.window?.windowScene?.activationState != .foregroundActive
              }
              if seed.hasPrefix("count-style-replay") {
                var work = host.operationWork
                host.operationWork.removeAll(keepingCapacity: true)
                let published = Int(revision - startingRevision)
                work["publications"] = published
                work["publication-attempts"] = published + host.refusedChanges - startingRefusals
                if let attempt { work["open-publication-attempts"] = attempt.attempts }
                value["editWork"] = work
              }
              value["platform"] = platform
              value["platformTexts"] = tree
              if let secureType { value["secureType"] = secureType }
              if seed == "engine-input", var result = value["result"] as? [String: Any],
                var ok = result["Ok"] as? [String: Any], var input = ok["input"] as? [String: Any]
              {
                input["through"] = "platform"
                ok["input"] = input
                result["Ok"] = ok
                value["result"] = result
              }
              if action["edited"] as? Bool == true, seed == "stale-ink" {
                for view in host.views.values {
                  (view as? UILabel)?.textColor = UIColor(
                    red: 29 / 255, green: 78 / 255, blue: 216 / 255, alpha: 1)
                }
              }
              if action["edited"] as? Bool == true, seed == "edit-drift",
                let node = host.snapshot?.all.first(where: { host.views[$0] is UITextField })
              {
                (host.views[node] as? UITextField)?.textColor = .magenta
              }
              #if !CANVAS
                if request?["texts"] as? String == "model",
                  seed == "field-holds-composition"
                {
                  let inspect = Array(#"{"inspect":true}"#.utf8)
                  let result = inspect.withUnsafeBufferPointer { bytes in
                    stringBytes {
                      exact_session_drive(host.session!, bytes.baseAddress, bytes.count, $0)
                    }
                  }
                  let inspection = try JSONSerialization.jsonObject(with: Data(result.utf8))
                  value["captureTurns"] = (inspection as? [String: Any])?["turns"]
                }
                value["platformNodes"] = (host.snapshot?.all.sorted() ?? []).map { id -> [Any] in
                  let view = host.views[id]
                  return [
                    id, host.snapshot!.parent(id), view.map { platformTexts($0, host) } ?? [],
                    platformColour(view).map { $0 as Any } ?? NSNull(),
                  ]
                }
              #endif
              #if CANVAS_DEVELOPMENT
                if seed.hasPrefix("measure-caltrain-home") {
                  var work: [String: Any] = [
                    "draws": host.canvasWork.draws,
                    "drawingRows": host.canvasVisits,
                    "updatedNodes": host.canvasViewUpdates,
                    "rootVisits": host.canvasRootVisits,
                    "revision": revision,
                    "refused": host.refusedChanges,
                    "dark": host.traitCollection.userInterfaceStyle == .dark,
                  ]
                  if action["testId"] as? String == "line-map",
                    let node = action["texts"] as? NSNumber,
                    let canvas = host.views[node.uint32Value] as? SceneCanvas
                  {
                    work["map"] = canvas.drawing.mapInk()
                    work["mapWidth"] = canvas.drawing.bounds.width
                    work["drawerFailure"] = canvas.drawerFailure ?? ""
                    if let layer = host.layers[node.uint32Value],
                      let colour = (layer.presentation() ?? layer).backgroundColor
                    {
                      var white: CGFloat = 0
                      var alpha: CGFloat = 0
                      if UIColor(cgColor: colour).getWhite(&white, alpha: &alpha) {
                        work["mapGround"] = (white * 255).rounded()
                      }
                    }
                  }
                  if let id = action["testId"] as? String, ["sky", "deck"].contains(id),
                    let node = action["texts"] as? NSNumber, let view = host.views[node.uint32Value]
                  {
                    work["surfaceMounted"] = view.window != nil
                    work["surfaceDraws"] =
                      view.layer is CAMetalLayer
                      || view.layer.sublayers?.contains { $0 is CAMetalLayer } == true
                      || view.subviews.contains { $0 is CanvasView }
                  }
                  if action["testId"] as? String == "caltrain-main" {
                    work["home"] = homePresentation()
                  }
                  value["canvasWork"] = work
                }
              #endif
              if action.keys.contains("style") { value["platformStyle"] = style(action) }
              if let path = argument("--text-reference"), let node = action["style"] as? NSNumber {
                let reference =
                  try JSONSerialization.jsonObject(
                    with: Data(contentsOf: URL(fileURLWithPath: path))) as! [String: Any]
                value["textStyle"] = try platformTextStyle(host, node.uint32Value, reference)
              }
              reply(value)
            } catch { reply(["error": String(describing: error)]) }
          }
        }
      }
      if let target = action["inputTarget"] as? String, action.keys.contains("press"),
        seed != "accepts-missing-press" || action["press"] is NSNumber
      {
        guard let node = action["press"] as? NSNumber else {
          rejectInput("press", target, "use the test id of a mounted control", missing: true)
          return
        }
        do {
          #if ALERTS
            let readsLastAlertTurn = seed == "last-alert-turn"
            if try host.dialogues.press(
              node.uint32Value,
              deliver: { [self] target, close in
                if readsLastAlertTurn {
                  return host.dialogues.deliverAlert(target, then: close)
                }
                guard let session = host.session else { return false }
                var address = target.target
                #if CAPTURED_SHOWN || CANVAS_FIELD_EVENTS
                  let identity: OpaquePointer? = target.authority.raw
                #else
                  let identity: OpaquePointer? = nil
                #endif
                guard exact_host_alert_action(state, session, &address, identity) else {
                  return false
                }
                host.hostWitness.delivered()
                host.take()
                close(.immediate)
                return true
              },
              finished: {
                if readsLastAlertTurn {
                  // The Close post schedules its own run before finish samples the verdict.
                  DispatchQueue.main.async(execute: finish)
                } else {
                  finish()
                }
              })
            {
              platform = true
              return
            }
          #endif

          guard let control = host.views[node.uint32Value] as? UIControl else {
            rejectWrongKind("press", target, "use the test id of a control")
            return
          }
          guard control.isEnabled, let window = host.window else {
            rejectInput("press", target, "enable and reveal the control")
            return
          }
          if seed == "engine-input" {
            let row = host.snapshot!.node(node.uint32Value)!
            var address = ExactSceneTarget(
              revision: host.snapshot!.header.revision, node: node.uint32Value,
              generation: row.generation)
            #if CAPTURED_SHOWN || CANVAS_FIELD_EVENTS
              if let shown = host.snapshot?.shown(address) {
                var queued = false
                if exact_session_press(host.session!, &address, shown.authority.raw, &queued),
                  queued
                {
                  _ = exact_session_run(host.session!)
                }
              }
            #else
              _ = exact_session_press(host.session!, &address)
              _ = exact_session_run(host.session!)
            #endif
          } else {
            try pointPress(control, in: window)
            platform = true
          }
        } catch {
          rejectInput("press", target, (error as NSError).domain)
          return
        }
      } else if let target = action["inputTarget"] as? String, action.keys.contains("type") {
        guard let node = action["type"] as? NSNumber else {
          rejectInput("type", target, "use the test id of a mounted text field", missing: true)
          return
        }
        guard let field = host.views[node.uint32Value] as? UITextField else {
          rejectWrongKind("type", target, "use the test id of a text field")
          return
        }
        let replacement = action["text"] as? String
        let compositionProbe = seed.hasPrefix("field-holds-composition")
        let beginComposition = compositionProbe && replacement?.hasPrefix("Marked") == true
        if compositionProbe && !beginComposition
          && (!field.isFirstResponder || field.markedTextRange == nil)
        {
          rejectInput("type", target, "the fixture lost its marked text before the type command")
          return
        }
        #if FIELD_POLICY
          let bypassPolicy =
            seed == "field-ignores-policy" || seed == "field-holds-composition-ignores-policy"
          guard bypassPolicy || host.textInputPermitsEdit(field) else {
            rejectInput("type", target, "enable and reveal the editable field")
            return
          }
        #endif
        let alreadyFocused = field.isFirstResponder
        guard field.isEnabled, field.isUserInteractionEnabled, admitsPoint(field),
          field.becomeFirstResponder()
        else {
          rejectInput("type", target, "enable and reveal the editable field")
          return
        }
        field.window?.layoutIfNeeded()
        var obstruction: UIControl?
        if seed.hasSuffix("focus-obstruction"), let window = field.window {
          let cover = UIControl(frame: field.convert(field.bounds, to: window))
          cover.alpha = 0.02
          window.addSubview(cover)
          obstruction = cover
        }
        defer { obstruction?.removeFromSuperview() }
        guard host.views[node.uint32Value] === field, field.isFirstResponder, field.isEnabled,
          field.isUserInteractionEnabled, seed == "ignores-focus-obstruction" || admitsPoint(field)
        else {
          if !alreadyFocused && field.isFirstResponder { field.resignFirstResponder() }
          rejectInput(
            "type", target, "the focused field lost its hit target. Reveal it and try again")
          return
        }
        #if FIELD_POLICY
          guard bypassPolicy || host.textInputPermitsEdit(field) else {
            if !alreadyFocused { field.resignFirstResponder() }
            rejectInput("type", target, "enable and reveal the editable field")
            return
          }
        #endif
        if seed == "queues-reveal-before-capture" {
          let matches = host.views.values.compactMap { $0 as? UIButton }.filter {
            $0.currentTitle == "Reveal"
          }
          guard matches.count == 1, field.isSecureTextEntry else {
            throw NSError(domain: "the fixture needs one Reveal button and a secure field", code: 1)
          }
          host.press(matches[0])
        }
        secureType = field.isSecureTextEntry
        if compositionProbe {
          let edit = #selector(SessionView.edit(_:))
          field.removeTarget(host, action: edit, for: .editingChanged)
          if beginComposition {
            field.setMarkedText(replacement, selectedRange: NSRange(location: 0, length: 0))
          } else {
            field.unmarkText()
            field.text = replacement
          }
          field.addTarget(host, action: edit, for: .editingChanged)
          guard (field.markedTextRange != nil) == beginComposition else {
            rejectInput("type", target, "the fixture did not change its marked text state")
            return
          }
          field.sendActions(for: .editingChanged)
        } else {
          field.text = replacement
          field.sendActions(for: .editingChanged)
        }
        platform = true
      } else if action["back"] as? Bool == true {
        #if NAVIGATION
          if let nav = host.navigation.values.first, nav.viewControllers.count > 1 {
            nav.popViewController(animated: false)
            platform = true
          } else {
            _ = exact_session_back(host.session!)
            _ = exact_session_run(host.session!)
          }
        #else
          _ = exact_session_back(host.session!)
          _ = exact_session_run(host.session!)
        #endif
      } else if let target = action["inputTarget"] as? String, action.keys.contains("scroll") {
        // Move UIKit's scroll view and flush the offset captured by its delegate.
        guard let node = action["scroll"] as? NSNumber else {
          rejectInput("scroll", target, "use the test id of a mounted scroll view", missing: true)
          return
        }
        guard let scroll = host.views[node.uint32Value] as? UIScrollView else {
          rejectWrongKind("scroll", target, "use the test id of a scroll view")
          return
        }
        guard scroll.isScrollEnabled, scroll.isUserInteractionEnabled, admitsPoint(scroll) else {
          rejectInput("scroll", target, "enable and reveal the scroll view")
          return
        }
        let at = mainAxis(scroll)
        let motion = action["motion"]
        var to =
          (motion as? String) == "End" ? at.maximum : (motion as? String) == "Start" ? 0 : at.offset
        if let by = (motion as? [String: Any])?["By"] as? Double { to = at.offset + by }
        if let offset = (motion as? [String: Any])?["Offset"] as? Double { to = offset }
        to = min(max(0, to), at.maximum)
        let inset = scroll.adjustedContentInset
        scroll.setContentOffset(
          at.across
            ? CGPoint(x: to - inset.left, y: scroll.contentOffset.y)
            : CGPoint(x: scroll.contentOffset.x, y: to - inset.top), animated: false)
        host.flushReports()
        scrolled = scroll
        platform = true
      } else if let node = action["texts"] as? NSNumber {
        let root = host.views[node.uint32Value] ?? controllerView(node.uint32Value)
        if seed == "scene-texts" {
          if let field = root as? UITextField { field.text = "platform text sentinel" }
          if let label = root as? UILabel { label.text = "platform text sentinel" }
        }
        #if ALERTS
          if let labels = host.dialogues.texts(node.uint32Value) {
            tree = labels
          } else {
            tree = try host.observedTexts(node.uint32Value, action["testId"] as? String)
          }
        #else
          tree = try host.observedTexts(node.uint32Value, action["testId"] as? String)
        #endif
        if seed == "scene-texts" {
          shown = host.snapshot!.subtree([node.uint32Value]).map { id in
            if let field = host.views[id] as? UITextField, host.hidesCapturedText(field) {
              return "•••"
            }
            return host.snapshot!.text(id)
          }.filter { !$0.isEmpty }
        } else {
          shown = tree
        }
      } else if action["replayDrafts"] as? Bool == true {
        var drafts: [String: String] = [:]
        var uncommitted: UInt32?
        for (id, view) in host.views {
          guard let field = view as? UITextField else { continue }
          let value = field.text ?? ""
          if host.hidesCapturedText(field) {
            let witness = HMAC<SHA256>.authenticationCode(for: Data(value.utf8), using: draftKey)
            drafts[String(id)] = "\0" + Data(witness).base64EncodedString()
          } else {
            drafts[String(id)] = value.hasPrefix("\0") ? "\0" + value : value
          }
          if value != (host.snapshot?.text(id) ?? "") {
            uncommitted = min(id, uncommitted ?? id)
          }
        }
        shown = ["fields": drafts, "uncommitted": uncommitted.map { $0 as Any } ?? NSNull()]
      } else if action["screen"] as? Bool == true {
        tree = platformTexts(host.window ?? host, host)
        shown = tree
      }
      if let node = action["style"] as? NSNumber, seed == "scene-style" {
        (host.views[node.uint32Value] as? UILabel)?.textColor = .magenta
        let colour: ExactSceneTextColour? = host.snapshot?.row(node.uint32Value, .textcolour)
        shown =
          colour.map {
            String(
              format: "#%08x", host.traitCollection.userInterfaceStyle == .dark ? $0.dark : $0.light
            )
          }.map { $0 as Any } ?? NSNull()
      } else if action.keys.contains("style") {
        shown = style(action)
      }
      finish()
    } catch {
      exact_host_abort(state)
      send(["error": String(describing: error)])
    }
  }
  func admitsPoint(_ view: UIView) -> Bool {
    seed == "ignores-input-hit" ? visibleCentre(view) != nil : pointHits(view, in: host.window)
  }
  func rejectWrongKind(_ verb: String, _ target: String, _ reason: String) {
    rejectInput(verb, target, reason, missing: seed == "mislabels-input-kind")
  }
  func rejectInput(_ verb: String, _ target: String, _ reason: String, missing: Bool = false) {
    exact_host_abort(state)
    send(["inputRefusal": "\(verb) `\(target)`: \(reason)", "missingInput": missing])
  }
  #if CANVAS_DEVELOPMENT
    private func rotateHome(_ command: String) throws {
      let mask: UIInterfaceOrientationMask
      switch command {
      case "landscape": mask = .landscapeRight
      case "portrait": mask = .portrait
      default: throw NSError(domain: "request portrait or landscape", code: 1)
      }
      guard let scene = host.window?.windowScene else {
        throw NSError(domain: "open Home on a mounted window before requesting rotation", code: 1)
      }
      homeRotationError = nil
      scene.requestGeometryUpdate(.iOS(interfaceOrientations: mask)) { [weak self] error in
        self?.homeRotationError = error.localizedDescription
      }
    }

    private func homePresentation() -> [String: Any] {
      guard let session = host.session else { return [:] }
      func node(_ id: String) -> UInt32 {
        Array(id.utf8).withUnsafeBufferPointer {
          exact_canvas_test_node(session, $0.baseAddress, $0.count)
        }
      }
      let column = node("column-station")
      return [
        "header": homeHeader(column),
        "scroll": homeScroll(column),
        "departure": homeDeparture(node("dep-mv-north-207")),
        "boards": ["board-north", "board-south"].map { homeBoard(node($0)) },
        "ink": ["brand", "board-north", "deck-toggle", "map-mv"].map {
          homeInk(node($0), dot: $0 == "map-mv")
        },
      ]
    }

    private func homeScroll(_ column: UInt32) -> [String: Any] {
      guard let marker = host.snapshot?.children(column).first, let view = host.views[marker],
        let window = view.window,
        let scroll = sequence(first: view, next: { $0.superview }).first(where: {
          $0 is UIScrollView
        }) as? UIScrollView
      else { return [:] }
      var reading = host.scrollGeometry(scroll, marker: marker, in: window)
      reading["rotationError"] = homeRotationError
      return reading
    }

    private func homeInk(_ id: UInt32, dot: Bool) -> [String: String] {
      guard let snapshot = host.snapshot else { return [:] }
      for child in snapshot.subtree([id]) {
        guard let view = host.views[child] else { continue }
        let tint = colourHex(view.tintColor.resolvedColor(with: view.traitCollection))
        let ink =
          dot
          ? (host.layers[child]?.backgroundColor).flatMap { colourHex(UIColor(cgColor: $0)) }
          : platformColour(view)
        if let tint, let ink { return ["tint": tint, "paint": ink] }
      }
      return [:]
    }

    private func homeHeader(_ id: UInt32) -> [String: Any] {
      guard let snapshot = host.snapshot, let node = snapshot.children(id).first,
        let header = host.views[node]
      else { return [:] }
      let content = header.convert(header.bounds.insetBy(dx: 14, dy: 14), to: host)
      let controls = snapshot.subtree([node]).compactMap { id -> [String: Any]? in
        guard let control = host.views[id] as? UIControl else { return nil }
        return [
          "name": control.accessibilityLabel ?? "",
          "frame": rect(control.convert(control.bounds, to: host)),
        ]
      }
      return ["content": rect(content), "controls": controls]
    }

    private func homeDeparture(_ id: UInt32) -> [String: Any] {
      guard let snapshot = host.snapshot, let (parent, frame) = host.placement(id),
        let detail = snapshot.children(id).last,
        let label = host.views[detail] as? UILabel
      else { return [:] }
      return [
        "row": rect(parent.convert(frame, to: host)),
        "frame": rect(label.convert(label.bounds, to: host)),
        "lines": textGeometry(label)["lineCount"] ?? 0,
        "limit": label.numberOfLines, "breakMode": label.lineBreakMode.rawValue,
      ]
    }

    private func homeBoard(_ id: UInt32) -> [String: Any] {
      guard let snapshot = host.snapshot, let board = host.views[id], let layer = host.layers[id]
      else { return [:] }
      let breaksMask = seed == "measure-caltrain-home-broken-board-mask"
      let originalMask = layer.mask
      if breaksMask { layer.mask = CAShapeLayer() }
      defer { if breaksMask { layer.mask = originalMask } }
      let corners: [CACornerMask] = [
        .layerMaxXMinYCorner, .layerMaxXMaxYCorner, .layerMinXMaxYCorner, .layerMinXMinYCorner,
      ]
      var radii: [CGFloat] = []
      if let mask = layer.mask {
        guard let path = (mask as? CAShapeLayer)?.path, !path.isEmpty else {
          return ["error": "mounted board mask has no readable shape path"]
        }
        let box = path.boundingBoxOfPath
        path.applyWithBlock { element in
          guard element.pointee.type == .addCurveToPoint else { return }
          let point = element.pointee.points[2]
          radii.append(
            min(point.x - box.minX, box.maxX - point.x)
              + min(point.y - box.minY, box.maxY - point.y))
        }
      } else {
        radii = corners.map { layer.maskedCorners.contains($0) ? layer.cornerRadius : 0 }
      }
      let clip = sequence(first: board, next: { $0.superview }).reduce(host.bounds) {
        visible, view in
        view.clipsToBounds ? visible.intersection(view.convert(view.bounds, to: host)) : visible
      }
      return [
        "rows": snapshot.children(id).count - 1, "radii": radii,
        "viewport": rect(host.bounds), "clip": rect(clip),
      ]
    }
  #endif
  func style(_ action: [String: Any]) -> Any {
    guard let id = (action["style"] as? NSNumber)?.uint32Value else { return NSNull() }
    func frame(_ node: UInt32) -> CGRect? {
      if let view = host.views[node] { return view.convert(view.bounds, to: host) }
      if let layer = host.layers[node] { return layer.convert(layer.bounds, to: host.layer) }
      return nil
    }
    func pixels(_ value: CGFloat) -> String { String(format: "%gpx", Double(value)) }
    switch action["styleProbe"] as? String {
    case "colour":
      return platformColour(host.views[id]).map { $0 as Any } ?? NSNull()
    case "gap":
      guard let children = host.snapshot?.children(id), children.count >= 2,
        let first = frame(children[0]), let second = frame(children[1]),
        first.minY < second.minY, first.maxY <= second.minY,
        max(first.minX, second.minX) < min(first.maxX, second.maxX)
      else { return NSNull() }
      return pixels(second.minY - first.maxY)
    case "alpha":
      if let view = host.views[id] { return String(format: "%g", Double(view.alpha)) }
      if let layer = host.layers[id] { return String(format: "%g", Double(layer.opacity)) }
    case "font":
      if let label = host.views[id] as? UILabel { return pixels(label.font.pointSize) }
    default: break
    }
    return NSNull()
  }
  // A navigation entry's node has no view of its own; its controller's view stands for it.
  func controllerView(_ node: UInt32) -> UIView? {
    #if NAVIGATION
      return host.snapshot?.entries.first(where: { $0.node == node }).flatMap {
        host.controllers[$0.visit]?.view
      }
    #else
      return nil
    #endif
  }
  func send(_ value: [String: Any]) {
    do {
      #if IMAGES
        if let path = argument("--host-witness"), let snapshot = host.snapshot {
          let rows = snapshot.all.compactMap { id -> [String: Any]? in
            guard let view = host.views[id] as? SceneImageView, let node = snapshot.node(id) else {
              return nil
            }
            var row = view.readback()
            #if CANVAS
              row["sceneSource"] = host.imageSource(snapshot, id)
            #else
              row["sceneSource"] = stringBytes {
                exact_images_snapshot_source(snapshot.raw, id, $0)
              }
            #endif
            row["node"] = id
            row["sceneSize"] = [node.width, node.height]
            return row
          }
          try JSONSerialization.data(withJSONObject: rows).write(
            to: URL(fileURLWithPath: path + ".images.json"), options: .atomic)
        }
      #endif

      var bytes = try JSONSerialization.data(withJSONObject: value)
      bytes.append(10)
      try FileHandle(fileDescriptor: client, closeOnDealloc: false).write(contentsOf: bytes)
    } catch { NSLog("listener answer refused: %@", String(describing: error)) }
  }
}

// The independent label takes the fixture's authored values, never the scene's style.
func platformTextStyle(_ host: SessionView, _ node: UInt32, _ reference: [String: Any]) throws
  -> [String: Any]
{
  guard let label = host.views[node] as? UILabel, let record = host.snapshot?.node(node),
    let text = reference["text"] as? String, let size = reference["size"] as? NSNumber,
    let alignment = reference["alignment"] as? NSNumber,
    let align = NSTextAlignment(rawValue: alignment.intValue)
  else {
    throw NSError(domain: "text reference needs a mounted label, text, size and alignment", code: 1)
  }
  let pointSize =
    reference["dynamic"] as? Bool == true
    ? UIFont.preferredFont(forTextStyle: .body).pointSize : CGFloat(size.doubleValue)
  let expected = UILabel()
  expected.text = text
  expected.numberOfLines = 0
  expected.font = UIFont.preferredFont(forTextStyle: .body).withSize(pointSize)
  if let weight = reference["weight"] as? NSNumber {
    let weights: [Int: UIFont.Weight] = [400: .regular, 500: .medium, 600: .semibold, 700: .bold]
    guard let named = weights[weight.intValue] else {
      throw NSError(domain: "reference weight needs 400, 500, 600 or 700", code: 1)
    }
    expected.font = .systemFont(ofSize: pointSize, weight: named)
  }
  expected.textAlignment = align
  func weight(_ font: UIFont) -> Double {
    let traits = font.fontDescriptor.object(forKey: .traits) as? [UIFontDescriptor.TraitKey: Any]
    return (traits?[.weight] as? NSNumber)?.doubleValue ?? Double(UIFont.Weight.regular.rawValue)
  }
  let limit = CGSize(
    width: (reference["width"] as? NSNumber).map { CGFloat($0.doubleValue) }
      ?? CGFloat.greatestFiniteMagnitude, height: CGFloat.greatestFiniteMagnitude)
  var answer: [String: Any] = [
    "text": label.text ?? "", "expectedText": text,
    "weight": weight(label.font), "expectedWeight": weight(expected.font),
    "alignment": label.textAlignment.rawValue, "expectedAlignment": expected.textAlignment.rawValue,
    "kernelWidth": record.width, "labelWidth": ceil(label.sizeThatFits(limit).width),
    "expectedWidth": ceil(expected.sizeThatFits(limit).width),
  ]
  if reference["geometry"] as? Bool == true {
    if reference["weight"] as? NSNumber == nil { expected.font = .systemFont(ofSize: pointSize) }
    if reference["italic"] as? Bool == true {
      expected.font = UIFont(
        descriptor: expected.font.fontDescriptor.withSymbolicTraits(
          expected.font.fontDescriptor.symbolicTraits.union(.traitItalic))!, size: pointSize)
    }
    if reference["numeric"] as? Bool == true {
      expected.font = UIFont(
        descriptor: expected.font.fontDescriptor.addingAttributes([
          .featureSettings: [
            [UIFontDescriptor.FeatureKey.type: 6, UIFontDescriptor.FeatureKey.selector: 0]
          ]
        ]), size: pointSize)
    }
    let h = (reference["lineHeight"] as? NSNumber).map { CGFloat($0.doubleValue) }
    expected.numberOfLines = (reference["clamp"] as? NSNumber)?.intValue ?? 0
    expected.lineBreakMode = NSLineBreakMode(
      rawValue: (reference["mode"] as? NSNumber)?.intValue ?? 0)!
    let p = NSMutableParagraphStyle()
    p.alignment = align
    p.lineBreakMode = expected.lineBreakMode
    p.tabStops = []
    p.defaultTabInterval = 8 * (" " as NSString).size(withAttributes: [.font: expected.font!]).width
    var attributes: [NSAttributedString.Key: Any] = [
      .font: expected.font!, .paragraphStyle: p, .baselineOffset: 0,
    ]
    var baseline = expected.font.ascender
    if let h = h {
      let ascent = expected.font.ascender.rounded()
      let descent = -expected.font.descender
      baseline = ascent + floor((h - ascent - descent.rounded()) / 2)
      p.minimumLineHeight = h
      p.maximumLineHeight = h
      attributes[.baselineOffset] = h - descent - baseline
    }
    if let kern = reference["kern"] as? NSNumber, kern.doubleValue != 0 { attributes[.kern] = kern }
    attributes[.underlineStyle] =
      reference["underline"] as? Bool == true ? NSUnderlineStyle.single.rawValue : 0
    attributes[.strikethroughStyle] =
      reference["strike"] as? Bool == true ? NSUnderlineStyle.single.rawValue : 0
    expected.attributedText = NSAttributedString(string: text, attributes: attributes)
    expected.frame = CGRect(
      x: 0, y: 0,
      width: (reference["width"] as? NSNumber).map { CGFloat($0.doubleValue) }
        ?? CGFloat(record.width), height: 1)
    let count = (textGeometry(expected)["lineCount"] as! Int)
    let line = h ?? expected.font.lineHeight
    let height = h.map { $0 * CGFloat(count) } ?? expected.sizeThatFits(limit).height
    // The scene quantizes layout to 1/64 pt. The backing layer needs
    // a whole number of physical rows without losing the bottom line.
    let scale = label.traitCollection.displayScale
    let rounded = (height * 64).rounded() / 64
    let backing = ceil(rounded * scale) / scale
    expected.frame.size.height = backing
    answer["expectedFrameHeight"] = backing
    expected.textColor = label.textColor
    let actual = textGeometry(label)
    answer.merge(actual) { _, new in new }
    answer["kernelHeight"] = record.height
    answer["kernelBaseline"] = -1
    #if TYPOGRAPHY
      answer["kernelBaseline"] = host.textStyle(node)?.baseline ?? -1
    #endif
    answer["kern"] =
      label.attributedText.flatMap {
        $0.length > 0 ? $0.attribute(.kern, at: 0, effectiveRange: nil) : nil
      } as? NSNumber ?? 0
    answer["expectedKern"] = reference["kern"] as? NSNumber ?? 0
    if let delta = reference["trackingDelta"] as? NSNumber {
      let unspaced = UILabel()
      unspaced.font = expected.font
      unspaced.numberOfLines = expected.numberOfLines
      let plain = NSMutableAttributedString(attributedString: expected.attributedText!)
      plain.removeAttribute(.kern, range: NSRange(location: 0, length: plain.length))
      unspaced.attributedText = plain
      let width = unspaced.sizeThatFits(limit).width
      answer["labelTrackingDelta"] = label.sizeThatFits(limit).width - width
      answer["kernelTrackingDelta"] = CGFloat(record.width) - ceil(width)
      answer["expectedTrackingDelta"] = delta
    }
    answer["numberOfLines"] = label.numberOfLines
    answer["expectedNumberOfLines"] = expected.numberOfLines
    answer["lineBreakMode"] = label.lineBreakMode.rawValue
    answer["expectedLineBreakMode"] = expected.lineBreakMode.rawValue
    if reference["width"] != nil { answer["expectedFrameWidth"] = expected.bounds.width }
    answer["expectedGeometry"] = textGeometry(expected).filter { $0.key != "pixels" }
    func attribute(_ key: NSAttributedString.Key) -> Int {
      guard let content = label.attributedText, content.length > 0 else { return 0 }
      return (content.attribute(key, at: 0, effectiveRange: nil) as? NSNumber)?.intValue ?? 0
    }
    let features =
      label.font.fontDescriptor.object(forKey: .featureSettings)
      as? [[UIFontDescriptor.FeatureKey: Any]] ?? []
    answer["italic"] = label.font.fontDescriptor.symbolicTraits.contains(.traitItalic)
    answer["numeric"] = features.contains {
      ($0[.type] as? NSNumber)?.intValue == 6 && ($0[.selector] as? NSNumber)?.intValue == 0
    }
    answer["underline"] = attribute(.underlineStyle) == NSUnderlineStyle.single.rawValue
    answer["strike"] = attribute(.strikethroughStyle) == NSUnderlineStyle.single.rawValue
    for (actual, authored) in [
      ("expectedItalic", "italic"), ("expectedNumeric", "numeric"),
      ("expectedUnderline", "underline"), ("expectedStrike", "strike"),
    ] { answer[actual] = reference[authored] as? Bool ?? false }
    answer["digitAdvances"] = (0...9).map {
      (String($0) as NSString).size(withAttributes: [.font: label.font!]).width
    }
    answer["fontSize"] = label.font.pointSize
    answer["expectedFontSize"] = expected.font.pointSize
    answer["dynamic"] = reference["dynamic"] as? Bool ?? false
    answer["fontMetrics"] = [
      label.font.ascender, label.font.descender, label.font.leading, label.font.lineHeight,
    ]
    answer["offset"] =
      (label.attributedText?.attribute(.baselineOffset, at: 0, effectiveRange: nil) as? NSNumber)
      ?? 0
    answer["expectedHeight"] = height
    answer["expectedBaseline"] = baseline
    answer["expectedLineCount"] = count
    answer["expectedBaselines"] = (0..<count).map {
      Double((baseline + CGFloat($0) * line) * 64).rounded() / 64
    }
    answer["expectedWidth"] = ceil(expected.sizeThatFits(limit).width)
    if let h, count > 0 {
      // Build an independent UIKit reference. Set the baseline attribute
      // from the last line of the fixture, without a drawing transform.
      let native = ((height + expected.font.descender) * scale).rounded() / scale
      let target = baseline + CGFloat(count - 1) * h
      attributes[.baselineOffset] = native - target + (0.5 - 1.0 / 128) / scale
      expected.attributedText = NSAttributedString(string: text, attributes: attributes)
    }
    answer["expectedPixels"] = textPixels(expected).0
  }
  return answer
}

// TextKit supplies independent glyph locations; the bitmap comes from UILabel itself.
func textGeometry(_ label: UILabel) -> [String: Any] {
  let content = NSMutableAttributedString(
    attributedString: label.attributedText
      ?? NSAttributedString(string: label.text ?? "", attributes: [.font: label.font!]))
  // UILabel wraps before truncating its last allowed line; TextKit's paragraph mode
  // would truncate the first line. The container keeps the real truncation mode.
  if label.numberOfLines > 1 && label.lineBreakMode == .byTruncatingTail {
    content.enumerateAttribute(.paragraphStyle, in: NSRange(location: 0, length: content.length)) {
      value, range, _ in
      let p =
        (value as? NSParagraphStyle)?.mutableCopy() as? NSMutableParagraphStyle
        ?? NSMutableParagraphStyle()
      p.lineBreakMode = .byWordWrapping
      content.addAttribute(.paragraphStyle, value: p, range: range)
    }
  }
  let storage = NSTextStorage(attributedString: content)
  let manager = NSLayoutManager()
  let container = NSTextContainer(
    size: CGSize(width: label.bounds.width, height: .greatestFiniteMagnitude))
  container.lineFragmentPadding = 0
  container.maximumNumberOfLines = label.numberOfLines
  container.lineBreakMode = label.lineBreakMode
  storage.addLayoutManager(manager)
  manager.addTextContainer(container)
  manager.ensureLayout(for: container)
  var baselines: [Double] = []
  manager.enumerateLineFragments(forGlyphRange: manager.glyphRange(for: container)) {
    rect, used, _, range, _ in
    let offset =
      (content.attribute(
        .baselineOffset, at: manager.characterIndexForGlyph(at: range.location), effectiveRange: nil
      ) as? NSNumber)?.doubleValue ?? 0
    let baseline = rect.minY + manager.location(forGlyphAt: range.location).y + max(0, -offset)
    baselines.append(Double((baseline * 64).rounded() / 64))
  }
  let drawing = textPixels(label)
  return [
    "labelHeight": label.sizeThatFits(
      CGSize(width: label.bounds.width, height: .greatestFiniteMagnitude)
    ).height,
    "frameHeight": label.bounds.height, "labelBaseline": baselines.first ?? -1,
    "lineCount": baselines.count, "baselines": baselines, "pixels": drawing.0,
    "inkLineCount": drawing.1,
  ]
}
func textPixels(_ label: UILabel) -> (String, Int) {
  guard label.bounds.width > 0, label.bounds.height > 0 else { return ("empty", 0) }
  let format = UIGraphicsImageRendererFormat()
  format.scale = label.traitCollection.displayScale
  format.opaque = false
  let image = UIGraphicsImageRenderer(size: label.bounds.size, format: format).image { context in
    label.layer.render(in: context.cgContext)
  }
  let cg = image.cgImage!
  let w = image.cgImage!.width
  let h = image.cgImage!.height
  var rgba = [UInt8](repeating: 0, count: w * h * 4)
  rgba.withUnsafeMutableBytes { bytes in
    let context = CGContext(
      data: bytes.baseAddress, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4,
      space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
    context.draw(cg, in: CGRect(x: 0, y: 0, width: w, height: h))
  }
  var lines = 0
  var previous = false
  for y in 0..<h {
    let ink = stride(from: y * w * 4 + 3, to: (y + 1) * w * 4, by: 4).contains { rgba[$0] > 0 }
    if ink && !previous { lines += 1 }
    previous = ink
  }
  return (image.pngData()!.base64EncodedString(), lines)

}

func platformColour(_ view: UIView?) -> String? {
  guard let view = view else { return nil }
  let colour: UIColor?
  if let label = view as? UILabel {
    colour = label.textColor
  } else if let field = view as? UITextField {
    colour = field.textColor
  } else if let button = view as? UIButton {
    colour = button.titleLabel?.textColor
  } else {
    return nil
  }
  return (colour?.resolvedColor(with: view.traitCollection)).flatMap(colourHex)
}
private func colourHex(_ colour: UIColor) -> String? {
  var r: CGFloat = 0
  var g: CGFloat = 0
  var b: CGFloat = 0
  var a: CGFloat = 0
  guard colour.getRed(&r, green: &g, blue: &b, alpha: &a) else { return nil }
  return "#"
    + [r, g, b, a].map { String(format: "%02x", Int((max(0, min(1, $0)) * 255).rounded())) }
    .joined()
}

#if !APP_CALLS
  typealias ResidentListener = HostListener
#endif
