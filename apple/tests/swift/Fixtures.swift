import UIKit

// Observe two identical presented platform states; native chrome may outlive didShow.
final class PresentedFrame: NSObject {
  var link: CADisplayLink?, ticks = 0, previous: NSDictionary?, pixels: Data?
  var transitions = Set<ObjectIdentifier>()
  let expectedChrome: NSArray?
  let host: SessionView, body: (String?) -> Void
  init(
    _ host: SessionView, matching reference: SessionView? = nil, _ body: @escaping (String?) -> Void
  ) {
    expectedChrome = reference.map { chromeElements(windowAccessibility($0)) }
    self.host = host
    self.body = body
    super.init()
    link = CADisplayLink(target: self, selector: #selector(frame))
    link!.add(to: .main, forMode: .common)
  }
  @objc func frame() {
    ticks += 1
    host.window?.layoutIfNeeded()
    host.layoutIfNeeded()
    let elements = windowAccessibility(host)
    let current: NSDictionary = ["platform": platformTree(host), "accessibility": elements]
    for nav in host.navigation.values {
      if let transition = nav.transitionCoordinator,
        transitions.insert(ObjectIdentifier(transition)).inserted
      {
        transition.animate(alongsideTransition: nil) { [self] context in
          transitions.remove(ObjectIdentifier(transition))
          previous = nil
          pixels = nil
        }
      }
    }
    // The bar's transient elements live until its transition completes, even after didShow.
    func animates(_ view: UIView) -> Bool {
      !(view.layer.animationKeys() ?? []).isEmpty || view.subviews.contains(where: animates)
    }
    let animating = !transitions.isEmpty || animates(host)
    let drawn = contentPixels(host)
    // UIKit can retain the departing Back element, or report an intermediate
    // scale twice, after the transition coordinator and layer animations end.
    let settled = expectedChrome.map { $0 == chromeElements(elements) } ?? true
    let stable =
      settled && previous == current && pixels.map { samePixels($0, drawn) } == true && !animating
    pixels = drawn
    previous = current
    guard stable || ticks == 120 else { return }
    link?.invalidate()
    link = nil
    body(
      stable
        ? nil : "presentation did not settle within 120 display frames; inspect the platform tree")
  }
}
private func chromeElements(_ elements: [[String: Any]]) -> NSArray {
  NSArray(array: elements.filter { $0["node"] == nil })
}
func fixtureRuns(_ host: SessionView, completion: @escaping ([[String: Any]]) -> Void) throws {
  let data = try Data(
    contentsOf: Bundle.main.url(forResource: "fixtures-scenes", withExtension: "json")!)
  let cases = try JSONSerialization.jsonObject(with: data) as! [[String: Any]]
  let hidden = host.isHidden
  host.isHidden = true
  var records: [[String: Any]] = []
  func run(_ index: Int) {
    guard index < cases.count else {
      host.isHidden = hidden
      completion(records)
      return
    }
    if cases[index]["timing"] != nil {
      timingFixture(cases[index], in: host) {
        records.append($0)
        run(index + 1)
      }
      return
    }
    let fixture = cases[index]
    let view = SessionView(frame: host.frame, holding: Snapshot())
    let started = CACurrentMediaTime()
    host.superview?.addSubview(view)
    var failures: [String] = []
    var observations: [[String: Any]] = []
    var events: [UInt32] = []
    var at = 0
    let expected = Snapshot()
    var oldControls: [UInt32: UIControl] = [:]
    var priorGenerations: [UInt32: UInt32] = [:]
    var priorOffsets: [UInt32: CGPoint] = [:]
    var presses: [[String: Any]] = []
    view.pressSink = {
      presses.append(["node": $0.node, "revision": $0.revision, "generation": $0.generation])
    }
    func record(_ errors: [String], _ observation: String = "presentation") {
      observations += errors.map { error in
        let kind =
          error.hasPrefix("Error Domain=")
          ? "back"
          : error.contains("fresh mount differs")
            ? "fresh-tree"
            : error.contains("pixels differ")
              ? "pixels"
              : error.contains("window accessibility")
                ? "accessibility"
                : error.contains(":") ? String(error.prefix { $0 != ":" }) : observation
        return ["step": at, "observation": kind, "diagnostic": error]
      }
    }
    let revisions = fixture["revisions"] as! [[String: Any]]
    func finish() {
      let window = windowAccessibility(view)
      if let labels = fixture["labels"] as? [String] {
        let actual = window.filter { $0["node"] != nil }.map { $0["label"] as! String }
        if actual != labels {
          failures.append("reading order differs from the fixture's tree order, got \(actual)")
        }
      }
      records.append([
        "name": fixture["name"]!,
        "failures": observations
          + (failures + view.workFailures).map {
            ["step": at, "observation": "fixture", "diagnostic": $0]
          }, "presses": presses,
        "work": view.workHistory, "window": window,
        "elapsedMs": (CACurrentMediaTime() - started) * 1000,
      ])
      view.dispose()
      view.removeFromSuperview()
      run(index + 1)
    }
    func checkPop() {
      guard let outlet = (fixture["pop"] as? NSNumber)?.uint32Value,
        let nav = view.navigation[outlet]
      else {
        finish()
        return
      }
      let other = view.navigation.filter { $0.key != outlet }.mapValues { $0.viewControllers }
      let entries = view.entryGroups()[outlet] ?? []
      view.backSink = { events.append($0) }
      do { try pressBack(view, nav) } catch {
        failures.append(String(describing: error))
        finish()
        return
      }
      _ = PresentedFrame(view) { error in
        if let error = error { failures.append(error) }
        if entries.dropLast().last.map({ view.controllers[$0.visit] === nav.topViewController })
          != true
        {
          failures.append("pop destination differs from the previous entry in its outlet")
        }
        if let message = view.failure?.text { failures.append(message) }
        if events != [outlet] {
          failures.append("completed pop must post exactly one Back to its outlet")
        }
        if other.contains(where: { view.navigation[$0.key]?.viewControllers != $0.value }) {
          failures.append("pop changed another outlet")
        }
        finish()
      }
    }
    func advance() {
      guard at < revisions.count else {
        if let text = fixture["absent"] as? String,
          descendants(view).contains(where: { ($0 as? UILabel)?.text == text })
        {
          failures.append("removed visible row remains presented")
        }
        if let node = (fixture["press"] as? NSNumber)?.uint32Value,
          let control = view.views[node] as? UIControl
        {
          let refusal = fixture["pressRefusal"] as? String
          let count = presses.count
          do {
            if view.seed == "delivers-refused-press" { control.sendActions(for: .touchUpInside) }
            if view.seed == "accepts-covered-press" {
              control.sendActions(for: .touchUpInside)
            } else {
              try pointPress(control, in: view.window!)
            }
            if refusal != nil { failures.append("covered-press: expected the visibility refusal") }
            if presses.count != count + 1
              || presses.last?["revision"] as? UInt64 != expected.header.revision
            {
              failures.append("point press must deliver one receipt against the presented revision")
            }
          } catch {
            if let refusal = refusal, String(describing: error).contains(refusal) {
              if presses.count != count {
                failures.append("covered-press: refused input delivered a receipt")
              }
            } else {
              failures.append(String(describing: error))
            }
          }
        }
        if let id = (fixture["nativeButton"] as? NSNumber)?.uint32Value {
          if let button = view.views[id] as? UIButton, button.buttonType == .system {
            if button.title(for: .normal) != view.snapshot?.name(id) {
              failures.append("native Button has no platform title")
            }
          } else {
            failures.append("native Button is not a UIButton")
          }
        }
        if let id = (fixture["hitSlop"] as? NSNumber)?.uint32Value, let control = view.views[id],
          let window = view.window
        {
          let point = control.convert(CGPoint(x: -10, y: 20), to: window)
          if window.hitTest(point, with: nil) !== control {
            failures.append("authored hit slop does not reach the control")
          }
        }
        failures += rulingChecks(fixture, view)
        checkPop()
        return
      }
      do {
        let step = revisions[at]
        at += 1
        if let facts = step["environment"] as? [String: Any] { try environment(facts, on: view) }
        if step["scroll"] != nil {
          for scroll in view.views.values.compactMap({ $0 as? UIScrollView }) {
            scroll.contentOffset.y = max(0, scroll.contentSize.height - scroll.bounds.height)
          }
          advance()
          return
        }
        oldControls = view.views.compactMapValues { $0 as? UIControl }
        priorGenerations = Dictionary(
          uniqueKeysWithValues: view.snapshot!.nodes.map { ($0.node, $0.generation) })
        priorOffsets = view.views.compactMapValues { ($0 as? UIScrollView)?.contentOffset }
        if step["environment"] != nil {
          comparePresentation(view, expected: expected) { checks in
            record(checks)
            advance()
          }
          return
        }
        let bytes = try JSONSerialization.data(withJSONObject: step)
        guard
          let raw = bytes.withUnsafeBytes({ b in
            exact_revision_fixture(b.bindMemory(to: UInt8.self).baseAddress, b.count)
          })
        else { throw NSError(domain: "invalid generated fixture revision", code: 1) }
        try expected.apply(Revision(raw))
        guard
          let again = bytes.withUnsafeBytes({ b in
            exact_revision_fixture(b.bindMemory(to: UInt8.self).baseAddress, b.count)
          })
        else { throw NSError(domain: "fixture reparse refused", code: 1) }
        if view.seed != "skips-fixture-revision" || expected.header.whole != 0 {
          try view.apply(Revision(again))
        } else {
          _ = Revision(again)
        }
        #if TEST_IDENTIFIERS
          if let id = (fixture["numericIdentifierNode"] as? NSNumber)?.uint32Value {
            view.testIdentifiers.names[id] = (id, "42")
            let label = expected.name(id)
            let first = windowAccessibility(view).first { $0["label"] as? String == label }
            view.testIdentifiers.names.removeValue(forKey: id)
            if view.views[id] != nil || first == nil {
              failures.append("first-read fixture requires a visible viewless heading")
            } else if (first?["node"] as? NSNumber)?.uint32Value != id {
              let actual = (first?["node"] as? NSNumber)?.stringValue ?? "no node"
              failures.append("first-read-identity: read \(actual) instead of scene node \(id)")
            }
          }
        #endif
        if view.seed == "drops-fixture-action" {
          for control in view.views.values.compactMap({ $0 as? UIControl }) {
            control.removeTarget(nil, action: nil, for: .allEvents)
          }
        }
      } catch { failures.append(String(describing: error)) }
      comparePresentation(view, expected: expected) { checks in
        record(checks + sceneInputChecks(view, expected))
        for node in expected.nodes
        where expected.inert(node.node) || node.flags & SceneFlag.disabled != 0 {
          guard let control = view.views[node.node] as? UIControl else { continue }
          let count = presses.count
          control.sendActions(for: .touchUpInside)
          if presses.count != count {
            record(["press-eligibility: disabled or covered control delivered an input"])
          }
        }
        for (id, control) in oldControls where view.views[id] !== control {
          let before = presses.count
          control.sendActions(for: .touchUpInside)
          if presses.count != before {
            record(["stale-press: removed or replaced control delivered an input"])
          }
        }
        if fixture["personScroll"] as? Bool == true && at == 1 {
          for scroll in view.views.values.compactMap({ $0 as? UIScrollView }) {
            scroll.contentOffset.y = max(0, scroll.contentSize.height - scroll.bounds.height)
          }
        } else {
          for (id, before) in priorOffsets {
            guard expected.node(id)?.generation == priorGenerations[id],
              let scroll = view.views[id] as? UIScrollView
            else { continue }
            let y = min(
              max(before.y, -scroll.adjustedContentInset.top),
              max(
                -scroll.adjustedContentInset.top,
                scroll.contentSize.height - scroll.bounds.height
                  + scroll.adjustedContentInset.bottom))
            if abs(scroll.contentOffset.y - y) > 0.01 {
              record([
                "scroll: node \(id) lost the person's offset; before \(before.y), expected \(y), after \(scroll.contentOffset.y)"
              ])
            }
          }
        }
        advance()
      }
    }
    advance()
  }
  run(0)
}
