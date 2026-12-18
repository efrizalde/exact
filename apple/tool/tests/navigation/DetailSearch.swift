import UIKit

struct ExactSceneEntry {
  var node: UInt32 = 10
  var visit: UInt64 = 1
  var column: UInt32 = 0
  let outlet: UInt32 = 1
  let modal_group = 0
}

struct ExactContentOwnerId {
  let node: UInt32
  let generation: UInt32
}

struct ExactSceneChrome {
  let header: UInt32 = 11
  let large: UInt32 = 0
  let scroll: UInt32 = 0
}
struct ExactSceneChromeItem {
  let route: UInt32 = 10
  var flags: UInt32 = 4
  let results: UInt32
}
enum Table { case chrome, chromeitem }
final class Snapshot {
  var entries = [ExactSceneEntry()]
  var target: UInt32 = 20
  var searchFlags: UInt32 = 4
  var generation: UInt32 = 1
  func children(_ id: UInt32) -> [UInt32] { [12] }
  func node(_ id: UInt32) -> ExactContentOwnerId? {
    ExactContentOwnerId(node: id, generation: generation)
  }
  func row<T>(_ id: UInt32, _ table: Table) -> T? {
    if table == .chrome { return ExactSceneChrome() as? T }
    return ExactSceneChromeItem(flags: searchFlags, results: target) as? T
  }
}

enum KeyboardHost {
  static func firstResponder(in window: UIWindow) -> UIView? { nil }
}

enum FoldHost {
  static func columnFrames(session: UnsafeMutableRawPointer?, activeCols: [UInt32], height: CGFloat)
    -> [CGRect]
  {
    if height > 700 { return [] }
    return [
      CGRect(x: 0, y: 0, width: 320, height: height),
      CGRect(x: 320, y: 0, width: 480, height: height),
    ]
  }
}

func exact_session_update_owner(
  _ s: UnsafeMutableRawPointer, _ id: ExactContentOwnerId, _ sample: UnsafeRawPointer?
) -> Int32 { 0 }

final class SessionView: UIView {
  var editable = true
  var fieldValues = [UInt32: String]()
  var edits = [String]()
  var cancellations = 0
  var snapshot: Snapshot?
  var session: UnsafeMutableRawPointer?
  let owner = UIViewController()
  var controllers = [UInt64: UIViewController]()
  var navigation = [UInt32: UINavigationController]()
  var views = [UInt32: UIView]()
  func hostViewController() -> UIViewController? { owner }
  var secondary: UINavigationController?
  func splitColumnNavs() -> [UINavigationController] { secondary.map { [$0] } ?? [] }
  func splitColumnNav(_ id: UInt32, _ col: UInt32) -> UINavigationController? { secondary }
  func take() {}
  func reportContentOwner(
    _ view: UIView, rect: CGRect, node: UInt32, generation: UInt32, session: UnsafeMutableRawPointer
  ) {}
  func layoutEntries() { layoutSearchPanes(self) }
}

final class Search: UISearchController {
  override var isActive: Bool {
    get { probeActive }
    set { probeActive = newValue }
  }
  var probeActive = true
}

typealias ExactSceneNode = ExactContentOwnerId
enum SceneKind: UInt32 { case field = 5 }
enum SceneFlag { static let disabled: UInt32 = 1, editable: UInt32 = 2 }
enum SceneTable: UInt32 { case chrome, chromeitem }
extension ExactContentOwnerId {
  var flags: UInt32 { SceneFlag.editable }
  var kind: UInt32 { SceneKind.field.rawValue }
}
extension ExactSceneChrome { var bar: UInt32 { 0 } }
extension ExactSceneChromeItem { var header: UInt32 { 11 } }
extension Snapshot {
  func name(_ id: UInt32) -> String { "Search" }
  func nativeTarget(_ id: UInt32) -> UInt32? { id }
  func subtree(_ ids: [UInt32]) -> [UInt32] { [12] }
  func acceptsTarget(_ id: UInt32, generation: UInt32) -> Bool { true }
}
struct Revision {
  struct Removal { let table: UInt32 }
  var header: (whole: UInt32, unused: UInt32) = (1, 0)
  var removals: [Removal] = []
  var chrome_items: [Int] = []
  var chrome: [Int] = []
}
struct ExactSceneNativeDecision {
  var request: UInt64 = 0
  var node: UInt32 = 0
  var generation: UInt32 = 0
  var allowed: UInt32 = 0
}
enum Input { case requestclose }
func exact_session_native_decision(
  _ ptr: UnsafeMutableRawPointer, _ answer: inout ExactSceneNativeDecision
) -> Bool { false }

