import ObjectiveC
import UIKit

let chromeReadoutFlag: UInt32 = 1 << 5

// A module can install a menu anywhere in the navigation item. Replace
// only the buttons created here, in UIKit order from the outside edge.
private class ProjectedBarButton: UIBarButtonItem {
  var toolbarGroup: UInt32?
  #if BUTTON
    private var foreground: UInt64?
    func applyTint(_ id: UInt32, in scene: Snapshot, host: SessionView) {
      let ink: ExactSceneTextColour? = scene.row(id, .textcolour)
      let next = ink.map { UInt64($0.light) << 32 | UInt64($0.dark) }
      guard next != foreground else { return }
      foreground = next
      tintColor = ink.map { host.packedControlColour($0.light, $0.dark) }
    }
  #endif
}

private final class ProjectedBarSpace: ProjectedBarButton {}

@MainActor
private func groupedBarItems(_ items: [UIBarButtonItem]) -> [UIBarButtonItem]? {
  if items.isEmpty { return nil }
  guard #available(iOS 26, *), items.count > 1 else { return items }
  var result: [UIBarButtonItem] = []
  var start = 0
  // A native fixed space separates glass and lets UIKit choose the distance on either axis.
  for index in items.indices.dropFirst() {
    guard let previous = items[index - 1] as? ProjectedBarButton, !(previous is BoundBackItem),
      let next = items[index] as? ProjectedBarButton, previous.toolbarGroup != next.toolbarGroup
    else { continue }
    result.append(contentsOf: items[start..<index])
    result.append(ProjectedBarSpace(barButtonSystemItem: .fixedSpace, target: nil, action: nil))
    start = index
  }
  if start == 0 { return items }
  result.append(contentsOf: items[start...])
  return result
}

@MainActor
private func replacingProjectedButtons(
  _ current: [UIBarButtonItem]?, with buttons: [UIBarButtonItem]
) -> [UIBarButtonItem]? {
  guard let current, current.contains(where: { !($0 is ProjectedBarButton) }) else {
    return groupedBarItems(buttons)
  }
  var replacements = buttons.makeIterator()
  var result = current.compactMap { item -> UIBarButtonItem? in
    if item is ProjectedBarSpace { return nil }
    return item is ProjectedBarButton ? replacements.next() : item
  }
  result.append(contentsOf: replacements)
  // The guard and native pop action live on the first leading item.
  if let back = buttons.first as? BoundBackItem, let index = result.firstIndex(of: back), index > 0
  {
    result.insert(result.remove(at: index), at: 0)
  }
  return groupedBarItems(result)
}

private struct WeakViewRef: Equatable {
  weak var view: UIView?
  static func == (lhs: Self, rhs: Self) -> Bool { lhs.view === rhs.view }
}

private struct ChromeBarItemKey: Equatable {
  let group: UInt32?
  let id, generation, flags: UInt32
  let spec: String
  let testId: String?
  let readout: WeakViewRef?
}

private struct ChromeBackKey: Equatable {
  let id: UInt32
  let testId: String?
  let disabled: Bool
}

private final class BoundBackItem: ProjectedBarButton {
  var guardAction: UIAction?
}

extension UINavigationItem {
  // UIKit synthesizes another Back button if backAction stays set while a
  // custom item hides the system button. Keep the guard on the visible item.
  var routeBackAction: UIAction? {
    get { (leftBarButtonItem as? BoundBackItem)?.guardAction ?? backAction }
    set {
      if let bound = leftBarButtonItem as? BoundBackItem {
        bound.guardAction = newValue
      } else {
        backAction = newValue
      }
    }
  }

  fileprivate func installLeadingItems(_ items: [UIBarButtonItem]) {
    let previous = leftBarButtonItem as? BoundBackItem
    let bound = items.first as? BoundBackItem
    let action = routeBackAction
    if let bound {
      bound.guardAction = action
      if backAction != nil { backAction = nil }
    }
    hidesBackButton = bound != nil
    leftItemsSupplementBackButton = bound == nil && !items.isEmpty
    leftBarButtonItems = items.isEmpty ? nil : items
    if previous != nil && bound == nil { backAction = action }
    previous?.guardAction = nil
  }
}

