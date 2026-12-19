final class SessionView: NSView {
  var pageZoom = MacPageZoom()
  var textScale: CGFloat = 1
  var snapshot: Snapshot?
  var keyViewLoopDirty = false
  var dialog: UInt32?
  let retired = false
  var routeOwners = RouteOwners()
  func containerView(_ view: NSView) -> NSView { view }
  var views: [UInt32: NSView] = [:]
  let dialogHostStorage: AnyObject? = MacDialogHost()
  var changes = 0
  override func setBoundsSize(_ newSize: NSSize) {
    changes += 1
    super.setBoundsSize(newSize)
  }
  var refused = false
  override var isFlipped: Bool { true }
  func presentRefusal(_ reason: String) { refused = true }

  func zoom(_ factor: Double) {
    let bits = factor.bitPattern
    var pending: TextReplacement?
    let words: [(UInt32, UInt32)] = [
      (74, UInt32(truncatingIfNeeded: bits)), (75, UInt32(bits >> 32)),
    ]
    for (kind, word) in words {
      precondition(!TextReplacement.consume(&pending, kind, word) { _ in preconditionFailure() })
      applyMacWindowCommand(self, kind, word)
    }
    layoutSubtreeIfNeeded()
  }
}

final class SceneLinkTextView: NSView { let textView = NSView() }
final class ExactWindow: NSWindow { weak var sessionView: SessionView? }
let macAccessory = false
func showMacWindow(_ window: ExactWindow) {}
func hideMacWindowIfKept(_ window: ExactWindow) -> Bool { false }
@MainActor final class MacPopoverHost {
  var popovers: [NSPopover] = []
}
@MainActor final class MacDialogHost {
  let nativePopovers = MacPopoverHost()
}

struct ExactSafeAreaInsets { var top, right, bottom, left: Float }
let readsWindowContent = true
let readsScreen = true
let readsNativeChain = true
struct ExactWindowRect { var x, y, width, height: Float }
struct ExactWindowFrames {
  var session, content, display: ExactWindowRect
  var content_safe: ExactSafeAreaInsets
}
func reportWindowInsets(
  _: UnsafeMutableRawPointer, _: Float, _: Float, _: Float, _: ExactSafeAreaInsets, _: Bool,
  _: ExactSafeAreaInsets, _: Bool, _: ExactSafeAreaInsets, _: UnsafePointer<ExactWindowFrames>?
) -> Int32 { 0 }

@MainActor func openWindow() -> (ExactWindow, SessionView) {
  let frame = NSMakeRect(100, 100, 800, 600)
  let window = ExactWindow(
    contentRect: frame, styleMask: [.titled, .resizable, .fullSizeContentView],
    backing: .buffered, defer: false)
  let view = SessionView(frame: frame)
  view.wantsLayer = true
  window.contentView = view
  window.sessionView = view
  view.layoutSubtreeIfNeeded()
  return (window, view)
}

