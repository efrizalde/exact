private final class RangeProbeClip: NSClipView {
  var invalid = false
  override var documentRect: NSRect {
    var rect = super.documentRect
    if invalid { rect.size.width = .infinity }
    return rect
  }
}

private final class RecycledBox: SceneBoxView {
  var appearanceWrites = 0
  var visibilityWrites = 0
  var subroleReads = 0
  override func accessibilitySubrole() -> NSAccessibility.Subrole? {
    subroleReads += 1
    return super.accessibilitySubrole()
  }
  override func setAccessibilitySubrole(_ value: NSAccessibility.Subrole?) {
    accessibilityWrites.append("subrole")
    super.setAccessibilitySubrole(value)
  }
  var identifierReads = 0
  override func accessibilityIdentifier() -> String {
    identifierReads += 1
    return super.accessibilityIdentifier()
  }
  var accessibilityWrites: [String] = []
  override func setAccessibilityRole(_ value: NSAccessibility.Role?) {
    accessibilityWrites.append("role")
    super.setAccessibilityRole(value)
  }
  override func setAccessibilityLabel(_ value: String?) {
    accessibilityWrites.append("label")
    super.setAccessibilityLabel(value)
  }
  override func setAccessibilityIdentifier(_ value: String?) {
    accessibilityWrites.append("identifier")
    super.setAccessibilityIdentifier(value)
  }
  override func setAccessibilityEnabled(_ value: Bool) {
    accessibilityWrites.append("enabled")
    super.setAccessibilityEnabled(value)
  }
  override var appearance: NSAppearance? {
    didSet { appearanceWrites += 1 }
  }
  override var isHidden: Bool {
    didSet { visibilityWrites += 1 }
  }
  override var alphaValue: CGFloat {
    didSet { visibilityWrites += 1 }
  }
}

@MainActor private func checkRowMatches(_ host: SessionView) {
  func row(_ id: UInt32, _ kind: SceneKind, _ flags: UInt32 = 0) -> ExactSceneNode {
    var n = ExactSceneNode()
    n.node = id
    n.kind = kind.rawValue
    n.flags = flags
    n.generation = 1
    return n
  }
  // Several rows share a deep layout path to nested scroll containers.
  for count in [100, 800] {
    var updates = Set((0..<count).map { UInt32($0 + 100) })
    var placement = Set<UInt32>()
    var reads = 0
    includeMacOwners(
      &updates, &placement,
      parent: { id in id >= 100 ? 12 + Int64(id % 10) : id >= 12 ? 11 : Int64(id) - 1 },
      node: { id in
        reads += 1
        if id == 0 { return row(id, .scroll) }
        return row(id, .box, id == 10 ? SceneFlag.scrolls : 0)
      })
    precondition(placement == [0, 10] && updates.count == count)
    if reads != 22 { fatalError("read \(reads) ancestors for \(count) changes under 22 owners") }
  }
  // A walk above a button cannot satisfy another path looking for its first button.
  for leaves: Set<UInt32> in [[5], [5, 6]] {
    var updates = leaves
    var placement = Set<UInt32>()
    includeMacOwners(
      &updates, &placement,
      parent: { id in id == 6 ? 3 : Int64(id) - 1 },
      node: { id in row(id, id == 0 ? .scroll : id == 2 || id == 4 ? .button : .box) })
    precondition(placement == [0])
    precondition(updates == (leaves.count == 1 ? [4, 5] : [2, 4, 5, 6]))
  }
  func check(_ old: [ExactSceneNode], _ next: [ExactSceneNode], _ expected: [(UInt32, UInt32)]) {
    let before = [row(1, .box)] + old
    let held = Dictionary(uniqueKeysWithValues: before.map { ($0.node, $0) })
    var root = row(2, .box)
    root.children_count = UInt32(next.count)
    var reads = 0
    let matches = ([root] + next).withUnsafeBufferPointer { nodes in
      next.map(\.node).withUnsafeBufferPointer { children in
        [ExactSceneReplace(node: 2, from: 1)].withUnsafeBufferPointer { pairs in
          host.macRowRecyclePlan(
            nodes, children, pairs, before.map(\.node),
            node: {
              reads += 1
              return held[$0]
            },
            oldChildren: { $0 == 1 ? old.map(\.node) : [] })
        }
      }
    }
    precondition(matches.elementsEqual([(1, 2)] + expected, by: ==))
    let limit = old.count + next.count + 3
    if reads > limit { fatalError("row matching read \(reads) nodes for a limit of \(limit)") }
  }

  let labels = (10..<138).map { row(UInt32($0), .text) }
  let boxes = (200..<328).map { row(UInt32($0), .box) }
  check(labels, boxes + [row(328, .text)], [(10, 328)])
  check(
    labels, (200..<328).map { row(UInt32($0), .text) },
    (10..<138).map { (UInt32($0), UInt32($0 + 190)) })
  check(
    [
      row(10, .box), row(11, .field), row(12, .box, SceneFlag.pressable), row(13, .text),
      row(14, .text),
    ],
    [
      row(20, .field), row(21, .box, SceneFlag.pressable), row(22, .box), row(23, .text),
      row(24, .text),
    ],
    [(12, 21), (13, 23), (14, 24)])

  // The container and sibling text move together. The module must unmount.
  check(
    [row(10, .nativeview), row(11, .text)],
    [row(20, .nativeview), row(21, .text)], [(10, 20), (11, 21)])

  var replacement = row(10, .text)
  replacement.generation = 2
  check(
    [row(10, .text), row(11, .text)],
    [row(11, .text), replacement, row(22, .text)], [(10, 10), (11, 22)])
}

