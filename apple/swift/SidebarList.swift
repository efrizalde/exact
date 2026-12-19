import UIKit

@MainActor final class SidebarLists {
  fileprivate var inspectorScroll: UInt32 = 0
  fileprivate var inspectorCards: [UInt32: UIView] = [:]
  fileprivate var columns: [ObjectIdentifier: SidebarColumn] = [:]
}

@MainActor private final class SidebarColumn {
  weak var primary: UINavigationController?
  weak var detail: UINavigationController?
  weak var page: UIView?
  private weak var content: UIView?
  private var saved: (UIColor?, Bool)?
  var scroll: UInt32 = 0
  var flags: UInt32 = 0
  var visit: UInt64?
  var fills = Set<UInt32>()
  var cards = Set<UInt32>()
  private var disclosures: [UInt32: UIView] = [:]
  private var highlight: UIView?
  private var addedTrait = false

  func mount(_ next: UIView?) {
    guard next !== content else { return }
    if let saved {
      content?.backgroundColor = saved.0
      content?.isOpaque = saved.1
    }
    content = next
    saved = next.map { ($0.backgroundColor, $0.isOpaque) }
    next?.backgroundColor = .clear
    next?.isOpaque = false
  }

  func select(_ row: UIView?) {
    if let highlight, let row, highlight.superview === row {
      if addedTrait { row.accessibilityTraits.insert(.selected) }
      return
    }
    if addedTrait { highlight?.superview?.accessibilityTraits.remove(.selected) }
    highlight?.removeFromSuperview()
    highlight = nil
    guard #available(iOS 26.0, *), let row else { return }
    addedTrait = !row.accessibilityTraits.contains(.selected)
    row.accessibilityTraits.insert(.selected)
    let traits = row.traitCollection.modifyingTraits { $0.listEnvironment = .sidebar }
    var state = UICellConfigurationState(traitCollection: traits)
    state.isSelected = true
    let config = UIBackgroundConfiguration.listCell().updated(for: state)
    let plate = UIView(frame: row.bounds)
    plate.autoresizingMask = [.flexibleWidth, .flexibleHeight]
    plate.isUserInteractionEnabled = false
    plate.backgroundColor = config.resolvedBackgroundColor(for: row.tintColor)
    plate.layer.cornerRadius = config.cornerRadius
    plate.layer.cornerCurve = .continuous
    row.insertSubview(plate, at: 0)
    highlight = plate
  }

  func display(
    _ host: SessionView, _ scene: Snapshot, _ next: UIView?, _ chrome: ExactSceneChrome?,
    _ destination: UInt64?
  ) {
    page = next
    flags = chrome?.implicit_backgrounds ?? 0
    scroll = chrome?.scroll ?? 0
    visit = destination
    let oldCards = cards
    let oldFills = fills
    cards.removeAll(keepingCapacity: true)
    fills.removeAll(keepingCapacity: true)
    var arrows: [UInt32: UIView] = [:]
    var matches: [UInt32] = []
    let path = destination.map { visit in
      stringBytes { exact_snapshot_side_text(scene.raw, SceneTable.entry.rawValue, visit, $0) }
    }
    if scroll != 0 {
      for section in scene.children(scroll) {
        for card in scene.children(section) {
          for id in scene.children(card) {
            guard let site: ExactSceneSite = scene.row(id, .site), site.grouped_edges & 1 != 0
            else {
              continue
            }
            cards.insert(card)
            guard let href: ExactSceneHref = scene.row(id, .href), href.external == 0 else {
              continue
            }
            if let path, !path.isEmpty,
              path
                == stringBytes({
                  exact_snapshot_side_text(scene.raw, SceneTable.href.rawValue, UInt64(id), $0)
                })
            {
              matches.append(id)
            }
            let children = scene.children(id)
            if children.count > 1, let tail = children.last,
              let child = scene.node(tail), groupedSymbol(scene, child),
              host.currentImageSource(scene, tail) == "chevron.forward",
              let arrow = host.views[tail], !arrow.isHidden || disclosures[tail] === arrow
            {
              arrows[tail] = arrow
            }
          }
        }
      }
    }
    for (id, view) in disclosures where arrows[id] !== view { view.isHidden = false }
    for view in arrows.values where !view.isHidden { view.isHidden = true }
    disclosures = arrows
    select(matches.count == 1 ? host.views[matches[0]] : nil)
    mount(cards.isEmpty ? nil : next)
    if !cards.isEmpty, let chrome, let next {
      fills = cards
      if chrome.implicit_backgrounds & 1 != 0 { fills.insert(UInt32(next.tag)) }
      if chrome.implicit_backgrounds & 2 != 0 { fills.insert(scroll) }
    }
    // A fold changes ownership even if every scene paint row stayed identical.
    for id in oldFills.symmetricDifference(fills) { host.style(id) }
    host.groupedLines.draw(host, scene, oldCards.symmetricDifference(cards))
  }
}

