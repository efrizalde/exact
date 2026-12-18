import UIKit

final class ReferenceSnap: NSObject, UIScrollViewDelegate {
  var mode = 0
  func scrollViewWillEndDragging(
    _ scrollView: UIScrollView, withVelocity velocity: CGPoint,
    targetContentOffset: UnsafeMutablePointer<CGPoint>
  ) {
    if mode == 2 { return }
    let projected = targetContentOffset.pointee.x
    // With padding the viewing interval is 12...297. The second
    // card starts at 194 after its margin, the third at 600.
    let candidates: [CGFloat] =
      mode == 0
      ? [0, min(300, max(200, projected)), 600]
      : [0, min(303, max(182, projected)), min(600, max(588, projected))]
    var nearest = candidates[0]
    for p in candidates.dropFirst() {
      if abs(p - projected) < abs(nearest - projected)
        || (abs(p - projected) == abs(nearest - projected) && p < nearest)
      {
        nearest = p
      }
    }
    if mode == 0 || abs(nearest - projected) <= 95 {
      targetContentOffset.pointee.x = nearest
    }
  }
}
final class AppearanceChecks {
  weak var host: SessionView?
  var stage = 0, comparisons = 0, failures: [String] = [], ticks = 0
  var paintRevision: UInt64?, lightBorders: [String: [Int]] = [:], paintTicks = 0
  let reference = UIScrollView(frame: CGRect(x: 0, y: 0, width: 300, height: 100)),
    snap = ReferenceSnap()
  init(_ host: SessionView) {
    self.host = host
    reference.contentSize = CGSize(width: 900, height: 100)
    reference.delegate = snap
    #if DEVELOPMENT
      if host.seeded("delays-paint-frame") || host.seeded("withholds-paint-frame") {
        host.layer.isHidden = true
      }
    #endif
    DispatchQueue.main.async { self.next() }
  }
  func check(_ test: Bool, _ name: String) {
    comparisons += 1
    if !test { failures.append("stage \(stage) \(name)") }
  }
  func view(_ label: String) -> UIView? {
    host?.views.values.first(where: { $0.accessibilityLabel == label && !($0 is UILabel) })
  }
  func button(_ label: String) -> UIControl? {
    host?.views.values.compactMap { $0 as? UIControl }.first(where: {
      $0.accessibilityLabel == label
    })
  }
  func hit(_ button: UIControl) -> Bool {
    guard let window = host?.window else { return false }
    let r = button.convert(button.bounds, to: window)
    let result = window.hitTest(CGPoint(x: r.midX, y: r.midY), with: nil)
    return result === button || result?.isDescendant(of: button) == true
  }
  func colour(_ c: UIColor?, _ traits: UITraitCollection) -> [CGFloat]? {
    guard let c = c?.resolvedColor(with: traits) else { return nil }
    var r: CGFloat = 0
    var g: CGFloat = 0
    var b: CGFloat = 0
    var a: CGFloat = 0
    guard c.getRed(&r, green: &g, blue: &b, alpha: &a) else { return nil }
    return [r, g, b, a]
  }
  func next() {
    guard let host = host else { return }
    if host.snapshot == nil || host.acknowledgement != nil {
      ticks += 1
      if ticks > 100 {
        check(false, "did not settle")
        finish()
        return
      }
      DispatchQueue.main.asyncAfter(deadline: .now() + 0.05) { self.next() }
      return
    }
    ticks = 0
    if CommandLine.arguments.contains("--paint-runs")
      || CommandLine.arguments.contains("--paint-glyphs")
    {
      readParagraph(host)
      return
    }
    if CommandLine.arguments.contains("--paint-window") {
      readWindowPaint(host)
      return
    }
    if CommandLine.arguments.contains("--paint-dark")
      || CommandLine.arguments.contains("--paint-viewport")
    {
      readPaintColours(host)
      return
    }
    if CommandLine.arguments.contains("--paint-census") {
      readPaint(host)
      return
    }
    #if HOVER
      if CommandLine.arguments.contains("--hover-button") {
        guard
          let (id, label) = host.views.first(where: {
            type(of: $0.value) == host.tier2TextViewType($0.key)
          }),
          let button = label.superview as? UIControl, let window = host.window
        else {
          check(false, "missing Tier-2 button label")
          finish()
          return
        }
        let effect: ExactSceneEffect? = host.snapshot?.row(id, .effect)
        check(button.alpha == 0.5, "button opacity")
        check(effect == nil, "label has an effect")
        let rect = label.convert(label.bounds, to: window)
        check(
          window.hitTest(CGPoint(x: rect.midX, y: rect.midY), with: nil) === button, "button hit")
        finish()
        return
      }
      if CommandLine.arguments.contains("--appearance-hover") {
        for (name, expected) in [
          ("Enabled hover", true), ("Blocked hover", false),
          ("Disabled hover", false), ("Plain label", false),
        ] {
          let label = host.views.values.compactMap { $0 as? UILabel }.first { $0.text == name }
          check(label?.isUserInteractionEnabled == expected, name)
        }
        finish()
        return
      }
    #endif
    let expectedAlpha: CGFloat = [0, 0.5, 1][stage]
    let fade = UIView()
    fade.alpha = expectedAlpha
    check(view("Fade")?.alpha == fade.alpha, "alpha")
    if let transparent = button("Transparent hit") {
      check(hit(transparent), "opacity changes hit testing")
    } else {
      check(false, "transparent control missing")
    }
    check(view("Blocked")?.isUserInteractionEnabled == false, "parent pointer gate")
    if let blocked = button("Inherited none") {
      check(!blocked.isUserInteractionEnabled, "inherited pointer gate")
      check(!hit(blocked), "inherited pointer hit")
    } else {
      check(false, "blocked control missing")
    }
    if let restored = button("Restored auto") {
      check(restored.isUserInteractionEnabled, "auto restores interaction")
      check(hit(restored), "auto restores hit")
    } else {
      check(false, "restored control missing")
    }
    let disabledTitle = "Authored disabled"
    if let actual = button(disabledTitle),
      !host.seeded("css-disabled-requires-button") || actual is UIButton
    {
      let expected = UIButton(type: .custom)
      let disabled = stage != 1
      expected.isEnabled = !disabled
      expected.alpha = disabled ? 0.4 : 1
      expected.setTitleColor(disabled ? .red : .blue, for: .normal)
      expected.setTitleColor(disabled ? .red : .blue, for: .disabled)
      let native = actual as? UIButton
      let label = actual.subviews.compactMap { $0 as? UILabel }.first { $0.text == disabledTitle }
      if native == nil && disabled && host.seeded("css-disabled-dims") { actual.alpha *= 0.5 }
      check(actual.isEnabled == expected.isEnabled, "disabled state")
      check(abs(actual.alpha - expected.alpha) < 0.000001, "disabled alpha")
      let a = colour(native?.currentTitleColor ?? label?.textColor, host.traitCollection)
      let b = colour(expected.currentTitleColor, host.traitCollection)
      check(
        a != nil && b != nil && zip(a!, b!).allSatisfy { abs($0 - $1) < 0.000001 },
        "authored disabled ink")
      if let native {
        check(!native.adjustsImageWhenDisabled, "automatic image dimming")
      } else {
        check(
          actual.accessibilityTraits.contains(.notEnabled) == !expected.isEnabled,
          "disabled accessibility")
      }
    } else {
      check(false, "disabled control missing")
    }
    #if SNAP
      if let pages = host.views.values.compactMap({ $0 as? SceneScroll }).first(where: {
        $0.bounds.width == 100 && $0.bounds.height == 40
      }) {
        // The first drag interrupts a previous page. The next stages keep only
        // the two interior barriers and then let a flick pass every page.
        for reverse in [false, true] {
          func x(_ value: CGFloat) -> CGFloat { reverse ? 400 - value : value }
          pages.contentOffset.x = x(stage == 0 ? 60 : 0)
          host.scrollViewWillBeginDragging(pages)
          check(pages.isPagingEnabled == (stage == 0), "native paging selection")
          var page = CGPoint(x: x(stage == 0 ? 200 : 400), y: 0)
          host.scrollViewWillEndDragging(
            pages, withVelocity: CGPoint(x: reverse ? -1 : 1, y: 0), targetContentOffset: &page)
          let expected = x([200, 100, 400][stage])
          check(
            page.x == expected && pages.snapDragOrigin == nil,
            "page at \(page.x) expected \(expected)")
        }
      } else {
        check(false, "pager missing")
      }
      checkHeaders(host)
      if let scroll = host.views.values.compactMap({ $0 as? UIScrollView }).first(where: {
        $0.bounds.height == 100
      }) {
        check(scroll.delegate === host, "snap delegate attached")
        check(!scroll.isPagingEnabled, "variable positions use the delegate")
        check(abs(scroll.contentSize.width - 900) < 0.5, "scroll extent")
        let dismissal: [UIScrollView.KeyboardDismissMode] = [
          .onDrag, .interactiveWithAccessory, .none,
        ]
        check(scroll.keyboardDismissMode == dismissal[stage], "scroll keyboard dismissal")
        snap.mode = stage
        for x: CGFloat in [0, 90, 150, 240, 280, 350, 450, 550, 600] {
          var actual = CGPoint(x: x, y: 0)
          var expected = actual
          host.scrollViewWillEndDragging(scroll, withVelocity: .zero, targetContentOffset: &actual)
          reference.delegate?.scrollViewWillEndDragging?(
            reference, withVelocity: .zero, targetContentOffset: &expected)
          check(
            abs(actual.x - expected.x) < 0.000001 && actual.y == expected.y,
            "snap at \(x): \(actual.x) expected \(expected.x)")
        }
        let original = scroll.contentInset
        scroll.contentInset = UIEdgeInsets(top: 0, left: 12, bottom: 0, right: 28)
        scroll.layoutIfNeeded()
        // The middle card covers 188...328 without authored spacing.
        // In stage 1 it covers 170...331 with a proximity limit of 245 / 3.
        let probes: [(CGFloat, CGFloat)] =
          stage == 0
          ? [(320, 320), (360, 328), (650, 628)]
          : stage == 1 ? [(88, 88), (89, 170)] : [(360, 360)]
        for (x, expected) in probes {
          var actual = CGPoint(x: x, y: 9)
          host.scrollViewWillEndDragging(scroll, withVelocity: .zero, targetContentOffset: &actual)
          check(
            actual == CGPoint(x: expected, y: 9),
            "inset snap at \(x): \(actual), expected \(expected)")
        }
        scroll.contentInset = original
      } else {
        check(false, "scroll missing")
      }
    #endif
    if stage < 2 {
      button("Toggle disabled")?.sendActions(for: .touchUpInside)
      button("Advance")?.sendActions(for: .touchUpInside)
      stage += 1
      DispatchQueue.main.asyncAfter(deadline: .now() + 0.15) { self.next() }
    } else {
      finish()
    }
  }
  func checkGroupedLines(_ host: SessionView, _ snapshot: Snapshot) {
    let labels = host.views.values.compactMap { $0 as? UILabel }
    guard let label = labels.first(where: { $0.text == "Atlas" }),
      let card = UInt32(exactly: snapshot.parent(snapshot.parent(label.tag))),
      let layer = host.layers[card] ?? host.views[card]?.layer,
      let shape = layer.sublayers?.compactMap({ $0 as? CAShapeLayer }).first,
      let path = shape.path
    else {
      check(false, "missing grouped row separators")
      return
    }
    func line(_ title: String, _ x: CGFloat?) -> Bool {
      guard let label = labels.first(where: { $0.text == title }),
        let text = snapshot.node(label.tag), let row = snapshot.node(snapshot.parent(label.tag))
      else { return false }
      let y = row.frame.maxY
      func inside(_ x: CGFloat, _ dy: CGFloat = -0.5) -> Bool {
        path.contains(CGPoint(x: x, y: y + dy))
      }
      guard let x else { return !inside(100) }
      let end = row.frame.maxX - 20
      return abs(text.frame.minX - x) < 0.5 && inside(x + 0.5) && !inside(x - 0.5)
        && inside(end - 0.5) && !inside(end + 0.5) && !inside(100, -1.5) && !inside(100, 0.5)
    }
    check(line("Atlas", 20), "plain row separator")
    check(line("Starred", 60), "symbol row separator")
    check(line("Offset", stage == 1 ? 31 : 24), "separator follows title")
    check(line("Custom", nil) && line("Last", nil), "author and end edges")
  }
  func checkHeaders(_ host: SessionView) {
    guard let snapshot = host.snapshot,
      let label = host.views.values.compactMap({ $0 as? UILabel }).first(where: {
        $0.text == "Peaks"
      }),
      let scroll = sequence(first: label as UIView, next: { $0.superview })
        .first(where: { $0 is UIScrollView }) as? UIScrollView
    else {
      check(false, "section missing")
      return
    }
    let headerID = snapshot.parent(label.tag)
    let sectionID = snapshot.parent(headerID)
    guard let header = snapshot.node(headerID), let section = snapshot.node(sectionID),
      let text = snapshot.node(label.tag)
    else {
      check(false, "header geometry missing")
      return
    }
    checkGroupedLines(host, snapshot)
    let natural = section.frame.minY + header.frame.minY
    let bottom = section.frame.maxY - header.frame.height
    let content = scroll.contentSize
    func sample(_ edge: CGFloat, _ expected: CGFloat, _ message: String) {
      scroll.contentOffset.y = edge - scroll.adjustedContentInset.top
      let y = label.convert(label.bounds, to: scroll).minY - text.frame.minY
      check(abs(y - expected) < 0.5, "\(message) at \(y), expected \(expected)")
      scroll.layoutIfNeeded()
    }
    let pins = stage != 1
    sample(0, natural, "natural header")
    sample(60, pins ? 60 : natural, "scrolled header")
    let offset = scroll.contentOffset
    scroll.contentInset.top += 13
    scroll.layoutIfNeeded()
    let edge = scroll.bounds.minY + scroll.adjustedContentInset.top
    let y = label.convert(label.bounds, to: scroll).minY - text.frame.minY
    check(abs(y - (pins ? edge : natural)) < 0.5, "adjusted edge")
    scroll.contentInset.top -= 13
    scroll.contentOffset = offset
    host.refreshAppearance()
    let container = host.views[UInt32(headerID)]
    check(!pins || container?.layer.backgroundColor != nil, "header ground after refresh")
    if let view = container {
      let hit = scroll.hitTest(CGPoint(x: scroll.bounds.midX, y: 75), with: nil)
      check(
        !pins || hit === view || hit?.isDescendant(of: view) == true, "row under header took hit")
    } else {
      check(!pins, "missing header container")
    }
    sample(bottom + 15, pins ? bottom : natural, "end of section")
    check(scroll.contentSize == content, "pinning changed content size")
    sample(60, pins ? 60 : natural, "return to section")
    guard
      let middle = host.views.values.compactMap({ $0 as? UILabel }).first(where: {
        $0.text == "Valleys"
      }),
      let box = middle.superview, let parent = box.superview,
      let middleSlot = snapshot.node(box.tag)?.frame,
      let middleSection = snapshot.node(parent.tag)?.frame
    else {
      check(false, "missing middle section")
      return
    }
    let start = middleSection.minY + middleSlot.minY
    let hover = box.gestureRecognizers?.contains { $0 is UIHoverGestureRecognizer && $0.isEnabled }
    check(hover == true, "native header hover")
    scroll.contentOffset.y = start + 60 - scroll.adjustedContentInset.top
    let contact = scroll.hitTest(CGPoint(x: scroll.bounds.midX, y: start + 65), with: nil)
    check(contact === box || contact?.isDescendant(of: box) == true, "touch through hover header")
    for refresh in [false, true] {
      scroll.contentOffset.y = middleSection.maxY + 90 - scroll.adjustedContentInset.top
      if refresh { host.refreshAppearance() }
      scroll.contentOffset.y = start - 32 - scroll.adjustedContentInset.top
      let restored = box.convert(box.bounds, to: scroll).minY
      check(abs(restored - start) < 0.5, "middle slot after reverse jump refresh=\(refresh)")
    }
  }
  func readParagraph(_ host: SessionView) {
    func report() {
      writePaint([
        "refusal": host.failure?.text ?? "", "comparisons": comparisons, "failures": failures,
      ])
    }
    guard let snapshot = host.snapshot,
      let pair = host.views.first(where: { $0.value.accessibilityIdentifier == "runs" })
    else {
      check(false, "missing paragraph")
      report()
      return
    }
    if paintRevision == snapshot.header.revision {
      paintTicks += 1
      if paintTicks >= 100 {
        check(false, "paragraph update did not settle")
        report()
        return
      }
      DispatchQueue.main.asyncAfter(deadline: .now() + 0.05) { self.next() }
      return
    }
    if CommandLine.arguments.contains("--paint-glyphs") {
      let view = pair.value
      check(type(of: view) == host.tier2TextViewType(pair.key), "expected a shaped paragraph")
      let width = Int(view.bounds.width)
      let height = Int(view.bounds.height)
      guard
        let ctx = CGContext(
          data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: width * 4,
          space: CGColorSpaceCreateDeviceRGB(),
          bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue),
        let bytes = ctx.data?.assumingMemoryBound(to: UInt8.self)
      else {
        check(false, "empty paragraph")
        report()
        return
      }
      view.layer.render(in: ctx)
      let yellow = stride(from: 0, to: width * height * 4, by: 4).contains { i in
        bytes[i] > 240 && bytes[i + 1] > 200 && bytes[i + 2] < 20
      }
      check(yellow == (stage == 0), "unexpected highlight")
      if stage == 0 {
        paintRevision = snapshot.header.revision
        stage += 1
        button("Advance")?.sendActions(for: .touchUpInside)
        DispatchQueue.main.async { self.next() }
      } else {
        report()
      }
      return
    }
    guard let label = pair.value as? UILabel else {
      check(false, "expected a label")
      report()
      return
    }
    let text = stage == 2 ? "Known peak" : "Known tree 🌲"
    check(label.text == text, "paragraph text \(label.text ?? "")")
    check(label.bounds.height > 0, "paragraph has no height")
    let exposed = host.accessibleContent(pair.key).compactMap { $0 as? UILabel }
    check(exposed.count == 1 && exposed.first === label, "exposed \(exposed.count) labels")
    let links = host.accessibleContent(nil).compactMap { $0 as? UIControl }.filter {
      $0.accessibilityIdentifier == "park"
    }
    check(links.count == 1 && links.first?.isAccessibilityElement == true, "missing nested link")
    #if HREFS
      let reference = host.views.first { $0.value.accessibilityIdentifier == "reference" }
      let order = host.accessibleContent(reference?.key).map {
        ($0 as? UIView)?.accessibilityIdentifier ?? "-"
      }
      check(order == ["reference", "park", "map"], "reference order \(order)")
      let ref = (reference?.value as? UILabel)?.attributedText
      // Contract gives nested links the LinkText role, which uses the host tint on iOS.
      let expected: [(Int, UIColor)] = [
        (0, .label), (6, host.tintColor), (11, .label), (14, host.tintColor),
        (17, UIColor(red: 170.0 / 255, green: 51.0 / 255, blue: 34.0 / 255, alpha: 1)),
      ]
      for (offset, referenceInk) in expected {
        let ink =
          ref?.string == "Visit Park or Maps"
          ? ref?.attribute(.foregroundColor, at: offset, effectiveRange: nil) as? UIColor : nil
        check(
          colour(ink, host.traitCollection) == colour(referenceInk, host.traitCollection),
          "nested link ink at \(offset)")
      }
      let guide = host.views.values.first { $0.accessibilityIdentifier == "guide" }
      let title = (guide as? LinkTextControl)?.label.attributedText
      let base =
        title?.string == "Park guide"
        ? title?.attribute(.foregroundColor, at: 0, effectiveRange: nil) as? UIColor : nil
      check(
        colour(base, host.traitCollection) == colour(.link, host.traitCollection),
        "missing default link colour")
      let ink =
        title?.string == "Park guide"
        ? title?.attribute(.foregroundColor, at: 5, effectiveRange: nil) as? UIColor : nil
      let rgba = colour(ink, host.traitCollection)?.map { Int(($0 * 255).rounded()) }
      check(
        rgba == (stage == 0 ? [170, 51, 34, 255] : [17, 102, 51, 255]),
        "link title ink \(String(describing: rgba))")
    #endif
    // Reproduce the mounted state just after removal of a span's explicit name.
    if let span = host.views.first(where: { $0.value.accessibilityIdentifier == "span" }) {
      span.value.accessibilityLabel = "Previous name"
      host.accessCustom.insert(span.key)
      host.update(span.key)
      let elements = host.accessibleContent(nil, forAutomation: true)
      check(
        elements.contains { ($0 as? UIView) === span.value }
          && span.value.accessibilityLabel == "Mount",
        "obsolete span name \(span.value.accessibilityLabel ?? "")")
    } else {
      check(false, "missing span")
    }
    for key in ["listOwner", "nestedListOwner"] {
      let list = host.views.first { $0.value.accessibilityIdentifier == key }
      let labels = host.accessibleContent(list?.key).compactMap { $0 as? UILabel }.filter {
        $0 !== list?.value
      }
      check(
        list?.value.isAccessibilityElement == false && labels.count == 2
          && labels.compactMap { $0.text?.trimmingCharacters(in: .whitespaces) } == [
            "Park", "guide",
          ],
        "missing text inside \(key), found \(labels.count) labels")
    }
    let transparent = host.views.first { $0.value.accessibilityIdentifier == "transparent" }
    let items = host.accessibleContent(transparent?.key)
    check(
      items.count == 1 && (items.first as? UIView) === transparent?.value
        && transparent?.value.accessibilityLabel == "Landmark",
      "expected one named paragraph through the presentational span, got \(items.count)")
    let automation = host.accessibleContent(pair.key, forAutomation: true)
    let words = automation.compactMap { $0 as? UILabel }.filter {
      $0.accessibilityIdentifier == "word"
    }
    check(
      words.count == 1 && words.first?.text == (stage == 2 ? "peak" : "tree"),
      "nested word missing from automation")
    check(label.accessibilityLabel == text, "accessible text \(label.accessibilityLabel ?? "")")
    for (key, expected) in [
      ("named", "Mountain"), ("speech", "Park tree"), ("spokenLink", "Park tree"),
      ("guide", "Park guide"),
    ] {
      let view = host.views.values.first { $0.accessibilityIdentifier == key }
      check(view?.accessibilityLabel == expected, "\(key) label \(view?.accessibilityLabel ?? "")")
    }
    if let runs = label.attributedText, runs.string == text {
      let font = runs.attribute(.font, at: 6, effectiveRange: nil) as? UIFont
      let expected = UIFont.systemFont(ofSize: 17, weight: stage == 0 ? .semibold : .regular)
      check(font == expected, "run font \(String(describing: font))")
      for offset in [0, 6] {
        let fill = runs.attribute(.backgroundColor, at: offset, effectiveRange: nil) as? UIColor
        let background = colour(fill, host.traitCollection)?.map { Int(($0 * 255).rounded()) }
        let highlighted = offset == 6 && stage == 0
        check(
          highlighted ? background == [255, 221, 0, 255] : (background?.last ?? 0) == 0,
          "run background at \(offset) in stage \(stage): \(String(describing: background))")
        let ink = runs.attribute(.foregroundColor, at: offset, effectiveRange: nil) as? UIColor
        let rgba = colour(ink, host.traitCollection)?.map { Int(($0 * 255).rounded()) }
        let expected =
          offset == 0
          ? [17, 51, 85, 255]
          : (stage == 0 ? [170, 51, 34, 255] : [17, 102, 51, 255])
        check(rgba == expected, "run ink \(offset) \(String(describing: rgba))")
      }
    } else {
      check(false, "missing attributed paragraph")
    }
    guard stage < 2 else {
      report()
      return
    }
    paintRevision = snapshot.header.revision
    stage += 1
    button("Advance")?.sendActions(for: .touchUpInside)
    DispatchQueue.main.async { self.next() }
  }
  func readViewportPaint(_ host: SessionView) {
    guard let window = host.window, let screen = window.rootViewController?.view,
      let revision = host.snapshot?.header.revision, let advance = button("Advance")
    else {
      check(false, "missing viewport or button")
      finish()
      return
    }
    func sample(_ style: UIUserInterfaceStyle, _ grouped: Bool) {
      window.overrideUserInterfaceStyle = style
      if #available(iOS 17, *) { window.updateTraitsIfNeeded() }
      window.layoutIfNeeded()
      let traits = screen.traitCollection
      let actual = colour(screen.backgroundColor, traits)?.map { Int(($0 * 255).rounded()) }
      let system = colour(.systemBackground, traits)?.map { Int(($0 * 255).rounded()) }
      let expected = grouped ? (style == .dark ? [0, 0, 0, 255] : [242, 242, 247, 255]) : system
      check(actual == expected, "window fill \(String(describing: actual))")
      check(host.frame == screen.safeAreaLayoutGuide.layoutFrame, "safe frame")
      check(hit(advance), "button hit")
    }
    if stage == 0 {
      sample(.light, true)
      sample(.dark, true)
    }
    sample(.light, stage == 0 || stage == 4)
    guard stage < 4 else {
      writePaint([
        "refusal": host.failure?.text ?? "", "failures": failures, "comparisons": comparisons,
      ])
      return
    }
    paintRevision = revision
    stage += 1
    advance.sendActions(for: .touchUpInside)
    DispatchQueue.main.async { self.next() }
  }
  func readWindowPaint(_ host: SessionView) {
    guard let snapshot = host.snapshot, let window = host.window else {
      check(false, "window paint did not mount")
      finish()
      return
    }
    let layers = host.layers
    var samples: [String: [String: [Int]]] = [:]
    func sample(_ stage: String) {
      if #available(iOS 17, *) { window.updateTraitsIfNeeded() }
      window.layoutIfNeeded()
      var reads: [String: [Int]] = [:]
      func read(_ key: String, _ ink: CGColor?) {
        guard let ink, let rgba = colour(UIColor(cgColor: ink), host.traitCollection) else {
          return
        }
        reads[key] = rgba.map { Int(($0 * 255).rounded()) }
      }
      for (id, layer) in layers where layer === host.layers[id] && layer.superlayer != nil {
        let name = snapshot.name(id)
        read(name, layer.backgroundColor)
        read(name + "-border", layer.borderColor)
        if name == "first" {
          let shadows = (layer.sublayers ?? []).filter { $0.shadowPath != nil }
          read("first-shadow", shadows.last?.shadowColor)
          read("first-under", shadows.first?.shadowColor)
          reads["inset-opacity"] = shadows.map { Int(($0.shadowOpacity * 255).rounded()) }
          // The first declared inset sits on top. Only its shadow may paint the spread.
          for (index, caster) in shadows.enumerated() {
            let y = caster.bounds.midY
            reads["caster-\(index)"] =
              [2, 6, 40].map { x in
                caster.shadowPath?.contains(CGPoint(x: x, y: y)) == true ? 1 : 0
              } + [caster.backgroundColor == nil && (caster as? CAShapeLayer)?.path == nil ? 1 : 0]
          }
        }
      }
      samples[stage] = reads
    }
    window.overrideUserInterfaceStyle = .light
    sample("initial")
    window.overrideUserInterfaceStyle = .dark
    sample("window dark")
    window.overrideUserInterfaceStyle = .light
    sample("window light")
    // A sheet can finish inheriting its appearance after the host's layout pass.
    // Only the card changes traits. Its controller and scene revision stay put.
    if let card = view("first") {
      for (style, stage) in [
        (UIUserInterfaceStyle.dark, "box dark"), (.unspecified, "box inherited"),
      ] {
        #if DEVELOPMENT
          let before = host.revisionWork["scope-paint"]?.count ?? 0
        #endif
        card.overrideUserInterfaceStyle = style
        sample(stage)
        #if DEVELOPMENT
          let paints = (host.revisionWork["scope-paint"] ?? []).dropFirst(before)
          check(paints.map(Int.init) == [card.tag], "\(stage) repainted \(paints)")
        #endif
      }
    }
    // Let the route inherit the new appearance after the session has laid out.
    if let button = button("Dark"),
      let route = sequence(first: button as UIResponder, next: \.next)
        .first(where: { $0 is UIViewController }) as? UIViewController
    {
      route.overrideUserInterfaceStyle = .light
      window.overrideUserInterfaceStyle = .dark
      sample("route pinned")
      route.overrideUserInterfaceStyle = .unspecified
      sample("route inherited")
    }
    func choose(_ labels: ArraySlice<String>) {
      guard let label = labels.first else {
        writePaint([
          "fills": samples, "refusal": host.failure?.text ?? "", "failures": failures,
          "systemDark": window.windowScene?.traitCollection.userInterfaceStyle == .dark,
          "inherits": window.overrideUserInterfaceStyle == .unspecified,
        ])
        return
      }
      button(label)?.sendActions(for: .touchUpInside)
      DispatchQueue.main.async {
        sample(label)
        choose(labels.dropFirst())
      }
    }
    choose(["Light", "Dark", "System"])
  }
  func readPaintColours(_ host: SessionView) {
    guard let snapshot = host.snapshot else { return }
    let revision = snapshot.header.revision
    if paintRevision == revision {
      paintTicks += 1
      if paintTicks >= 100 {
        check(false, "paint colour revision did not settle")
        finish()
        return
      }
      DispatchQueue.main.asyncAfter(deadline: .now() + 0.05) { self.next() }
      return
    }
    if CommandLine.arguments.contains("--paint-viewport") {
      readViewportPaint(host)
      return
    }
    var borders: [String: [Int]] = [:]
    for id in snapshot.all {
      let name = snapshot.name(id)
      guard name == "Uniform border" || name == "Separator",
        let layer = host.layers[id],
        let ink = layer.borderColor ?? layer.sublayers?.first?.backgroundColor,
        let rgba = colour(UIColor(cgColor: ink), host.traitCollection)
      else { continue }
      borders[name] = rgba.map { Int(($0 * 255).rounded()) }
    }
    if paintRevision == nil {
      paintRevision = revision
      lightBorders = borders
      guard let toggle = button("Dark paint") else {
        check(false, "paint scheme button missing")
        finish()
        return
      }
      toggle.sendActions(for: .touchUpInside)
      DispatchQueue.main.async { self.next() }
      return
    }
    writePaint(["light": lightBorders, "dark": borders, "refusal": host.failure?.text ?? ""])
  }
  func readPaint(_ host: SessionView) {
    guard let snapshot = host.snapshot, let window = host.window else {
      check(false, "paint did not mount")
      finish()
      return
    }
    var kinds: [String: Any] = [:]
    #if DEVELOPMENT
      let start = CACurrentMediaTime()
      var repeated: [UInt32] = []
    #endif
    for id in snapshot.all {
      let name = snapshot.name(id)
      let mounted = name == "Clipped content" ? host.views[id]?.layer : host.layers[id]
      if let layer = mounted,
        !name.isEmpty, layer.superlayer != nil
      {
        // CSS admits a 16-point box for these borders. Exercise a smaller scene box.
        if name == "Overlapping square bands", let paint: ExactScenePaint = snapshot.row(id, .paint)
        {
          CATransaction.begin()
          CATransaction.setDisableActions(true)
          var frame = layer.frame
          frame.size.height = 10
          layer.frame = frame
          host.paint(paint, frame.size, on: layer)
          CATransaction.commit()
        }
        let frame = layer.convert(layer.bounds, to: window.layer)
        let coordinates = [frame.minX, frame.minY, frame.width, frame.height].map(Double.init)
        var reading: [String: Any] = ["frame": coordinates]
        #if DEVELOPMENT
          if host.seeded("adds-plain-paint-sublayer"),
            ["Plain", "Uniform border", "Separator"].contains(name)
          {
            layer.addSublayer(CALayer())
          }
          reading["counts"] = host.paintCensus([layer])
          if name.hasPrefix("Repeated separator ") {
            repeated.append(id)
            continue
          }
        #endif
        kinds[name] = reading
      }
    }
    var report: [String: Any] = [
      "kinds": kinds, "scale": window.screen.scale,
      "refusal": host.failure?.text ?? "",
    ]
    #if DEVELOPMENT
      report["counts"] = host.paintCensus([window.layer])
      report["milliseconds"] = (CACurrentMediaTime() - start) * 1000
      func mountedPaintLayers() -> [[CALayer]] {
        repeated.map { id in
          guard let layer = host.layers[id], layer.superlayer != nil else { return [] }
          return host.paintLayers([layer])
        }
      }
      report["restyles"] = [1, 8].map { count -> [String: Any] in
        let previous = mountedPaintLayers()
        let started = CACurrentMediaTime()
        for id in repeated.prefix(count) {
          host.style(id)
          if host.seeded("replaces-mounted-paint-root"), let original = host.layers[id],
            let parent = original.superlayer
          {
            let replacement = CALayer()
            replacement.frame = original.frame
            replacement.sublayers = original.sublayers
            parent.replaceSublayer(original, with: replacement)
            host.layers[id] = replacement
          }
        }
        let milliseconds = (CACurrentMediaTime() - started) * 1000
        let next = mountedPaintLayers()
        let allocated = zip(previous, next).map { old, new in
          new.filter { layer in !old.contains(where: { $0 === layer }) }.count
        }
        let preserved = zip(previous, next).map { old, new in
          !old.isEmpty && old.count == new.count && zip(old, new).allSatisfy { $0 === $1 }
        }
        return [
          "changed": min(count, repeated.count), "milliseconds": milliseconds,
          "allocated": allocated, "preserved": preserved,
        ]
      }
    #endif
    #if DEVELOPMENT
      if host.seeded("delays-paint-frame") { releasePaintAfterBlankCapture() }
    #endif
    writePaint(report)
  }
  #if DEVELOPMENT
    private func releasePaintAfterBlankCapture() {
      guard let host else { return }
      let cue = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
        .appendingPathComponent("release-paint-frame")
      guard FileManager.default.fileExists(atPath: cue.path) else {
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.05) { [weak self] in
          self?.releasePaintAfterBlankCapture()
        }
        return
      }
      CATransaction.begin()
      CATransaction.setDisableActions(true)
      host.layer.isHidden = false
      CATransaction.commit()
    }
  #endif
  func writePaint(_ report: [String: Any]) {
    let url = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
      .appendingPathComponent("appearance.json")
    try! JSONSerialization.data(withJSONObject: report).write(to: url, options: .atomic)
  }
  func finish() {
    let path = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
      .appendingPathComponent("appearance.json")
    try! JSONSerialization.data(withJSONObject: ["comparisons": comparisons, "failures": failures])
      .write(to: path, options: .atomic)
  }
}