extension SessionView: UITextFieldDelegate {
  func remove(_ id: UInt32) { views.removeValue(forKey: id) }
  func testIdentifier(_ id: UInt32) -> String { "search" }
  func textInputPermitsEdit(_ input: UITextField, continuingComposition: Bool = false) -> Bool {
    editable
  }
  func fieldFace(_ id: UInt32) {}
  func textInputDidBegin(_ input: UITextField) {}
  func textInputDidEnd(_ input: UITextField) {}
  func textFieldDidChangeSelection(_ field: UITextField) {}
  func edit(_ field: UITextField) {
    edits.append(field.text ?? "")
    fieldValues[UInt32(field.tag)] = field.text
  }
  func nativeInput(_ id: UInt32, _ input: Input, request: UInt64) -> Bool {
    cancellations += 1
    return true
  }
}

@MainActor
func checkSearchClear() {
  let host = SessionView()
  let scene = Snapshot()
  host.snapshot = scene
  let source = UIViewController()
  host.controllers[1] = source
  host.navigation[1] = UINavigationController(rootViewController: source)
  var touched = Set<UInt32>()
  var gates = Set<UInt32>()
  var geometry = [UInt32]()
  prepareHeaderSearch(host, scene, Revision(), true, &touched, &gates, &geometry)
  let controller = source.navigationItem.searchController!
  let bar = controller.searchBar
  let field = bar.searchTextField
  let events = bar.delegate!
  let reference = UISearchController(searchResultsController: nil)
  let native = reference.searchBar.searchTextField
  func apply(_ flags: UInt32, _ keyboard: UIKeyboardType, _ correction: UITextAutocorrectionType) {
    scene.searchFlags = 4 | flags
    var layout = UIKeyboardType.webSearch
    var correct = UITextAutocorrectionType.default
    searchKeyboardDefaults(field, &layout, &correct)
    field.keyboardType = layout
    field.autocorrectionType = correct
    precondition(field.keyboardType == keyboard, "search replaced the keyboard")
    precondition(field.autocorrectionType == correction, "search replaced autocorrection")
  }
  apply(0, native.keyboardType, native.autocorrectionType)
  apply(8, .webSearch, native.autocorrectionType)
  apply(16, native.keyboardType, .default)
  apply(24, .webSearch, .default)
  apply(0, native.keyboardType, native.autocorrectionType)
  func enter(_ word: String) {
    field.text = word
    events.searchBar?(bar, textDidChange: word)
  }
  func dismiss() {
    events.searchBarCancelButtonClicked?(bar)
    enter("")
    controller.delegate?.didDismissSearchController?(controller)
  }
  host.editable = false
  precondition(field.delegate?.textFieldShouldClear?(field) == false)
  host.editable = true
  enter("e")
  // The sidebar clear button asks for a clear, then cancels presentation
  // before the bar reports its empty value. A separate Cancel skips the ask.
  precondition(field.delegate?.textFieldShouldClear?(field) != false)
  dismiss()
  precondition(
    host.edits == ["e", ""] && host.cancellations == 0 && field.text == "",
    "the sidebar clear button became a cancellable close")
  enter("a")
  dismiss()
  precondition(
    host.cancellations == 1 && field.text == "a" && host.edits.last == "a",
    "a separate Cancel lost the retained query")
  precondition(field.delegate?.textFieldShouldClear?(field) != false)
  enter("")
  enter("next")
  dismiss()
  precondition(host.cancellations == 2 && field.text == "next", "an old clear swallowed Cancel")
  let forwarder = field.delegate!
  scene.generation += 1
  prepareHeaderSearch(host, scene, Revision(), true, &touched, &gates, &geometry)
  precondition(field.delegate !== forwarder && host.views[12] !== field)
  precondition(forwarder.textFieldShouldClear?(field) == false, "retired field accepted Clear")
}

