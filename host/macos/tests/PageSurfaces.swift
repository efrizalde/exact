@MainActor final class Toolbar {
  let toolbar = NSToolbar(identifier: "zoom")
  var empty = false
  func sync(items: [Int], showBack: Bool, search: Int? = nil) {
    empty = items.isEmpty && !showBack && search == nil
  }
}

let macosHasDialogs = true
final class ShiftedDocument: NSView {}
func macScrollDocumentNode(_ view: NSView) -> UInt32? { view is ShiftedDocument ? 2 : nil }
@MainActor func isExternallyHostedAppDialog(_ host: SessionView, _ id: UInt32) -> Bool {
  host.dialog == id
}
@MainActor func appOpenDialogsCount(_ host: SessionView) -> Int { host.dialog == nil ? 0 : 1 }
func applyMacGroupedLines(_ host: SessionView, _ snapshot: Snapshot, _ ids: [UInt32]) {}
func applyMacSectionHeaders(
  _ host: SessionView, _ snapshot: Snapshot, _ ids: [UInt32], changed: Set<UInt32>?
) {}

struct ExactContentOwnerId { let node, generation: UInt32 }
struct ExactSceneNode {
  let frame: CGRect
  var x: CGFloat { frame.minX }
  var y: CGFloat { frame.minY }
  let generation: UInt32 = 1
}
struct Snapshot {
  let entries = [(node: UInt32(1), modal_group: 1, column: 0)]
  func node(_ id: UInt32) -> ExactSceneNode? {
    ExactSceneNode(
      frame: id == 3
        ? CGRect(x: 1, y: 0, width: 1, height: 10) : CGRect(x: 0, y: 0, width: 100, height: 100))
  }
  func parent(_ id: UInt32) -> Int64 { id == 1 ? -1 : Int64(id - 1) }
  func children(_ id: UInt32) -> [UInt32] { id < 3 ? [id + 1] : [] }
  func subtree(_ ids: [UInt32]) -> [UInt32] { ids.flatMap { [$0] + subtree(children($0)) } }
}
final class AppRoutePane: NSView {
  let splitOwner: ExactContentOwnerId? = nil
  func belongs(to document: NSWindow, owner: ExactContentOwnerId) -> Bool { window != nil }
}
struct RouteOwners {
  struct Mount { let generation: UInt32, pane: AppRoutePane }
  var mounts: [UInt32: Mount] = [:]
  var hasMounts: Bool { !mounts.isEmpty }
  func pane(_ id: UInt32, _ generation: UInt32) -> NSView? { mounts[id]?.pane }
  func localOrigin(_ id: UInt32, _ generation: UInt32, _ origin: CGPoint) -> CGPoint { origin }
}
@MainActor enum MacInspector {
  static func move(_ page: NSView, to parent: NSView, id: UInt32, in scene: Snapshot) {
    parent.addSubview(page)
  }
}
@MainActor func placeMacView(_ view: NSView, _ frame: CGRect, _ id: UInt32, _ snapshot: Snapshot)
  -> Bool
{
  view.frame = frame
  return true
}

final class SheetWindow: NSWindow {
  var scale: CGFloat = 1
  override var backingScaleFactor: CGFloat { scale }
}

MainActor.assumeIsolated {
  var failures = [String]()
  let size = NSSize(width: 800, height: 600)
  for factor in [2.0, 0.5] {
    for attach in [true, false] {
      let (window, host) = openWindow()
      let th = Toolbar()
      if !attach { window.toolbar = th.toolbar }
      window.setContentSize(size)
      host.zoom(factor)
      let auxiliary = auxiliarySize(host)
      toolbar(window, th, showBack: attach)
      precondition((window.toolbar === th.toolbar) == attach)
      precondition(th.empty == !attach)
      if auxiliary != size || host.frame.size != size
        || host.bounds.size != host.pageZoom.logical(size)
      {
        failures.append(
          "zoom \(factor), attach \(attach), auxiliary \(auxiliary), frame \(host.frame.size), bounds \(host.bounds.size)"
        )
      }
    }
  }
  for backing: CGFloat in [1, 2] {
    let (document, host) = openWindow()
    let sheet = SheetWindow(
      contentRect: document.frame, styleMask: [.titled], backing: .buffered, defer: false)
    sheet.scale = backing
    let pane = AppRoutePane(frame: document.frame)
    sheet.contentView = pane
    host.zoom(0.5 / backing)
    host.textScale = backing * host.pageZoom.factor
    let scene = Snapshot()
    host.snapshot = scene
    let page = NSView()
    let container = ShiftedDocument()
    let rule = NSView()
    host.views = [1: page, 2: container, 3: rule]
    host.addSubview(page)
    page.addSubview(container)
    container.addSubview(rule)
    container.setBoundsOrigin(CGPoint(x: 0, y: 8))
    rule.frame = host.appliedFrame(3, scene)
    precondition(rule.frame.width == 0)
    let id = ExactContentOwnerId(node: 1, generation: 1)
    precondition(host.attachRoute(id, to: pane) && rule.window === sheet)
    precondition(host.placement(1, in: scene).grid.scale == backing)
    precondition(rule.frame.minY == 8 && host.appliedFrame(3, scene).minY == 8)
    let moved = rule.frame.width
    container.removeFromSuperview()
    let placed = host.appliedFrame(3, scene).width
    page.addSubview(container)
    rule.frame = scene.node(3)!.frame
    precondition(host.detachRoute(id, from: pane) && rule.window === document)
    precondition(rule.frame.minY == 8)
    let detached = rule.frame.width
    host.dialog = 1
    pane.addSubview(page)
    host.resnapDescendants(1, in: scene)
    precondition(rule.frame.width == 1 && host.appliedFrame(3, scene).width == 1)
    if moved != 1 || placed != 1 || detached != 0 {
      failures.append(
        "backing \(backing), zoom \(host.pageZoom.factor), attached \(moved), new \(placed), detached \(detached)"
      )
    }
  }
  if !failures.isEmpty {
    print(failures.joined(separator: "\n"))
    exit(1)
  }
}
