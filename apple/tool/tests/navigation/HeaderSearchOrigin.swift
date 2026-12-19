import UIKit

@MainActor
private final class HeaderSearch: UISearchController {
  final class Events {
    var origin: SearchListOrigin?
  }
  let events = Events()
}

// The probe drives focus and the native clamp separately from the inset sample.
@MainActor
private final class FindField: UITextField {
  var reportsFocus = true
  override var isFirstResponder: Bool { reportsFocus }
}

extension FoldHostProbeMain {
  static func headerSearchOrigin() {
    indicatorChanges()
    let host = SessionView(frame: CGRect(x: 0, y: 0, width: 390, height: 844))
    let page = UIViewController()
    let search = HeaderSearch(searchResultsController: nil)
    page.navigationItem.searchController = search
    host.controllers[42] = page
    host.snapshot?.header.revision = 9
    let pane = SceneContent(frame: host.bounds)
    pane.tag = 7
    page.view = pane
    host.addSubview(pane)
    let list = UIScrollView(frame: host.bounds)
    list.contentInsetAdjustmentBehavior = .never
    list.contentSize = CGSize(width: 390, height: 2108)
    host.views[11] = list
    pane.addSubview(list)
    host.locateScrollInset(11, under: pane)
    host.applyScrollInsets(cover: true, barChanges: [])

    func apply(_ height: Float) {
      host.terms.keyboard.bottom = height
      host.applyReportedInsets()
    }
    func focusAtEnd() {
      apply(0)
      list.contentInset.bottom = 86
      list.contentOffset.y = 1350
      search.events.origin = SearchListOrigin(list)
      // Moving the toolbar reduces its clearance before the keyboard arrives.
      list.contentInset.bottom = 66
      list.contentOffset.y = 1330
    }
    check(SearchListOrigin(list) == nil, "header search captured the top")
    list.contentOffset.y = 220
    check(SearchListOrigin(list) == nil, "header search captured a middle row")
    focusAtEnd()
    check(takeSearchOrigin(host, 11, UIScrollView()) == nil, "another scroller took the origin")
    apply(347)
    check(list.contentInset.bottom == 413, "search lost keyboard clearance")
    check(list.contentOffset.y == 1350, "expanding search moved the list to the keyboard")
    check(search.events.origin == nil, "search reused a consumed origin")
    list.contentOffset.y = 1677
    apply(367)
    check(list.contentOffset.y == 1697, "later resizes stopped following the bottom")
    focusAtEnd()
    list.contentOffset.y = 400
    apply(347)
    check(list.contentOffset.y == 400, "search overrode a new reading position")
    focusAtEnd()
    list.contentSize.height -= 48
    list.contentOffset.y = 1282
    apply(347)
    check(list.contentOffset.y == 1629, "search restored a stale list extent")
    list.contentSize.height += 48
    focusAtEnd()
    host.addSubview(list)
    apply(0)
    pane.addSubview(list)
    apply(347)
    check(
      list.contentOffset.y == 1677 && search.events.origin == nil,
      "search restored a position saved before the list left its route")
    focusAtEnd()
    host.entryByNode[7]?.visit = 43
    apply(347)
    check(list.contentOffset.y == 1677, "search reused a retired visit")

    let field = FindField(frame: CGRect(x: 20, y: 700, width: 200, height: 44))
    field.returnKeyType = .search
    field.tag = 19
    host.views[19] = field
    host.addSubview(field)
    func atEnd() {
      apply(0)
      list.contentOffset.y = 1330
      host.rememberFloatingSearch(field)
      apply(320)
    }
    atEnd()
    check(list.contentOffset.y == 1650, "search changed an overlapping list on another route")
    host.addSubview(list)
    atEnd()
    check(list.contentOffset.y == 1330, "overlaid search shifted the reader to the keyboard")
    check(list.contentInset.bottom == 386, "overlaid search lost the final row")
    list.contentOffset.y = 1650
    apply(340)
    check(list.contentOffset.y == 1670, "resize after search activation lost bottom attachment")
    // UIKit drops the home-indicator inset before the host sees the keyboard.
    func clampAtFocus() {
      apply(0)
      list.contentInset.bottom = 100
      list.contentOffset.y = 1364
      host.rememberFloatingSearch(field)
      list.contentInset.bottom = 66
      list.contentOffset.y = 1330
    }
    clampAtFocus()
    apply(320)
    check(list.contentOffset.y == 1364, "find lost the original bottom inset")
    check(host.scrollInsets.floatingSearch.isEmpty, "find left a pending origin")
    clampAtFocus()
    list.contentOffset.y = 507
    apply(320)
    check(list.contentOffset.y == 507, "find overrode a new reading position")
    clampAtFocus()
    list.contentSize.height -= 20
    list.contentOffset.y = 1310
    apply(320)
    check(list.contentOffset.y == 1630, "find restored a changed document")
    list.contentSize.height += 20
    clampAtFocus()
    field.reportsFocus = false
    apply(320)
    check(list.contentOffset.y == 1650, "find restored a resigned field")
    field.reportsFocus = true
    clampAtFocus()
    let other = SceneContent(frame: host.bounds)
    other.tag = 8
    host.addSubview(other)
    other.addSubview(list)
    apply(320)
    check(list.contentOffset.y == 1650, "find restored a moved list")
    host.addSubview(list)
    clampAtFocus()
    host.views[19] = FindField()
    apply(320)
    check(list.contentOffset.y == 1650, "find restored a replaced editor")
    host.views[19] = field
    field.returnKeyType = .send
    atEnd()
    check(list.contentOffset.y == 1650, "message composer detached from the last row")
    field.returnKeyType = .search
    field.frame.origin.x = 450
    atEnd()
    check(list.contentOffset.y == 1650, "search in a different pane changed the list")
    list.addSubview(field)
    field.frame.origin = CGPoint(x: 20, y: 1570)
    atEnd()
    check(list.contentOffset.y == 1650, "inline editor detached from the last row")
  }
}

