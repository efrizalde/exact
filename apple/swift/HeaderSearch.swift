import ObjectiveC
import UIKit

// A sidebar clear can produce a cancel callback before the empty edit.
// Let UIKit decide the clear and forward every other field delegate call.
private final class SearchClear: NSObject, UISearchTextFieldDelegate {
  weak var original: UITextFieldDelegate?
  var pending = false

  @MainActor func textFieldShouldClear(_ field: UITextField) -> Bool {
    pending = false
    guard let host = searchFieldOwner(field), host.textInputPermitsEdit(field),
      original?.textFieldShouldClear?(field) != false, field.delegate === self,
      searchFieldOwner(field) === host
    else { return false }
    pending = field.hasText
    return true
  }

  override func responds(to selector: Selector!) -> Bool {
    super.responds(to: selector) || original?.responds(to: selector) == true
  }

  override func forwardingTarget(for selector: Selector!) -> Any? {
    original?.responds(to: selector) == true ? original : super.forwardingTarget(for: selector)
  }
}

@MainActor
private final class SearchEvents: NSObject, UISearchBarDelegate, UISearchControllerDelegate {
  weak var host: SessionView?
  var id: UInt32 = 0
  var generation: UInt32 = 0

  weak var editor: UISearchTextField?
  var nativeTraits: (keyboard: UIKeyboardType, correction: UITextAutocorrectionType)?
  var origin: SearchListOrigin?
  private var cancellation: UInt64 = 0
  private var cancelled = false
  private let clear = SearchClear()
  // UIKit can empty its field before dismissal. Only an unbound field
  // needs a saved draft for a cancelled default action.
  private var draft: String?

  // A search bar owns its text field delegate. A commit that only removes
  // the marked range gives the bar no text change to forward.
  private var composition: CFRunLoopObserver?

  private func observeCommit(_ bar: UISearchBar) {
    guard composition == nil, bar.searchTextField.markedTextRange != nil else { return }
    composition = CFRunLoopObserverCreateWithHandler(
      nil, CFRunLoopActivity.beforeWaiting.rawValue, true, 0
    ) { [weak self, weak bar] observer, _ in
      guard let self, let bar, let host = self.current(bar) else {
        CFRunLoopObserverInvalidate(observer)
        self?.composition = nil
        return
      }
      let field = bar.searchTextField
      guard field.markedTextRange == nil else { return }
      CFRunLoopObserverInvalidate(observer)
      self.composition = nil
      if host.fieldValues[self.id] == nil && !self.cancelled { self.draft = field.text }
      host.textFieldDidChangeSelection(field)
    }
    CFRunLoopAddObserver(CFRunLoopGetMain(), composition, .commonModes)
  }

  deinit { composition.map(CFRunLoopObserverInvalidate) }

  static let key = unsafeBitCast(SearchEvents.self, to: UnsafeRawPointer.self)

  func releaseClearDelegate() {
    if let editor, editor.delegate === clear { editor.delegate = clear.original }
    clear.pending = false
    clear.original = nil
  }

