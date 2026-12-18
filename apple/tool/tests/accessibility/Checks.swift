import UIKit

// The product screen's accessibility acceptance (apple/tool/tests/accessibility.rs): after
// the first revision and after each press, the tree UIKit exposes for exact3's screen equals
// the tree of the hand-built screen (Reference.swift) in the same window, and no element that
// shows a node is replaced by a state change. Writes Documents/accessibility.json.

final class AccessibilityChecks {
  weak var host: SessionView?
  var reference: ReferenceScreen?
  var failures: [String] = [], records: [[String: Any]] = []
  var step = 0, attempts = 0, waitingFor: UInt64 = 0
  private let visibilityWork = CommandLine.arguments.contains("--visibility-work")
  private let visibilityResize = CommandLine.arguments.contains("--visibility-resize")
  private var visibilityStarted = 0.0
  /// Each press, by the name of the control pressed: tab, check, press, busy off and on, a
  /// progress value, hide and show, open and dismiss the dialog.
  let presses = [
    "Reviews", "Open", "Sort by price", "Reload", "Reload", "Upload more", "Hide promo",
    "Hide promo", "Delete item", "Cancel",
  ]
  init(_ host: SessionView) {
    self.host = host
    // UIKit's own accessibility (a button's title as its label, a progress view's value) is
    // answered by the runtime an automation client loads.
    if let library = dlopen("/usr/lib/libAccessibility.dylib", RTLD_NOW) {
      for name in [
        "_AXSSetAccessibilityEnabled", "_AXSSetAutomationEnabled",
        "_AXSApplicationAccessibilitySetEnabled",
      ] {
        if let symbol = dlsym(library, name) {
          unsafeBitCast(symbol, to: (@convention(c) (Bool) -> Void).self)(true)
        }
      }
    }
    if let process = dlopen(nil, RTLD_NOW),
      let initialize = dlsym(process, "_UIAccessibilityInitialize")
    {
      unsafeBitCast(initialize, to: (@convention(c) () -> Void).self)()
    } else {
      failures.append("the accessibility runtime did not load")
    }
    poll()
  }
  func poll() {
    DispatchQueue.main.asyncAfter(deadline: .now() + 0.05) { [weak self] in self?.tick() }
  }
  private func enclosingControl(_ view: UIView?) -> UIControl? {
    var cur = view
    while let v = cur {
      if let control = v as? UIControl { return control }
      cur = v.superview
    }
    return nil
  }
  private func hitControl(_ control: UIControl) -> UIControl? {
    guard control.isEnabled, let window = control.window else { return nil }
    window.layoutIfNeeded()
    let frame = control.convert(control.bounds, to: window)
    let hit = window.hitTest(CGPoint(x: frame.midX, y: frame.midY), with: nil)
    return enclosingControl(hit)
  }
  func tick() {
    guard let host = host, let snapshot = host.snapshot else { return }
    attempts += 1
    if attempts > 400 {
      failures.append("timeout at step \(step): \(host.failure?.text ?? "")")
      return finish()
    }
    guard snapshot.header.revision > waitingFor, host.acknowledgement == nil, host.failure == nil
    else { return poll() }
    if visibilityWork { return measureVisibility(host, snapshot) }
    if CommandLine.arguments.contains("--inline-controls") { return checkInline(host, snapshot) }
    if reference == nil, let parent = host.superview {
      let screen = ReferenceScreen(frame: host.frame)
      parent.insertSubview(screen, belowSubview: host)
      reference = screen
    }
    guard let reference = reference else { return poll() }
    host.layoutIfNeeded()
    reference.layoutIfNeeded()
    let name = step == 0 ? "first revision" : "after \(presses[step - 1])"
    let actual = accessTree(host)
    let expected = accessTree(reference)
    if NSArray(array: actual) != NSArray(array: expected) {
      failures.append("tree \(name): \(difference(actual, expected))")
    }
    let held = identities(host)
    if let before = records.last?["identities"] as? [UInt32: ObjectIdentifier] {
      for (node, object) in held where before[node].map({ $0 != object }) ?? false {
        failures.append("identity \(name): node \(node) was replaced")
      }
    }
    if step <= 2 {
      let radios = ["All", "Open"].compactMap { title in
        host.views.values.first { $0 is UIButton && $0.accessibilityLabel == title } as? UIButton
      }
      guard radios.count == 2, let segments = hitControl(radios[0]) as? UISegmentedControl,
        hitControl(radios[1]) === segments, segments.numberOfSegments == 2,
        segments.titleForSegment(at: 0) == "All", segments.titleForSegment(at: 1) == "Open",
        segments.selectedSegmentIndex == (step == 2 ? 1 : 0),
        segments.accessibilityElementsHidden, radios.allSatisfy({ $0.layer.mask != nil })
      else {
        failures.append("Filter needs one native track with the displayed choice \(name)")
        return finish()
      }
    }
    records.append(["step": name, "actual": actual, "expected": expected, "identities": held])
    guard step < presses.count else { return finish() }
    let press = presses[step]
    step += 1
    guard
      let id = snapshot.order.first(where: {
        snapshot.name($0) == press && host.views[$0] is UIControl
      }), let control = host.views[id] as? UIControl
    else {
      failures.append("no control named \(press)")
      return finish()
    }
    waitingFor = snapshot.header.revision
    if press == "Open", let segments = hitControl(control) as? UISegmentedControl {
      segments.selectedSegmentIndex = 1
      segments.sendActions(for: .valueChanged)
    } else if hitControl(control) === control {
      control.sendActions(for: .touchUpInside)
    } else {
      failures.append("control \(press) is not hittable")
      return finish()
    }
    reference.press(press)
    poll()
  }
  private func checkInline(_ host: SessionView, _ snapshot: Snapshot) {
    guard let window = host.window else { return poll() }
    window.layoutIfNeeded()
    let objects = (host.accessibilityElements ?? []).compactMap { $0 as? NSObject }
    let charts = objects.filter { $0.accessibilityLabel == "Chart" }
    if charts.count != 1 || !charts[0].isAccessibilityElement
      || !charts[0].accessibilityTraits.contains(.image)
      || objects.contains(where: { $0.accessibilityLabel == "Example" })
    {
      failures.append("Chart must be a single image with no separate text stop")
    }
    let elements = objects.compactMap { $0 as? UIView }
    func element(_ id: String) -> UIView? {
      let matches = elements.filter {
        $0.accessibilityIdentifier == id && $0.isAccessibilityElement
      }
      return matches.count == 1 ? matches.first : nil
    }
    guard let line = element("line"), let guide = element("guide"),
      let button = element("inline"), let counter = element("counter") as? UILabel,
      let wrapped = element("wrapped"), let link = element("map"),
      let actions = element("actions"), let more = element("more"),
      let plain = element("plain"), let clamped = element("clamped"),
      let partial = element("partial"), let route = element("route"),
      let hidden = clamped.subviews.first(where: { $0 is UIControl }),
      let scroll = host.views.values.first(where: { $0.accessibilityIdentifier == "reader" })
        as? UIScrollView
    else {
      failures.append("missing or duplicate inline element")
      return finish()
    }
    func checkHit(_ point: CGPoint, _ expected: UIView, _ name: String) {
      let selector = NSSelectorFromString("_accessibilityHitTest:withEvent:")
      guard window.responds(to: selector) else {
        failures.append("accessibility hit testing unavailable")
        return
      }
      typealias Hit =
        @convention(c) (UIWindow, Selector, CGPoint, UIEvent?) -> Unmanaged<AnyObject>?
      let hit = unsafeBitCast(window.method(for: selector), to: Hit.self)(
        window, selector, point, nil)?.takeUnretainedValue()
      if hit !== expected {
        failures.append(
          "accessibility missed \(name): \((hit as? UIView)?.accessibilityIdentifier ?? "nil")")
      }
    }
    for paragraph in [line, plain, wrapped] {
      let point = paragraph.convert(CGPoint(x: 4, y: 9), to: window)
      checkHit(point, paragraph, paragraph.accessibilityIdentifier!)
      if window.hitTest(point, with: nil) === paragraph {
        failures.append("paragraph captured a plain word")
      }
    }
    for control in [guide, button] {
      if !control.isDescendant(of: scroll) || !scroll.touchesShouldCancel(in: control) {
        failures.append("scroll cannot cancel \(control.accessibilityIdentifier!)")
      }
    }
    let ellipsis = clamped.convert(CGPoint(x: 106, y: 10), to: window)
    if step == 0 {
      checkHit(ellipsis, clamped, "ellipsis")
      if !hidden.frame.isEmpty || hidden.isAccessibilityElement || elements.contains(hidden)
        || window.hitTest(ellipsis, with: nil) === hidden || hidden.accessibilityActivate()
      {
        failures.append("truncated link remains live at \(hidden.frame)")
      }
    } else if element("hidden") !== hidden || hidden.frame.width <= 10 {
      failures.append("link did not return after widening")
    }
    let tail = partial.convert(CGPoint(x: 106, y: 10), to: window)
    checkHit(tail, partial, "partial ellipsis")
    if route.frame.width <= 10 || window.hitTest(tail, with: nil) === route {
      failures.append("partial link includes the ellipsis at \(route.frame)")
    }
    let before = link.frame
    host.frameView(link, .zero)
    window.layoutIfNeeded()
    if link.frame != before { failures.append("retained span lost its inline frame") }
    for (control, owner, name) in [
      (guide, line, "guide"), (button, line, "add one"), (link, wrapped, "park directions"),
      (more, actions, "adding another one"),
    ] {
      let frame = control.accessibilityFrame
      if control.accessibilityLabel != name || frame.width <= 10 || frame.height <= 10
        || !owner.accessibilityFrame.insetBy(dx: -1, dy: -1).contains(frame)
      {
        failures.append("\(name) frame \(frame), label \(control.accessibilityLabel ?? "")")
      }
      let point = window.convert(
        control.accessibilityActivationPoint, from: window.screen.coordinateSpace)
      checkHit(point, control, name)
      if window.hitTest(point, with: nil) !== control { failures.append("missed \(name)") }
    }
    if !guide.accessibilityTraits.contains(.link) || !button.accessibilityTraits.contains(.button)
      || guide.accessibilityFrame.minX <= line.accessibilityFrame.minX
      || button.accessibilityFrame.minX <= guide.accessibilityFrame.maxX
    {
      failures.append("incorrect inline roles or order")
    }
    if (link.accessibilityFrame.height > line.accessibilityFrame.height * 1.5) != (step == 0)
      || more.accessibilityFrame.height < line.accessibilityFrame.height * 1.5
    {
      failures.append("wrapped bounds did not follow the paragraph width")
    }
    if step == 0 {
      let prefix = wrapped.convert(CGPoint(x: 4, y: 9), to: window)
      if window.hitTest(prefix, with: nil) === link { failures.append("link stole the prefix") }
    }
    if counter.text != "Count: \(step)" { failures.append("wrong count after activation") }
    var frames: [String: String] = [:]
    frames["hidden"] = NSCoder.string(for: hidden.accessibilityFrame)
    for view in [line, guide, button, wrapped, link, actions, more, route] {
      frames[view.accessibilityIdentifier!] = NSCoder.string(for: view.accessibilityFrame)
    }
    records.append(["step": step, "frames": frames])
    guard failures.isEmpty, step == 0 else { return finish() }
    waitingFor = snapshot.header.revision
    step += 1
    guard button.accessibilityActivate() else {
      failures.append("inline activation refused")
      return finish()
    }
    poll()
  }
  private func measureVisibility(_ host: SessionView, _ snapshot: Snapshot) {
    if step == 1 || step == 4 {
      let count = step == 1 ? 8 : 64
      let expected = Set((0..<count).map { "Retained \($0)" })
      let retained = Set(host.views.values.compactMap { ($0 as? UILabel)?.text }).intersection(
        expected)
      let reads = host.revisionWork["hidden-read"]?.count ?? 0
      let publications = snapshot.header.revision - waitingFor
      let leaves = Set(
        host.views.compactMap { id, view in
          ((view as? UILabel)?.text).map(expected.contains) == true ? id : nil
        })
      let visits = (host.revisionWork["hidden-visit"] ?? []).filter(leaves.contains).count
      // The affected controls and their ancestor paths fit under 42 reads.
      if visibilityResize && (visits != count || publications != 1 || retained.count != count) {
        failures.append(
          "combined resize and hide with \(count) leaves: \(visits) visits, \(publications) publications"
        )
      } else if !visibilityResize
        && (retained.count != count || !(1...42).contains(reads) || publications != 1)
      {
        failures.append(
          "hidden work with \(count) retained: \(reads) reads, \(publications) publications, \(retained.count) retained"
        )
      }
      records.append([
        "retained": retained.count, "reads": reads, "publications": publications, "visits": visits,
        "milliseconds": (CACurrentMediaTime() - visibilityStarted) * 1000,
      ])
    }
    if step == 4 { return finish() }
    let resize = "Resize and hide retained rows"
    let name =
      (visibilityResize
      ? [resize, "Restore retained rows", "Retain more", resize]
      : ["Hide rows", "Show rows", "Retain more", "Hide rows"])[step]
    guard
      let control = host.views.first(where: {
        snapshot.name($0.key) == name && $0.value is UIControl
      })?.value as? UIControl
    else {
      failures.append("visibility work needs the control \(name)")
      return finish()
    }
    guard hitControl(control) === control else {
      failures.append("visibility control \(name) is not hittable")
      return finish()
    }
    step += 1
    waitingFor = snapshot.header.revision
    visibilityStarted = CACurrentMediaTime()
    control.sendActions(for: .touchUpInside)
    poll()
  }