private final class LabelLayer: CALayer {
  var writes = 0
  override var backgroundColor: CGColor? { didSet { writes += 1 } }
  override var cornerRadius: CGFloat { didSet { writes += 1 } }
  override var borderWidth: CGFloat { didSet { writes += 1 } }
  override var borderColor: CGColor? { didSet { writes += 1 } }
}

@MainActor private func checkRowPaint() {
  final class Box: SceneBoxView {
    var requests = 0
    override var needsDisplay: Bool {
      get { super.needsDisplay }
      set {
        if newValue { requests += 1 }
        super.needsDisplay = newValue
      }
    }
  }
  let box = Box(nodeId: 1)
  var paint = ExactScenePaint()
  paint.background_light = 0xff00_00ff
  paint.background_dark = paint.background_light
  box.paint = paint
  // Configuration precedes placement, including on a recycled row.
  box.applyClip(ExactSceneClipRect(node: 1, x: 4, y: 0, width: 68, height: 24))
  box.frame = NSRect(x: 0, y: 0, width: 72, height: 24)
  func checkStable() {
    box.updateLayer()
    box.requests = 0
    for _ in 0..<8 { box.layout() }
    guard box.requests == 0 else { fatalError("unchanged row scheduled a repaint") }
  }
  checkStable()
  guard let mask = box.layer?.mask as? CAShapeLayer, mask.frame == box.bounds,
    mask.path?.boundingBox == NSRect(x: 4, y: 0, width: 68, height: 24)
  else { fatalError("clip missed first placement") }
  box.applyClip(nil)
  precondition(box.layer?.mask == nil)
  paint.bottom = 1
  paint.bottom_light = 0x0000_ffff
  paint.bottom_dark = paint.bottom_light
  box.paint = paint
  checkStable()
  precondition(box.layer?.sublayers?.last?.frame.width == 72)
  box.frame.size.width = 96
  box.requests = 0
  box.layout()
  guard box.requests > 0 else { fatalError("resized row kept its old border") }
  checkStable()
  precondition(box.layer?.sublayers?.last?.frame.width == 96)
}