// A detached search bar can retain its last presentation until the sidebar returns.
private final class FadingLayer: CALayer {
  override func presentation() -> Self? {
    let copy = Self.init()
    copy.opacity = 0
    return copy
  }
}

@MainActor private func checkSidebarPublication() {
  let host = SessionView()
  let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 800, height: 600))
  let primary = UINavigationController(rootViewController: UIViewController())
  let secondary = UINavigationController(rootViewController: UIViewController())
  host.navigation[1] = primary
  host.secondary = secondary
  for nav in [primary, secondary] {
    window.addSubview(nav.view)
    nav.view.layoutIfNeeded()
    nav.navigationBar.layer.addSublayer(FadingLayer())
    precondition(host.barsMoving(), "visible bar released publication")
    nav.view.removeFromSuperview()
    precondition(!host.barsMoving(), "detached bar held publication")
  }
}

@main
enum Probe {
  @MainActor static func main() {
    checkSidebarPublication()
    checkSearchClear()
    let host = SessionView(frame: CGRect(x: 0, y: 0, width: 800, height: 600))
    let scene = Snapshot()
    host.snapshot = scene
    let source = UIViewController()
    let search = Search(searchResultsController: nil)
    source.navigationItem.searchController = search
    host.controllers[1] = source
    host.navigation[1] = UINavigationController(rootViewController: source)
    func bind() {
      var geometry = [UInt32]()
      bindSearchPanes(host, scene, &geometry)
    }
    bind()
    precondition(resultParent(host, 20)?.isHidden == false)
    let detail = ExactSceneEntry(node: 40, visit: 2, column: 1)
    scene.entries.append(detail)
    bind()
    precondition(resultParent(host, 20)?.isHidden == true)
    precondition(coveredSearchRoots(host) == [20], "hidden results leaked through a detail")
    scene.target = 21
    bind()
    precondition(coveredSearchRoots(host) == [21], "replacement leaked through a detail")
    precondition(resultParent(host, 21)?.isHidden == true, "replacement covered a push")
    scene.generation += 1
    precondition(replacedSearchRoot(host, scene))
    bind()
    precondition(!replacedSearchRoot(host, scene))
    precondition(resultParent(host, 21)?.isHidden == true, "generation change covered a push")
    scene.target = 0
    bind()
    scene.target = 21
    scene.generation += 1
    bind()
    precondition(resultParent(host, 21)?.isHidden == true, "remount covered a push")
    scene.entries.removeLast()
    bind()
    precondition(resultParent(host, 21)?.isHidden == false, "Back did not uncover the replacement")
    scene.entries.append(detail)
    bind()
    revealSearchResults(host, search.searchBar)
    precondition(resultParent(host, 21)?.isHidden == false, "editing did not reveal results")
    precondition(coveredSearchRoots(host) == [40], "the detail leaked through results")
    let sidebar = UIView(frame: source.view.bounds)
    sidebar.layer.zPosition = 3
    source.view.addSubview(sidebar)
    host.frame.size = CGSize(width: 400, height: 800)
    host.layoutEntries()
    let results = resultParent(host, 21)!
    func checkRoute() {
      precondition(searchScrollRoute(results) == 10, "results lost their search route")
      precondition(searchScrollRoute(source.view) == nil, "search claimed its containing view")
    }
    checkRoute()
    precondition(results.superview === source.view && !results.isHidden)
    precondition(coveredSearchRoots(host)?.isEmpty == true, "compact results hid their own route")
    precondition(results.layer.zPosition >= sidebar.layer.zPosition, "sidebar covers results")
    precondition(source.view.subviews.last === results)
    sidebar.layer.zPosition = 5
    host.layoutEntries()
    precondition(results.layer.zPosition == 5, "sidebar changed paint order")
    host.frame.size = CGSize(width: 800, height: 600)
    host.layoutEntries()
    precondition(resultParent(host, 21) === results && results.superview === host)
    precondition(results.layer.zPosition == 0, "compact rank leaked into detail")
    let split = UISplitViewController(style: .doubleColumn)
    let page = UIViewController()
    let secondary = UINavigationController(rootViewController: page)
    let primary = host.navigation[1]!
    host.secondary = secondary
    host.controllers[detail.visit] = page
    split.addChild(primary)
    split.addChild(secondary)
    secondary.loadViewIfNeeded()
    secondary.setNavigationBarHidden(true, animated: false)
    host.layoutEntries()
    let pane = secondary.topViewController!
    precondition(
      pane.view === results && secondary.viewControllers.count == 1,
      "results did not own the native detail stack")
    precondition(
      pane.navigationItem.title == "Search Results"
        && pane.navigationItem.largeTitleDisplayMode == .always
        && secondary.navigationBar.prefersLargeTitles && !secondary.isNavigationBarHidden,
      "missing native results title")
    precondition(!secondary.view.accessibilityElementsHidden, "result ancestor hidden")
    for width: CGFloat in [670, 410] {
      secondary.view.frame = CGRect(x: 0, y: 0, width: width, height: 600)
      secondary.view.layoutIfNeeded()
      precondition(results.bounds.width == width, "results missed a native column resize")
    }
    precondition(coveredSearchRoots(host) == [40], "covered detail returned under results")
    checkRoute()
    let destination = UIViewController()
    let pushed = ExactSceneEntry(node: 50, visit: 3, column: 1)
    scene.entries.append(pushed)
    host.controllers[pushed.visit] = destination
    let projected = searchDetailStack(secondary, [page, destination])
    precondition(
      projected == [pane, destination] && searchDetailBase(pane) == detail.visit
        && searchDetailRoot(secondary) === pane,
      "Back lost its native search destination")
    secondary.setViewControllers(projected!, animated: false)
    host.layoutEntries()
    precondition(coveredSearchRoots(host) == [21], "a pushed destination exposed the results")
    precondition(searchDetailRoot(secondary) === pane, "a push lost the large-title root")
    let popped = secondary.popViewController(animated: false)
    scene.entries.removeLast()
    host.layoutEntries()
    precondition(
      popped === destination && secondary.topViewController === pane
        && coveredSearchRoots(host) == [40], "Back restored the covered detail")
    search.isActive = false
    host.layoutEntries()
    precondition(
      secondary.viewControllers == [page] && secondary.isNavigationBarHidden
        && !secondary.navigationBar.prefersLargeTitles && page.navigationItem.title == nil,
      "dismissal changed the covered page")
    precondition(
      pane.parent == nil && coveredSearchRoots(host) == [21], "dismissed results were remounted")
    search.isActive = true
    host.layoutEntries()
    precondition(secondary.topViewController === pane, "search replaced the result controller")
    primary.removeFromParent()
    host.layoutEntries()
    precondition(
      results.superview === host && results.frame.minX == 320,
      "separate columns lost their projected bounds")
    precondition(resultParent(host, 21) === results, "column change replaced results")
    checkRoute()
    search.isActive = false
    host.layoutEntries()
    scene.entries.removeLast()
    let empty = UIViewController()
    secondary.setViewControllers([empty], animated: false)
    split.addChild(primary)
    search.isActive = true
    host.layoutEntries()
    precondition(
      searchDetailStack(secondary, [destination]) == [pane, destination]
        && searchDetailStack(secondary, []) == [pane] && searchDetailBase(pane) == 0,
      "an empty detail became a Back step")
    search.isActive = false
    host.layoutEntries()
    precondition(secondary.viewControllers == [empty], "dismissal replaced the blank detail")
    print("Search replacement passed")
  }
}