private struct ChromeBarSignature: Equatable {
  let back: ChromeBackKey?
  let leading: [ChromeBarItemKey]
  let trailing: [ChromeBarItemKey]
}

// Keep title styling local to the item. A controller can outlive the heading
// that supplied its font, or change between transparent and standard edges.
@MainActor
private final class ChromeTitle {
  weak var controller: UIViewController?
  private let saved: [UINavigationBarAppearance?]
  private var weight: UInt32 = 0
  private var transparent = false
  private(set) var subtitle: UInt32 = 0

  init(_ controller: UIViewController) {
    self.controller = controller
    let item = controller.navigationItem
    saved = [
      item.standardAppearance, item.compactAppearance, item.scrollEdgeAppearance,
      item.compactScrollEdgeAppearance,
    ]
  }

  func apply(
    _ row: ExactSceneChrome?, in scene: Snapshot, traits: UITraitCollection, on bar: UINavigationBar
  ) {
    let previous = subtitle
    subtitle = row?.subtitle ?? 0
    if subtitle != 0 || previous != 0 { updateSubtitle(in: scene) }
    let next = row?.title_weight ?? 0
    let clear = row?.mode == 2
    if next != weight || clear != transparent {
      weight = next
      transparent = clear
      updateAppearance(traits, on: bar)
    }
  }

  func updateSubtitle(in scene: Snapshot) {
    #if os(iOS)
      if #available(iOS 26.0, *), let item = controller?.navigationItem {
        let raw = subtitle == 0 ? "" : scene.text(subtitle)
        let text = raw.components(separatedBy: CharacterSet(charactersIn: " \t\n\r"))
          .filter { !$0.isEmpty }.joined(separator: " ")
        let value = text.isEmpty ? nil : text
        if item.subtitle != value { item.subtitle = value }
      }
    #endif
  }

  func updateAppearance(_ traits: UITraitCollection, on pending: UINavigationBar? = nil) {
    guard let controller else { return }
    let item = controller.navigationItem
    let bar = pending ?? controller.navigationController?.navigationBar
    func face(_ index: Int, _ base: UINavigationBarAppearance?) -> UINavigationBarAppearance? {
      let clear = index >= 2 && transparent
      if !clear && weight == 0 { return saved[index] }
      let appearance: UINavigationBarAppearance
      if clear {
        appearance = UINavigationBarAppearance()
        appearance.configureWithTransparentBackground()
      } else {
        let original =
          saved[index] ?? base ?? bar?.standardAppearance ?? UINavigationBarAppearance()
        appearance = original.copy()
      }
      #if TEXT_STYLES
        if weight != 0 {
          func font(_ style: UIFont.TextStyle) -> UIFont {
            let size = UIFont.preferredFont(forTextStyle: style, compatibleWith: traits).pointSize
            return .systemFont(ofSize: size, weight: textWeight(weight))
          }
          appearance.titleTextAttributes[.font] = font(.headline)
          #if !os(tvOS)
            appearance.largeTitleTextAttributes[.font] = font(.largeTitle)
          #endif
        }
      #endif
      return appearance
    }
    item.standardAppearance = face(0, bar?.standardAppearance)
    item.compactAppearance = face(1, bar?.compactAppearance)
    item.scrollEdgeAppearance = face(2, bar?.scrollEdgeAppearance)
    item.compactScrollEdgeAppearance = face(3, bar?.compactScrollEdgeAppearance)
  }
}

@MainActor
final class ChromeBarCache {
  private static let key = unsafeBitCast(ChromeBarCache.self, to: UnsafeRawPointer.self)
  private struct Entry {
    weak var controller: UIViewController?
    var signature: ChromeBarSignature
  }
  struct BackBinding {
    weak var controller: UIViewController?
    var routeNode: UInt32
  }
  private var entries: [ObjectIdentifier: Entry] = [:]
  fileprivate var titles: [ObjectIdentifier: ChromeTitle] = [:]
  var itemsByNode: [UInt32: UIBarButtonItem] = [:]
  var routeOfItem: [UInt32: UInt32] = [:]
  var releasedReadouts: [UInt32] = []
  var backByNode: [UInt32: BackBinding] = [:]