  func bind(_ next: UISearchTextField, _ host: SessionView, _ scene: Snapshot) {
    let delegate = next.delegate === clear ? clear.original : next.delegate
    releaseClearDelegate()
    clear.original = delegate
    next.delegate = clear
    editor = next
    nativeTraits = (next.keyboardType, next.autocorrectionType)
    host.views[id] = next
    next.tag = Int(id)
    next.accessibilityIdentifier = host.testIdentifier(id)
    next.accessibilityLabel = scene.name(id)
    objc_setAssociatedObject(next, Self.key, self, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
  }

  func current(_ bar: UISearchBar) -> SessionView? {
    guard let host, let scene = host.snapshot, let node = scene.node(id),
      node.generation == generation, let editor, host.views[id] === editor,
      let _: ExactSceneChromeItem = scene.row(id, .chromeitem)
    else { return nil }
    // UIKit can replace its editor when search expands out of the toolbar.
    let next = bar.searchTextField
    if editor !== next {
      if editor.markedTextRange == nil, next.markedTextRange == nil, next.text?.isEmpty != false {
        next.text = editor.text
      }
      bind(next, host, scene)
      applySearchGate(next, scene, node)
      host.fieldFace(id)
    }
    return host
  }

  func searchBarShouldBeginEditing(_ bar: UISearchBar) -> Bool {
    guard let host = current(bar), host.textInputPermitsEdit(bar.searchTextField) else {
      return false
    }
    let begin =
      (host as UITextFieldDelegate).textFieldShouldBeginEditing?(bar.searchTextField) ?? true
    origin = begin ? headerSearchOrigin(host, id) : nil
    return begin
  }

  func searchBarTextDidBeginEditing(_ bar: UISearchBar) {
    clear.pending = false
    cancelled = false
    cancellation &+= 1
    current(bar)?.textInputDidBegin(bar.searchTextField)
  }

  func searchBarTextDidEndEditing(_ bar: UISearchBar) {
    origin = nil
    current(bar)?.textInputDidEnd(bar.searchTextField)
  }

  func searchBar(_ bar: UISearchBar, shouldChangeTextIn range: NSRange, replacementText: String)
    -> Bool
  {
    current(bar)?.textInputPermitsEdit(bar.searchTextField, continuingComposition: true) == true
  }

  func searchBar(_ bar: UISearchBar, textDidChange text: String) {
    origin = nil
    guard !cancelled, let host = current(bar) else { return }
    clear.pending = false
    if host.fieldValues[id] == nil, bar.searchTextField.markedTextRange == nil { draft = text }
    observeCommit(bar)
    host.edit(bar.searchTextField)
    revealSearchResults(host, bar)
  }

  func searchBarCancelButtonClicked(_ bar: UISearchBar) {
    guard current(bar) != nil else { return }
    cancelled = !clear.pending
    clear.pending = false
  }

  func didPresentSearchController(_ controller: UISearchController) {
    if let host = current(controller.searchBar) { layoutSearchPanes(host) }
  }

  func didDismissSearchController(_ controller: UISearchController) {
    let bar = controller.searchBar
    guard let host = current(bar) else { return }
    clear.pending = false
    layoutSearchPanes(host)
    if let value = host.fieldValues[id] ?? draft, bar.searchTextField.markedTextRange == nil {
      bar.text = value
    }
    guard cancelled else { return }
    cancelled = false
    guard host.textInputPermitsEdit(bar.searchTextField) else { return }
    guard let target = host.snapshot?.nativeTarget(id) else { return }
    cancellation &+= 1
    let request = cancellation
    guard host.nativeInput(target, .requestclose, request: request) else { return }
    DispatchQueue.main.async { [weak self, weak bar] in
      guard let self, self.cancellation == request, let bar, let host = self.current(bar),
        let session = host.session
      else { return }
      var answer = ExactSceneNativeDecision()
      guard exact_session_native_decision(session, &answer), answer.request == request,
        answer.node == self.id, answer.generation == self.generation
      else { return }
      if answer.allowed != 0, host.textInputPermitsEdit(bar.searchTextField) {
        self.draft = nil
        bar.text = ""
        host.edit(bar.searchTextField)
      }
    }
  }

  func searchBarSearchButtonClicked(_ bar: UISearchBar) {
    guard let host = current(bar) else { return }
    observeCommit(bar)
    _ = (host as UITextFieldDelegate).textFieldShouldReturn?(bar.searchTextField)
  }
}

#if SCROLL && VIEWPORT
  @MainActor
  func takeSearchOrigin(_ host: SessionView, _ id: UInt32, _ scroll: UIScrollView) -> CGFloat? {
    guard let route = host.scrollInsets.routes[id] ?? nil, let entry = host.entryByNode[route],
      let search = host.controllers[entry.visit]?.navigationItem.searchController as? HeaderSearch,
      let origin = search.events.origin, origin.scroll === scroll
    else { return nil }
    search.events.origin = nil
    return origin.size == scroll.contentSize ? origin.y : nil
  }

