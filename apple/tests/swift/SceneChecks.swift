import UIKit

func sceneObservation(_ snapshot: Snapshot, _ offsets: [String: [CGFloat]] = [:]) -> NSDictionary {
  let bytes = try! JSONSerialization.data(withJSONObject: offsets)
  let count = bytes.withUnsafeBytes { b in
    exact_snapshot_observe(snapshot.raw, b.bindMemory(to: UInt8.self).baseAddress, b.count, nil, 0)
  }
  var output = Data(count: count)
  let written = output.withUnsafeMutableBytes { out in
    bytes.withUnsafeBytes { b in
      exact_snapshot_observe(
        snapshot.raw, b.bindMemory(to: UInt8.self).baseAddress, b.count,
        out.bindMemory(to: UInt8.self).baseAddress, out.count)
    }
  }
  precondition(written == count, "scene observation changed during a synchronous read")
  return try! JSONSerialization.jsonObject(with: output) as! NSDictionary
}
func sceneChecks(_ host: SessionView, _ expected: Snapshot) -> [String] {
  guard let snapshot = host.snapshot else { return ["identity: snapshot missing"] }
  let offsets = Dictionary(
    uniqueKeysWithValues: host.views.compactMap { id, view -> (String, [CGFloat])? in
      guard let scroll = view as? UIScrollView else { return nil }
      return (String(id), [scroll.contentOffset.x, scroll.contentOffset.y])
    })
  let oracle = sceneObservation(expected, offsets)
  var failures: [String] = []
  if sceneObservation(snapshot, offsets) != oracle {
    failures.append(
      "identity: applied snapshot differs from independently applied fixture revision")
  }
  let ax = windowAccessibility(host).filter { $0["node"] != nil }.map {
    ["node": $0["node"]!, "label": $0["label"]!]
  }
  if NSArray(array: ax) != oracle["accessibility"] as? NSArray {
    failures.append("window accessibility: public sequence or joined names differ from scene")
  }
  let sides = oracle["sides"] as! [String: Any]
  func row(_ table: String, _ id: UInt32) -> [String: Any]? {
    ((sides[table] as? [String: Any])?[String(id)] as? [Any])?.first as? [String: Any]
  }
  func rgba(_ value: NSNumber) -> [CGFloat] {
    let n = value.uint32Value
    return [24, 16, 8, 0].map { CGFloat((n >> $0) & 255) / 255 }
  }
  func near(_ a: [CGFloat], _ b: [CGFloat]) -> Bool {
    a.count == b.count && zip(a, b).allSatisfy { abs($0 - $1) < 0.005 }
  }
  for node in expected.nodes {
    let id = node.node
    guard let view = host.views[id] else {
      if node.tier == .view { failures.append("presence: node \(id) requires a platform view") }
      continue
    }
    if node.kind == SceneKind.field.rawValue && !(view is UITextField) {
      failures.append("native-field: node \(id) requires the native text field piece")
    }
    if node.kind == SceneKind.button.rawValue && !(view is UIButton) {
      failures.append("native-button: node \(id) requires the native button face piece")
    }
    if node.kind == SceneKind.button.rawValue { failures += buttonChecks(host, expected, id) }
    if let field = view as? UITextField {
      if field.markedTextRange == nil && field.text != expected.text(id) {
        failures.append("field-text: node \(id) differs from scene")
      }
      let reference = UITextField()
      if field.keyboardType != reference.keyboardType
        || field.returnKeyType != reference.returnKeyType
        || field.isSecureTextEntry != reference.isSecureTextEntry
      {
        failures.append(
          "field-policy: node \(id) differs from the platform defaults absent scene rows")
      }
      let size =
        expected.font(id).map(CGFloat.init)
        ?? UIFont.preferredFont(forTextStyle: .body, compatibleWith: host.traitCollection).pointSize
      if abs((field.font?.pointSize ?? 0) - size) > 0.01 {
        failures.append("field-font: node \(id) differs from scene/platform size")
      }
      if let ink = row("colours", id),
        let value = ink[host.traitCollection.userInterfaceStyle == .dark ? "dark" : "light"]
          as? NSNumber, !near(colour(field.textColor, in: field), rgba(value))
      {
        failures.append("field-ink: node \(id) differs from scene")
      }
    }
    if let rank = row("stacking", id)?["rank"] as? NSNumber,
      view.layer.zPosition != CGFloat(rank.doubleValue)
    {
      failures.append("stacking: node \(id) differs from PaintOrder")
    }
    if !expected.inert(id) {
      var frame = node.frame
      var offset = CGPoint.zero
      var at = expected.parent(id)
      var entry = expected.entries.first { $0.node == id }
      while entry == nil && at >= 0, let parent = expected.node(at) {
        frame.origin.x += CGFloat(parent.x)
        frame.origin.y += CGFloat(parent.y)
        if let scroll = host.views[UInt32(at)] as? UIScrollView {
          offset.x += scroll.contentOffset.x
          offset.y += scroll.contentOffset.y
        }
        entry = expected.entries.first { $0.node == UInt32(at) }
        at = expected.parent(at)
      }
      // Compute window edges from the full ancestor chain, independently of
      // the incremental placement cache. UIKit scroll offsets remain continuous.
      let scale = host.traitCollection.displayScale
      func edge(_ p: CGFloat) -> CGFloat {
        floor((p * 64).rounded() * scale / 64 + 0.5) / scale
      }
      let origin = CGPoint(x: edge(frame.minX), y: edge(frame.minY))
      if node.kind != SceneKind.text.rawValue {
        frame.size = CGSize(
          width: edge(frame.maxX) - origin.x, height: edge(frame.maxY) - origin.y)
      }
      if view is UILabel { frame.size.height = ceil(frame.height * scale) / scale }
      frame.origin = CGPoint(x: origin.x - offset.x, y: origin.y - offset.y)
      if let entry = entry, let nav = host.navigation[entry.outlet] {
        let bar = nav.navigationBar.convert(nav.navigationBar.bounds, to: host)
        frame.origin.x += bar.minX
        frame.origin.y += bar.maxY
      }
      let actual = view.convert(view.bounds, to: host)
      if abs(actual.minX - frame.minX) > 0.01 || abs(actual.minY - frame.minY) > 0.01
        || abs(actual.width - frame.width) > 0.00001 || abs(actual.height - frame.height) > 0.00001
      {
        failures.append(
          "frame: node \(id) window frame \(actual) differs from expected \(frame)")
      }
    }
    if let label = view as? UILabel {
      if (label.text ?? "") != expected.text(id) {
        failures.append("text: node \(id) string differs from scene")
      }
      // Heading carries its resolved size; the Font/body fallback applies when Heading is absent.
      let size =
        (row("headings", id)?["size"] as? NSNumber).map { CGFloat($0.doubleValue) }
        ?? expected.font(id).map(CGFloat.init)
        ?? UIFont.preferredFont(forTextStyle: .body, compatibleWith: host.traitCollection).pointSize
      if abs(label.font.pointSize - size) > 0.01 {
        failures.append("font: node \(id) size differs from authored/platform size")
      }
      if let heading = row("headings", id) {
        if abs(label.font.pointSize - CGFloat((heading["size"] as! NSNumber).doubleValue)) > 0.01 {
          failures.append("heading-size: node \(id) differs from Heading")
        }
        let weight = (heading["weight"] as! NSNumber).doubleValue
        if label.font.fontDescriptor.symbolicTraits.contains(.traitBold) != (weight >= 600) {
          failures.append("heading-weight: node \(id) differs from Heading")
        }
      }
      if let ink = row("colours", id),
        let value = ink[host.traitCollection.userInterfaceStyle == .dark ? "dark" : "light"]
          as? NSNumber,
        !near(colour(label.textColor, in: label), rgba(value))
      {
        failures.append("ink: node \(id) differs from TextColour")
      }
    }
    let enabled = !expected.inert(id) && node.flags & SceneFlag.disabled == 0
    if let control = view as? UIControl, control.isEnabled != enabled {
      failures.append("enabled: node \(id) differs from scene")
    }
    if view is UIControl && node.flags & SceneFlag.disabled != 0
      && !view.accessibilityTraits.contains(.notEnabled)
    {
      failures.append("disabled-trait: node \(id) lacks the platform not-enabled trait")
    }
    if let clip = row("clips", id) {
      let values = ["x", "y", "width", "height"].map { (clip[$0] as! NSNumber).doubleValue }
      let wanted = CGRect(x: values[0], y: values[1], width: values[2], height: values[3])
      let actual =
        (view.layer.mask as? CAShapeLayer)?.path?.boundingBoxOfPath
        ?? (view.clipsToBounds ? CGRect(origin: .zero, size: view.bounds.size) : .infinite)
      if actual != wanted {
        failures.append("clip: node \(id) clip rectangle differs from ClipRect")
      }
    }
    if let paint = row("paints", id) {
      let patterns = (row("border_patterns", id)?["styles"] as? NSNumber)?.uint32Value ?? 0
      failures += paintChecks(host, view, paint, id, patterns: patterns)
    }
  }
  // The scene's reader supplies every hit, including empty space and non-control samples.
  if host.navigation.isEmpty, let window = host.window {
    var mismatches: [String] = []
    for sample in oracle["points"] as! [[Any]] {
      let point = host.convert(
        CGPoint(x: (sample[0] as! NSNumber).doubleValue, y: (sample[1] as! NSNumber).doubleValue),
        to: window)
      guard window.bounds.contains(point) else { continue }
      var hit = window.hitTest(point, with: nil)
      var actual: UInt32?
      while let view = hit {
        if let control = view as? UIControl, host.views[UInt32(clamping: control.tag)] === control,
          control.isEnabled
        {
          actual = UInt32(control.tag)
          break
        }
        hit = view.superview
      }
      let wanted = (sample[2] as? NSNumber)?.uint32Value
      if actual != wanted {
        mismatches.append(
          "\(sample[0]),\(sample[1]): \(String(describing: actual)) != \(String(describing: wanted))"
        )
      }
    }
    if !mismatches.isEmpty {
      failures.append(
        "hit: \(mismatches.count) scene samples differ: \(mismatches.prefix(3).joined(separator: "; "))"
      )
    }
  }
  return failures
}