// Model the native home indicator independently of the keyboard. A manual
// reader should move only when the obstruction itself changes.
@MainActor private final class KeyboardPort: UIScrollView {
  override var safeAreaInsets: UIEdgeInsets {
    UIEdgeInsets(top: 0, left: 0, bottom: 34, right: 0)
  }
  var reveals = 0
}

@MainActor func revealEditor(
  _ owner: SessionView, _ scroll: UIScrollView, _ previous: CGFloat?, _ clearance: CGFloat
) {
  if previous != clearance, let port = scroll as? KeyboardPort { port.reveals += 1 }
}

extension FoldHostProbeMain {
  static func indicatorChanges() {
    let host = SessionView(frame: CGRect(x: 0, y: 0, width: 390, height: 844))
    let list = KeyboardPort(frame: host.bounds)
    host.addSubview(list)
    list.contentSize = CGSize(width: 390, height: 1500)
    host.snapshot?.header.revision = 9
    host.views[11] = list
    host.locateScrollInset(11, under: host)
    host.policy = .init(mode: .never)
    host.terms.keyboard.bottom = 336
    host.applyReportedInsets()
    check(
      list.reveals == 1 && list.verticalScrollIndicatorInsets.bottom == 302,
      "the keyboard must clear the home indicator once")
    list.contentOffset.y = 280
    host.policy?.automaticIndicators = false
    host.applyReportedInsets()
    check(
      list.reveals == 1 && list.contentOffset.y == 280
        && list.verticalScrollIndicatorInsets.bottom == 0,
      "changing the indicator policy reclaimed a manual scroll")
    host.policy?.automaticIndicators = true
    host.terms.keyboard.bottom = 370
    host.applyReportedInsets()
    check(
      list.reveals == 2 && list.verticalScrollIndicatorInsets.bottom == 336,
      "an unchanged indicator contribution hid a keyboard resize")
  }
}