@MainActor func refreshSidebar(
  _ host: SessionView, _ primary: UINavigationController,
  _ detail: UINavigationController?, force: Bool
) {
  guard let scene = host.snapshot else { return }
  let lists = host.groupedLines.sidebars
  let key = ObjectIdentifier(primary)
  guard let detail, let content = primary.topViewController?.viewIfLoaded,
    let id = UInt32(exactly: content.tag), let chrome = host.chrome(id), chrome.scroll != 0
  else {
    lists.columns.removeValue(forKey: key)?.display(host, scene, nil, nil, nil)
    return
  }
  let visit = detail.viewControllers.first?.viewIfLoaded.flatMap { view in
    UInt32(exactly: view.tag).flatMap { host.entryByNode[$0]?.visit }
  }
  let column = lists.columns[key] ?? SidebarColumn()
  if column.primary !== primary {
    column.primary = primary
    lists.columns[key] = column
  }
  column.detail = detail
  if force || column.page !== content || column.scroll != chrome.scroll
    || column.flags != chrome.implicit_backgrounds || column.visit != visit
  {
    column.display(host, scene, content, chrome, visit)
  }
}

// Only the compiler's card enclosing a marked row gets the system background.
// Keep the color dynamic so UIKit can resolve it against the inspector material.
@MainActor func refreshInspectorCards(
  _ host: SessionView, _ scroll: UInt32, force: Bool = false
) {
  let lists = host.groupedLines.sidebars
  guard force || lists.inspectorScroll != scroll else { return }
  var cards = Set<UInt32>()
  if scroll != 0, let scene = host.snapshot {
    for section in scene.children(scroll) {
      for card in scene.children(section) {
        if scene.children(card).contains(where: { row in
          guard let site: ExactSceneSite = scene.row(row, .site) else { return false }
          return site.grouped_edges & 1 != 0
        }) {
          cards.insert(card)
        }
      }
    }
  }
  lists.inspectorScroll = scroll
  for id in cards.symmetricDifference(lists.inspectorCards.keys) {
    if let plate = lists.inspectorCards.removeValue(forKey: id) {
      plate.removeFromSuperview()
    } else {
      let plate = UIView()
      plate.isUserInteractionEnabled = false
      plate.autoresizingMask = [.flexibleWidth, .flexibleHeight]
      plate.backgroundColor = .secondarySystemGroupedBackground
      lists.inspectorCards[id] = plate
    }
    host.style(id)
  }
}

@MainActor func resetInspectorCard(_ host: SessionView, _ id: UInt32, _ view: UIView) {
  if let plate = host.groupedLines.sidebars.inspectorCards[id], plate.superview === view {
    plate.removeFromSuperview()
  }
}

@MainActor func updateSidebars(
  _ host: SessionView, _ touched: Set<UInt32>, _ ancestors: Set<UInt32>
) {
  let lists = host.groupedLines.sidebars
  if lists.inspectorScroll != 0, ancestors.contains(lists.inspectorScroll) {
    refreshInspectorCards(host, lists.inspectorScroll, force: true)
  }
  for column in lists.columns.values {
    guard let primary = column.primary else { continue }
    // Moving the viewport alone leaves the card contents and selection intact.
    let descendants = ancestors.contains(column.scroll)
    if descendants || touched.contains(column.scroll)
      || column.page.map({ touched.contains(UInt32($0.tag)) }) == true
    {
      refreshSidebar(host, primary, column.detail, force: descendants)
    }
  }
}

@MainActor func sidebarCard(_ host: SessionView, _ id: UInt32) -> Bool {
  host.groupedLines.sidebars.columns.values.contains { $0.cards.contains(id) }
}

@MainActor func adjustSidebarPaint(
  _ host: SessionView, _ id: UInt32, _ paint: inout ExactScenePaint
) {
  let lists = host.groupedLines.sidebars
  if let plate = lists.inspectorCards[id], let card = host.views[id] {
    if plate.superview !== card {
      plate.frame = card.bounds
      card.insertSubview(plate, at: 0)
    }
    plate.layer.cornerRadius = CGFloat(paint.top_left_x)
  } else if !lists.columns.values.contains(where: { $0.fills.contains(id) }) {
    return
  }
  paint.background_light = 0
  paint.background_dark = 0
}