  func sharingButton(_ id: UInt32, window: UIWindow) -> (UIViewController, UIBarButtonItem)? {
    guard let item = itemsByNode[id] else { return nil }
    for entry in entries.values {
      guard let controller = entry.controller, controller.viewIfLoaded?.window === window,
        let nav = controller.navigationController, nav.topViewController === controller,
        !nav.isNavigationBarHidden
      else { continue }
      let bar = controller.navigationItem
      if bar.leftBarButtonItems?.contains(item) == true
        || bar.rightBarButtonItems?.contains(item) == true
      {
        return (controller, item)
      }
    }
    return nil
  }

  @discardableResult
  fileprivate func updateSignature(
    _ next: ChromeBarSignature?, for controller: UIViewController, route: UInt32
  ) -> Bool {
    let key = ObjectIdentifier(controller)
    if let old = entries[key], next == nil || old.controller === controller {
      guard old.signature != next else { return false }
      let trackReadouts = chromeReadoutCacheEnabled(self)
      for item in old.signature.leading + old.signature.trailing {
        if trackReadouts, (item.flags & chromeReadoutFlag) != 0 { releasedReadouts.append(item.id) }
        if routeOfItem[item.id] == route {
          itemsByNode[item.id] = nil
          routeOfItem[item.id] = nil
        }
      }
    }
    entries[key] = next.map { Entry(controller: controller, signature: $0) }
    return true
  }

  func prune(liveControllers: Set<ObjectIdentifier>, isLiveNode: (UInt32) -> Bool) {
    let trackReadouts = chromeReadoutCacheEnabled(self)
    entries = entries.filter { key, entry in
      let keep = entry.controller != nil && liveControllers.contains(key)
      if trackReadouts, !keep {
        for item in entry.signature.leading + entry.signature.trailing
        where (item.flags & chromeReadoutFlag) != 0 {
          releasedReadouts.append(item.id)
        }
      }
      return keep
    }
    let retained: Set<UInt32>? =
      trackReadouts
      ? Set(entries.values.flatMap { ($0.signature.leading + $0.signature.trailing).map(\.id) })
      : nil
    for id in Array(itemsByNode.keys) where retained?.contains(id) == false || !isLiveNode(id) {
      itemsByNode[id] = nil
      routeOfItem[id] = nil
    }
    titles = titles.filter { key, title in title.controller != nil && liveControllers.contains(key)
    }
    backByNode = backByNode.filter { id, binding in
      isLiveNode(id)
        && binding.controller.map { liveControllers.contains(ObjectIdentifier($0)) } == true
    }
  }

  static func attached(to view: SessionView) -> ChromeBarCache? {
    objc_getAssociatedObject(view, key) as? ChromeBarCache
  }

