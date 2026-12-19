import UIKit

final class ComparedAccessibilityElement: UIAccessibilityElement {
  let node: UInt32
  init(_ node: UInt32, parent: UIView) {
    self.node = node
    super.init(accessibilityContainer: parent)
  }
}

func descendants(_ view: UIView) -> [UIView] {
  view is UINavigationBar ? [] : [view] + view.subviews.flatMap { descendants($0) }
}
// Read the platform objects and their actual hierarchy; no snapshot getter supplies this tree.
func platformTree(_ host: SessionView) -> NSDictionary {
  func walk(_ root: UIView, in space: UIView? = nil) -> [[String: Any]] {
    root.subviews.flatMap { view -> [[String: Any]] in
      if view is UINavigationBar { return [] }
      guard host.views[UInt32(clamping: view.tag)] === view else { return walk(view, in: space) }
      let scroll = view as? UIScrollView
      let extent: [CGFloat] =
        scroll.map {
          [
            $0.contentSize.width, $0.contentSize.height,
            -$0.adjustedContentInset.left, -$0.adjustedContentInset.top,
            max(
              -$0.adjustedContentInset.left,
              $0.contentSize.width - $0.bounds.width + $0.adjustedContentInset.right),
            max(
              -$0.adjustedContentInset.top,
              $0.contentSize.height - $0.bounds.height + $0.adjustedContentInset.bottom),
          ]
        } ?? []
      return [
        [
          "scroll": extent + (scroll.map { [$0.contentOffset.x, $0.contentOffset.y] } ?? []),
          "node": view.tag, "class": String(describing: type(of: view)),
          "frame": rect(view.convert(view.bounds, to: space ?? host)),
          "text": (view as? UILabel)?.text ?? (view as? UITextField)?.text ?? "",
          "enabled": (view as? UIControl)?.isEnabled ?? view.isUserInteractionEnabled,
          "element": view.isAccessibilityElement, "hidden": view.accessibilityElementsHidden,
          "label": view.accessibilityLabel ?? "", "traits": view.accessibilityTraits.rawValue,
          "appearance": appearance(view), "children": walk(view, in: space),
        ]
      ]
    }
  }
  let stacks = host.navigation.keys.sorted().map { outlet -> [String: Any] in
    let nav = host.navigation[outlet]!
    return [
      "outlet": outlet, "class": String(describing: type(of: nav)),
      "top": nav.topViewController.flatMap { c in host.controllers.first { $0.value === c }?.key }
        ?? UInt64.max,
      "title": nav.navigationBar.topItem?.title ?? "",
      "backItem": nav.navigationBar.backItem != nil,
      "hidesBackButton": nav.navigationBar.topItem?.hidesBackButton ?? false,
      "stack": nav.viewControllers.map { c -> [String: Any] in
        [
          "visit": host.controllers.first { $0.value === c }?.key ?? UInt64.max,
          "class": String(describing: type(of: c)), "views": walk(c.view, in: c.view),
        ]
      },
    ]
  }
  func unmapped(_ view: UIView) -> [[String: Any]] {
    if let other = view as? SessionView, other !== host { return [] }
    if view !== host && (view.isHidden || view.alpha <= 0) { return [] }
    if view is UINavigationBar { return [] }
    // Native control internals are UIKit's; face/value checks use its public surface.
    if host.views[UInt32(clamping: view.tag)] === view && (view is UIButton || view is UITextField)
    {
      return []
    }
    let children = view.subviews.flatMap(unmapped)
    if host.views[UInt32(clamping: view.tag)] === view { return children }
    return [
      [
        "class": String(describing: type(of: view)),
        "frame": rect(view.convert(view.bounds, to: host)),
        "text": (view as? UILabel)?.text ?? "", "alpha": view.alpha, "opacity": view.layer.opacity,
        "clips": view.clipsToBounds, "bounds": rect(view.bounds), "children": children,
      ]
    ]
  }
  return ["views": walk(host), "navigation": stacks, "unmapped": unmapped(host.window ?? host)]
}