@MainActor private func checkLabelPaint() {
  let label = SceneTextView(frame: NSRect(x: 0, y: 0, width: 72, height: 24))
  let layer = LabelLayer()
  label.layer = layer
  func bind(_ paint: ExactScenePaint?) {
    label.configure(
      text: "Row", font: .systemFont(ofSize: 13), lightInk: 0, darkInk: 0, hasInk: false,
      alignment: .left, decoration: 0, spacing: 0, lineHeight: nil, clamp: 1, ellipsis: false,
      whitespace: 0, paint: paint)
  }
  func checkClear() {
    precondition(layer.backgroundColor == nil && layer.cornerRadius == 0)
    precondition(layer.borderWidth == 0 && layer.borderColor == nil)
  }
  var badge = ExactScenePaint()
  badge.background_dark = 0xff00_00ff
  badge.background_light = badge.background_dark
  badge.top_dark = 0x0000_ffff
  badge.top_light = badge.top_dark
  badge.top = 2
  badge.right = 2
  badge.bottom = 2
  badge.left = 2
  badge.left_light = badge.top_light
  badge.right_light = badge.top_light
  badge.bottom_light = badge.top_light
  badge.left_dark = badge.top_dark
  badge.right_dark = badge.top_dark
  badge.bottom_dark = badge.top_dark
  badge.top_left_x = 5
  badge.top_left_y = 5
  badge.top_right_x = 5
  badge.top_right_y = 5
  badge.bottom_left_x = 5
  badge.bottom_left_y = 5
  badge.bottom_right_x = 5
  badge.bottom_right_y = 5
  for reuse in [false, true] {
    bind(badge)
    label.updateLayer()
    precondition(layer.backgroundColor != nil && layer.cornerRadius == 5)
    precondition(layer.borderWidth == 2 && layer.borderColor != nil)
    bind(nil)
    // The next row may arrive before AppKit draws the pending change.
    if reuse { label.resetForRecycle() } else { label.updateLayer() }
    checkClear()
  }
  var mark = ExactScenePaint()
  mark.bottom = 1
  mark.bottom_light = 0xff00_00ff
  mark.bottom_dark = mark.bottom_light
  bind(mark)
  label.updateLayer()
  guard let underline = layer.sublayers?.last,
    underline.frame == CGRect(x: 0, y: 23, width: 72, height: 1), layer.borderWidth == 0
  else { fatalError("label lost its underline") }
  let glyphs = layer.contents as AnyObject?
  mark.bottom_light = 0x00ff_00ff
  mark.bottom_dark = mark.bottom_light
  bind(mark)
  label.updateLayer()
  precondition(underline.superlayer == nil)
  guard layer.sublayers?.last?.backgroundColor == packedNSColor(mark.bottom_light).cgColor,
    glyphs != nil, layer.contents as AnyObject? === glyphs
  else { fatalError("changing the underline replaced the glyphs or kept the old color") }
  label.frame.size.width = 96
  label.layout()
  label.updateLayer()
  precondition(layer.sublayers?.last?.frame.width == 96)
  label.resetForRecycle()
  checkClear()
  precondition(layer.sublayers?.isEmpty != false)
  layer.writes = 0
  bind(nil)
  label.updateLayer()
  precondition(layer.contents != nil)
  label.resetForRecycle()
  precondition(layer.contents == nil && label.accessibilityLabel() == "")
  guard layer.writes == 0 else {
    fatalError("plain label wrote box paint \(layer.writes) times")
  }
}

