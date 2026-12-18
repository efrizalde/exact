import Metal
import QuartzCore

extension ExactMacAppDelegate {
  @MainActor func exerciseWindow() {
    applicationDidFinishLaunching(Notification(name: NSApplication.didFinishLaunchingNotification))
    guard let window, let host = sessionView, macCoreOffMain == expectsWorker else {
      fatalError("missing collection window or wrong engine")
    }
    func view(_ name: String) -> NSView? {
      host.testIds.first { $0.value == name }.flatMap { host.views[$0.key] }
    }
    func wait(_ name: @autoclosure () -> String, _ ready: () -> Bool) {
      let deadline = Date().addingTimeInterval(8)
      while true {
        window.layoutIfNeeded()
        if ready() { return }
        if Date() > deadline { fatalError("waiting for " + name()) }
        RunLoop.main.run(until: Date().addingTimeInterval(0.01))
      }
    }
    window.setContentSize(NSSize(width: 636, height: 520))
    wait("cards") { view("third") != nil }
    guard let port = view("port") as? SceneScrollView,
      let first = view("first"), let third = view("third")
    else { fatalError("missing cards") }
    func frame(_ item: NSView) -> CGRect { item.convert(item.bounds, to: host) }
    guard let tile = view("tile"), let toggle = host.testIds.first(where: { $0.value == "second" })
    else { fatalError("missing cover tile") }
    func checkCover(_ scale: CGFloat) {
      let card = frame(first)
      let expected = CGRect(
        origin: card.origin,
        size: CGSize(width: card.width * scale, height: card.height * scale))
      wait(
        "cover \(frame(tile)) expected \(expected) parent \(String(describing: tile.superview)) tile \(tile.bounds)"
      ) {
        let actual = frame(tile)
        return abs(actual.minX - expected.minX) <= 0.5 && abs(actual.minY - expected.minY) <= 0.5
          && abs(actual.width - expected.width) <= 0.5
          && abs(actual.height - expected.height) <= 0.5
      }
      precondition(view("tile") === tile && tile.bounds.size == first.bounds.size)
      let inside = NSPoint(x: card.width / 4, y: card.height / 4)
      let outside = NSPoint(x: card.width * 0.75, y: card.height * 0.75)
      func hits(_ point: NSPoint) -> Bool {
        let hit = first.hitTest(first.convert(point, to: first.superview))
        return hit === tile || hit?.isDescendant(of: tile) == true
      }
      precondition(hits(inside) && hits(outside) == (scale == 1))
      if scale == 1 || first.visibleRect.height >= first.bounds.height - 1 {
        guard let bitmap = first.bitmapImageRepForCachingDisplay(in: first.bounds) else {
          fatalError("missing cover pixels")
        }
        first.cacheDisplay(in: first.bounds, to: bitmap)
        func sample(_ x: Int) -> NSColor {
          bitmap.colorAt(x: x * bitmap.pixelsWide / 4, y: bitmap.pixelsHigh / 4)!
            .usingColorSpace(.sRGB)!
        }
        let left = sample(1)
        let right = sample(3)
        guard left.redComponent > 0.8, left.blueComponent < 0.2,
          scale == 1 ? right.redComponent > 0.8 : right.blueComponent > 0.8
        else { fatalError("scale \(scale) left \(left) right \(right)") }
      }
    }
    func checkMotion() {
      guard let cover = view("cover")?.layer, let pivot = view("pivot")?.layer,
        let slide = view("slide")?.layer, let color = view("color"),
        let reverse = host.testIds.first(where: { $0.value == "third" }),
        let resize = host.testIds.first(where: { $0.value == "resize" }),
        let stop = host.testIds.first(where: { $0.value == "stop" })
      else { fatalError("missing motion views") }
      guard let shade = view("shade") else { fatalError("missing shaded tile") }
      func checkGradient(_ visible: Bool) {
        shade.displayIfNeeded()
        let fills = shade.layer?.sublayers?.compactMap { $0 as? CAGradientLayer } ?? []
        guard fills.count == (visible ? 1 : 0) else { fatalError("gradient count \(fills.count)") }
        if !visible { return }
        guard let image = shade.bitmapImageRepForCachingDisplay(in: shade.bounds) else {
          fatalError("missing gradient pixels")
        }
        shade.cacheDisplay(in: shade.bounds, to: image)
        func red(_ y: Int) -> CGFloat {
          image.colorAt(x: image.pixelsWide / 2, y: y * image.pixelsHigh / 8)!.usingColorSpace(
            .sRGB)!.redComponent
        }
        guard red(1) > 0.95, red(5) < 0.91, red(7) < 0.55, red(7) > 0.25 else {
          fatalError("wrong top, middle and bottom gradient samples \(red(1)) \(red(5)) \(red(7))")
        }
      }
      checkGradient(true)
      guard let paragraph = view("reader"),
        let reader = paragraph.subviews.first as? NSTextView
      else { fatalError("missing native selectable paragraph") }
      let fresh = MacParagraph(frame: paragraph.bounds)
      precondition(!fresh.isEditable && fresh.inputContext == nil, "paragraph requested text input")
      fresh.enabledTextCheckingTypes = 0
      guard let emptyBuffer = fresh.textStorage, fresh.textContentStorage != nil else {
        fatalError("missing initial TextKit storage")
      }
      MacParagraph.display(fresh, NSAttributedString(string: "First line"))
      precondition(emptyBuffer.length == 0, "initial display edited the empty storage")
      fresh.insertText("x", replacementRange: NSRange(location: 0, length: 1))
      precondition(fresh.string == "First line" && fresh.selectedRange() == NSRange())
      paragraph.displayIfNeeded()
      precondition(reader.string == "One mountain" && reader.isSelectable && !reader.isEditable)
      let link = reader.textStorage?.attribute(.link, at: 4, effectiveRange: nil) as? URL
      precondition(link?.absoluteString == "https://example.org/peak")
      precondition(reader.enabledTextCheckingTypes == 0, "paragraph scheduled text checks")
      precondition(reader.frame == paragraph.bounds && reader.textContainerInset == .zero)
      precondition(!reader.isHorizontallyResizable && !reader.isVerticallyResizable)
      precondition(reader.textContainer?.widthTracksTextView == true)
      precondition(
        paragraph.hitTest(NSPoint(x: paragraph.frame.midX, y: paragraph.frame.midY)) === reader)
      paragraph.isHidden = true
      precondition(
        paragraph.hitTest(NSPoint(x: paragraph.frame.midX, y: paragraph.frame.midY)) == nil)
      paragraph.isHidden = false
      guard let blocked = view("clamped-reader"),
        let clamped = blocked.subviews.first as? NSTextView
      else { fatalError("missing clamped text") }
      precondition(blocked.hitTest(NSPoint(x: blocked.frame.midX, y: blocked.frame.midY)) == nil)
      precondition(clamped.isSelectable && clamped.textContainer?.maximumNumberOfLines == 1)
      precondition(clamped.textContainer?.lineBreakMode == .byTruncatingTail)
      precondition(reader.textContainer?.maximumNumberOfLines == 0)
      reader.setSelectedRange(NSRange(location: 4, length: 8))
      let scratch = NSPasteboard.withUniqueName()
      defer { scratch.releaseGlobally() }
      let selected = reader.attributedString().attributedSubstring(from: reader.selectedRange())
      precondition(selected.string == "mountain")
      if scratch.setString("probe", forType: .string) {
        scratch.declareTypes(reader.writablePasteboardTypes, owner: nil)
        precondition(reader.writeSelection(to: scratch, types: reader.writablePasteboardTypes))
        precondition(scratch.string(forType: .string) == selected.string)
      } else {
        FileHandle.standardError.write(
          Data("Private pasteboard unavailable. Checked the native text range only.\n".utf8))
      }
      paragraph.needsDisplay = true
      paragraph.displayIfNeeded()
      precondition(reader.selectedRange() == NSRange(location: 4, length: 8))
      precondition(paragraph.layer?.contents == nil && !paragraph.isAccessibilityElement())
      // The background window has no screen compositor. Attach the real
      // AppKit layer tree to an offscreen Core Animation destination.
      var root = cover
      while let parent = root.superlayer { root = parent }
      let descriptor = MTLTextureDescriptor.texture2DDescriptor(
        pixelFormat: .bgra8Unorm, width: Int(root.bounds.width), height: Int(root.bounds.height),
        mipmapped: false)
      descriptor.usage = [.renderTarget, .shaderRead, .shaderWrite]
      guard let texture = MTLCreateSystemDefaultDevice()?.makeTexture(descriptor: descriptor) else {
        fatalError("missing offscreen render target")
      }
      let renderer = CARenderer(mtlTexture: texture)
      renderer.layer = root
      renderer.bounds = root.bounds
      // Advance the layer tree explicitly so a busy worker cannot run out
      // the 350 ms transition before the resize and reversal reach AppKit.
      let speed = root.speed
      let offset = root.timeOffset
      root.speed = 0
      root.timeOffset = 1
      defer {
        renderer.layer = nil
        root.timeOffset = offset
        root.speed = speed
      }
      func present() {
        CATransaction.flush()
        renderer.beginFrame(atTime: CACurrentMediaTime(), timeStamp: nil)
        renderer.addUpdate(renderer.bounds)
        renderer.render()
        renderer.endFrame()
      }
      present()
      guard let park = view("park"), let lake = view("lake"), let card = park.layer,
        let other = lake.layer,
        let reorder = host.testIds.first(where: { $0.value == "reorder" })
      else { fatalError("missing favorites") }
      guard let fluid = view("fluid")?.layer,
        let fid = host.testIds.first(where: { $0.value == "fluid" })?.key,
        let policy: ExactSceneTransform = host.snapshot?.row(fid, .transform),
        policy.layout_timing.duration > 0
      else { fatalError("missing fluid layout timing") }
      let reduced = NSWorkspace.shared.accessibilityDisplayShouldReduceMotion
      guard let tray = view("tray")?.layer,
        let fade = host.testIds.first(where: { $0.value == "fade" })
      else { fatalError("missing fade control") }
      func ghost() -> CALayer? {
        tray.sublayers?.first { $0.name == "exact.exit" }
      }
      guard let spinner = view("spinner")?.layer, let toast = view("toast")?.layer else {
        fatalError("missing keyframe transforms")
      }
      let turn = "exact.keyframe.0.transform"
      let overrideTurn = "exact.keyframe.1.transform"
      func checkOverride() {
        guard !reduced else { return }
        guard view("spinner")?.layer === spinner, spinner.animation(forKey: turn) == nil,
          let last = spinner.animation(forKey: overrideTurn), abs(last.duration - 0.4) < 0.001
        else { fatalError("two animations drove the same rotation") }
      }
      checkOverride()
      // Both rotations started together. Reveal the first one 125 ms into its cycle.
      if let second = spinner.animation(forKey: overrideTurn) {
        root.timeOffset = second.beginTime + 0.125
      }
      precondition(host.performAccessiblePress(fade.key))
      wait("appearing badge") { view("badge")?.layer != nil }
      guard let badge = view("badge"), let face = badge.layer,
        let remove = host.testIds.first(where: { $0.value == "removeBadge" })
      else { fatalError("missing badge") }
      let opacityKey = "exact.keyframe.0.opacity"
      // Check both final fills with Reduce Motion regardless of the
      // preference on this Mac. Only an explicitly different end needs a hold.
      guard let snapshot = host.snapshot,
        let bid = host.testIds.first(where: { $0.value == "badge" })?.key
      else { fatalError("missing badge identity") }
      let wire = stringBytes {
        exact_snapshot_side_text(snapshot.raw, SceneTable.keyframeanim.rawValue, UInt64(bid), $0)
      }
      guard let spec = MotionWire.decode(wire), let appear = spec.enter.first,
        let vanish = spec.exit.first
      else { fatalError("missing badge tracks") }
      let sample = CALayer()
      sample.opacity = 0.8
      let basis = MacFades.Basis(
        reduced: true, opacity: sample.opacity, w: 0.9, h: 0.4, angle: 0, x: 0, y: 0)
      host.fades.play([appear], sample, basis, 1, clocks: [(1, nil)])
      precondition(sample.animation(forKey: opacityKey) == nil, "redundant final fill")
      host.fades.play([vanish], sample, basis, 1, clocks: [(1, nil)])
      let shift =
        sample.animation(forKey: "exact.keyframe.0.transform.translation.y") as? CAKeyframeAnimation
      precondition(shift?.values as? [Double] == [20, 20], "missing reduced translation fill")
      let hold = sample.animation(forKey: opacityKey) as? CAKeyframeAnimation
      let held = hold?.values as? [Double]
      guard held == [0, 0] else { fatalError("final hold \(String(describing: hold?.values))") }
      let entry = face.animation(forKey: opacityKey) as? CAKeyframeAnimation
      guard reduced ? entry == nil : abs((entry?.duration ?? 0) - 0.2) < 0.001
      else { fatalError("missing opacity animation on entry") }
      // A spinner turns about its centre although AppKit anchors the layer
      // at its origin. A toast rises from the static translation it keeps.
      let spin = spinner.animation(forKey: turn) as? CAKeyframeAnimation
      if !reduced {
        guard let spin, abs(spin.duration - 0.8) < 0.001,
          abs(root.timeOffset - spin.beginTime - 0.125) < 0.001,
          spinner.animation(forKey: overrideTurn) == nil
        else { fatalError("removing the second rotation did not restore the first") }
      }
      let rise = toast.animation(forKey: "exact.keyframe.0.transform.translation.y")
      if reduced {
        guard spin == nil && rise == nil else { fatalError("reduced motion played transforms") }
      } else {
        let pins = ["1.0", "-1.0"].map { spinner.animation(forKey: "\(turn).\($0)") }
        guard let spin, spin.isAdditive, spin.repeatCount == .infinity, !spin.isRemovedOnCompletion,
          let turns = spin.values as? [Double], turns.count == 2, turns[0] == 0,
          abs(turns[1] - 2 * .pi) < 1e-9,
          spin.valueFunction != nil,
          pins.allSatisfy({ ($0 as? CAKeyframeAnimation).map { $0.valueFunction == nil } == true }),
          let rise = rise as? CAKeyframeAnimation, rise.isAdditive,
          rise.values as? [Double] == [8, 0],
          (toast.animation(forKey: "exact.keyframe.0.transform.translation.x")
            as? CAKeyframeAnimation)?.values as? [Double] == [0, 0]
        else {
          fatalError(
            "missing planar keyframe transforms: \(String(describing: spinner.animationKeys())) \(String(describing: toast.animationKeys())) \(String(describing: spin?.values)) \(String(describing: (rise as? CAKeyframeAnimation)?.values))"
          )
        }
        // In-process presentation composes additive transforms differently
        // from the window server, so check the order the window server
        // applies: move the centre to the origin, turn, move it back.
        let keys = spinner.animationKeys() ?? []
        let order = ["\(turn).-1.0", turn, "\(turn).1.0"].compactMap { keys.firstIndex(of: $0) }
        let first = (pins[1] as? CAKeyframeAnimation)?.values?.first as? NSValue
        guard order.count == 3, order == order.sorted(),
          first?.caTransform3DValue.m41 == -spinner.bounds.width / 2,
          first?.caTransform3DValue.m42 == -spinner.bounds.height / 2
        else { fatalError("spinner pivot out of order: \(keys)") }
      }
      root.timeOffset += 0.05
      present()
      let sampled = face.presentation()?.opacity
      let initial = fluid.bounds.width
      let saved = host.additionalSafeAreaInsets
      var shifted = saved
      shifted.right = 84
      for insets in [shifted, saved] {
        host.additionalSafeAreaInsets = insets
        // A pending worker frame can be presented before the new layout
        // reaches the worker. Reading it must not consume the inset change.
        if expectsWorker { _ = host.layoutViewport.changed(host) }
        wait("safe area reflow") {
          insets.right == 84 ? fluid.bounds.width > initial + 20 : fluid.bounds.width == initial
        }
        present()
        guard let frame = fluid.presentation(), abs(frame.bounds.width - fluid.bounds.width) < 0.5,
          fluid.animation(forKey: "exact.layout.bounds.size.width") == nil
        else { fatalError("safe area must update presented width immediately") }
      }
      let start = park.frame
      let target = lake.frame
      guard let liveOpacity = face.presentation()?.opacity else { fatalError("no visible badge") }
      if !reduced {
        guard let sampled, abs(sampled - liveOpacity) < 0.01,
          liveOpacity > 0.2, liveOpacity < 0.4, badge === view("badge"),
          face.animation(forKey: opacityKey)?.beginTime == entry?.beginTime
        else { fatalError("entry restarted or jumped during reflow") }
      }
      guard let stripe = view("stripe"), stripe.convert(stripe.bounds, to: badge).minY == 0 else {
        fatalError("missing top stripe")
      }
      let livePosition = face.position
      precondition(host.performAccessiblePress(remove.key))
      wait("departing badge") { view("badge") == nil && view("removeBadge") == nil }
      checkOverride()
      precondition(badge.superview == nil && host.views[remove.key] == nil)
      present()
      if reduced {
        precondition(ghost() == nil)
      } else {
        guard let exit = ghost(), exit.position == livePosition,
          let image = exit.contents as! CGImage?,
          let red = NSBitmapImageRep(cgImage: image).colorAt(
            x: image.width * 4 / 5, y: image.height / 6)?.usingColorSpace(.deviceRGB),
          red.redComponent > 0.8, red.greenComponent < 0.2,
          let green = NSBitmapImageRep(cgImage: image).colorAt(
            x: image.width * 4 / 5, y: image.height * 5 / 6)?.usingColorSpace(.deviceRGB),
          green.alphaComponent > 0.95, green.greenComponent > 0.3, green.redComponent < 0.2,
          let from = exit.presentation()?.opacity, abs(from - liveOpacity) < 0.02
        else { fatalError("missing snapshot or opacity jumped on exit") }
        let drop =
          exit.animation(forKey: "exact.exit.0.transform.translation.y") as? CAKeyframeAnimation
        precondition(drop?.values as? [Double] == [0, 20], "missing exit translation")
        guard exit.animation(forKey: "exact.exit.1.transform") == nil,
          exit.animation(forKey: "exact.exit.2.transform") != nil
        else { fatalError("exit rotations added together") }
        root.timeOffset += 0.15
        present()
        guard let halfway = exit.presentation()?.opacity, halfway > 0, halfway < from
        else { fatalError("no intermediate exit") }
        let paused = root.timeOffset
        let base = root.beginTime
        root.beginTime = CACurrentMediaTime() - paused
        root.timeOffset = 0
        root.speed = 1
        wait("exit cleanup") {
          present()
          return ghost() == nil
        }
        root.speed = 0
        root.beginTime = base
        root.timeOffset = paused + 0.25
      }
      let layoutKey = "exact.layout.position.x"
      precondition(start.minX < target.minX && card.animation(forKey: layoutKey) == nil)
      precondition(host.performAccessiblePress(reorder.key))
      wait("first reorder \(park.frame) \(lake.frame)") {
        view("park") === park && view("lake") === lake && park.frame == target
          && lake.frame == start.insetBy(dx: 15, dy: 10)
      }
      if reduced {
        precondition(card.animation(forKey: layoutKey) == nil)
      } else {
        guard let spring = card.animation(forKey: layoutKey) as? CASpringAnimation,
          abs(spring.stiffness - 438.6) < 0.01, abs(spring.damping - 41.9) < 0.01,
          spring.mass == 1
        else { fatalError("missing favorite spring \(String(describing: card.animationKeys()))") }
        root.timeOffset += 0.07
        present()
        guard let live = card.presentation()?.position.x, live > start.minX + 1,
          live < target.minX - 1
        else { fatalError("missing intermediate favorite position") }
        guard let face = other.presentation() else { fatalError("missing scaled favorite") }
        let edge = face.position.x
        let scale = face.affineTransform().a
        guard scale > 0.5 && scale < 1,
          abs(edge + 30 * scale - (start.midX + target.minX - live)) < 0.5
        else { fatalError("scale moved the spring centre") }
        precondition(host.performAccessiblePress(reorder.key))
        wait("reversed favorites") { park.frame == start && lake.frame == target }
        // An older worker frame can be snapped to a new display scale
        // before the frame with updated text metrics is ready.
        let previousScale = host.placementScale
        precondition(!host.layoutViewport.changed(host))
        host.placementScale = previousScale == 1 ? 2 : 1
        guard host.layoutViewport.changed(host) else { fatalError("animated backing scale") }
        host.placementScale = previousScale
        present()
        guard let reversed = card.presentation(), abs(reversed.position.x - live) < 0.5,
          let peer = other.presentation(), abs(peer.position.x - edge) < 0.5,
          abs(peer.affineTransform().a - scale) < 0.01
        else { fatalError("jump on reversing the favorite spring") }
      }
      let key = "exact.transform.scale.x"
      let keys = [
        key, "exact.transform.scale.y", "exact.position.x", "exact.position.y", "exact.opacity",
      ]
      let pivotId = host.testIds.first { $0.value == "pivot" }!.key
      let shadows = appOuterShadowCarriers(host, pivotId)
      precondition(
        shadows.count == 2 && shadows.allSatisfy { $0.alphaValue == 0.25 },
        "outer shadows must start at the box opacity")
      func idle() -> Bool {
        shadows.allSatisfy { $0.layer?.animation(forKey: "exact.opacity") == nil }
          && keys.allSatisfy {
            cover.animation(forKey: $0) == nil && pivot.animation(forKey: $0) == nil
          }
      }
      let id = host.testIds.first { $0.value == "cover" }!.key
      let background = "exact.backgroundColor"
      color.displayIfNeeded()
      precondition(idle() && color.layer?.animation(forKey: background) == nil)
      precondition(host.performAccessiblePress(toggle.key))
      wait("expanded model") { abs(pivot.affineTransform().a - 1) < 0.01 }
      precondition(shadows.allSatisfy { $0.alphaValue == 1 })
      precondition(reader.string == "Two lakes" && reader.selectedRange().length == 0)
      checkGradient(false)
      paragraph.displayIfNeeded()
      precondition(reader.textStorage?.attribute(.link, at: 4, effectiveRange: nil) == nil)
      precondition(reader.string == "Two lakes" && reader.selectedRange().length == 0)
      color.displayIfNeeded()
      if NSWorkspace.shared.accessibilityDisplayShouldReduceMotion {
        precondition(idle() && color.layer?.animation(forKey: background) == nil)
      } else {
        guard let change = color.layer?.animation(forKey: background) as? CABasicAnimation,
          abs(change.duration - 0.35) < 0.001
        else { fatalError("missing paint-only transition") }
        guard let scale = cover.animation(forKey: key) as? CABasicAnimation,
          abs(scale.duration - 0.35) < 0.001
        else { fatalError("missing cover transition") }
        for name in keys {
          guard let animation = pivot.animation(forKey: name) as? CABasicAnimation,
            animation.beginTime == scale.beginTime, animation.duration == scale.duration
          else {
            fatalError("pivot clock \(name), keys \(String(describing: pivot.animationKeys()))")
          }
        }
        guard
          let move = slide.animation(forKey: "exact.transform.translation.x") as? CABasicAnimation,
          abs(move.duration - 0.7) < 0.001, move.beginTime == scale.beginTime,
          let delta = move.fromValue as? NSNumber, delta.doubleValue == -60,
          let centre = slide.animation(forKey: "exact.position.x") as? CABasicAnimation,
          centre.duration == scale.duration, (centre.fromValue as? NSNumber)?.doubleValue == 20
        else {
          fatalError(
            "combined scale and translation clocks \(String(describing: slide.animationKeys()))")
        }
        root.timeOffset += 0.12
        wait("intermediate pivot") {
          present()
          guard let face = pivot.presentation(), let corner = cover.presentation() else {
            return false
          }
          let s = face.affineTransform().a
          guard s > 0.55 && s < 0.96 else { return false }
          guard abs(corner.position.x - cover.position.x) < 0.5,
            abs(corner.position.y - cover.position.y) < 0.5,
            abs(corner.affineTransform().a - s) < 0.02
          else {
            fatalError(
              "cover moved \(corner.position) vs \(cover.position), scale \(corner.affineTransform().a) vs \(s)"
            )
          }
          precondition(abs(face.position.x + 120 * s - pivot.position.x - 120) < 1)
          precondition(abs(face.position.y + 100 * s - pivot.position.y - 100) < 1)
          precondition(face.opacity > 0.25 && face.opacity < 1)
          for shadow in shadows {
            guard let live = shadow.layer?.presentation(), abs(live.opacity - face.opacity) < 0.01
            else { fatalError("outer shadow left the box fade") }
          }
          guard let moving = slide.presentation() else { return false }
          let matrix = moving.affineTransform()
          let translated = moving.position.x + 40 * matrix.a + matrix.tx - slide.position.x - 40
          guard abs(matrix.a - s) < 0.02, translated > -60, translated < -30 else {
            fatalError(
              "combined motion \(matrix) at \(moving.position), displacement \(translated)")
          }
          return true
        }
      }
      guard let nested = view("nested"), nested.superview === view("tray"),
        let percent = view("percent")?.layer
      else { fatalError("expected an unmounted layout parent") }
      let origin = nested.frame.minX
      let left = percent.position.x
      precondition(host.performAccessiblePress(resize.key))
      wait("resized pivot") { pivot.bounds.width == 240 }
      present()
      if !NSWorkspace.shared.accessibilityDisplayShouldReduceMotion {
        guard nested.frame.minX == origin + 40,
          let start = nested.layer?.presentation(), abs(start.position.x - origin) < 0.5,
          let resized = percent.presentation(),
          abs(resized.position.x + resized.affineTransform().tx - left) < 0.5
        else {
          fatalError(
            "nested \(nested.frame) displayed \(String(describing: nested.layer?.presentation()?.position.x)) percent \(String(describing: percent.presentation()?.position.x)) tx \(String(describing: percent.presentation()?.affineTransform().tx)) expected \(left)"
          )
        }
        guard let immediate = view("immediate")?.layer?.presentation(),
          immediate.bounds.width == 100,
          abs(immediate.position.x + immediate.affineTransform().tx - left) < 0.5
        else { fatalError("immediate box must translate against its destination width") }
        guard let face = pivot.presentation() else { fatalError("missing resized presentation") }
        let error = face.position.x + 240 * face.affineTransform().a - pivot.position.x - 240
        guard abs(error) < 1 else { fatalError("pivot drift on resize: \(error)") }
        precondition(pivot.animation(forKey: key) == nil)
        precondition(pivot.animation(forKey: "exact.opacity") != nil)
        precondition(park.bounds.size == CGSize(width: 75, height: 50))
        root.timeOffset += 0.05
        present()
        guard let nestedX = nested.layer?.presentation()?.position.x,
          nestedX > origin, nestedX < origin + 40
        else { fatalError("no intermediate placement under layout parent") }
        guard let box = card.presentation()?.bounds, box.width > 60, box.width < 75,
          box.height > 40, box.height < 50
        else { fatalError("no intermediate favorite size") }
      }
      precondition(host.performAccessiblePress(reverse.key))
      wait("reverse model") { abs(pivot.affineTransform().a - 0.5) < 0.01 }
      checkGradient(true)
      if !NSWorkspace.shared.accessibilityDisplayShouldReduceMotion {
        color.displayIfNeeded()
        let opacity = "exact.opacity"
        guard let fade = pivot.animation(forKey: opacity) as? CABasicAnimation,
          let start = fade.fromValue as? NSNumber, start.doubleValue > 0.25, start.doubleValue < 1
        else { fatalError("missing opacity reversal") }
        for shadow in shadows {
          guard let live = shadow.layer?.animation(forKey: opacity) as? CABasicAnimation,
            live.beginTime == fade.beginTime, live.fromValue as? NSNumber == start
          else { fatalError("shadow restarted on reversal") }
        }
        guard let reverseColor = color.layer?.animation(forKey: background) as? CABasicAnimation,
          let start = NSColor(cgColor: reverseColor.fromValue as! CGColor)?.usingColorSpace(.sRGB),
          start.redComponent > 0.01, start.blueComponent > 0.01
        else { fatalError("color reversal missed the presentation") }
        guard let animation = cover.animation(forKey: key) as? CABasicAnimation,
          let value = animation.fromValue as? NSNumber, value.doubleValue > 0.5,
          value.doubleValue < 1
        else { fatalError("reversal did not start at the displayed scale") }
      }
      precondition(host.performAccessiblePress(stop.key))
      wait("cancelled playback") {
        let row: ExactSceneTransform? = host.snapshot?.row(id, .transform)
        return row?.scale_timing.duration == 0 && idle() && pivot.bounds.width == 120
          && slide.animation(forKey: "exact.transform.translation.x") == nil
          && color.layer?.animation(forKey: background) == nil
      }
      guard let medal = view("medal") else { fatalError("missing medal") }
      func checkMedal(_ glass: Bool) {
        window.layoutIfNeeded()
        let size = CGSize(width: 76, height: 76)
        guard medal === view("medal"), medal.frame.size == size else {
          FileHandle.standardError.write(
            Data("Expected the same 76 by 76 medal with glass=\(glass), got \(medal.frame)\n".utf8))
          fatalError("medal geometry")
        }
        if #available(macOS 26.0, *) {
          precondition((medal.subviews.first?.subviews.first is NSGlassEffectView) == glass)
        }
      }
      checkMedal(false)
      precondition(host.performAccessiblePress(fade.key))
      wait("immediate badge") { view("badge")?.layer != nil }
      checkMedal(true)
      present()
      precondition(view("badge")?.layer?.animation(forKey: opacityKey) == nil)
      precondition(host.performAccessiblePress(fade.key))
      wait("immediate removal") { view("badge") == nil }
      checkMedal(false)
      present()
      precondition(ghost() == nil)
      precondition(park.bounds.width == 60 && card.animation(forKey: layoutKey) == nil)
      precondition(card.animation(forKey: "exact.layout.bounds.size.width") == nil)
      checkCover(0.5)
    }
    let clip = port.contentView
    let original = host.additionalSafeAreaInsets
    var offset: CGFloat = 0
    for (left, right) in [(0, 0), (0, 62), (84, 0), (30, 62), (0, 0)] {
      var extra = original
      extra.left = CGFloat(left)
      extra.right = CGFloat(right)
      host.additionalSafeAreaInsets = extra
      let room = CGFloat(636 - left - right - 52)
      let count = floor((room + 14) / 174)
      let width = (room + 14) / count - 14
      func describe() -> String {
        "safe \(host.safeAreaInsets) port \(frame(port)) \(port.safeAreaInsets) first \(frame(first)) third \(frame(third)) clip \(clip.bounds) range \(clip.scrollRange) insets \(port.contentInsets) scroller \(port.scrollerInsets)"
      }
      wait(describe()) {
        abs(frame(first).width - width) <= 0.5 && abs(frame(first).minX - extra.left - 26) <= 0.5
      }
      let safe = host.safeAreaInsets
      guard safe.left == extra.left, safe.right == extra.right, safe.top > 0,
        !port.automaticallyAdjustsContentInsets,
        port.contentInsets.top == safe.top, port.scrollerInsets.top == 0,
        port.contentInsets.left == 0, port.contentInsets.right == 0,
        port.scrollerInsets.left == safe.left, port.scrollerInsets.right == safe.right,
        abs(frame(first).minY + offset - safe.top) <= 0.5,
        abs(clip.scrollPosition.y - offset) <= 0.5,
        clip.scrollRange.width <= 0.5, abs(clip.scrollPosition.x) <= 0.5,
        abs(frame(first).height - width) <= 0.5,
        (abs(frame(third).minY - frame(first).minY) <= 0.5) == (count == 3),
        view("first") === first, view("port") === port
      else { fatalError(describe()) }
      guard let fluid = view("fluid")?.layer, abs(fluid.bounds.width - width) <= 1,
        !(fluid.animationKeys() ?? []).contains(where: { $0.hasPrefix("exact.layout.") })
      else { fatalError("safe area triggered authored layout motion") }
      checkCover(0.5)
      if offset == 0 {
        checkMotion()
        precondition(host.performAccessiblePress(toggle.key))
        checkCover(1)
        precondition(host.performAccessiblePress(toggle.key))
        wait("inverted cover") {
          let origin = tile.convert(CGPoint.zero, to: first)
          let far = tile.convert(NSPoint(x: tile.bounds.width, y: tile.bounds.height), to: first)
          return abs(origin.x) < 0.5 && abs(origin.y) < 0.5
            && abs(far.x + first.bounds.width / 2) < 0.5
            && abs(far.y + first.bounds.height / 2) < 0.5
        }
        precondition(host.performAccessiblePress(toggle.key))
        wait("collapsed cover") { tile.isHiddenOrHasHiddenAncestor }
        precondition(host.performAccessiblePress(toggle.key))
        checkCover(0.5)
        offset = 103
        clip.scrollToPosition(NSPoint(x: 0, y: offset))
        port.reflectScrolledClipView(clip)
        window.layoutIfNeeded()
        precondition(abs(clip.scrollPosition.y - offset) <= 0.5)
      }
    }
    window.setContentSize(NSSize(width: 1120, height: 520))
    guard let open = host.testIds.first(where: { $0.value == "open" }) else {
      fatalError("missing detail action")
    }
    precondition(host.performAccessiblePress(open.key))
    for width: CGFloat in [1120, 1240, 1120] {
      window.setContentSize(NSSize(width: width, height: 520))
      let detailWidth = width - 280
      let x = 280 + detailWidth / 4
      func splitState() -> String {
        let projected =
          host.snapshot?.entries.map { e in
            "\(e.column) node \(e.node) \(String(describing: host.snapshot?.node(e.node)?.frame))"
          } ?? []
        return
          "split at \(x), detail \(String(describing: view("detail")?.frame)), port \(frame(port)), plan \(projected)"
      }
      wait(splitState()) {
        guard let detail = view("detail") else { return false }
        return abs(frame(detail).minX - x) <= 0.5
          && abs(frame(detail).width - detailWidth / 2) <= 0.5
      }
    }
  }
}