func sceneInputChecks(_ host: SessionView, _ expected: Snapshot) -> [String] {
  guard host.navigation.isEmpty, let window = host.window else { return [] }
  let prior = host.pressSink
  let priorText = host.textSink
  var targets: [ExactSceneTarget] = []
  var failures: [String] = []
  host.pressSink = {
    targets.append($0)
    prior?($0)
  }
  host.textSink = { target in
    targets.append(target)
    priorText?(target)
  }
  defer {
    host.pressSink = prior
    host.textSink = priorText
  }
  let offsets = Dictionary(
    uniqueKeysWithValues: host.views.compactMap { id, view -> (String, [CGFloat])? in
      guard let s = view as? UIScrollView else { return nil }
      return (String(id), [s.contentOffset.x, s.contentOffset.y])
    })
  let oracle = sceneObservation(expected, offsets)
  for sample in oracle["points"] as! [[Any]] {
    guard let id = (sample[2] as? NSNumber)?.uint32Value, let node = expected.node(id) else {
      continue
    }
    let point = host.convert(
      CGPoint(x: (sample[0] as! NSNumber).doubleValue, y: (sample[1] as! NSNumber).doubleValue),
      to: window)
    guard let control = window.hitTest(point, with: nil) as? UIControl, host.views[id] === control
    else { continue }
    targets = []
    control.sendActions(for: control is UITextField ? .editingChanged : .touchUpInside)
    if targets.count != 1 || targets[0].node != id
      || targets[0].revision != expected.header.revision || targets[0].generation != node.generation
    {
      let receipts = targets.map { "\($0.node)/\($0.revision)/\($0.generation)" }
      let applied = host.snapshot?.header.revision ?? 0
      failures.append(
        "press: receipt count or node/revision/generation differs from scene hit. "
          + "\(type(of: control)), applied \(applied), "
          + "expected \(id)/\(expected.header.revision)/\(node.generation), received \(receipts)"
      )
      break
    }
  }
  return failures
}