func comparePresentation(
  _ host: SessionView, expected: Snapshot? = nil, _ complete: @escaping ([String]) -> Void
) {
  guard let snapshot = host.snapshot, let window = host.window, let scene = window.windowScene
  else {
    complete(["snapshot or window missing"])
    return
  }
  let fresh = SessionView(frame: host.frame, holding: Snapshot())
  fresh.seedOverride = ""
  fresh.backgroundColor = host.backgroundColor
  fresh.font = Float(
    UIFont.preferredFont(forTextStyle: .body, compatibleWith: host.traitCollection).pointSize)
  if #available(iOS 17.0, *) {
    fresh.traitOverrides.preferredContentSizeCategory =
      host.traitCollection.preferredContentSizeCategory
  }
  fresh.overrideUserInterfaceStyle = host.overrideUserInterfaceStyle
  fresh.semanticContentAttribute = host.semanticContentAttribute
  let referenceWindow = UIWindow(windowScene: scene)
  let owner = UIViewController()
  referenceWindow.frame = window.frame
  referenceWindow.windowLevel = window.windowLevel - 1
  owner.view.backgroundColor = host.superview?.backgroundColor
  referenceWindow.rootViewController = owner
  owner.view.addSubview(fresh)
  referenceWindow.isHidden = false
  referenceWindow.layoutIfNeeded()
  func finish(_ errors: [String]) {
    let failures =
      errors + presentationChecks(host, fresh) + sceneChecks(host, expected ?? snapshot)
    fresh.dispose()
    referenceWindow.isHidden = true
    fresh.removeFromSuperview()
    complete(failures)
  }
  do { try fresh.apply(Revision(exact_snapshot_whole((expected ?? snapshot).raw)!)) } catch {
    fresh.dispose()
    referenceWindow.isHidden = true
    complete(["fresh mount refused: \(error)"])
    return
  }
  for (id, view) in host.views {
    if let scroll = view as? UIScrollView, let other = fresh.views[id] as? UIScrollView {
      other.contentOffset = scroll.contentOffset
    }
  }
  renderingSeed(host)
  for nav in host.navigation.values { backSeed(host, nav) }
  _ = PresentedFrame(fresh) { error in
    _ = PresentedFrame(host, matching: host.navigation.isEmpty ? nil : fresh) { hostError in
      finish([error, hostError].compactMap { $0 })
    }
  }
}