  static func ensure(on view: SessionView) -> ChromeBarCache {
    if let existing = attached(to: view) { return existing }
    let cache = ChromeBarCache()
    objc_setAssociatedObject(view, key, cache, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
    return cache
  }
}

private func decodeChromeItemSpec(_ raw: String) -> (String, String, String) {
  let bytes = Array(raw.utf8)
  var pos = 0
  func readField() -> String {
    var len = 0
    let start = pos
    while pos < bytes.count, bytes[pos] >= 48, bytes[pos] <= 57 {
      len = len &* 10 &+ Int(bytes[pos] - 48)
      pos += 1
    }
    guard pos > start, pos < bytes.count, bytes[pos] == 58 else { return "" }
    pos += 1
    guard len >= 0, pos + len <= bytes.count else { return "" }
    defer { pos += len }
    return String(decoding: bytes[pos..<(pos + len)], as: UTF8.self)
  }
  return (readField(), readField(), readField())
}

@MainActor func hidesNavigationBar(_ host: SessionView, _ entries: [ExactSceneEntry]) -> Bool {
  entries.last.flatMap { host.chrome($0.node) }.map { $0.bar == 2 } ?? (entries.count <= 1)
}

extension SessionView {
  func chrome(_ id: UInt32) -> ExactSceneChrome? { snapshot?.row(id, .chrome) }
  private func chromeSideText(_ table: SceneTable, _ id: UInt32) -> String {
    guard let s = snapshot else { return "" }
    return stringBytes { exact_snapshot_side_text(s.raw, table.rawValue, UInt64(id), $0) }
  }
  func chromeTitle(_ id: UInt32) -> String { chromeSideText(.chrome, id) }
  func chromeRect(_ entry: ExactSceneEntry) -> CGRect {
    guard let c = controllers[entry.visit] else { return bounds }
    #if VIEWPORT
      if viewportCover { return c.view.bounds }
    #endif
    return chrome(entry.node)?.mode == 2 ? c.view.bounds : c.view.safeAreaLayoutGuide.layoutFrame
  }
  var nativeContentRect: CGRect? {
    if let rect = tabBarContentRectHook(self) { return rect }
    guard let outlet = viewportOutlet, let e = entryGroups()[outlet]?.last,
      let c = controllers[e.visit]
    else { return nil }
    let content = chromeRect(e)
    let whole = c.view.bounds
    // The viewport pays only the platform's insets. An authored outlet may occupy
    // part of the session; feeding its height back into layout shrinks it each turn.
    return bounds.inset(
      by: UIEdgeInsets(
        top: content.minY - whole.minY, left: content.minX - whole.minX,
        bottom: whole.maxY - content.maxY, right: whole.maxX - content.maxX))
  }
  func chromeItemSpec(_ id: UInt32) -> String { chromeSideText(.chromeitem, id) }
  func chromeOwnsBackTestIdentifier(_ id: UInt32) -> Bool {
    ChromeBarCache.attached(to: self)?.backByNode[id]?.controller != nil
  }
  func bindChromeBackItem(
    _ controller: UIViewController, routeNode: UInt32, chrome row: ExactSceneChrome?
  ) {
    #if TEST_IDENTIFIERS || BACK_GUARDS
      guard let row, row.bar != 2, row.back != 0 else { return }
      let cache = ChromeBarCache.ensure(on: self)
      cache.backByNode[row.back] = ChromeBarCache.BackBinding(
        controller: controller, routeNode: routeNode)
      projectBackTestIdentifier(row.back, native: true)
    #endif
  }
  private func syncChromeBackBindings(for entries: [ExactSceneEntry]) -> Bool {
    let hidden = hidesNavigationBar(self, entries)
    #if TEST_IDENTIFIERS || BACK_GUARDS
      let cache = ChromeBarCache.ensure(on: self)
      var active = Set<UInt32>()
      if !hidden {
        for entry in entries.dropFirst() {
          guard let c = controllers[entry.visit], let row = chrome(entry.node),
            row.bar != 2, row.back != 0
          else { continue }
          active.insert(row.back)
          bindChromeBackItem(c, routeNode: entry.node, chrome: row)
        }
      }
      let routes = Set(entries.map(\.node))
      for (id, binding) in cache.backByNode
      where routes.contains(binding.routeNode) && !active.contains(id) {
        cache.backByNode.removeValue(forKey: id)
        projectBackTestIdentifier(id, native: false)
      }
    #endif
    return hidden
  }
  func sharingBarItem(_ id: UInt32, in window: UIWindow) -> (UIViewController, UIBarButtonItem)? {
    ChromeBarCache.attached(to: self)?.sharingButton(id, window: window)
  }
  var projectedBarItems: [UInt32: UIBarButtonItem] {
    ChromeBarCache.attached(to: self)?.itemsByNode ?? [:]
  }
  #if BUTTON
    func refreshChromeItemTints(_ touched: Set<UInt32>) {
      guard let snapshot, let cache = ChromeBarCache.attached(to: self) else { return }
      for (id, item) in cache.itemsByNode where touched.contains(id) {
        (item as? ProjectedBarButton)?.applyTint(id, in: snapshot, host: self)
      }
    }
  #endif
  func updateChromeBarItemTestIdentifier(_ id: UInt32, _ identifier: String?) {
    guard let cache = ChromeBarCache.attached(to: self) else { return }
    let next = (identifier?.isEmpty == false) ? identifier : nil
    if let item = cache.itemsByNode[id], item.accessibilityIdentifier != next {
      item.accessibilityIdentifier = next
    }
    if let binding = cache.backByNode[id], let controller = binding.controller, let s = snapshot {
      applyChromeBarItems(
        controller, routeNode: binding.routeNode, chrome: chrome(binding.routeNode), in: s)
    }
  }
  func applyChromeBarItems(
    _ controller: UIViewController, routeNode: UInt32, chrome: ExactSceneChrome?, in s: Snapshot
  ) {
    let cache = ChromeBarCache.ensure(on: self)
    let backKey: ChromeBackKey?
    #if TEST_IDENTIFIERS || BACK_GUARDS
      if let backNode = chrome?.back, cache.backByNode[backNode]?.controller === controller,
        let node = s.node(backNode)
      {
        let identifier = testIdentifier(backNode).flatMap { $0.isEmpty ? nil : $0 }
        let disabled = node.flags & SceneFlag.disabled != 0
        backKey =
          disabled || identifier != nil
          ? ChromeBackKey(id: backNode, testId: identifier, disabled: disabled) : nil
      } else {
        backKey = nil
      }
    #else
      backKey = nil
    #endif
    let hasHeader = chrome != nil && chrome?.bar != 2 && chrome?.header != 0
    guard hasHeader || backKey != nil else {
      cache.updateSignature(nil, for: controller, route: routeNode)
      let bar = controller.navigationItem
      if bar.hidesBackButton
        || bar.leftBarButtonItems?.contains(where: { $0 is ProjectedBarButton }) == true
      {
        bar.installLeadingItems(replacingProjectedButtons(bar.leftBarButtonItems, with: []) ?? [])
      }
      if bar.rightBarButtonItems?.contains(where: { $0 is ProjectedBarButton }) == true {
        bar.rightBarButtonItems = replacingProjectedButtons(bar.rightBarButtonItems, with: [])
      }
      return
    }
    var leadingRows: [(UInt32, ExactSceneChromeItem, UInt32?)] = []
    var trailingRows: [(UInt32, ExactSceneChromeItem, UInt32?)] = []
    if let chrome, hasHeader {
      var stack = s.children(chrome.header).reversed().map { ($0, UInt32?.none) }
      var seen = Set<UInt32>()
      while let (id, group) = stack.popLast() {
        guard seen.insert(id).inserted else { continue }
        if let item: ExactSceneChromeItem = s.row(id, .chromeitem),
          item.route == routeNode, item.header == chrome.header
        {
          guard let node = s.node(id), node.kind != SceneKind.field.rawValue else { continue }
          if (item.flags & 1) != 0 {
            trailingRows.append((node.generation, item, group))
          } else {
            leadingRows.append((node.generation, item, group))
          }
          continue
        }
        let children = s.children(id)
        if children.isEmpty { continue }
        let enclosing = s.role(id) == .group ? id : group
        for child in children.reversed() { stack.append((child, enclosing)) }
      }
      leadingRows.sort { $0.1.ordinal < $1.1.ordinal }
      trailingRows.sort { $0.1.ordinal < $1.1.ordinal }
    }
    func itemKey(_ generation: UInt32, _ row: ExactSceneChromeItem, _ group: UInt32?)
      -> ChromeBarItemKey
    {
      let id = row.node
      let tid = testIdentifier(id)
      let isReadout = (row.flags & chromeReadoutFlag) != 0
      let rawSpec = chromeItemSpec(id)
      let label = isReadout ? decodeChromeItemSpec(rawSpec).2 : ""
      let spec = isReadout ? "0:0:\(label.utf8.count):\(label)" : rawSpec
      return ChromeBarItemKey(
        group: group, id: id, generation: generation, flags: row.flags, spec: spec,
        testId: (tid?.isEmpty == false) ? tid : nil,
        readout: isReadout ? WeakViewRef(view: views[id]) : nil)
    }
    let sig = ChromeBarSignature(
      back: backKey,
      leading: leadingRows.map(itemKey), trailing: trailingRows.map(itemKey))
    guard cache.updateSignature(sig, for: controller, route: routeNode) else { return }
    func makeBarItem(_ item: ChromeBarItemKey) -> UIBarButtonItem? {
      let (id, generation) = (item.id, item.generation)
      let (title, symbol, label) = decodeChromeItemSpec(item.spec)
      if (item.flags & chromeReadoutFlag) != 0 {
        guard let view = item.readout?.view else { return nil }
        let readout = ProjectedBarButton(customView: view)
        view.isUserInteractionEnabled = false
        if #available(iOS 26, *) { readout.hidesSharedBackground = true }
        if !label.isEmpty { readout.accessibilityLabel = label }
        readout.accessibilityIdentifier = item.testId
        cache.itemsByNode[id] = readout
        cache.routeOfItem[id] = routeNode
        return readout
      }
      let image = symbolImage(symbol, points: 22)
      let action = UIAction(title: image == nil ? title : "", image: image) { [weak self] _ in
        guard let self, let snap = snapshot, snap.acceptsTarget(id, generation: generation) else {
          return
        }
        self.dispatchPress(id, generation: generation, snapshot: snap)
      }
      let barButton = ProjectedBarButton(primaryAction: action)
      barButton.toolbarGroup = item.group
      if let menu = barMenu(self, id, barButton) {
        barButton.primaryAction = nil
        barButton.title = image == nil ? title : nil
        barButton.image = image
        barButton.menu = menu
      }
      barButton.isEnabled = (item.flags & (1 << 1)) == 0
      let a11yLabel = !label.isEmpty ? label : title
      if !a11yLabel.isEmpty {
        // UIKit reads the item's title when it moves an icon into the overflow menu.
        if image != nil || title.isEmpty { barButton.title = a11yLabel }
        barButton.accessibilityLabel = a11yLabel
      }
      if let testId = item.testId {
        barButton.accessibilityIdentifier = testId
      }
      #if BUTTON
        barButton.applyTint(id, in: s, host: self)
      #endif
      projectChromeBadge(self, id, barButton)
      cache.itemsByNode[id] = barButton
      cache.routeOfItem[id] = routeNode
      return barButton
    }
    var leftItems: [UIBarButtonItem] = []
    if let back = sig.back {
      let backButton = BoundBackItem()
      backButton.primaryAction = UIAction(title: "", image: UIImage(systemName: "chevron.backward"))
      {
        [weak controller, weak backButton] _ in
        guard let controller, let backButton, backButton.isEnabled,
          controller.navigationItem.leftBarButtonItem === backButton,
          controller.navigationController?.topViewController === controller
        else { return }
        if let backAction = backButton.guardAction {
          backAction.performWithSender(nil, target: nil)
        } else {
          controller.navigationController?.popViewController(animated: true)
        }
      }
      backButton.isEnabled = !back.disabled
      backButton.accessibilityLabel = "Back"
      backButton.accessibilityIdentifier = back.testId
      leftItems.append(backButton)
    }
    leftItems.append(contentsOf: sig.leading.compactMap { makeBarItem($0) })
    let bar = controller.navigationItem
    bar.installLeadingItems(
      replacingProjectedButtons(bar.leftBarButtonItems, with: leftItems) ?? [])
    // UIKit places rightBarButtonItems right-to-left (index 0 at the trailing edge),
    // so reverse authored left-to-right trailing order to preserve visual order.
    bar.rightBarButtonItems = replacingProjectedButtons(
      bar.rightBarButtonItems, with: sig.trailing.reversed().compactMap { makeBarItem($0) })
  }