@MainActor private func checkRowImageBudget() {
  let view = SceneTextView(frame: .zero)
  var cache = MacRowImages()
  let space = CGColorSpaceCreateDeviceRGB()
  let ink = NSColor.black.cgColor
  func lookup(_ index: Int, hit: Bool, scale: CGFloat = 1, rows: Int? = nil) {
    view.configure(
      text: String(index), font: .systemFont(ofSize: 13), lightInk: 0, darkInk: 0, hasInk: false,
      alignment: .left, decoration: 0, spacing: 0, lineHeight: nil, clamp: 1, ellipsis: false,
      whitespace: 0)
    // Padding takes half of each row. Count the full stride.
    let height = rows ?? (index == 64 ? 128 : 64)
    let size = CGSize(width: 64, height: height)
    var drew = false
    func draw() -> CGImage? {
      drew = true
      return CGContext(
        data: nil, width: 64, height: height, bitsPerComponent: 8, bytesPerRow: 512,
        space: space, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)?.makeImage()
    }
    let image: CGImage?
    if view.superview == nil {
      image = cache.image(view.label!, ink, size, scale, space, draw)
    } else {
      view.setFrameSize(size)
      image = appRowImage(view, view.label!, ink, scale, space, draw)
    }
    guard let image, image.bytesPerRow == 512, drew != hit else {
      fatalError("bitmap \(index) expected hit \(hit), drew \(drew)")
    }
  }
  // Fill 2 MiB, reuse the oldest and replace the next two with one 64 KiB image.
  for index in 0..<64 { lookup(index, hit: false) }
  lookup(0, hit: true)
  lookup(64, hit: false)
  for index in [0, 3, 64] { lookup(index, hit: true) }
  // Looking up 1 first could evict 2 and mask an undercharged insertion.
  for index in [2, 1] { lookup(index, hit: false) }

  // A single pass through large previews must leave the small labels alone.
  cache = MacRowImages()
  lookup(100, hit: false)
  for index in 0...64 { lookup(index, hit: false, scale: 2, rows: 256) }
  lookup(100, hit: true)
  lookup(0, hit: false, scale: 2, rows: 256)
  lookup(0, hit: false, scale: 2, rows: 256)
  lookup(0, hit: true, scale: 2, rows: 256)
  for _ in 0..<3 {
    lookup(0, hit: false, rows: 256)
    lookup(0, hit: false, scale: 2, rows: 257)
  }

  func admitPreview(_ index: Int) {
    for _ in 0..<2 { lookup(index, hit: false, scale: 2, rows: 256) }
  }

  // Small labels cannot borrow the extra space or evict a preview to meet their own limit.
  cache = MacRowImages()
  admitPreview(0)
  for index in 1...33 { lookup(index, hit: false, rows: 128) }
  lookup(0, hit: true, scale: 2, rows: 256)
  lookup(1, hit: false, rows: 128)

  // The 5 MiB limit includes both 1 MiB of small labels and 4 MiB of previews.
  cache = MacRowImages()
  for index in 0..<16 { lookup(index, hit: false, rows: 128) }
  for index in 16..<48 { admitPreview(index) }
  lookup(0, hit: true, rows: 128)
  lookup(16, hit: true, scale: 2, rows: 256)
  admitPreview(48)
  lookup(48, hit: true, scale: 2, rows: 256)
  for index in [0, 3] { lookup(index, hit: true, rows: 128) }
  for index in [2, 1] { lookup(index, hit: false, rows: 128) }

  guard macCoreOffMain else { return }
  let list = SceneScrollView(nodeId: 1, frame: NSRect(x: 0, y: 0, width: 128, height: 80))
  list.flippedDoc.setFrameSize(NSSize(width: 128, height: 800))
  let row = SceneBoxView(nodeId: 2, frame: NSRect(x: 0, y: 160, width: 128, height: 300))
  list.flippedDoc.addSubview(row)
  row.addSubview(view)
  // A prefetched row can report a nonempty visibleRect outside the clip.
  lookup(10, hit: false, rows: 32)
  lookup(10, hit: true, rows: 32)
  for _ in 0..<3 {
    lookup(11, hit: false, rows: 33)
    lookup(12, hit: false, scale: 2, rows: 256)
  }
  // One visible point is enough. Prefetching must not count as a preview visit.
  list.contentView.scroll(to: NSPoint(x: 0, y: row.frame.minY - list.contentView.bounds.height + 1))
  lookup(11, hit: false, rows: 33)
  lookup(11, hit: true, rows: 33)
  admitPreview(12)
  lookup(12, hit: true, scale: 2, rows: 256)
  list.contentView.scroll(to: .zero)
  lookup(11, hit: true, rows: 33)
  lookup(12, hit: true, scale: 2, rows: 256)

  // During a gesture the next row can enter the viewport before another draw.
  list.isLiveScrolling = true
  lookup(13, hit: false, rows: 33)
  lookup(13, hit: true, rows: 33)
  admitPreview(14)
  lookup(14, hit: true, scale: 2, rows: 256)
  list.isLiveScrolling = false
  lookup(15, hit: false, rows: 33)
  lookup(15, hit: false, rows: 33)
}