func paintChecks(
  _ host: SessionView, _ view: UIView, _ row: [String: Any], _ id: UInt32, patterns: UInt32 = 0
)
  -> [String]
{
  let w = view.bounds.width
  let h = view.bounds.height
  guard w > 1 && h > 1 else { return [] }
  let format = UIGraphicsImageRendererFormat()
  format.scale = view.layer.contentsScale
  format.opaque = false
  format.preferredRange = .standard
  let backdrop = host.layers[id] ?? view.layer
  let paint: ExactScenePaint? = host.snapshot?.row(id, .paint)
  let mutation = paint.flatMap { paint -> ExactScenePaint? in
    var changed = paint
    switch host.seed {
    case "narrows-rounded-border":
      changed.top /= 4
    case "widens-rounded-border":
      guard paint.top == 2 else { return nil }
      changed.top = 3
    case "changes-rounded-border-radius":
      changed.top_left_x += 2
      changed.top_left_y += 2
    case "drops-rounded-border":
      changed.top = 0
      changed.right = 0
      changed.bottom = 0
      changed.left = 0
    default: return nil
    }
    return changed
  }
  if let mutation { host.paint(mutation, view.bounds.size, on: backdrop) }
  defer { if mutation != nil, let paint { host.paint(paint, view.bounds.size, on: backdrop) } }
  let image = UIGraphicsImageRenderer(size: view.bounds.size, format: format).image {
    backdrop.render(in: $0.cgContext)
  }
  guard let cg = image.cgImage, let data = cg.dataProvider?.data else {
    return ["paint: node \(id) has no readable platform pixels"]
  }
  let bytes = data as Data
  let scale = CGFloat(cg.width) / w
  func number(_ key: String) -> CGFloat { (row[key] as! NSNumber).doubleValue }
  func expected(_ key: String) -> [Int] {
    let n = (row[key] as! NSNumber).uint32Value
    let a = Int(n & 255)
    return [24, 16, 8].map { Int((n >> $0) & 255) * a / 255 } + [a]
  }
  let dark = view.traitCollection.userInterfaceStyle == .dark
  let background = expected(dark ? "background_dark" : "background_light")
  func pixel(_ x: CGFloat, _ y: CGFloat) -> [Int] {
    let at =
      min(cg.height - 1, Int(max(0, y) * scale)) * cg.bytesPerRow + min(
        cg.width - 1, Int(max(0, x) * scale)) * 4
    // The renderer uses premultiplied BGRA on the simulator.
    return [Int(bytes[at + 2]), Int(bytes[at + 1]), Int(bytes[at]), Int(bytes[at + 3])]
  }
  var details: [String] = []
  func probe(_ label: String, _ x: CGFloat, _ y: CGFloat, _ wanted: [Int]) {
    let actual = pixel(x, y)
    if zip(actual, wanted).contains(where: { abs($0 - $1) > 4 }) {
      details.append("\(label) at \(x),\(y): \(actual) expected \(wanted)")
    }
  }
  if w > number("left") + number("right") && h > number("top") + number("bottom") {
    probe(
      "fill centre", (w + number("left") - number("right")) / 2,
      (h + number("top") - number("bottom")) / 2, background)
  }
  for (index, (edge, opposite, vertical, near)) in [
    ("top", "bottom", true, true), ("right", "left", false, false),
    ("bottom", "top", true, false), ("left", "right", false, true),
  ].enumerated() {
    let width = number(edge)
    guard width > 0 else { continue }
    let extent = vertical ? h : w
    let origin: CGFloat = near ? 0 : extent
    let direction: CGFloat = near ? 1 : -1
    let ink = expected(edge + (dark ? "_dark" : "_light"))
    let remain = 255 - ink[3]
    let border = zip(ink, background).map { $0 + $1 * remain / 255 }
    func sample(_ location: String, _ at: CGFloat, _ colour: [Int]) {
      probe("\(edge) \(location)", vertical ? w / 2 : at, vertical ? at : h / 2, colour)
    }
    let patterned = (patterns >> (index * 8)) & 255 != 0
    let midpoint = origin + direction * width / 2
    if patterned {
      let count = vertical ? cg.width : cg.height
      let strip = (count / 4..<(count * 3 / 4)).map { i in
        let at = (CGFloat(i) + 0.5) / scale
        return vertical ? pixel(at, midpoint) : pixel(midpoint, at)
      }
      for (target, colour) in [("ink", border), ("gap", background)] {
        if !strip.contains(where: { zip($0, colour).allSatisfy { abs($0 - $1) <= 4 } }) {
          details.append("\(edge) pattern lacks \(target)")
        }
      }
    } else {
      sample("midpoint", midpoint, border)
    }
    // Use the first whole pixel on each side of the authored boundary.
    let boundary = (origin + direction * width) * scale
    let lower = (floor(boundary) - 0.5) / scale
    let upper = (ceil(boundary) + 0.5) / scale
    let (borderSide, fillSide) = near ? (lower, upper) : (upper, lower)
    if !patterned && (0..<extent).contains(borderSide) {
      sample("border side of inner edge", borderSide, border)
    }
    if abs(fillSide - origin) + 0.5 / scale <= extent - number(opposite) {
      sample("fill side of inner edge", fillSide, background)
    }
  }
  var wrong = details.count
  let sides = ["top", "right", "bottom", "left"]
  if background[3] == 255
    && sides.allSatisfy({ number($0) <= 0 || expected($0 + (dark ? "_dark" : "_light"))[3] == 255 })
  {
    let corners = ["top_left", "top_right", "bottom_right", "bottom_left"]
    let horizontal = corners.map { max(0, number($0 + "_x")) }
    let vertical = corners.map { max(0, number($0 + "_y")) }
    let radius = horizontal.max()!
    let halfShortest = min(w, h) / 2
    let fit = min(
      1, w / max(0.001, horizontal[0] + horizontal[1], horizontal[2] + horizontal[3]),
      h / max(0.001, vertical[0] + vertical[3], vertical[1] + vertical[2]))
    let activeColours = sides.filter { number($0) > 0 }.map {
      [number($0 + "_light"), number($0 + "_dark")]
    }
    let widths = sides.map { max(0, number($0)) }
    let uniformWidth = widths.allSatisfy { $0 == widths[0] }
    let platformCorners =
      patterns == 0 && horizontal == vertical && horizontal.allSatisfy { $0 == 0 || $0 == radius }
      && radius * fit <= halfShortest.nextUp && Set(activeColours).count <= 1
      && (fit == 1 || uniformWidth)
    for (index, corner) in corners.enumerated() {
      let left = corner.hasSuffix("left")
      let top = corner.hasPrefix("top")
      let reference = UIGraphicsImageRenderer(size: view.bounds.size, format: format).image { c in
        let box = CGRect(origin: .zero, size: view.bounds.size)
        let rx = horizontal[index] * fit
        let ry = vertical[index] * fit
        if platformCorners {
          let expected = CALayer()
          expected.frame = box
          expected.contentsScale = view.window?.screen.scale ?? UIScreen.main.scale
          expected.cornerRadius = min(rx, halfShortest)
          expected.cornerCurve = .circular
          expected.backgroundColor = UIColor.white.cgColor
          if uniformWidth && widths[0] <= halfShortest {
            expected.borderWidth = widths[0]
            expected.borderColor = UIColor.white.cgColor
          } else if radius > 0 {
            // The ring covers the antialiased outer edge again before the pixel is read.
            let ring = CGMutablePath()
            ring.addRoundedRect(in: box, cornerWidth: rx, cornerHeight: ry)
            let innerWidth = w - widths[3] - widths[1]
            let innerHeight = h - widths[0] - widths[2]
            if innerWidth > 0 && innerHeight > 0 {
              let inner = CGRect(x: widths[3], y: widths[0], width: innerWidth, height: innerHeight)
              let insetX = widths[left ? 3 : 1]
              let insetY = widths[top ? 0 : 2]
              ring.addRoundedRect(
                in: inner, cornerWidth: max(0, rx - insetX),
                cornerHeight: max(0, ry - insetY))
            }
            let border = CAShapeLayer()
            border.frame = box
            border.contentsScale = expected.contentsScale
            border.path = ring
            border.fillRule = .evenOdd
            border.fillColor = UIColor.white.cgColor
            expected.addSublayer(border)
          }
          expected.render(in: c.cgContext)
        } else {
          c.cgContext.addPath(
            CGPath(roundedRect: box, cornerWidth: rx, cornerHeight: ry, transform: nil))
          c.cgContext.setFillColor(UIColor.white.cgColor)
          c.cgContext.fillPath()
        }
      }.cgImage!
      let mask = reference.dataProvider!.data! as Data
      var mismatch = false
      for dy in 0...min(reference.height / 2, Int(ceil(max(1, number(corner + "_y")) * scale))) {
        for dx in 0...min(reference.width / 2, Int(ceil(max(1, number(corner + "_x")) * scale))) {
          let px = left ? dx : reference.width - 1 - dx
          let py = top ? dy : reference.height - 1 - dy
          let at = py * reference.bytesPerRow + px * 4 + 3
          if abs(Int(bytes[py * cg.bytesPerRow + px * 4 + 3]) - Int(mask[at])) > 4 {
            mismatch = true
          }
        }
      }
      if mismatch {
        wrong += 1
        details.append("\(corner): native-pixel alpha differs from the platform's rounded path")
      }
    }
  }
  return wrong == 0
    ? []
    : [
      "paint: node \(id) differs from Paint at \(wrong) border, corner or fill probes: \(details.joined(separator:"; "))"
    ]
}