func presentationChecks(_ host: SessionView, _ fresh: SessionView) -> [String] {
  guard let snapshot = host.snapshot else { return ["snapshot missing"] }
  var failures: [String] = []
  let stacks = host.navigation.mapValues { $0.viewControllers }
  let items = host.navigation.mapValues {
    (
      $0.topViewController?.navigationItem.title,
      $0.topViewController?.navigationItem.hidesBackButton ?? false
    )
  }
  defer {
    for (outlet, nav) in host.navigation {
      if let stack = stacks[outlet], nav.viewControllers != stack {
        nav.setViewControllers(stack, animated: false)
      }
      nav.topViewController?.navigationItem.title = items[outlet]?.0
      nav.topViewController?.navigationItem.hidesBackButton = items[outlet]?.1 ?? false
    }
    host.installing = false
  }
  do {
    host.window?.layoutIfNeeded()
    host.layoutIfNeeded()
    fresh.layoutIfNeeded()
    fresh.navigation.values.forEach { $0.view.layoutIfNeeded() }
    host.installing = true
    for nav in host.navigation.values {
      if host.seed == "missing-back-item", nav.viewControllers.count > 1 {
        nav.setViewControllers([nav.topViewController!], animated: false)
      }
      if host.seed == "wrong-navigation-title" {
        nav.topViewController?.navigationItem.title = "Wrong title"
      }
      if host.seed == "wrong-stack-order", nav.viewControllers.count > 1 {
        nav.setViewControllers(Array(nav.viewControllers.reversed()), animated: false)
      }
      if host.seed == "extra-controller-after-pop", !host.navigationTrace.isEmpty,
        nav.viewControllers.count == 1
      {
        nav.setViewControllers(nav.viewControllers + [UIViewController()], animated: false)
      }
      if host.seed == "hides-back-button" {
        nav.topViewController?.navigationItem.hidesBackButton = true
      }
    }
    let reached = platformTree(host)
    let mounted = platformTree(fresh)
    let mountedAX = windowAccessibility(fresh)
    let reachedPixels = contentPixels(host)
    let freshPixels = contentPixels(fresh)
    if !samePixels(reachedPixels, freshPixels) {
      failures.append("settled content pixels differ below the bar")
      let directory = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
      for (name, bytes) in [("reached", reachedPixels), ("fresh", freshPixels)] {
        try bytes.write(
          to: directory.appendingPathComponent(
            "comparison-\(host.seed)-\(snapshot.header.revision)-\(name).png"), options: .atomic)
      }
    }
    if NSArray(array: windowAccessibility(host)) != NSArray(array: mountedAX) {
      let bytes = try JSONSerialization.data(
        withJSONObject: ["reached": windowAccessibility(host), "fresh": mountedAX],
        options: [.sortedKeys])
      failures.append(
        "fresh window accessibility differs: " + String(decoding: bytes, as: UTF8.self))
    }
    if reached != mounted {
      let bytes = try JSONSerialization.data(
        withJSONObject: ["reached": reached, "fresh": mounted], options: [.sortedKeys])
      failures.append("fresh mount differs: " + String(decoding: bytes, as: UTF8.self))
    }
  } catch { failures.append("fresh mount refused: \(error)") }
  let backCount = windowElements(host).filter {
    $0.accessibilityLabel == "Back" && $0.accessibilityTraits.contains(.button)
  }.count
  if backCount != host.navigation.values.filter({ $0.viewControllers.count > 1 }).count {
    failures.append("Back accessibility count differs from the scene stacks")
  }
  if host.failure != nil { failures.append("successful presentation retains a failure overlay") }
  for mount in [host, fresh] {
    for (outlet, entries) in mount.entryGroups() {
      guard let nav = mount.navigation[outlet] else {
        failures.append("outlet \(outlet) has no navigation controller")
        continue
      }
      let actual = nav.viewControllers.map { c in
        mount.controllers.first { $0.value === c }?.key ?? UInt64.max
      }
      if actual != entries.map({ $0.visit }) {
        failures.append("outlet \(outlet) stack entries differ from the scene")
      }
      if entries.last.map({ mount.controllers[$0.visit] === nav.topViewController }) != true {
        failures.append("outlet \(outlet) top differs from the scene")
      }
      // Overlapping outlets paint in scene order; only the front bar must receive a point press.
      let topOutlet = mount.mountOrder(mount.snapshot!.all).last(where: {
        mount.navigation[$0] != nil
      })
      if entries.count > 1 && outlet == topOutlet && !backCoveredByScene(mount, nav) {
        do { _ = try backHit(mount, nav) } catch { failures.append(String(describing: error)) }
      }
      if (nav.navigationBar.backItem != nil) != (entries.count > 1) {
        failures.append(
          "outlet \(outlet) back item must exist exactly when its stack is deeper than one")
      }
    }
  }
  return failures
}

// The UIAccessibility client projection: enter at the window, respect ancestor gates and
// element boundaries, then read each container's public enumeration. No scene row supplies it.
func windowElements(_ host: SessionView, root: NSObject? = nil) -> [NSObject] {
  var seen: Set<ObjectIdentifier> = []
  var result: [NSObject] = []
  func walk(_ object: NSObject) {
    guard seen.insert(ObjectIdentifier(object)).inserted else { return }
    if let other = object as? SessionView, other !== host { return }
    var owner =
      (object as? UIView)
      ?? ((object as? UIAccessibilityElement)?.accessibilityContainer as? UIView)
    while let view = owner {
      if view.isHidden || view.alpha <= 0 || view.accessibilityElementsHidden || view.layer.isHidden
        || view.layer.opacity <= 0
      {
        return
      }
      owner = view.superview
    }
    guard !object.accessibilityElementsHidden else { return }
    if let view = object as? UIView,
      view.isHidden || view.alpha <= 0 || view.accessibilityElementsHidden
    {
      return
    }
    if object.isAccessibilityElement {
      result.append(object)
      return
    }
    if let view = object as? UIView, let elements = view.accessibilityElements {
      elements.compactMap { $0 as? NSObject }.forEach(walk)
    } else {
      let count = object.accessibilityElementCount()
      if count != NSNotFound && count > 0 {
        for i in 0..<count {
          if let child = object.accessibilityElement(at: i) as? NSObject { walk(child) }
        }
      } else if let view = object as? UIView {
        view.subviews.forEach(walk)
      }
    }
  }
  if let start = root ?? host.window { walk(start) }
  return result
}

