import AppKit
import UniformTypeIdentifiers

// AppKit supplies a stable sequence and window location across the route change.
@MainActor
private final class HeldDrag: NSObject, NSDraggingInfo {
  let draggingDestinationWindow: NSWindow?
  let draggingLocation: NSPoint
  let draggingPasteboard = NSPasteboard.withUniqueName()
  let draggingSequenceNumber = 7
  var draggingSourceOperationMask: NSDragOperation = .copy
  let springLoadingHighlight: NSSpringLoadingHighlight = .none
  var draggingSource: Any?
  let draggedImageLocation = NSPoint.zero
  let draggedImage: NSImage? = nil
  var draggingFormation: NSDraggingFormation = .default
  var animatesToDestination = false
  var numberOfValidItemsForDrop = 1
  private(set) var resets = 0

  init(_ window: NSWindow, at point: NSPoint) {
    draggingDestinationWindow = window
    draggingLocation = point
    super.init()
  }

  func resetSpringLoading() { resets += 1 }
  func slideDraggedImage(to screenPoint: NSPoint) {}
  func enumerateDraggingItems(
    options: NSDraggingItemEnumerationOptions = [], for view: NSView?,
    classes classArray: [AnyClass], searchOptions: [NSPasteboard.ReadingOptionKey: Any] = [:],
    using block: @escaping (NSDraggingItem, Int, UnsafeMutablePointer<ObjCBool>) -> Void
  ) {}
}