@MainActor private func checkRowReset(_ host: SessionView) {
  let old = UInt32.max
  let box = RecycledBox(nodeId: old)
  precondition(host.views[old] == nil)
  box.syncAccessibility(role: .group, label: "", identifier: "", enabled: true)
  guard box.accessibilityWrites.isEmpty else {
    fatalError("wrote defaults \(box.accessibilityWrites)")
  }
  precondition(box.accessibilityRole() == .group && box.accessibilitySubrole() == nil)
  precondition(box.isAccessibilityEnabled() && !box.isAccessibilityElement())
  precondition(box.accessibilityLabel() == nil && box.accessibilityIdentifier() == "")
  func recycle(_ view: NSView) {
    host.views[old] = view
    let removed = host.detachMacRecycledViews([(old, old - 1)])
    precondition(removed.count == 1 && removed.first?.view === view && host.views[old] == nil)
    precondition(view.appearance == nil && view.accessibilityIdentifier() == "")
    precondition(view.alphaValue == 1 && !view.isHidden)
  }
  box.appearance = NSAppearance(named: .darkAqua)
  box.setAccessibilityIdentifier("prior")
  box.appearanceWrites = 0
  box.visibilityWrites = 0
  recycle(box)
  guard box.appearanceWrites == 1, box.visibilityWrites == 0 else {
    fatalError(
      "recycled row wrote appearance \(box.appearanceWrites) times and default visibility \(box.visibilityWrites) times"
    )
  }
  box.accessibilityWrites = []
  box.syncAccessibility(role: .button, label: "Prior", identifier: "before", enabled: false)
  precondition(box.accessibilityRole() == .button && !box.isAccessibilityEnabled())
  precondition(box.accessibilityLabel() == "Prior" && box.accessibilityIdentifier() == "before")
  recycle(box)
  guard box.accessibilityWrites == ["identifier", "identifier"] else {
    fatalError("expected only identifier assignment and reset, got \(box.accessibilityWrites)")
  }
  guard box.accessibilityRole() == .group, box.accessibilityLabel() == nil,
    box.isAccessibilityEnabled(), !box.isAccessibilityElement()
  else { fatalError("recycled box still exposes the old native role, label or enabled state") }
  box.accessibilityWrites = []
  box.subroleReads = 0
  box.identifierReads = 0
  box.syncAccessibility(role: .group, label: "", identifier: "", enabled: true)
  recycle(box)
  guard box.subroleReads == 0 else {
    fatalError("unchanged row queried the native subrole \(box.subroleReads) times")
  }
  // Only the assertion in recycle reads the native identifier.
  guard box.identifierReads == 1 else {
    fatalError("native identifier reads \(box.identifierReads)")
  }
  guard box.accessibilityWrites.isEmpty else {
    fatalError("unchanged accessibility writes on reuse \(box.accessibilityWrites)")
  }
  for landmark in ["AXLandmarkRegion", "AXLandmarkNavigation"] {
    let subrole = NSAccessibility.Subrole(rawValue: landmark)
    for _ in 0..<2 {
      box.syncAccessibility(
        role: .group, subrole: subrole, label: "", identifier: "", enabled: true)
      guard box.accessibilitySubrole() == subrole else { fatalError("expected \(landmark)") }
    }
  }
  recycle(box)
  precondition(box.accessibilitySubrole() == nil)
  guard box.accessibilityWrites.isEmpty else {
    fatalError("landmark updates called setters \(box.accessibilityWrites)")
  }
  let main = NSAccessibility.Subrole(rawValue: "AXLandmarkMain")
  box.setAccessibilitySubrole(main)
  box.setAccessibilityLabel("Main")
  guard box.accessibilitySubrole() == main, box.accessibilityLabel() == "Main" else {
    fatalError("box ignored an explicit subrole or label")
  }
  box.accessibilityWrites = []
  recycle(box)
  guard box.accessibilitySubrole() == nil, box.accessibilityLabel() == nil,
    box.accessibilityWrites.isEmpty
  else { fatalError("expected a cleared subrole and label without setter calls") }
  for name in ["é", "e\u{301}"] {
    box.syncAccessibility(role: .group, label: name, identifier: "", enabled: true)
    guard box.accessibilityLabel()?.utf8.elementsEqual(name.utf8) == true else {
      fatalError("expected label bytes \(Array(name.utf8))")
    }
  }
  guard box.accessibilityWrites.isEmpty else {
    fatalError("label updates called setters \(box.accessibilityWrites)")
  }
  for identifier in ["é", "e\u{301}"] {
    box.accessibilityWrites = []
    box.syncAccessibility(role: .group, label: "e\u{301}", identifier: identifier, enabled: true)
    guard box.accessibilityWrites == ["identifier"],
      box.axIdentifier.utf8.elementsEqual(identifier.utf8),
      box.accessibilityIdentifier().utf8.elementsEqual(identifier.utf8)
    else { fatalError("wrong writes for changed identifier \(box.accessibilityWrites)") }
  }
  recycle(box)
  box.setAccessibilityIdentifier("external")
  box.setAccessibilityRole(.link)
  box.setAccessibilityEnabled(false)
  precondition(box.accessibilityRole() == .link && !box.isAccessibilityEnabled())
  recycle(box)
  precondition(box.accessibilityRole() == .group && box.isAccessibilityEnabled())
  for view in [SceneTextView(frame: .zero), NSView(frame: .zero)] {
    view.appearance = NSAppearance(named: .aqua)
    view.setAccessibilityIdentifier("prior")
    view.alphaValue = 0.25
    view.isHidden = true
    recycle(view)
  }
}