  @discardableResult
  func projectChromeTitle(
    _ c: UIViewController, _ node: UInt32, in scene: Snapshot, on bar: UINavigationBar
  ) -> ExactSceneChrome? {
    let row = chrome(node)
    if !arrangementOwnsBar(self, c) {
      c.navigationItem.largeTitleDisplayMode = row?.large == 1 ? .always : .never
    }
    syncBlankLargeTitle(self, c, node)
    let key = ObjectIdentifier(c)
    let prior = ChromeBarCache.attached(to: self)?.titles[key]
    let styled = row.map { $0.mode == 2 || $0.subtitle != 0 || $0.title_weight != 0 } ?? false
    guard styled || prior != nil else { return row }
    let title = prior.flatMap { $0.controller === c ? $0 : nil } ?? ChromeTitle(c)
    title.apply(row, in: scene, traits: traitCollection, on: bar)
    ChromeBarCache.ensure(on: self).titles[key] = styled ? title : nil
    return row
  }

  func refreshChromeTitles(_ touched: Set<UInt32>?) {
    guard let cache = ChromeBarCache.attached(to: self), let scene = snapshot else { return }
    for title in cache.titles.values {
      if let touched {
        if title.subtitle != 0 && touched.contains(title.subtitle) {
          title.updateSubtitle(in: scene)
        }
      } else {
        title.updateAppearance(traitCollection)
      }
    }
  }