  /// Each node's element: its view, or the element answering for it.
  func identities(_ host: SessionView) -> [UInt32: ObjectIdentifier] {
    var out: [UInt32: ObjectIdentifier] = [:]
    for (id, view) in host.views { out[id] = ObjectIdentifier(view) }
    for (id, held) in host.accessObjects { out[id] = ObjectIdentifier(held.1) }
    return out
  }
  func difference(_ a: [[String: Any]], _ b: [[String: Any]]) -> String {
    func lines(_ rows: [[String: Any]], _ depth: Int) -> [String] {
      rows.flatMap { r -> [String] in
        var r = r
        let kids = r.removeValue(forKey: "children") as? [[String: Any]] ?? []
        let text = r.keys.sorted().map { "\($0)=\(r[$0]!)" }.joined(separator: " ")
        return [String(repeating: "  ", count: depth) + text] + lines(kids, depth + 1)
      }
    }
    let (x, y) = (lines(a, 0), lines(b, 0))
    let at = (0..<min(x.count, y.count)).first { x[$0] != y[$0] } ?? min(x.count, y.count)
    return
      "exact3 \(at < x.count ? x[at] : "(nothing)") | hand-built \(at < y.count ? y[at] : "(nothing)")"
  }
  func finish() {
    guard let host = host else { return }
    if NSArray(array: host.announcements) != NSArray(array: reference?.announcements ?? []) {
      failures.append(
        "announcements: exact3 \(host.announcements) | hand-built \(reference?.announcements ?? [])"
      )
    }
    let report: [String: Any] = [
      "failures": failures, "seed": host.seed, "system": UIDevice.current.systemVersion,
      "steps": records.map { $0.filter { $0.key != "identities" } },
      "announcements": host.announcements,
    ]
    do {
      let data = try JSONSerialization.data(
        withJSONObject: report, options: [.sortedKeys, .prettyPrinted])
      try data.write(
        to: FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
          .appendingPathComponent("accessibility.json"), options: .atomic)
    } catch { NSLog("accessibility report refused: %@", String(describing: error)) }
  }
}
