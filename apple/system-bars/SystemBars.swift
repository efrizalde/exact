import UIKit

// A controller owns its own preferences. UIKit decides when a presented
// controller covers the bar, including during interactive transitions.
private struct BarChoice {
  var style: UIStatusBarStyle?
  var hidden: Bool?
  var styleFade = false
  var hiddenFade = false
}

@MainActor private protocol BarOwner: UIViewController {
  var choice: BarChoice { get set }
}

extension BarOwner {
  fileprivate func install(_ next: BarChoice) {
    let previous = choice
    choice = next
    let style = previous.style != next.style
    let hidden = previous.hidden != next.hidden
    guard style || hidden else { return }
    if hidden { setNeedsUpdateOfHomeIndicatorAutoHidden() }
    if (style && next.styleFade) || (hidden && next.hiddenFade) {
      UIView.animate(withDuration: 0.3) { self.setNeedsStatusBarAppearanceUpdate() }
    } else {
      setNeedsStatusBarAppearanceUpdate()
    }
  }
}

@MainActor func makeWindowScreen(_ scene: UIWindowScene) -> ScreenController { BarScreen() }

private final class BarScreen: ScreenController, BarOwner {
  var choice = BarChoice()
  var declarations = Set<UInt32>()
  override var preferredStatusBarStyle: UIStatusBarStyle {
    choice.style ?? super.preferredStatusBarStyle
  }
  override var prefersStatusBarHidden: Bool { choice.hidden ?? super.prefersStatusBarHidden }
  override var prefersHomeIndicatorAutoHidden: Bool {
    choice.hidden ?? super.prefersHomeIndicatorAutoHidden
  }
  override var preferredStatusBarUpdateAnimation: UIStatusBarAnimation {
    choice.hidden == nil
      ? super.preferredStatusBarUpdateAnimation : (choice.hiddenFade ? .fade : .none)
  }
}

#if NAVIGATION
  #if BACK_GUARDS
    private typealias BarStackBase = GuardedNavigationController
  #else
    private typealias BarStackBase = UINavigationController
  #endif

  @MainActor func makeSystemBarStack(_ host: SessionView, _ outlet: UInt32)
    -> UINavigationController?
  {
    #if BACK_GUARDS
      return BarStack(outlet: outlet)
    #else
      return BarStack()
    #endif
  }

  private final class BarStack: BarStackBase, BarOwner {
    var choice = BarChoice()
    override var childForStatusBarStyle: UIViewController? {
      choice.style == nil ? super.childForStatusBarStyle : nil
    }
    override var childForStatusBarHidden: UIViewController? {
      choice.hidden == nil ? super.childForStatusBarHidden : nil
    }
    override var childForHomeIndicatorAutoHidden: UIViewController? {
      choice.hidden == nil ? super.childForHomeIndicatorAutoHidden : nil
    }
    override var preferredStatusBarStyle: UIStatusBarStyle {
      choice.style ?? super.preferredStatusBarStyle
    }
    override var prefersStatusBarHidden: Bool { choice.hidden ?? super.prefersStatusBarHidden }
    override var prefersHomeIndicatorAutoHidden: Bool {
      choice.hidden ?? super.prefersHomeIndicatorAutoHidden
    }
    override var preferredStatusBarUpdateAnimation: UIStatusBarAnimation {
      choice.hidden == nil
        ? super.preferredStatusBarUpdateAnimation : (choice.hiddenFade ? .fade : .none)
    }
  }
#endif

@MainActor private struct BarCandidate {
  let view: UIView
  let row: ExactSceneSystemBars
  let place: Int

  // Compare at the first divergent branches. A child is in front of its
  // parent, regardless of the order in which their properties changed.
  func above(_ other: BarCandidate?) -> Bool {
    guard let other else { return true }
    let left = Array(sequence(first: view, next: { $0.superview }).reversed())
    let right = Array(sequence(first: other.view, next: { $0.superview }).reversed())
    for (a, b) in zip(left, right) where a !== b {
      if a.layer.zPosition != b.layer.zPosition { return a.layer.zPosition > b.layer.zPosition }
      return place > other.place
    }
    return left.count > right.count
  }

  var style: UIStatusBarStyle {
    if row.style == 2 { return .lightContent }
    if row.style == 3 { return .darkContent }
    for ancestor in sequence(first: view, next: { $0.superview }) {
      switch ancestor.overrideUserInterfaceStyle {
      case .dark: return .lightContent
      case .light: return .darkContent
      default: continue
      }
    }
    return .default
  }
}

@MainActor private struct BarWinners {
  var style: BarCandidate?
  var hidden: BarCandidate?

  mutating func add(_ next: BarCandidate) {
    if next.row.style != 0 && next.above(style) { style = next }
    if next.row.visibility != 0 && next.above(hidden) { hidden = next }
  }

  var choice: BarChoice {
    BarChoice(
      style: style?.style, hidden: hidden.map { $0.row.visibility == 2 },
      styleFade: style?.row.fade == 1, hiddenFade: hidden?.row.fade == 1)
  }
}

@MainActor func applySystemBars(_ host: SessionView, _ revision: Revision) {
  guard let screen = host.window?.rootViewController as? BarScreen,
    screen.sessions.first === host
  else { return }
  if revision.header.whole != 0 { screen.declarations.removeAll(keepingCapacity: true) }
  for removal in revision.removals
  where removal.table == SceneTable.node.rawValue || removal.table == SceneTable.systembars.rawValue
  {
    screen.declarations.remove(UInt32(truncatingIfNeeded: removal.key))
  }
  screen.declarations.formUnion(revision.system_bars.lazy.map { $0.node })

  refreshSystemBars(host)
}

// UIKit may attach the revealed page after the revision that popped its successor.
@MainActor func refreshSystemBars(_ host: SessionView) {
  guard let screen = host.window?.rootViewController as? BarScreen,
    screen.sessions.first === host, let snapshot = host.snapshot
  else { return }
  var root = BarWinners()
  #if NAVIGATION
    var presentations: [ObjectIdentifier: BarWinners] = [:]
  #endif
  candidates: for id in screen.declarations {
    guard let row: ExactSceneSystemBars = snapshot.row(id, .systembars),
      let view = host.views[id], let place = snapshot.place(id)
    else { continue }
    let candidate = BarCandidate(view: view, row: row, place: place)
    for ancestor in sequence(first: view, next: { $0.superview }) {
      if ancestor.isHidden || ancestor.alpha == 0 { continue candidates }
      #if NAVIGATION
        if let content = ancestor as? SceneContent,
          let page = content.next as? UIViewController, let nav = page.navigationController
        {
          guard nav.topViewController === page else { continue candidates }
          if host.modals.group(of: nav) != nil {
            presentations[ObjectIdentifier(nav), default: BarWinners()].add(candidate)
            continue candidates
          }
        }
      #endif
      if ancestor === host || ancestor === screen.view {
        root.add(candidate)
        continue candidates
      }
    }
  }
  screen.install(root.choice)
  #if NAVIGATION
    for case let stack as BarStack in host.modals.navigation.values {
      stack.install(presentations[ObjectIdentifier(stack)]?.choice ?? BarChoice())
    }
  #endif
}
