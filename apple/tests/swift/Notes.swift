import UIKit

final class NotesDrive {
  let host: SessionView
  var steps: [[String: Any]] = []
  var records: [[String: Any]] = []
  var at = 0
  var nodes: [String: UInt32] = [:]
  var current: [String: Any] = [:]
  var finishing = false
  var presses: [[String: Any]] = []
  lazy var wire: WireNotes? = argument("--transport-origin").map { WireNotes(host, $0) }
  init(_ host: SessionView) { self.host = host }
  func start() {
    do {
      if CommandLine.arguments.contains("--native-field-suite") { host.seedOverride = "" }
      try enablePlatformAccessibility()
      if CommandLine.arguments.contains("--applier-fixtures") {
        try fixtureRuns(host) { [self] rows in write(["fixtures": rows]) }
        return
      }
      steps =
        try JSONSerialization.jsonObject(
          with: Data(contentsOf: Bundle.main.url(forResource: "steps", withExtension: "json")!))
        as! [[String: Any]]
      DispatchQueue.main.asyncAfter(deadline: .now() + Double(steps.count) * 2) { [weak self] in
        guard let self = self, self.at < self.steps.count else { return }
        self.write(["error": "notes presentation did not complete", "notes": self.records])
      }
      host.afterPresentation = { [weak self] in self?.next() }
      if host.acknowledgement == nil { next() }
    } catch { write(["error": String(describing: error)]) }
  }
  func drive(_ step: [String: Any]) throws -> [String: Any] {
    let bytes = try JSONSerialization.data(withJSONObject: step)
    let text = bytes.withUnsafeBytes { b in
      stringBytes {
        exact_session_drive(host.session!, b.bindMemory(to: UInt8.self).baseAddress, b.count, $0)
      }
    }
    let result = try JSONSerialization.jsonObject(with: Data(text.utf8)) as! [String: Any]
    if let error = result["error"] as? String { throw NSError(domain: error, code: 1) }
    return result
  }
  func next() {
    guard !finishing else { return }
    guard at < steps.count else {
      write(["notes": records])
      return
    }
    current = steps[at]
    finishing = true
    host.afterPresentation = { [weak self] in self?.finish() }
    do {
      if let events = current["events"] as? [[String: Any]], let input = events.first {
        if let id = input["press"] as? String {
          guard let node = nodes[id], let control = host.views[node] as? UIControl else {
            throw NSError(domain: "no control for \(id)", code: 1)
          }
          let snapshot = host.snapshot!
          let row = snapshot.node(node)!
          presses.append([
            "revision": snapshot.header.revision, "generation": row.generation, "node": node,
          ])
          try pointPress(control, in: host.window!)
        } else if input["back"] as? Bool == true {
          guard let nav = host.navigation.values.first else {
            throw NSError(domain: "no navigation controller", code: 1)
          }
          nav.view.layoutIfNeeded()
          backSeed(host, nav)
          try pressBack(host, nav)
        }
      } else {
        finish()
      }
    } catch { write(["error": String(describing: error), "notes": records]) }
  }
  func finish() {
    host.afterPresentation = nil
    if let wire = wire {
      wire.drive(current, at) { [self] result in
        do { try finished(result) } catch {
          write(["error": String(describing: error), "notes": records])
        }
      }
      return
    }
    do { try finished(drive(current)) } catch {
      write(["error": String(describing: error), "notes": records])
    }
  }
  func finished(_ result: [String: Any]) throws {
    if let error = result["error"] { throw NSError(domain: String(describing: error), code: 1) }
    nodes = (result["nodes"] as? [String: NSNumber] ?? [:]).mapValues { $0.uint32Value }
    host.take()
    if host.acknowledgement != nil {
      host.afterPresentation = { [weak self] in self?.capture(result) }
    } else {
      capture(result)
    }
  }
  func capture(_ result: [String: Any]) {
    host.afterPresentation = nil
    var overlay: UILabel?
    if host.seed == "window-overlay", let window = host.window {
      let label = UILabel(frame: window.bounds)
      label.text = "seeded window overlay"
      window.addSubview(label)
      overlay = label
    }
    if host.seed == "presenter-failure" { host.refuse("seeded presenter failure") }
    comparePresentation(host) { [self] checks in
      captureSettled(result, checks)
      overlay?.removeFromSuperview()

    }
  }
  func captureSettled(_ result: [String: Any], _ checks: [String]) {
    guard let snapshot = host.snapshot else { return }
    let texts = nodes.mapValues { contentTexts(host, node: $0) }
    let ancestor = host.navigation.values.first?.topViewController?.view ?? host
    let hidden = (host.navigation.values.first?.topViewController?.view ?? host)
      .accessibilityElementsHidden
    if host.seed == "hidden-ancestor" { ancestor.accessibilityElementsHidden = true }
    let external = windowAccessibility(host)
    ancestor.accessibilityElementsHidden = hidden
    let a11y = external.filter { $0["node"] != nil }.map {
      ["label": $0["label"]!, "traits": $0["traits"]!]
    }
    let elements = sceneObservation(snapshot)["accessibility"] as! [[String: Any]]
    let expected = elements.map { element in
      let id = (element["node"] as! NSNumber).uint32Value
      return [
        "label": element["label"]!,
        "traits": snapshot.role(id).traits(for: snapshot.node(id)?.kind).union(
          snapshot.node(id)?.kind == SceneKind.field.rawValue
            ? UITextField().accessibilityTraits : []
        ).rawValue,
      ] as [String: Any]
    }
    records.append([
      "step": at + 1, "delivery": result["delivery"] ?? NSNull(),
      "cancelled": result["cancelled"] ?? [], "name": current["name"] ?? "", "texts": texts,
      "url": result["url"] ?? "",
      "accessibility": a11y, "expectedAccessibility": expected, "windowAccessibility": external,
      "pushed": host.navigation.values.contains { $0.viewControllers.count > 1 },
      "turns": result["turns"] ?? [],
      "wireDeliveries": result["wireDeliveries"] ?? NSNull(), "presses": presses,
      "checks": checks + host.workFailures, "work": host.workHistory, "trace": host.navigationTrace,
      "objects": host.views.keys.sorted(), "refusal": result["refusal"] as? String ?? "",
      "presenterFailure": host.failure?.text ?? "", "refusedChanges": host.refusedChanges,
    ])
    at += 1
    finishing = false
    host.afterPresentation = nil
    if at == 7 && CommandLine.arguments.contains("--native-field-suite") {
      fieldAcceptance(host, nodes["title"]!) { [self] failures in write(["fields": failures]) }
      return
    }
    DispatchQueue.main.async { [weak self] in self?.next() }
  }
  func write(_ value: [String: Any]) {
    host.afterPresentation = nil
    do {
      var value = value
      value["seed"] = host.seed
      value["system"] = UIDevice.current.systemVersion
      let data = try JSONSerialization.data(withJSONObject: value, options: [.sortedKeys])
      let path = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
        .appendingPathComponent(argument("--tree") ?? "notes.json")
      try data.write(to: path, options: .atomic)
    } catch { NSLog("notes write refused: %@", String(describing: error)) }
  }
}