func windowAccessibility(_ host: SessionView) -> [[String: Any]] {
  let elements = windowElements(host)
  let ids = Dictionary(
    uniqueKeysWithValues: host.views.map { (ObjectIdentifier($0.value), $0.key) })
  #if ACCESSIBILITY
    let synthesized = Dictionary(
      uniqueKeysWithValues: host.accessObjects.map { (ObjectIdentifier($0.value.1), $0.key) })
  #else
    let synthesized = Dictionary(
      uniqueKeysWithValues: elements.compactMap { object in
        (object as? ComparedAccessibilityElement).map { (ObjectIdentifier($0), $0.node) }
      })
  #endif
  return elements.map { object in
    var row: [String: Any] = [
      "class": String(describing: type(of: object)), "label": object.accessibilityLabel ?? "",
      "traits": object.accessibilityTraits.rawValue, "frame": rect(object.accessibilityFrame),
      "value": object.accessibilityValue ?? "", "hint": object.accessibilityHint ?? "",
    ]
    let objectIdentity = ObjectIdentifier(object)
    if let node = ids[objectIdentity] ?? synthesized[objectIdentity] { row["node"] = node }
    if host.seed == "uses-identifier-as-node",
      let id = (object as? UIAccessibilityElement)?.accessibilityIdentifier,
      let node = UInt32(id)
    {
      row["node"] = node
    }
    return row
  }
}