#if APPEARANCE
  extension SessionView {
    #if DEVELOPMENT
      func paintLayers(_ roots: [CALayer]) -> [CALayer] {
        var pending = roots
        var result: [CALayer] = []
        var seen = Set<ObjectIdentifier>()
        while let layer = pending.popLast() {
          guard seen.insert(ObjectIdentifier(layer)).inserted else { continue }
          result.append(layer)
          if let mask = layer.mask { pending.append(mask) }
          pending.append(contentsOf: layer.sublayers ?? [])
        }
        return result
      }

      func paintCensus(_ roots: [CALayer]) -> [String: Int] {
        let painted = Set(layers.values.map(ObjectIdentifier.init))
        let clipped = Set(
          views.compactMap { (id, view) -> ObjectIdentifier? in
            let clip: ExactSceneClipRect? = snapshot?.row(id, .cliprect)
            return clip.map { _ in ObjectIdentifier(view.layer) }
          })
        var counts = [
          "painted": 0, "masks": 0, "shapes": 0, "bounds": 0, "clipMasks": 0, "sublayers": 0,
        ]
        for layer in paintLayers(roots) {
          let id = ObjectIdentifier(layer)
          if painted.contains(id) {
            counts["painted", default: 0] += 1
            counts["sublayers", default: 0] += layer.sublayers?.count ?? 0
          }
          if layer is CAShapeLayer { counts["shapes", default: 0] += 1 }
          if layer.masksToBounds { counts["bounds", default: 0] += 1 }
          if layer.mask != nil {
            counts["masks", default: 0] += 1
            if clipped.contains(id) { counts["clipMasks", default: 0] += 1 }
          }
        }
        return counts
      }
    #endif
  }
#endif