extension SessionView {
  func navigationController(
    _ navigationController: UINavigationController, willShow viewController: UIViewController,
    animated: Bool
  ) {
    if !installing, let session = session, let snapshot = snapshot,
      let top = snapshot.entries.last, controllers[top.visit] !== viewController
    {
      navigationTrace.append([
        "phase": "willShow", "url": stringBytes { exact_session_url(session, $0) },
      ])
      if seed == "back-at-start" {
        _ = exact_session_back(session)
        _ = exact_session_run(session)
      }
    }
  }
}

// The simulator enables the same native accessibility runtime used by automation clients.
func enablePlatformAccessibility() throws {
  guard let library = dlopen("/usr/lib/libAccessibility.dylib", RTLD_NOW) else {
    throw NSError(domain: "accessibility runtime unavailable", code: 1)
  }
  defer { dlclose(library) }
  for name in [
    "_AXSSetAccessibilityEnabled", "_AXSSetAutomationEnabled",
    "_AXSApplicationAccessibilitySetEnabled",
  ] {
    guard let symbol = dlsym(library, name) else {
      throw NSError(domain: "accessibility automation entry unavailable", code: 1)
    }
    unsafeBitCast(symbol, to: (@convention(c) (Bool) -> Void).self)(true)
  }
  guard let process = dlopen(nil, RTLD_NOW),
    let initialize = dlsym(process, "_UIAccessibilityInitialize")
  else {
    throw NSError(domain: "native accessibility initialization unavailable", code: 1)
  }
  defer { dlclose(process) }
  unsafeBitCast(initialize, to: (@convention(c) () -> Void).self)()
}

// Inspection includes covered visits; accessibility checks use the public sequence instead.
func contentTexts(_ host: SessionView, node: UInt32) -> [String] {
  guard let snapshot = host.snapshot else { return [] }
  return snapshot.all.compactMap { id in
    var at = Int64(id)
    while at >= 0 && at != Int64(node) { at = snapshot.parent(at) }
    guard at == Int64(node), let view = host.views[id] else { return nil }
    return (view as? UILabel)?.text ?? (view as? UITextField)?.text
  }
}