  func applyModalChrome() {
    guard let s = snapshot else { return }
    for modalGroup in modalEntryGroups() {
      guard let nav = modals.navigation[modalGroup.group] else { continue }
      applyBar(nav, modalGroup.entries, s) {
        deferPendingModalBarHidden(self, group: modalGroup.group, hidden: $0)
      }
    }
    if let (nav, entry) = inspectorChrome(self) {
      refreshInspectorPaint(self, nav, entry)
      applyBar(nav, [entry], s)
    }
    scheduleModalBoundsSyncHook(self)
  }
  private func scrollEnd(_ reader: UIScrollView) -> CGFloat {
    reader.contentSize.height + reader.adjustedContentInset.bottom - reader.bounds.height
  }
  private func applyBar(
    _ nav: UINavigationController, _ entries: [ExactSceneEntry], _ s: Snapshot,
    column: Bool = false, deferHidden: (Bool) -> Bool = { _ in false }
  ) {
    // A pushed page can hide its bar without changing the result root's title style.
    let results = column ? searchDetailRoot(nav) : nil
    let hidden =
      syncChromeBackBindings(for: entries)
      && !(results != nil && nav.topViewController === results)
    // Hide before clearing a large title so UIKit can expand it again on Back.
    let pending = deferHidden(hidden)
    if hidden && !pending { nav.setNavigationBarHidden(true, animated: false) }
    nav.navigationBar.prefersLargeTitles =
      results != nil || entries.contains { chrome($0.node)?.large == 1 }
      || (nav.navigationBar.prefersLargeTitles && arrangementOwnsBar(self, nav))
    let zeroIsView = column && allowZeroScrollSeed()
    for entry in entries {
      guard let c = controllers[entry.visit] else { continue }
      if column { worked("chrome", entry.node) }
      let r = projectChromeTitle(c, entry.node, in: s, on: nav.navigationBar)
      let scroll = r.flatMap {
        $0.scroll != 0 || zeroIsView ? views[$0.scroll] as? UIScrollView : nil
      }
      if !arrangementOwnsBar(self, c) {
        let reader = scroll ?? nativeRootScrollView(self, views[entry.node] ?? c.viewIfLoaded)
        // When a fitting document first gains travel, UIKit can anchor its
        // old bottom to the new bottom. It was resting at the top as well.
        let top = reader.map { -$0.adjustedContentInset.top }
        let atTop = reader?.contentOffset.y == top
        let fitted = atTop && reader.map { scrollEnd($0) <= $0.contentOffset.y } == true
        c.setContentScrollView(reader, for: .top)
        if atTop, let reader, !reader.isTracking, !reader.isDragging, !reader.isDecelerating {
          let adjusted = -reader.adjustedContentInset.top
          if adjusted != top,
            reader.contentOffset.y == top
              || (fitted && abs(reader.contentOffset.y - scrollEnd(reader)) <= 0.5)
          {
            reader.contentOffset.y = adjusted
          }
        }
      }
      applyChromeBarItems(c, routeNode: entry.node, chrome: r, in: s)
    }
    if pending { return }
    if !hidden { nav.setNavigationBarHidden(false, animated: false) }
    nav.view.layoutIfNeeded()
    restoreBarEdge(nav)
  }
  func applyNavigationChrome(
    changed: Bool, coverage: Set<UInt32>, itemRoutes: Set<UInt32> = [], gates: Set<UInt32> = [],
    nodesRemoved: Bool = false
  ) {
    guard let s = snapshot else { return }
    if !changed, !gates.isEmpty, let cache = ChromeBarCache.attached(to: self),
      !cache.backByNode.isEmpty
    {
      for node in gates {
        guard let binding = cache.backByNode[node], !itemRoutes.contains(binding.routeNode),
          let controller = binding.controller
        else { continue }
        applyChromeBarItems(
          controller, routeNode: binding.routeNode, chrome: chrome(binding.routeNode), in: s)
      }
    }
    for (outlet, group) in changed ? entryGroups() : [:] {
      for (col, colGroup) in Dictionary(grouping: group, by: \.column) {
        guard let nav = (col == 0 ? navigation[outlet] : splitColumnNav(outlet, col)) else {
          continue
        }
        applyBar(nav, colGroup, s, column: true) {
          deferPendingNavigationBarHidden(self, outlet: outlet, column: col, hidden: $0)
        }
      }
    }
    if changed {
      applyModalChrome()
    } else if !itemRoutes.isEmpty {
      func refreshItems(_ group: [ExactSceneEntry]) {
        for entry in group where itemRoutes.contains(entry.node) {
          guard let c = controllers[entry.visit] else { continue }
          applyChromeBarItems(c, routeNode: entry.node, chrome: chrome(entry.node), in: s)
        }
      }
      for group in entryGroups().values { refreshItems(group) }
      if let (nav, entry) = inspectorChrome(self), itemRoutes.contains(entry.node),
        let c = nav.topViewController
      {
        applyChromeBarItems(c, routeNode: entry.node, chrome: chrome(entry.node), in: s)
      }
      for group in modalEntryGroups() { refreshItems(group.entries) }
    }
    for id in coverage {
      guard let view = views[id] else { continue }
      let row: ExactSceneCovered? = s.row(id, .covered)
      worked("visibility", id)
      let hidden = row?.whole == 1
      if view.isHidden != hidden { view.isHidden = hidden }
    }
    if changed || nodesRemoved, let cache = ChromeBarCache.attached(to: self) {
      cache.prune(
        liveControllers: Set(controllers.values.map(ObjectIdentifier.init)),
        isLiveNode: { s.node($0) != nil })
    }
    remountReleasedReadoutsHook(self, s)
  }
}
private func restoreBarEdge<T: UIViewController>(_: T) {}
private func tabBarContentRectHook<T: UIView>(_: T) -> CGRect? { nil }
private func scheduleModalBoundsSyncHook<T: UIView>(_: T) {}
private func inspectorChrome<T: UIView>(_: T) -> (UINavigationController, ExactSceneEntry)? { nil }
private func deferPendingNavigationBarHidden<T: UIView>(
  _: T, outlet: UInt32, column: UInt32, hidden: Bool
) -> Bool { false }
private func deferPendingModalBarHidden<T: UIView>(_: T, group: UInt32, hidden: Bool) -> Bool {
  false
}
private func refreshInspectorPaint<T: UIView>(_: T, _: UINavigationController, _: ExactSceneEntry?)
{}
@inline(__always) private func searchDetailRoot<T: UINavigationController>(_: T)
  -> UIViewController?
{
  nil
}

@MainActor
func syncBlankLargeTitle(_ host: SessionView, _ c: UIViewController, _ node: UInt32) {
  let raw = host.chromeTitle(node)
  let blank = raw.unicodeScalars.allSatisfy {
    $0.properties.isWhitespace || $0.properties.isDefaultIgnorableCodePoint
  }
  // UIKit quotes invisible titles; reserve a large title line separately on iOS 26+.
  c.title = blank ? "" : raw
  if #available(iOS 26.0, *) {
    let large =
      blank && !raw.isEmpty && c.navigationItem.largeTitleDisplayMode == .always ? raw : nil
    if c.navigationItem.largeTitle != large { c.navigationItem.largeTitle = large }
  }
}
@inline(__always) private func arrangementOwnsBar<T: UIView>(_: T, _: UIViewController) -> Bool {
  false
}
@MainActor @inline(__always) private func chromeReadoutCacheEnabled<T: AnyObject>(_: T) -> Bool {
  false
}
@MainActor @inline(__always) private func remountReleasedReadoutsHook<T: UIView>(_: T, _: Snapshot)
{}
@MainActor @inline(__always)
private func nativeRootScrollView<T: UIView>(_: T, _: UIView?) -> UIScrollView? { nil }