func rulingChecks(_ fixture: [String: Any], _ host: SessionView) -> [String] {
  var failures: [String] = []
  if let id = (fixture["scrollTarget"] as? NSNumber)?.uint32Value, let label = host.views[id] {
    var at = label.superview
    while at != nil && !(at is UIScrollView) { at = at?.superview }
    if let scroll = at as? UIScrollView {
      let box = label.convert(label.bounds, to: scroll)
      if !scroll.bounds.contains(CGPoint(x: box.midX, y: box.midY)) {
        failures.append("overflowing label cannot be scrolled to")
      }
    } else {
      failures.append("overflowing label has no scroller")
    }
  }
  if let id = (fixture["fixedClip"] as? NSNumber)?.uint32Value, let view = host.views[id],
    view.layer.mask?.frame != view.bounds
  {
    failures.append(
      "scroller clip moves with its content instead of staying in its own box: mask \(String(describing:view.layer.mask?.frame)) bounds \(view.bounds)"
    )
  }
  if let id = (fixture["paintRequiresView"] as? NSNumber)?.uint32Value, host.views[id] == nil {
    failures.append("Paint row requires UIKit's generated view tier")
  }
  if let id = (fixture["backBeforeOutside"] as? NSNumber)?.uint32Value {
    let reading = windowAccessibility(host)
    let back = reading.firstIndex { $0["node"] == nil && $0["label"] as? String == "Back" }
    let outside = reading.firstIndex { ($0["node"] as? NSNumber)?.uint32Value == id }
    if back == nil || outside == nil || back! >= outside! {
      failures.append("bar Back reads after scene content outside the stack")
    }
  }
  if let first = (fixture["viewportOutlet"] as? NSNumber)?.uint32Value {
    // An outlet's own viewport is what the host reads with that outlet alone.
    let (viewport, outlets) = (host.contentRect, host.navigation)
    var alone: [UInt32: CGRect] = [:]
    for (outlet, stack) in outlets {
      host.navigation = [outlet: stack]
      alone[outlet] = host.contentRect
    }
    host.navigation = outlets
    if outlets.count != 2 || Set(alone.values.map { "\($0)" }).count != 2 {
      failures.append(
        "the viewport fixture needs two outlets with viewports of their own: \(alone)")
    } else if viewport != alone[first] {
      failures.append(
        "the viewport is not that of the first outlet in the scene's order: \(viewport), each alone \(alone)"
      )
    }
  }
  if let title = fixture["previousTitle"] as? String, let nav = host.navigation.values.first,
    nav.viewControllers.count > 1
  {
    nav.viewControllers[nav.viewControllers.count - 2].navigationItem.title = title
    nav.view.layoutIfNeeded()
    if !windowElements(host, root: nav.navigationBar).contains(where: {
      $0.accessibilityTraits.contains(.button) && $0.accessibilityLabel == title
    }) {
      failures.append("default Back does not use the previous page title")
    }
  }
  if let probe = fixture["clippedHit"] as? [NSNumber], let window = host.window {
    let point = host.convert(CGPoint(x: probe[1].doubleValue, y: probe[2].doubleValue), to: window)
    if window.hitTest(point, with: nil) === host.views[probe[0].uint32Value] {
      failures.append("clip-hit: invisible descendant takes input")
    }
  }
  for sample in fixture["surfacePixels"] as? [[Any]] ?? [] {
    let id = (sample[0] as! NSNumber).uint32Value
    guard let view = host.views[id] else {
      failures.append("surface pixel has no view")
      continue
    }
    let point = view.convert(
      CGPoint(x: (sample[1] as! NSNumber).doubleValue, y: (sample[2] as! NSNumber).doubleValue),
      to: host)
    let f = UIGraphicsImageRendererFormat()
    f.scale = 1
    f.opaque = false
    f.preferredRange = .standard
    let cg = UIGraphicsImageRenderer(size: host.bounds.size, format: f).image { _ in
      host.drawHierarchy(in: host.bounds, afterScreenUpdates: true)
    }.cgImage!
    let bytes = cg.dataProvider!.data! as Data
    let at = Int(point.y) * cg.bytesPerRow + Int(point.x) * 4
    let pixel = [Int(bytes[at + 2]), Int(bytes[at + 1]), Int(bytes[at]), Int(bytes[at + 3])]
    let wanted = (sample[3] as! [NSNumber]).map { $0.intValue }
    if zip(pixel, wanted).contains(where: { abs($0 - $1) > 4 }) {
      failures.append("surface pixel node \(id): \(pixel) expected \(wanted)")
    }
  }
  for sample in fixture["webPixels"] as? [[Any]] ?? [] {
    let id = (sample[0] as! NSNumber).uint32Value
    guard let layer = host.layers[id], layer.bounds.width > 0, layer.bounds.height > 0 else {
      failures.append("web paint has no platform drawing")
      continue
    }
    let f = UIGraphicsImageRendererFormat()
    f.scale = 1
    f.opaque = false
    f.preferredRange = .standard
    let cg = UIGraphicsImageRenderer(size: layer.bounds.size, format: f).image {
      layer.render(in: $0.cgContext)
    }.cgImage!
    let bytes = cg.dataProvider!.data! as Data
    let x = (sample[1] as! NSNumber).intValue
    let y = (sample[2] as! NSNumber).intValue
    let at = y * cg.bytesPerRow + x * 4
    let pixel = [Int(bytes[at + 2]), Int(bytes[at + 1]), Int(bytes[at]), Int(bytes[at + 3])]
    let wanted = (sample[3] as! [NSNumber]).map { $0.intValue }
    if zip(pixel, wanted).contains(where: { abs($0 - $1) > 4 }) {
      failures.append("web paint node \(id) at \(x),\(y): \(pixel) differs from Chrome \(wanted)")
    }
  }
  return failures
}
