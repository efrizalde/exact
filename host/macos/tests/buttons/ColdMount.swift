private struct ColdAXEntry: Equatable {
  let depth: Int
  let kind: String
  let frame: CGRect
  let role: NSAccessibility.Role?
  let subrole: NSAccessibility.Subrole?
  let label: String?
  let identifier: String
  let accessible: Bool
  let enabled: Bool
  let axHidden: Bool
  let hidden: Bool
  let alpha: CGFloat
}

private func check(_ ok: Bool, _ msg: String) {
  guard !ok else { return }
  FileHandle.standardError.write(Data("ColdMount FAIL: \(msg)\n".utf8))
  exit(1)
}

@MainActor private func flushDirtyLayers(_ view: NSView, force: Bool) {
  if view.wantsUpdateLayer && view.layer != nil && (force || view.needsDisplay) {
    view.updateLayer()
    view.needsDisplay = false
  }
  for child in view.subviews { flushDirtyLayers(child, force: force) }
}

@MainActor private func captureRGBA(_ host: SessionView, _ window: NSWindow, force: Bool) -> Data {
  window.layoutIfNeeded()
  host.displayIfNeeded()
  flushDirtyLayers(host, force: force)
  CATransaction.flush()
  let rep = host.bitmapImageRepForCachingDisplay(in: host.bounds)!
  host.cacheDisplay(in: host.bounds, to: rep)
  return Data(bytes: rep.bitmapData!, count: rep.bytesPerRow * rep.pixelsHigh)
}

@MainActor private func captureAX(_ root: NSView) -> [ColdAXEntry] {
  var entries: [ColdAXEntry] = []
  func walk(_ view: NSView, _ depth: Int) {
    entries.append(
      ColdAXEntry(
        depth: depth, kind: String(describing: type(of: view)), frame: view.frame,
        role: view.accessibilityRole(), subrole: view.accessibilitySubrole(),
        label: view.accessibilityLabel(), identifier: view.accessibilityIdentifier(),
        accessible: view.isAccessibilityElement(), enabled: view.isAccessibilityEnabled(),
        axHidden: view.isAccessibilityHidden(), hidden: view.isHidden, alpha: view.alphaValue))
    for child in view.subviews { walk(child, depth + 1) }
  }
  walk(root, 0)
  return entries
}

@MainActor private func fitAllButtonFaces(_ view: NSView) {
  if let face = view as? MacButtonFace, face.cell.isBordered, face.cell.image == nil {
    face.fitBezel()
    face.needsDisplay = true
  }
  for child in view.subviews { fitAllButtonFaces(child) }
}

@MainActor private func isFirstResponderInside(_ window: NSWindow, _ target: NSView) -> Bool {
  var cur = window.firstResponder as? NSView
  while let view = cur {
    if view === target { return true }
    cur = view.superview
  }
  return false
}