MainActor.assumeIsolated {
  NSApplication.shared.setActivationPolicy(.accessory)
  let (window, view) = openWindow()
  let (other, sibling) = openWindow()
  let backing = window.backingScaleFactor
  let top = view.safeAreaInsets.top
  precondition(top > 0 && view.pageZoom.factor == 1)
  let scroll = NSScrollView(frame: NSMakeRect(10, 60, 240, 130))
  scroll.automaticallyAdjustsContentInsets = false
  let document = SessionView(frame: NSMakeRect(0, 0, 240, 1000))
  scroll.documentView = document
  view.addSubview(scroll)
  let container = NSView(frame: NSMakeRect(18, 230, 120, 40))
  document.addSubview(container)
  let child = NSView(frame: container.bounds)
  child.setAccessibilityElement(true)
  container.addSubview(child)
  view.views[1] = container
  scroll.contentView.scroll(to: NSPoint(x: 0, y: 210))
  scroll.reflectScrolledClipView(scroll.contentView)
  let offset = scroll.contentView.bounds.origin
  precondition(offset.y == 210)
  let panel = NSView(frame: NSMakeRect(0, 0, 200, 100))
  let pop = NSPopover()
  let controller = NSViewController()
  controller.view = macPopoverContent(view, panel, child)
  pop.contentViewController = controller
  (view.dialogHostStorage as! MacDialogHost).nativePopovers.popovers.append(pop)
  precondition(macPopoverContent(view, panel, sibling) === panel)
  view.changes = 0
  view.zoom(1.25)
  precondition(pop.contentSize == NSMakeSize(250, 125))
  precondition(panel.frame.size == NSMakeSize(200, 100))
  // A resize reaches the container in window points and the content in session points.
  let wrapper = controller.view
  wrapper.setFrameSize(NSMakeSize(300, 150))
  precondition(panel.frame.size == NSMakeSize(240, 120))
  precondition(wrapper.convert(NSMakeRect(0, 0, 240, 120), to: nil).size == NSMakeSize(300, 150))
  wrapper.frame = NSMakeRect(0, 0, 250, 125)
  precondition(panel.frame.size == NSMakeSize(200, 100))
  precondition(view.bounds.size == NSMakeSize(640, 480))
  precondition(view.pageZoom.insets(view.safeAreaInsets).top == top / 1.25)
  precondition(window.backingScaleFactor == backing && macRasterScale(child, 2) == 2.5)
  precondition(child.frame == container.bounds && child.frame.size == NSMakeSize(120, 40))
  let frame = child.convert(child.bounds, to: nil)
  precondition(frame.size == NSMakeSize(150, 50))
  precondition(child.accessibilityFrame() == window.convertToScreen(frame))
  let p = NSPoint(x: 20, y: 10)
  let hit = child.convert(p, to: nil)
  precondition(child.convert(hit, from: nil) == p)
  precondition(view.hitTest(view.superview!.convert(hit, from: nil)) === child)
  // A clip snaps the top edge to the nearest backing pixel.
  let snapped = scroll.contentView.bounds.origin
  precondition(abs(snapped.y - offset.y) * backing * 1.25 <= 0.500001)
  precondition(sibling.pageZoom.factor == 1 && sibling.bounds.width == 800)
  sibling.zoom(0.5)
  precondition(sibling.bounds.width == 1600 && view.bounds.width == 640)
  view.zoom(1.25)
  precondition(view.changes == 1 && !view.needsLayout)
  window.setContentSize(NSMakeSize(900, 600))
  precondition(view.bounds.width == 720 && scroll.contentView.bounds.origin == snapped)
  view.zoom(1)
  precondition(pop.contentSize == NSMakeSize(200, 100))
  precondition(view.bounds.size == view.frame.size && view.changes == 2)
  precondition(scroll.contentView.bounds.origin == offset)
  precondition(child.convert(child.bounds, to: nil).size == child.bounds.size)
  view.zoom(.nan)
  precondition(view.refused && view.changes == 2 && view.pageZoom.factor == 1)
  precondition(other.contentView === sibling && sibling.pageZoom.factor == 0.5)
  // The window reports both bands in points; a zoomed session reads them in
  // logical points, also when the session is not the window's content view.
  for nested in [false, true] {
    let (window, view) = openWindow()
    if nested {
      let content = NSView(frame: view.frame)
      window.contentView = content
      content.addSubview(view)
    }
    let source = WindowSource()
    let plain = source.sample(view, safe: view.safeAreaInsets, view.pageZoom)
    precondition(plain.content!.x > 0 && plain.screen != nil)
    view.zoom(2)
    let zoomed = source.sample(view, safe: view.safeAreaInsets, view.pageZoom)
    precondition(zoomed.content! == plain.content! / 2 && zoomed.screen! == plain.screen! / 2)
    precondition(zoomed.frames == plain.frames)
  }
}