extension ExactMacAppDelegate {
  @MainActor func exerciseWindow() {
    applicationDidFinishLaunching(Notification(name: NSApplication.didFinishLaunchingNotification))
    guard let window, let host = sessionView, macCoreOffMain == expectsWorker else {
      fatalError("missing window or wrong owner")
    }
    func find(_ name: String) -> UInt32? { host.testIds.first { $0.value == name }?.key }
    func result() -> String? { find("result").flatMap { host.snapshot?.text($0) } }
    func until(_ label: String, _ ready: () -> Bool) {
      let deadline = Date().addingTimeInterval(20)
      while !ready() {
        if Date() > deadline {
          let aim = find("aim").flatMap { host.snapshot?.text($0) }
          let field = find("destination").flatMap { host.views[$0] }
          let edge = field.map { $0.convert($0.bounds, to: host).minY }
          fatalError(
            "waiting for \(label), got \(result() ?? aim ?? "-"), field \(String(describing: edge)), safe \(host.safeAreaInsets.top), extra \(host.additionalSafeAreaInsets.top), toolbar \(window.toolbar != nil)"
          )
        }
        RunLoop.main.run(until: Date().addingTimeInterval(0.01))
      }
    }
    guard window.styleMask.contains(.fullSizeContentView), host.safeAreaInsets.top > 0 else {
      fatalError("the cover window opened without its safe area")
    }
    let openingTop = host.safeAreaInsets.top
    until("spring link") { find("link-0") != nil }
    let link = host.views[find("link-0")!] as! AppSceneControl
    let firstY = link.convert(link.bounds, to: host).minY
    guard abs(firstY - openingTop) <= 0.5 else {
      fatalError("first link at \(firstY), window safe edge at \(openingTop)")
    }
    if !window.isKeyWindow { window.becomeKey() }
    let drops = host.dragDropHostStorage as! MacDragDropHost
    func deliver(_ drag: HeldDrag, _ value: String) {
      let board = drag.draggingPasteboard
      defer { board.releaseGlobally() }
      if board.clearContents() > 0 {
        guard let root = drag.draggingDestinationWindow?.contentView,
          board.setString(value, forType: .string), root.draggingUpdated(drag) == .copy,
          root.performDragOperation(drag)
        else { fatalError("pasteboard drop failed for \(value)") }
      } else {
        // Background sessions can lack a pasteboard server. Supply the item locally.
        let item = NSPasteboardItem()
        guard item.setString(value, forType: .string),
          drops.insert(
            in: host, location: { drag.draggingLocation }, read: { item.string(forType: .string) })
        else { fatalError("local drop failed for \(value)") }
      }
    }
    func waitForSafeEdge(_ control: NSView, line: Int = #line) {
      until("window safe edge at line \(line)") {
        window.layoutIfNeeded()
        return host.safeAreaInsets.top > 0
          && abs(control.convert(control.bounds, to: host).minY - host.safeAreaInsets.top) <= 0.5
      }
    }
    let point = link.convert(NSPoint(x: link.bounds.midX, y: link.bounds.midY), to: nil)
    guard let lift = link.gestureRecognizers.first(where: { $0 is LinkDrag }) as? LinkDrag,
      let source = lift.source(at: point), source.localTransfer?.type == "x-exact/landmark",
      source.localTransfer?.data == "0",
      Set(source.item.types) == [.string, .html, .init(UTType.flatRTFD.identifier)]
    else { fatalError("missing card offer at the opening safe edge") }
    guard let actions = source.lift else { fatalError("missing drag actions") }
    actions.begin()
    actions.begin()
    until("one drag start") { find("lift").flatMap { host.snapshot?.text($0) } == "0S" }
    let tile = host.views[find("tile")!]!
    let center = tile.convert(NSPoint(x: tile.bounds.midX, y: tile.bounds.midY), to: nil)
    let sheetSource = lift.source(at: point)!
    let transfer = HeldDrag(window, at: center)
    transfer.draggingSource = lift.source(at: point)
    defer { transfer.draggingPasteboard.releaseGlobally() }
    guard host.contentHit(at: center)?.isDescendant(of: tile) != true,
      host.draggingUpdated(transfer) == .copy, host.performDragOperation(transfer),
      host.contentHit(at: center)?.isDescendant(of: tile) != true
    else { fatalError("a plain tile must take the drop and pass through ordinary clicks") }
    until("plain tile") { find("tile-id").flatMap { host.snapshot?.text($0) } == "0" }
    let removed = HeldDrag(window, at: center)
    removed.draggingSource = lift.source(at: point)
    defer { removed.draggingPasteboard.releaseGlobally() }
    guard host.draggingUpdated(removed) == .copy else { fatalError("missing initial proposal") }
    removed.draggingSourceOperationMask = []
    guard !host.performDragOperation(removed) else { fatalError("released without copy") }
    removed.draggingSourceOperationMask = .copy
    guard host.draggingUpdated(removed).isEmpty else { fatalError("a refused release reopened") }
    let nest = host.views[find("nest")!] as! NSScrollView
    do {
      let scene = host.snapshot!
      let item = source.localTransfer!
      var path = DropPath()
      path.include(find("nest")!, scene, item, client: center, offset: .zero, inside: false)
      path.include(find("tile")!, scene, item, client: center, offset: .zero, inside: true)
      guard path.hasReceiver, path.receiver == nil else {
        fatalError("overflow past the nested receiver exposed its parent")
      }

      var eligible = DropPath()
      eligible.include(find("nest")!, scene, item, client: center, offset: .zero, inside: true)
      let parent = eligible.listeners[0]
      var row = parent.row
      row.node = find("tile")!
      let child = DropPath.Visit(
        row: row, generation: parent.generation, client: center, offset: .zero)
      let preview = LinkPreview(host, item, scene)
      var events: [SceneNativeEvent] = []
      preview.update([child, parent]) { _, kind in
        events.append(kind)
        if kind == .localenter {
          preview.update([]) { _, exit in events.append(exit) }
        }
      }
      guard events == [.localenter, .localleave], preview.listeners.isEmpty else {
        fatalError("a nested exit must end only the preview that began")
      }
      events.removeAll()
      preview.update([child]) { _, kind in
        events.append(kind)
        if kind == .localenter {
          preview.update([child]) { _, again in events.append(again) }
        }
      }
      guard events == [.localenter, .localover] else {
        fatalError("a repeated proposal during enter owes exactly one over")
      }
      preview.update([child, parent]) { _, _ in }
      var exits: [UInt32] = []
      preview.update([]) { visit, _ in exits.append(visit.row.node) }
      guard exits == [child.row.node, parent.row.node] else {
        fatalError("a newly eligible parent must leave after its child")
      }

      item.preview = preview
      preview.update([child, parent]) { _, _ in }
      events.removeAll()
      preview.update([]) { _, kind in
        events.append(kind)
        item.propose(eligible, on: host, root: host, scene: scene)
      }
      guard events == [.localleave], item.preview === preview, preview.listeners.count == 1 else {
        fatalError("a nested proposal must keep its active parent")
      }
      preview.update([]) { _, _ in }
      preview.finish()

      let cancelled = LocalLinkTransfer(type: item.type, data: item.data)
      let last = LinkPreview(host, cancelled, scene)
      cancelled.preview = last
      last.update([child, parent]) { _, _ in }
      let terminal = cancelled.end() as! LinkPreview
      exits.removeAll()
      terminal.update([]) { visit, _ in
        exits.append(visit.row.node)
        cancelled.propose(eligible, on: host, root: host, scene: scene)
      }
      guard exits == [child.row.node, parent.row.node], cancelled.preview == nil,
        !cancelled.commit(eligible, on: host, scene: scene)
      else { fatalError("cancelled transfer reopened") }
    }
    let viewport = nest.convert(nest.bounds, to: host)
    let inner = HeldDrag(
      window, at: host.convert(NSPoint(x: viewport.midX, y: viewport.minY + 10), to: nil))
    let nestedSource = lift.source(at: point)!
    inner.draggingSource = nestedSource
    defer { inner.draggingPasteboard.releaseGlobally() }
    func preview(_ expected: String) {
      until("preview " + expected) { find("aim").flatMap { host.snapshot?.text($0) } == expected }
    }
    guard host.draggingUpdated(inner) == .copy, host.draggingUpdated(inner) == .copy else {
      fatalError("a repeated proposal lost the receiver")
    }
    preview("EO0/A")
    host.draggingExited(inner)
    guard link.draggingEntered(inner) == .copy else { fatalError("lost the window handoff") }
    // A stale update from an overlapping destination must not close this preview.
    nestedSource.localTransfer?.propose(DropPath(), on: host, root: link, scene: host.snapshot!)
    nest.contentView.scroll(to: NSPoint(x: 96, y: 0))
    nest.reflectScrolledClipView(nest.contentView)
    preview("EO0/B")
    inner.draggingSourceOperationMask = []
    guard host.draggingUpdated(inner).isEmpty else { fatalError("copy is unavailable") }
    preview("EO0L/")
    inner.draggingSourceOperationMask = .copy
    guard host.draggingUpdated(inner) == .copy else { fatalError("copy did not return") }
    preview("EO0LEO0/B")
    host.draggingExited(inner)
    host.draggingExited(inner)
    preview("EO0LEO0L/")
    guard host.draggingUpdated(inner) == .copy else { fatalError("lost scroll receiver") }
    preview("EO0LEO0LEO0/B")
    // Release before the run loop flushes the final movement under the held point.
    nest.contentView.scroll(to: .zero)
    nest.reflectScrolledClipView(nest.contentView)
    guard host.performDragOperation(inner) else { fatalError("scroll receiver missed its item") }
    preview("EO0LEO0LEO0DA/A")
    guard !host.performDragOperation(inner) else { fatalError("accepted a second release") }
    until("nested scroll receiver") {
      guard let text = find("nested").flatMap({ host.snapshot?.text($0) }),
        text.hasPrefix("0/"), let edge = Double(text.dropFirst(2))
      else { return false }
      return abs(edge - viewport.minY) <= 0.5
    }
    guard find("tile-id").flatMap({ host.snapshot?.text($0) }) == "0" else {
      fatalError("a drop on the inner scroll view reached the outer tile")
    }
    inner.draggingSource = sheetSource
    guard host.draggingUpdated(inner) == .copy,
      (sheetSource.localTransfer?.preview as? LinkPreview)?.root === host
    else { fatalError("missing page preview before navigation") }
    let local = HeldDrag(window, at: point)
    local.draggingSource = source
    defer { local.draggingPasteboard.releaseGlobally() }
    guard link.draggingEntered(local) == .copy, link.performDragOperation(local) else {
      fatalError("typed drop missed the opening safe edge")
    }
    until("one local item at the safe edge") {
      guard let text = find("bucket").flatMap({ host.snapshot?.text($0) }),
        text.hasPrefix("0/"), let edge = Double(text.dropFirst(2))
      else { return false }
      return abs(edge - openingTop) <= 0.5
    }
    local.draggingSource = lift.source(at: point)
    guard link.draggingUpdated(local).isEmpty, !link.performDragOperation(local) else {
      fatalError("an existing member was admitted again")
    }
    let drag = HeldDrag(window, at: point)
    guard link.registeredDraggedTypes.contains(.string),
      link.springLoadingEntered(drag).contains(.enabled),
      link.springLoadingUpdated(drag).contains(.enabled), drag.resets == 1
    else { fatalError("spring loading did not start at the safe edge") }
    link.springLoadingActivated(true, draggingInfo: drag)
    link.springLoadingActivated(true, draggingInfo: drag)
    until("new route") { result() == "1/0/" }
    // AppKit measures a new button caption after acknowledging the toolbar
    // revision. Its size report can take another scene on the same stack.
    until("map button") { find("map").flatMap { host.views[$0] } != nil }
    let field = host.views[find("destination")!] as! SceneTextField
    waitForSafeEdge(field)
    let rect = field.convert(field.bounds, to: host)
    guard rect.contains(host.convert(point, from: nil)) else {
      fatalError("destination missed the held point")
    }
    guard let text = source.item.string(forType: .string),
      let html = source.item.data(forType: .html),
      String(decoding: html, as: UTF8.self).contains("data:image/png;base64,"),
      let rich = source.item.data(forType: .init(UTType.flatRTFD.identifier)),
      let textBody = try? NSAttributedString(
        data: rich,
        options: [.documentType: NSAttributedString.DocumentType.rtfd], documentAttributes: nil),
      let attachment = textBody.attribute(.attachment, at: 9, effectiveRange: nil)
        as? NSTextAttachment,
      let png = attachment.fileWrapper?.regularFileContents, NSImage(data: png) != nil
    else { fatalError("source did not survive navigation") }
    deliver(drag, text)
    until("drop") { result() == "1/1/Landmark" }
    actions.finish()
    actions.finish()
    until("one drag end after navigation") {
      find("finished").flatMap { host.snapshot?.text($0) } == "0S0E"
    }
    guard field.activeEditor?.string == "Landmark", drops.dropCount == 1 else {
      fatalError("expected one insertion in the new editor")
    }

    // A new inset forces the worker to publish after the drop, before blur.
    // Neither publishing nor applying that frame may commit or erase the draft.
    let original = host.additionalSafeAreaInsets
    let top = host.safeAreaInsets.top
    func moveEdge(by extra: CGFloat) {
      var insets = original
      insets.top += extra
      host.additionalSafeAreaInsets = insets
      until("safe area update") {
        window.layoutIfNeeded()
        return host.safeAreaInsets.top == top + extra
          && abs(field.convert(field.bounds, to: host).minY - rect.minY - extra) <= 0.5
      }
    }
    for (i, name) in ["draft", "notes"].enumerated() {
      let control = host.views[find(name)!]!
      let position = control.convert(NSPoint(x: 12, y: 12), to: nil)
      // Rechecking the location can move focus without moving the hit control.
      // A shared field editor can even remain first responder for a different input.
      var movedFocus = false
      let dropped = drops.insert(
        in: host,
        location: {
          if let editor = window.firstResponder as? NSTextView, editor !== field.activeEditor {
            movedFocus = window.makeFirstResponder(field)
          }
          return position
        }, read: { "stale" })
      guard movedFocus, !dropped, drops.dropCount == i + 1,
        field.activeEditor?.string == (i == 0 ? "Landmark" : "draft")
      else { fatalError("drop followed focus away from \(name)") }
      deliver(HeldDrag(window, at: position), name)
      guard let editor = window.firstResponder as? NSTextView, editor.string == name else {
        fatalError("missing native \(name) draft")
      }
      moveEdge(by: i == 0 ? 24 : 0)
      let expected = i == 0 ? "1/1/Landmark" : "1/2/draft"
      guard editor.string == name, result() == expected else {
        fatalError(
          "drop committed before \(name) blur, got \(result() ?? "-"), editor \(editor.string)")
      }
      guard let history = editor.undoManager, history.canUndo else { fatalError("no undo") }
      history.undo()
      guard editor.string.isEmpty else { fatalError("drop did not undo as one edit") }
      history.redo()
      guard editor.string == name else { fatalError("lost draft after redo") }
      guard window.makeFirstResponder(host) else {
        fatalError("cannot leave draft editor")
      }
      until("commit \(name)") { result() == "1/\(i + 2)/\(name)" }
    }

    // Hold the window point still while the provider restores the toolbar.
    // AppKit can own the hit before the field has moved.
    guard let toolbar = window.toolbar else { fatalError("missing navigation toolbar") }
    window.toolbar = nil
    waitForSafeEdge(field)
    let held = field.convert(NSPoint(x: field.bounds.midX, y: 4), to: nil)
    var restored = false
    let obscured = drops.insert(in: host, location: { held }) {
      window.toolbar = toolbar
      restored = true
      return "covered"
    }
    guard restored, !window.contentLayoutRect.contains(held), !obscured,
      drops.dropCount == 3, result() == "1/3/notes"
    else { fatalError("drop passed through the toolbar") }
    _ = drops.insert(in: host, location: { held }) {
      fatalError("read a drop through the toolbar")
    }
    waitForSafeEdge(field)

    // The provider can run the event loop and move the target out from under the pointer.
    let edge = field.convert(NSPoint(x: 12, y: 8), to: nil)
    var supplied = false
    let accepted = drops.insert(in: host, location: { edge }) {
      supplied = true
      moveEdge(by: 24)
      return "stale"
    }
    guard supplied, !accepted, drops.dropCount == 3, result() == "1/3/notes" else {
      fatalError("accepted a stale drop")
    }

    guard host.performAccessiblePress(find("pick")!) else { fatalError("picker refused") }
    until("picker sheet") {
      find("sheet-tile").flatMap { host.views[$0]?.window?.sheetParent } === window
        && !host.routeSheets.transitioning
    }
    let pane = host.pointerRoot
    let picker = pane.window!
    picker.setContentSize(NSSize(width: 380, height: 280))
    pane.additionalSafeAreaInsets = NSEdgeInsets(top: 29, left: 17, bottom: 0, right: 0)
    let receiver = host.views[find("sheet-tile")!]!
    until("local safe corner") {
      picker.layoutIfNeeded()
      return receiver.convert(receiver.bounds, to: pane).origin == pane.safeAreaRect.origin
        && pane.bounds.height != host.bounds.height
    }
    let landing = receiver.convert(NSPoint(x: 35, y: 18), to: nil)
    let covered = HeldDrag(window, at: landing)
    let proposal = HeldDrag(picker, at: landing)
    covered.draggingSource = sheetSource
    proposal.draggingSource = sheetSource
    defer {
      covered.draggingPasteboard.releaseGlobally()
      proposal.draggingPasteboard.releaseGlobally()
    }
    guard host.draggingUpdated(covered).isEmpty else {
      fatalError("covered window claimed sheet hit")
    }
    let corner = pane.convert(NSPoint(x: 8, y: 16), to: nil)
    let blank = HeldDrag(picker, at: corner)
    blank.draggingSource = sheetSource
    defer { blank.draggingPasteboard.releaseGlobally() }
    guard sheetSource.localTransfer?.preview != nil, host.contentHit(at: corner) != nil,
      !receiver.bounds.contains(receiver.convert(corner, from: nil))
    else { fatalError("expected a blank sheet margin above the receiver") }
    _ = pane.draggingEntered(blank)
    guard sheetSource.localTransfer?.preview == nil else {
      fatalError("blank sheet must close the page preview")
    }
    guard pane.registeredDraggedTypes.contains(.html), pane.draggingEntered(proposal) == .copy
    else {
      fatalError("sheet cannot receive the card")
    }
    until("preview in sheet coordinates") {
      find("delivery").flatMap { host.snapshot?.text($0) } == "0/52/47/35/18"
    }
    guard host.draggingUpdated(covered).isEmpty else {
      fatalError("covered document took over the sheet preview")
    }
    host.draggingExited(covered)
    RunLoop.main.run(until: Date().addingTimeInterval(0.02))
    guard (sheetSource.localTransfer?.preview as? LinkPreview)?.root === pane,
      pane.performDragOperation(proposal)
    else { fatalError("stale exit lost the sheet preview or drop") }
    until("drop at sheet edge") {
      find("delivery").flatMap { host.snapshot?.text($0) } == "1/52/47/35/18"
    }
    let title = host.views[find("sheet-field")!]!
    let fieldPoint = title.convert(NSPoint(x: title.bounds.midX, y: title.bounds.midY), to: nil)
    deliver(HeldDrag(picker, at: fieldPoint), "Sheet")
    until("sheet text") { find("title").flatMap { host.snapshot?.text($0) } == "notesSheet" }
    guard picker.firstResponder === (title as? NSTextField)?.currentEditor(), drops.dropCount == 4
    else { fatalError("sheet did not keep the field editor") }
  }
}