extension ExactMacAppDelegate {
  @MainActor func exerciseWindow() {
    applicationDidFinishLaunching(Notification(name: NSApplication.didFinishLaunchingNotification))
    guard let window, let host = sessionView else { fatalError("missing window") }
    func viewById(_ testId: String) -> NSView {
      guard let id = host.testIds.first(where: { $0.value == testId })?.key,
        let view = host.views[id]
      else {
        check(false, "missing view \(testId)")
        fatalError()
      }
      return view
    }
    func press(_ testId: String) {
      let id = host.testIds.first { $0.value == testId }!.key
      check(host.performAccessiblePress(id), "press \(testId) failed")
    }

    // 1. Initial cold mount: verify bit-for-bit RGBA and AX parity against full non-fresh refresh.
    let coldInitial = captureRGBA(host, window, force: false)
    let coldAX = captureAX(host)

    // Cached tinted vector draws directly onto its backing layer without an extra sublayer.
    let tintedVec = viewById("vec-tinted")
    check(tintedVec.layer?.contents != nil, "cached tinted vector missing backing image")
    check(tintedVec.layer?.sublayers?.isEmpty != false, "cached tinted vector kept extra sublayer")
    check(
      tintedVec.accessibilityRole() == .image && tintedVec.isAccessibilityElement(),
      "tinted vector AX role/element")
    check(tintedVec.accessibilityLabel() == "Status icon", "tinted vector AX label")
    // System-ink vector paints via its lazy root sublayer.
    let systemVec = viewById("vec-system")
    check(systemVec.layer?.sublayers?.isEmpty == false, "system vector missing live layer")
    check(
      systemVec.accessibilityRole() == .image && systemVec.isAccessibilityElement(),
      "system vector AX role/element")

    // Cold-mounted views skip autoresizing constraint translation.
    check(!viewById("card-uniform").translatesAutoresizingMaskIntoConstraints, "card TAMIC")
    check(!viewById("btn-ascii").translatesAutoresizingMaskIntoConstraints, "btn TAMIC")
    check(!tintedVec.translatesAutoresizingMaskIntoConstraints, "vec TAMIC")

    // Standard <=14pt ASCII button bezel matches explicit fitBezel() bit-for-bit.
    host.refreshAllAppearances()
    fitAllButtonFaces(host)
    let refInitial = captureRGBA(host, window, force: true)
    let refAX = captureAX(host)
    check(coldInitial == refInitial, "cold initial RGBA differed from full reference refresh")
    check(coldAX == refAX, "cold initial AX differed from full reference refresh")

    // 2. Light and Dark appearance parity.
    window.appearance = NSAppearance(named: .aqua)
    host.refreshAllAppearances()
    let lightRGBA = captureRGBA(host, window, force: false)
    let lightAX = captureAX(host)
    fitAllButtonFaces(host)
    check(lightRGBA == captureRGBA(host, window, force: true), "light RGBA mismatch")
    check(lightAX == captureAX(host), "light AX mismatch")

    window.appearance = NSAppearance(named: .darkAqua)
    host.refreshAllAppearances()
    let darkRGBA = captureRGBA(host, window, force: false)
    check(darkRGBA != lightRGBA, "dark appearance did not repaint")
    let darkAX = captureAX(host)
    fitAllButtonFaces(host)
    check(darkRGBA == captureRGBA(host, window, force: true), "dark RGBA mismatch")
    check(darkAX == captureAX(host), "dark AX mismatch")

    // 3. Focus parity: retained focused input survives reparenting into a freshly promoted wrapper.
    let mainInputId = host.testIds.first { $0.value == "main-input" }!.key
    let mainInput = host.views[mainInputId]!
    let oldParent = mainInput.superview
    host.focusMacNodeById(mainInputId, notifyEngine: true)
    check(isFirstResponderInside(window, mainInput), "main input did not take focus")
    press("btn-ascii")
    check(host.views[mainInputId] === mainInput, "main input was recreated instead of reparented")
    check(mainInput.superview !== oldParent, "wrapper did not promote to a new superview")
    check(
      isFirstResponderInside(window, mainInput),
      "reparenting focused input into a deferred container dropped firstResponder")

    // 4. Cold modal open (empty recycle pool) + autofocus + pixel/AX parity.
    check(host.retiredViews.isEmpty, "expected empty recycle pool before cold modal open")
    press("btn-tall")
    let modalInput = viewById("modal-input")
    check(
      isFirstResponderInside(window, modalInput), "cold modal autofocus did not focus modal input")
    let modalCold = captureRGBA(host, window, force: false)
    let modalAX = captureAX(host)
    host.refreshAllAppearances()
    fitAllButtonFaces(host)
    let modalRef = captureRGBA(host, window, force: true)
    let modalRefAX = captureAX(host)
    check(modalCold == modalRef, "cold modal RGBA differed from full reference refresh")
    check(modalAX == modalRefAX, "cold modal AX differed from full reference refresh")
  }
}