extension ExactMacAppDelegate {
  @MainActor func exerciseWindow() {
    applicationDidFinishLaunching(Notification(name: NSApplication.didFinishLaunchingNotification))
    guard let window, let host = sessionView else { fatalError("missing window") }
    func find(_ name: String) -> UInt32? { host.testIds.first { $0.value == name }?.key }
    func expect(_ name: String, _ value: String) {
      let deadline = Date().addingTimeInterval(10)
      while true {
        window.layoutIfNeeded()
        let actual = find(name).flatMap { host.snapshot?.text($0) }
        if actual == value { return }
        if Date() > deadline {
          fatalError("\(name) expected \(value), got \(actual ?? "missing")")
        }
        RunLoop.main.run(until: Date().addingTimeInterval(0.01))
      }
    }
    func move(_ name: String, _ offset: Double) {
      guard let id = find(name), scriptAppScroll(host, id, offset),
        scriptAppScrollSettle(host, id)
      else { fatalError("cannot scroll \(name)") }
    }
    expect("status", "1:80:0:-")
    precondition(macCoreOffMain == expectsWorker)
    let strip = host.views[find("strip")!] as! SceneScrollView
    guard let mask = strip.layer?.mask as? CAShapeLayer, mask.frame == strip.bounds,
      let path = mask.path, path.contains(CGPoint(x: 120, y: 30)),
      !path.contains(CGPoint(x: 1, y: 1))
    else { fatalError("rounded strip clipped at the wrong size") }
    move("rows", 83)
    expect("status", "1:80:1:row:0:83:r2:3")
    move("rows", 83)
    move("rows", 120)
    expect("status", "1:80:2:row:0:120:r3:0")
    move("rows", 3000)
    expect("status", "1:90:3:row:0:3000:r75:0")
    let inbox = host.views[find("rows")!] as! SceneScrollView
    precondition(inbox.contentView.bounds.height == 200, "row viewport \(inbox.contentView.bounds)")
    precondition(inbox.mainAxis().offset == 3000, "followed an appended page")
    move("rows", 3400)
    expect("status", "1:100:4:row:0:3400:r85:0")
    precondition(inbox.mainAxis().offset == 3400, "followed the next page")
    expect("item-89", "Row 89")
    move("rows", 0)
    expect("status", "2:100:5:row:0:0:r0:0")
    move("strip", 240)
    expect("page", "240:0:240:720:240")
    func press(_ name: String) {
      guard let id = find(name), host.performAccessiblePress(id) else {
        fatalError("missing \(name)")
      }
    }
    func waitForOffset(_ name: String, _ desired: Double) {
      let deadline = Date().addingTimeInterval(4)
      let view = host.views[find(name)!] as! SceneScrollView
      while abs(view.mainAxis().offset - desired) > 0.01 {
        if Date() > deadline {
          fatalError("\(name) expected \(desired), got \(view.mainAxis().offset)")
        }
        RunLoop.main.run(until: Date().addingTimeInterval(0.01))
      }
    }
    press("end")
    waitForOffset("rows", 2468)
    expect("item-65", "Row 65")
    press("center")
    waitForOffset("rows", 1248)
    press("visible")
    press("missing")
    press("reveal")
    waitForOffset("strip", 368)
    waitForOffset("rows", 1248)
    press("nudge")
    // The first move stops at 480 before the last one moves back 48 points.
    waitForOffset("strip", 432)
    waitForOffset("rows", 1232)
    expect("page", "432:0:432:720:240")
    press("before")
    waitForOffset("rows", 468)
    press("after")
    waitForOffset("rows", 988)
    press("anchor")
    waitForOffset("rows", 2009)
    expect("item-50", "Row 50")
    press("resize-rows")
    waitForOffset("rows", 2027)
    press("resize-rows")
    waitForOffset("rows", 2009)
    press("earlier")
    waitForOffset("rows", 1993)
    precondition(window.makeFirstResponder(host))
    func repeatKey(_ key: String, _ count: Int) {
      for _ in 0..<count {
        window.sendEvent(
          NSEvent.keyEvent(
            with: .keyDown, location: .zero, modifierFlags: [],
            timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
            context: nil, characters: key, charactersIgnoringModifiers: key,
            isARepeat: true, keyCode: key == "j" ? 38 : 40)!)
      }
    }
    repeatKey("j", 10)
    expect("selection", "60")
    waitForOffset("rows", 2268)
    repeatKey("k", 7)
    expect("selection", "53")
    waitForOffset("rows", 2108)
    press("prepend")
    expect("older", "15")
    waitForOffset("rows", 2708)
    expect("item-52", "Row 52")
    move("rows", 23)
    expect("older", "30")
    waitForOffset("rows", 623)
    expect("landing", "row:0:623:r-15:23")
    move("rows", 0)
    waitForOffset("rows", 0)
    press("prepend")
    expect("older", "45")
    waitForOffset("rows", 0)
    expect("item--45", "Row -45")
    press("pad")
    expect("inset", "24")
    waitForOffset("rows", 0)
    precondition(inbox.mainAxis().maximum == 5672, "padded range \(inbox.mainAxis())")
    precondition(find("item-99") == nil, "padding mounted the entire list")
    func messageY() -> CGFloat {
      guard let id = find("item--42"), let view = host.views[id] else {
        fatalError("missing visible padded row")
      }
      return view.convert(view.bounds, to: inbox).minY
    }
    move("rows", 12)
    expect("reading", "row:0:12:r-45:-12")
    move("rows", 147)
    expect("reading", "row:0:147:r-42:3")
    let beforePadding = messageY()
    press("pad")
    expect("inset", "48")
    waitForOffset("rows", 171)
    expect("reading", "row:0:171:r-42:3")
    precondition(messageY() == beforePadding, "the padded row moved inside the window")
    press("anchor")
    waitForOffset("rows", 3857)
    expect("reading", "row:0:3857:r50:9")
    press("pad")
    expect("inset", "0")
    waitForOffset("rows", 3809)
    expect("reading", "row:0:3809:r50:9")
    func snap(_ name: String, _ offset: Double, _ target: Double) {
      move(name, offset)
      waitForOffset(name, target)
    }
    snap("pages", 180, 200)
    snap("other-pages", 200, 190)
    snap("pages", 300, 200)
    // The second 200-point page becomes wider than the visible part of its strip.
    let pages = host.views[find("pages")!] as! SceneScrollView
    pages.contentInsets = NSEdgeInsets(top: 0, left: 12, bottom: 0, right: 28)
    pages.layoutSubtreeIfNeeded()
    snap("pages", 225, 225)
    snap("pages", 250, 240)
    pages.scrollerInsets = NSEdgeInsets(top: 0, left: 8, bottom: 0, right: 6)
    pages.layoutSubtreeIfNeeded()
    snap("pages", 180, 192)
    snap("pages", 270, 246)
    pages.scrollerInsets = NSEdgeInsets()
    pages.contentInsets = NSEdgeInsets()
    pages.layoutSubtreeIfNeeded()
    // The chapter spans 137...159 with margins. Within the visible 6...38
    // band, scroll padding (10% of 60 and 2) leaves 12...36.
    let chapters = host.views[find("chapters")!] as! SceneScrollView
    // The authored margins reduce travel insets, but the chapter must
    // still clear both bands even with the track at the clip edges.
    chapters.additionalSafeAreaInsets = NSEdgeInsets(top: 14, left: 0, bottom: 14, right: 0)
    chapters.setNavigationInsets(primary: true, creditLimit: NSEdgeInsets())
    chapters.layoutSubtreeIfNeeded()
    let travel = chapters.contentView.contentInsets
    precondition(travel.top == 8 && travel.bottom == 12, "chapter travel \(travel)")
    precondition(chapters.scrollerInsets.top == -8 && chapters.scrollerInsets.bottom == -12)
    // Both axes have travel from margins alone. A change of reporting
    // axis must take effect even if neither document dimension changes.
    let rail = host.views[find("inset-strip")!] as! SceneScrollView
    func checkAxis(_ across: Bool) {
      let axis = rail.mainAxis()
      let range = rail.contentView.scrollRange
      precondition(range.width == 80 && range.height == 20, "inset range \(range)")
      precondition(axis.across == across && axis.maximum == (across ? 80 : 20), "axis \(axis)")
      move("inset-strip", axis.maximum)
      expect("page", across ? "80:0:80:320:240" : "0:20:0:240:240")
    }
    checkAxis(true)
    snap("chapters", 150, 125)
    press("advance")
    expect("stage", "1")
    checkAxis(false)
    snap("chapters", 150, 124)
    snap("pages", 230, 400)
    snap("other-pages", 170, 182)
    snap("other-pages", 220, 200)
    press("advance")
    expect("stage", "2")
    checkAxis(true)
    snap("chapters", 150, 123)
    snap("pages", 420, 600)
    snap("other-pages", 220, 205)
    press("advance")
    expect("stage", "3")
    snap("chapters", 132, 132)
    snap("chapters", 131, 123)
    snap("pages", 420, 420)
    snap("pages", 550, 600)
    snap("other-pages", 230, 230)
    snap("other-pages", 490, 370)
    precondition(mask.path === path, "scrolling rebuilt the strip mask")
    strip.automaticallyAdjustsContentInsets = false
    strip.contentInsets = NSEdgeInsets(top: 0, left: 0, bottom: 0, right: 84)
    strip.layoutSubtreeIfNeeded()
    precondition(strip.mainAxis().maximum == 564, "unexpected strip range \(strip.mainAxis())")
    move("strip", 564)
    waitForOffset("strip", 564)
    expect("page", "564:0:564:804:240")
    let id = strip.nodeId
    let probe = SceneScrollView(nodeId: id, frame: strip.frame)
    let clip = RangeProbeClip(frame: probe.bounds)
    probe.contentView = clip
    probe.documentView = probe.flippedDoc
    var reads = 0
    func extent() -> CGSize {
      reads += 1
      return CGSize(width: clip.bounds.width + 90, height: 10)
    }
    updateAppScrollExtent(probe.flippedDoc, extent())
    precondition(reads == 0, "placing a non-scroll view measured its subtree")
    updateAppScrollExtent(probe, extent())
    precondition(reads == 1 && probe.flippedDoc.frame.width == clip.bounds.width + 90)
    clip.scroll(to: CGPoint(x: 60, y: 0))
    host.views[id] = probe
    host.enqueueMacScroll(probe, allowQuiet: false, interactive: true)
    guard let first = host.scrollReports.pending[id], first.offset == 60, first.maximum == 90 else {
      fatalError("missing initial scroll sample \(probe.mainAxis())")
    }
    clip.scroll(to: CGPoint(x: 70, y: 0))
    clip.invalid = true
    host.enqueueMacScroll(probe, allowQuiet: false, interactive: true)
    clip.invalid = false
    let pending = host.scrollReports.pending.removeValue(forKey: id)
    guard pending?.offset == 60, pending?.maximum == 90 else {
      fatalError("invalid range replaced queued scroll with \(String(describing: pending))")
    }
    host.views[id] = strip
    checkRowMatches(host)
    checkRowReset(host)
    checkRowPaint()
    checkLabelPaint()
    checkRowImageBudget()
    print("Checked scroll callbacks, pagination, key repeat, list alignment and element reveal")
  }
}