  @MainActor
  private func headerSearchOrigin(_ host: SessionView, _ id: UInt32) -> SearchListOrigin? {
    guard let item: ExactSceneChromeItem = host.snapshot?.row(id, .chromeitem),
      let port = host.chrome(item.route)?.scroll, port != 0,
      let scroll = host.views[port] as? UIScrollView
    else { return nil }
    return SearchListOrigin(scroll)
  }
#else
  private typealias SearchListOrigin = Never
  @inline(__always) private func headerSearchOrigin(
    _ host: SessionView, _ id: UInt32
  ) -> SearchListOrigin? { nil }
#endif

@MainActor
private final class HeaderSearch: UISearchController {
  let events = SearchEvents()
}

// A search bar can exchange its editor when the sidebar moves. Restore
// that editor's own traits when an authored override goes away.
@MainActor
func searchKeyboardDefaults(
  _ field: UITextField, _ keyboard: inout UIKeyboardType,
  _ correction: inout UITextAutocorrectionType
) {
  guard field is UISearchTextField,
    let owner = objc_getAssociatedObject(field, SearchEvents.key) as? SearchEvents,
    owner.editor === field, let native = owner.nativeTraits,
    let item: ExactSceneChromeItem = owner.host?.snapshot?.row(owner.id, .chromeitem)
  else { return }
  if item.flags & 8 == 0 { keyboard = native.keyboard }
  if item.flags & 16 == 0 && correction == .default { correction = native.correction }
}

// A search field placed outside the navigation bar needs its own accessibility entry.
@MainActor
func floatingSearchEditor(_ nav: UINavigationController) -> UIView? {
  guard let search = nav.topViewController?.navigationItem.searchController as? HeaderSearch,
    let editor = search.events.editor, let root = nav.viewIfLoaded,
    searchFieldOwner(editor) != nil
  else { return nil }
  var current: UIView? = editor
  while let view = current {
    if view === nav.navigationBar || view.isHidden || view.accessibilityElementsHidden
      || view.alpha <= 0.01
    {
      return nil
    }
    if view === root { return editor }
    current = view.superview
  }
  return nil
}

@MainActor
func nativeSearchField(_ view: UIView?) -> Bool {
  guard let field = view as? UISearchTextField else { return false }
  return objc_getAssociatedObject(field, SearchEvents.key) != nil
}

@MainActor
func searchFieldOwner(_ field: UITextField) -> SessionView? {
  guard field is UISearchTextField,
    let owner = objc_getAssociatedObject(field, SearchEvents.key) as? SearchEvents,
    owner.editor === field, let host = owner.host, host.views[owner.id] === field
  else { return nil }
  return host
}

// Moving the navigation controller can end editing without closing search.
// Give UIKit the first chance to retain its responder and marked text.
@MainActor
func preserveSidebarEdit(_ primary: UINavigationController) {
  guard let search = primary.topViewController?.navigationItem.searchController as? HeaderSearch,
    search.isActive, let field = search.events.editor, field.isFirstResponder,
    let window = field.window, window.isKeyWindow,
    window.windowScene?.activationState != .background,
    let host = searchFieldOwner(field)
  else { return }
  let text = field.text
  // UIKit can replace the toolbar field. Positions belong to their original input.
  let selection =
    field.markedTextRange == nil
    ? field.selectedTextRange.map { range in
      (
        field.offset(from: field.beginningOfDocument, to: range.start),
        field.offset(from: field.beginningOfDocument, to: range.end)
      )
    } : nil
  DispatchQueue.main.async { [weak primary, weak search, weak host, weak window] in
    guard let window, window.isKeyWindow, !window.isHidden,
      window.windowScene?.activationState != .background,
      let search, search.isActive,
      primary?.topViewController?.navigationItem.searchController === search,
      let host, search.events.current(search.searchBar) === host, let field = search.events.editor,
      field.window === window, !field.isFirstResponder, field.text == text,
      host.textInputPermitsEdit(field), KeyboardHost.firstResponder(in: window) == nil,
      field.becomeFirstResponder()
    else { return }
    if let (start, end) = selection, field.markedTextRange == nil, field.text == text,
      let from = field.position(from: field.beginningOfDocument, offset: start),
      let to = field.position(from: field.beginningOfDocument, offset: end),
      let range = field.textRange(from: from, to: to)
    {
      field.selectedTextRange = range
    }
  }
}

@MainActor
func applySearchGate(_ view: UIView, _ scene: Snapshot, _ node: ExactSceneNode) {
  let blocked = !scene.acceptsTarget(node.node, generation: node.generation)
  let enabled = !blocked && node.flags & SceneFlag.disabled == 0
  (view as? UIControl)?.isEnabled = enabled && node.flags & SceneFlag.editable != 0
  view.accessibilityElementsHidden = blocked && node.flags & SceneFlag.disabled == 0
}

@MainActor
func prepareHeaderSearch(
  _ host: SessionView, _ scene: Snapshot, _ revision: Revision, _ changed: Bool,
  _ touched: inout Set<UInt32>, _ gates: inout Set<UInt32>, _ geometry: inout [UInt32]
) {
  guard
    changed || revision.header.whole != 0 || !revision.chrome_items.isEmpty
      || !revision.chrome.isEmpty || replacedSearchRoot(host, scene)
      || revision.removals.contains(where: {
        $0.table == SceneTable.chromeitem.rawValue || $0.table == SceneTable.chrome.rawValue
      })
  else { return }
  defer { bindSearchPanes(host, scene, &geometry) }
  for entry in scene.entries {
    guard let controller = host.controllers[entry.visit] else { continue }
    let item = controller.navigationItem
    let old = item.searchController as? HeaderSearch
    let chrome: ExactSceneChrome? = scene.row(entry.node, .chrome)
    var field: ExactSceneNode?
    if let chrome, chrome.header != 0, chrome.bar != 2 {
      for id in scene.subtree([chrome.header]) {
        guard let node = scene.node(id), node.kind == SceneKind.field.rawValue,
          let row: ExactSceneChromeItem = scene.row(id, .chromeitem),
          row.route == entry.node, row.header == chrome.header
        else { continue }
        field = node
        break
      }
    }
    if let old {
      let id = old.events.id
      if id == field?.node && old.events.generation == field?.generation,
        old.events.current(old.searchBar) != nil
      {
        // The header stays covered by native chrome while its route moves
        // behind a detail or becomes interactive again in a separate column.
        if changed { gates.insert(id) }
        continue
      }
      old.events.releaseClearDelegate()
      old.events.host = nil
      old.isActive = false
      item.searchController = nil
      if let editor = old.events.editor, host.views[id] === editor {
        host.remove(id)
        if scene.node(id) != nil {
          touched.insert(id)
          gates.insert(id)
          geometry.append(id)
        }
      }
    }
    guard let node = field else { continue }
    let id = node.node
    let search = HeaderSearch(searchResultsController: nil)
    search.obscuresBackgroundDuringPresentation = false
    search.events.host = host
    search.events.id = id
    search.events.generation = node.generation
    search.searchBar.delegate = search.events
    search.delegate = search.events
    controller.definesPresentationContext = true
    item.hidesSearchBarWhenScrolling = false
    item.searchController = search
    let editor = search.searchBar.searchTextField
    if host.views[id] != nil { host.remove(id) }
    search.events.bind(editor, host, scene)
    // The initial toolbar placement can finish after this scene application.
    let route = entry.node
    DispatchQueue.main.async { [weak controller, weak search] in
      guard let search, let host = search.events.current(search.searchBar),
        let controller, let nav = controller.navigationController,
        nav.topViewController === controller, !nav.isNavigationBarHidden,
        controller.navigationItem.searchController === search, !search.isActive,
        let chrome: ExactSceneChrome = host.snapshot?.row(route, .chrome),
        chrome.large == 1, chrome.scroll != 0,
        let scroll = host.views[chrome.scroll] as? UIScrollView,
        !scroll.isTracking, !scroll.isDecelerating,
        abs(scroll.contentOffset.y + scroll.adjustedContentInset.top) < 0.5
      else { return }
      // UIKit can retain the previous inline title until a pull crosses the
      // top edge. Recompute the resting offset after the bar expands.
      UIView.performWithoutAnimation {
        scroll.contentOffset.y = -scroll.adjustedContentInset.top - nav.navigationBar.frame.height
        nav.navigationBar.setNeedsLayout()
        nav.view.setNeedsLayout()
        nav.navigationBar.layoutIfNeeded()
        nav.view.layoutIfNeeded()
        scroll.contentOffset.y = -scroll.adjustedContentInset.top
      }
    }
    touched.insert(id)
    gates.insert(id)
  }
}