extension SessionView {
  func beginWork() throws -> Snapshot? {
    guard let snapshot = snapshot, snapshot.header.revision != 0 else { return nil }
    let previous = Snapshot()
    try previous.apply(Revision(exact_snapshot_whole(snapshot.raw)!))
    return previous
  }
  func endWork(_ old: Snapshot?, _ revision: Revision) {
    guard let now = snapshot else { return }
    let ids = Set(now.all)
    let before = Set(old?.all ?? [])
    var geometry = Set<UInt32>()
    var ordering = Set<UInt32>()
    var gates = Set<UInt32>()
    var content = Set(revision.nodes.map { $0.node })
    content.formUnion(revision.texts.map { $0.node })
    content.formUnion(revision.fonts.map { $0.node })
    content.formUnion(revision.headings.map { $0.node })
    content.formUnion(revision.typography.map { $0.node })
    content.formUnion(revision.slops.map { $0.node })
    content.formUnion(revision.labels.map { $0.node })
    content.formUnion(revision.roles.map { $0.node })
    content.formUnion(revision.colours.map { $0.node })
    content.formUnion(revision.paints.map { $0.node })
    content.formUnion(revision.border_patterns.map { $0.node })
    content.formUnion(revision.clips.map { $0.node })
    content.formUnion(revision.stacking.map { $0.node })
    content.formUnion(
      revision.removals.filter { $0.table != SceneTable.entry.rawValue }.map {
        UInt32(truncatingIfNeeded: $0.key)
      })
    if let old = old,
      old.all.filter({ old.parent($0) < 0 }) != now.all.filter({ now.parent($0) < 0 })
    {
      ordering.formUnion(ids)
    }
    let whole = Revision(exact_snapshot_whole(now.raw)!)
    let prior = old.map { Revision(exact_snapshot_whole($0.raw)!) }
    func children(_ r: Revision, _ id: UInt32) -> [UInt32] {
      guard let n = r.nodes.first(where: { $0.node == id }) else { return [] }
      return Array(r.children[Int(n.children_offset)..<Int(n.children_offset + n.children_count)])
    }
    func projectedSiblings(_ id: UInt32) -> [UInt32] {
      var parent = now.parent(id)
      while parent >= 0 && now.node(parent).map(now.tier) != .view
        && !now.entries.contains(where: { Int64($0.node) == parent })
      { parent = now.parent(parent) }
      return parent >= 0
        ? children(whole, UInt32(parent)) : Array(whole.children.prefix(Int(whole.header.roots)))
    }
    for id in revision.stacking.map({ $0.node })
      + revision.removals.filter({ $0.table == SceneTable.paintorder.rawValue }).map({
        UInt32(truncatingIfNeeded: $0.key)
      })
    { ordering.formUnion(projectedSiblings(id)) }
    for id in ids {
      let n = now.node(id)!
      let p = old?.node(id)
      if p == nil || p!.frame != n.frame || old!.tier(p!) != now.tier(n) || p!.kind != n.kind
        || ((p!.flags ^ n.flags) & (SceneFlag.pressable | SceneFlag.scrolls)) != 0
        || p!.generation != n.generation || old!.parent(id) != now.parent(id)
      {
        geometry.insert(id)
      }
      if p == nil || old!.tier(p!) != now.tier(n) || p!.kind != n.kind
        || ((p!.flags ^ n.flags) & (SceneFlag.pressable | SceneFlag.scrolls)) != 0
        || p!.generation != n.generation
      {
        ordering.formUnion(projectedSiblings(id))
      }
      if p == nil || old!.tier(p!) != now.tier(n) || p!.flags != n.flags || p!.kind != n.kind
        || p!.generation != n.generation || old!.inert(id) != now.inert(id)
      {
        gates.insert(id)
      }
      if p != nil && old!.name(id) != now.name(id) { content.insert(id) }
      if let prior = prior, children(whole, id) != children(prior, id) {
        ordering.formUnion(children(whole, id).flatMap(projectedSiblings))
      }
    }
    func widen(_ roots: Set<UInt32>) -> Set<UInt32> {
      Set(
        ids.filter { id in
          var at = Int64(id)
          while at >= 0 {
            if roots.contains(UInt32(at)) { return true }
            at = now.parent(at)
          }
          return false
        })
    }
    geometry = widen(geometry)
    ordering = widen(ordering)
    if revision.header.whole != 0 {
      geometry = ids
      ordering = ids
      gates = ids
      content = ids
    }
    // A changed visit selects its outlet's entries and the sibling lists it crosses.
    let visits = Set(
      revision.entries.map { $0.visit }
        + revision.removals.filter { $0.table == SceneTable.entry.rawValue }.map { $0.key })
    if !visits.isEmpty {
      var outlets = Set<UInt32>()
      for entries in [old?.entries ?? [], now.entries] {
        for e in entries where visits.contains(e.visit) { outlets.insert(e.outlet) }
      }
      let roots = Set(
        ((old?.entries ?? []) + now.entries).filter { $0.node != 0 && outlets.contains($0.outlet) }
          .map { $0.node })
      geometry.formUnion(widen(roots))
      ordering.formUnion(widen(roots))
      ordering.formUnion(
        widen(Set(roots.filter { now.node($0) != nil }.flatMap(projectedSiblings))))
    }
    let retiered = Set(
      revision.raising.filter { id in
        old.flatMap { o in o.node(id).map(o.tier) } != now.node(id).map(now.tier)
      })
    let allowed = [
      "updated": content, "created": Set(revision.nodes.map { $0.node }).union(retiered),
      "removed": before.subtracting(ids).union(Set(revision.nodes.map { $0.node })).union(retiered),
      "framed": geometry, "parented": geometry.union(ordering), "gates": gates,
    ]
    var counts: [String: Int] = [:]
    for kind in ["created", "removed", "parented", "framed", "gates", "updated"] {
      let work = revisionWork[kind] ?? []
      counts[kind] = work.count
      let outside = Set(work).subtracting(allowed[kind]!)
      if !outside.isEmpty || work.count > allowed[kind]!.count {
        workFailures.append(
          "revision \(revision.header.revision) \(kind) work \(work) exceeds record scope \(allowed[kind]!.sorted())"
        )
      }
    }
    workHistory.append([
      "revision": revision.header.revision, "counts": counts, "nodes": revision.nodes.count,
      "texts": revision.texts.count, "entries": revision.entries.count,
    ])
  }
}
