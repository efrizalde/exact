import ObjectiveC
import UIKit

private final class FoldHostAssocKey {
  static let token = FoldHostAssocKey()
}

/// Opt-in session-owned foldable posture and layout-region sampler (`LLP 1245.000` S1; `P9`, `P12`).
///
/// Linked only into plans that read `exactViewport` fold/segments, `env(viewport-segment-*)`,
/// `env(-exact-*)`, or `route_splits`. Attached to `SessionView` via associated object so
/// non-fold apps carry zero stored properties and zero `#if` guards.
@MainActor
final class FoldHost {
  private weak var view: SessionView?
  private var installedInteraction: UIInteraction?
  private var last: (sample: ExactViewportSample, keyboardGap: Float)?
  private var stopBarObservation: (() -> Void)?
  private var lastDocument: [ExactNativeBand]?
  private var displayed: (fold: ExactViewportFold, width: Float, height: Float)?
  private var pendingSample = false
  private struct ActiveFoldLayer {
    weak var layer: CALayer?
    weak var superlayer: CALayer?
    var paintRoot: ObjectIdentifier?
    var position: CGPoint
    var size: CGSize
    var fromPosition: CGPoint
    var fromSize: CGSize
    var duration: TimeInterval
    var posAnims: [String: CAAnimation]
    var sizeAnims: [String: CAAnimation]
  }
  private struct VerticalDragHold {
    weak var view: UIView?
    var node: UInt32
  }
  private var capturedPaint:
    [ObjectIdentifier: (node: UInt32, position: CGPoint, size: CGSize, superlayer: CALayer?)] = [:]
  private var activeTargets: [ObjectIdentifier: ActiveFoldLayer] = [:]
  private var verticalDragHolds: [ObjectIdentifier: VerticalDragHold] = [:]
  private var animatingReplaced: Set<UInt32>?
  private var activeTxDelegate: AnyObject?
  private var framedViews:
    [ObjectIdentifier: (
      node: UInt32, layer: CALayer, posAnims: [String: CAAnimation],
      sizeAnims: [String: CAAnimation]
    )] = [:]
  private var hinge = Hinge()
  private var retryPending = false

  var lastSample: ExactViewportSample? { last?.sample }

  func settleDisplayed() {
    pendingSample = false
    if let sample = last?.sample {
      displayed = (sample.fold, sample.width, sample.height)
    }
  }

  struct Hinge {
    var bent: Bool? {
      didSet { if bent != oldValue { remaining = 5 } }
    }
    private var remaining = 0

    mutating func needsRetry(active: Bool) -> Bool {
      guard let bent, bent != active, remaining > 0 else { return false }
      remaining -= 1
      return true
    }
  }

  private static func assocKey() -> UnsafeRawPointer {
    UnsafeRawPointer(Unmanaged.passUnretained(FoldHostAssocKey.token).toOpaque())
  }

  static func attached(to view: SessionView) -> FoldHost? {
    objc_getAssociatedObject(view, assocKey()) as? FoldHost
  }

  @discardableResult
  static func ensure(on view: SessionView) -> FoldHost {
    if let existing = attached(to: view) { return existing }
    let host = FoldHost(view: view)
    objc_setAssociatedObject(view, assocKey(), host, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
    return host
  }

  static func detach(from view: SessionView) {
    guard let host = attached(to: view) else { return }
    host.teardown()
    objc_setAssociatedObject(view, assocKey(), nil, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
  }

  private init(view: SessionView) {
    self.view = view
    observeViewportPreferences(view, active: true)
    stopBarObservation = watchDocumentEdge(view)
    if let interaction = Self.hingeInteraction({ [weak self] bent in
      self?.hinge.bent = bent
      self?.view?.scheduleViewportUpdate()
    }) {
      view.addInteraction(interaction)
      installedInteraction = interaction
    }
  }

  private func teardown() {
    stopBarObservation?()
    stopBarObservation = nil
    if let view { observeViewportPreferences(view, active: false) }
    if let installedInteraction { view?.removeInteraction(installedInteraction) }
    activeTargets.removeAll()
    verticalDragHolds.removeAll()
    framedViews.removeAll()
    installedInteraction = nil
    view = nil
  }

  static func continuousFold() -> ExactViewportFold {
    var fold = ExactViewportFold()
    fold.cols = 1
    fold.rows = 1
    return fold
  }

  static func sampleRegions(of view: UIView) -> ExactLayoutRegions {
    var out = ExactLayoutRegions()
    if #available(iOS 26.0, *) {
      func edges(_ y: UIEdgeInsets, _ x: UIEdgeInsets) -> (Float, Float, Float, Float) {
        (Float(y.top), Float(x.right), Float(y.bottom), Float(x.left))
      }
      let saH = view.edgeInsets(for: .safeArea(cornerAdaptation: .horizontal))
      let saV = view.edgeInsets(for: .safeArea(cornerAdaptation: .vertical))
      let margins = view.edgeInsets(for: .margins())
      let marginsH = view.edgeInsets(for: .margins(cornerAdaptation: .horizontal))
      let marginsV = view.edgeInsets(for: .margins(cornerAdaptation: .vertical))
      let readable = view.edgeInsets(for: .readableContent())
      let readableH = view.edgeInsets(for: .readableContent(cornerAdaptation: .horizontal))
      let readableV = view.edgeInsets(for: .readableContent(cornerAdaptation: .vertical))
      out.present = true
      out.edges.0 = edges(saV, saH)
      out.edges.1 = edges(margins, margins)
      out.edges.2 = edges(marginsV, marginsH)
      out.edges.3 = edges(readable, readable)
      out.edges.4 = edges(readableV, readableH)
    }
    return out
  }

  /// Divide `bounds` against vertical/horizontal division hinge rects in view coordinates into a
  /// canonical row-major `ExactViewportFold` (`LLP 1245.000` S1).
  static func computeFold(
    bounds: CGRect,
    divisions: [(frame: CGRect, active: Bool)],
    hingeFolded: Bool
  ) -> ExactViewportFold {
    let w = max(CGFloat(0), bounds.width)
    let h = max(CGFloat(0), bounds.height)
    guard w > 0, h > 0 else { return continuousFold() }
    var xSplit: (start: CGFloat, end: CGFloat)?
    var ySplit: (start: CGFloat, end: CGFloat)?
    var folded = hingeFolded
    // UIKit also describes the crease while flat. Only active regions divide content.
    for div in divisions where div.active {
      let f = div.frame
      guard f.origin.x.isFinite, f.origin.y.isFinite, f.width.isFinite, f.height.isFinite,
        f.size.width >= 0, f.size.height >= 0, f.width > 0 || f.height > 0
      else { continue }
      folded = true
      // The hinge can miss a child viewport. Test overlap along the band
      // separately so a zero-width crease can still cut across the view.
      let relX = f.minX - bounds.minX
      let relY = f.minY - bounds.minY
      if f.height >= f.width {
        if xSplit == nil, f.maxY > bounds.minY, f.minY < bounds.maxY,
          relX > 0, relX + f.width < w
        {
          xSplit = (relX, relX + f.width)
        }
      } else if ySplit == nil, f.maxX > bounds.minX, f.minX < bounds.maxX,
        relY > 0, relY + f.height < h
      {
        ySplit = (relY, relY + f.height)
      }
    }
    var xSpans: [(CGFloat, CGFloat)] = [(0, w)]
    var ySpans: [(CGFloat, CGFloat)] = [(0, h)]
    var fold = continuousFold()
    if let xs = xSplit, xs.start > 0, xs.end < w {
      xSpans = [(0, xs.start), (xs.end, w - xs.end)]
      fold.hinge_x = Float(xs.start)
      fold.hinge_w = Float(max(0, xs.end - xs.start))
    }
    if let ys = ySplit, ys.start > 0, ys.end < h {
      ySpans = [(0, ys.start), (ys.end, h - ys.end)]
      fold.hinge_y = Float(ys.start)
      fold.hinge_h = Float(max(0, ys.end - ys.start))
    }
    let total = xSpans.count * ySpans.count
    fold.cols = UInt8(xSpans.count)
    fold.rows = UInt8(ySpans.count)
    fold.separating = total > 1
    fold.posture = folded ? 1 : 0
    if total > 1 {
      fold.segment_count = UInt8(total)
      var idx = 0
      for (ry, rh) in ySpans {
        for (rx, rw) in xSpans {
          let seg = ExactSegmentRect(
            x: Float(rx), y: Float(ry), width: Float(rw), height: Float(rh))
          switch idx {
          case 0: fold.segments.0 = seg
          case 1: fold.segments.1 = seg
          case 2: fold.segments.2 = seg
          case 3: fold.segments.3 = seg
          default: break
          }
          idx += 1
        }
      }
    }
    return fold
  }

  func sampleFold(of view: UIView) -> ExactViewportFold {
    if let divisions = Self.divisions(of: view) {
      // UIKit can change division activity after the last hinge callback without resizing.
      if !retryPending && hinge.needsRetry(active: divisions.contains { $0.active }) {
        retryPending = true
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.1) { [weak self] in
          guard let self else { return }
          self.retryPending = false
          self.view?.scheduleViewportUpdate()
        }
      }
      return Self.computeFold(
        bounds: view.bounds, divisions: divisions, hingeFolded: hinge.bent == true)
    }
    return Self.continuousFold()
  }

  static func sampleKeyboardHeight(of view: UIView) -> Float {
    if let host = view.superview, let kbMinY = openKeyboardMinY(in: host),
      host.bounds.maxY.isFinite, kbMinY < host.bounds.maxY
    {
      return Float(max(0, host.bounds.maxY - kbMinY))
    }
    return 0
  }

  static func keyboardGap(of view: UIView, height: Float) -> Float {
    guard let host = view.superview else { return 0 }
    return min(height, Float(max(0, host.bounds.maxY - view.frame.maxY)))
  }

  private static func sameRegions(_ a: ExactLayoutRegions, _ b: ExactLayoutRegions) -> Bool {
    guard a.present == b.present else { return false }
    if !a.present { return true }
    return a.edges.0 == b.edges.0 && a.edges.1 == b.edges.1 && a.edges.2 == b.edges.2
      && a.edges.3 == b.edges.3 && a.edges.4 == b.edges.4
  }

  private static func sameSegment(_ a: ExactSegmentRect, _ b: ExactSegmentRect) -> Bool {
    a.x == b.x && a.y == b.y && a.width == b.width && a.height == b.height
  }

  private static func sameFold(_ a: ExactViewportFold, _ b: ExactViewportFold) -> Bool {
    a.posture == b.posture && a.cols == b.cols && a.rows == b.rows
      && a.separating == b.separating && a.hinge_x == b.hinge_x && a.hinge_w == b.hinge_w
      && a.hinge_y == b.hinge_y && a.hinge_h == b.hinge_h && a.segment_count == b.segment_count
      && sameSegment(a.segments.0, b.segments.0) && sameSegment(a.segments.1, b.segments.1)
      && sameSegment(a.segments.2, b.segments.2) && sameSegment(a.segments.3, b.segments.3)
  }

  func sendSample(
    session: UnsafeMutableRawPointer,
    view: SessionView,
    size: CGSize,
    font: Float,
    insets: ExactSafeAreaInsets,
    changed: Bool
  ) -> Int32? {
    let regions = Self.sampleRegions(of: view)
    let fold = sampleFold(of: view)
    let kb = Self.sampleKeyboardHeight(of: view)
    let gap = Self.keyboardGap(of: view, height: kb)
    var sample = ExactViewportSample(
      width: Float(size.width),
      height: Float(size.height),
      font: font,
      safe_area: insets,
      regions: regions,
      keyboard_height: kb,
      fold: fold,
      preferences: viewportPreferences(view) | arrangementCapability(view) | splitPreference(view)
    )
    // Compare and publish the same native observations, including changes at fixed size.
    let unchanged =
      !changed
      && last.map {
        sample.preferences == $0.sample.preferences && kb == $0.sample.keyboard_height
          && gap == $0.keyboardGap && Self.sameRegions(regions, $0.sample.regions)
          && Self.sameFold(fold, $0.sample.fold)
      } == true
    let document = documentBands(view, matching: unchanged ? lastDocument : nil)
    guard !unchanged || document != nil else { return nil }
    let result: Int32
    if let document {
      result = document.withUnsafeBufferPointer { entries in
        exact_session_resize_placed_chain(session, &sample, gap, entries.baseAddress, entries.count)
      }
    } else {
      result = exact_session_resize_placed(session, &sample, gap)
    }
    if result >= 0 {
      lastDocument = document
      if kb != (last?.sample.keyboard_height ?? 0) || gap != (last?.keyboardGap ?? 0) {
        refreshOwnerKeyboards(view)
      }
      last = (sample, gap)
      if result > 0 {
        pendingSample = true
      } else if !pendingSample {
        displayed = (sample.fold, sample.width, sample.height)
      }
    }
    return result
  }

  private static func shouldAnimate(
    from previous: (fold: ExactViewportFold, width: Float, height: Float),
    to sample: ExactViewportSample
  ) -> Bool {
    guard abs(previous.width - sample.width) < 1 && abs(previous.height - sample.height) < 1 else {
      return false
    }
    return previous.fold.separating != sample.fold.separating
      || previous.fold.posture != sample.fold.posture
  }

  // Compare presented fold layouts on the same display size so coalesced updates
  // and repeated hinge samples cannot restart an animation, while display and
  // orientation transitions stay owned by UIKit.
  func present(_ sample: ExactViewportSample) -> Bool {
    let fold = sample.fold
    defer {
      displayed = (fold, sample.width, sample.height)
      pendingSample = false
    }
    guard let previous = displayed else { return false }
    return Self.shouldAnimate(from: previous, to: sample)
  }

  private static func isVisibleInWindow(_ view: UIView) -> Bool {
    guard view.window != nil else { return false }
    var cur: UIView? = view
    while let v = cur {
      if v.isHidden || v.alpha <= 0 { return false }
      cur = v.superview
    }
    return true
  }

  private func eligibleDuration(_ view: SessionView, enabled: Bool) -> TimeInterval? {
    guard enabled, Self.isVisibleInWindow(view), !UIAccessibility.isReduceMotionEnabled,
      #available(iOS 27.1, *)
    else { return nil }
    let duration = CATransaction.animationDuration()
    guard duration > 0, !CATransaction.disableActions() else { return nil }
    return duration
  }

  @available(iOS 27.1, *)
  private static func addSpring(
    _ layer: CALayer, keyPath: String, from value: Any, duration: TimeInterval,
    owned: [String: CAAnimation] = [:]
  ) -> (String, CAAnimation)? {
    let key = "exact.fold." + keyPath
    if let existing = layer.animation(forKey: key), owned[key] !== existing {
      return nil
    }
    let animation = CASpringAnimation(perceptualDuration: duration, bounce: 0)
    animation.keyPath = keyPath
    animation.fromValue = value
    animation.duration = animation.settlingDuration
    layer.add(animation, forKey: key)
    return layer.animation(forKey: key).map { (key, $0) }
  }

  private static func currentUIKitTransactionDelegate() -> AnyObject? {
    let probe = UIView(frame: .zero)
    probe.center = CGPoint(x: 1, y: 0)
    return probe.layer.animationKeys()?.compactMap {
      probe.layer.animation(forKey: $0)?.delegate
    }.first
  }

  @available(iOS 27.1, *)
  private static func scheduleComponent<T: Equatable>(
    _ layer: CALayer, keyPath: String, current: T, from: T, savedTarget: T?, savedFrom: T?,
    live: [String: CAAnimation], duration: TimeInterval, equal: (T, T) -> Bool = (==)
  ) -> (anims: [String: CAAnimation], from: T) {
    let key = "exact.fold." + keyPath
    if let savedTarget, let savedFrom, live.count == 1, let a = live[key],
      equal(current, savedTarget)
    {
      return ([key: a], savedFrom)
    }
    if !equal(from, current) {
      removeVerified(live.filter { $0.key != key }, from: layer)
      if let (k, a) = addSpring(
        layer, keyPath: keyPath, from: from, duration: duration, owned: live)
      {
        return ([k: a], from)
      }
      return ([:], from)
    }
    removeVerified(live, from: layer)
    return ([:], from)
  }

  @available(iOS 27.1, *)
  private static func scheduleHorizontalOnly(
    _ layer: CALayer, fromPosition: CGPoint, fromSize: CGSize,
    existing: ActiveFoldLayer?, paintRoot: ObjectIdentifier?, duration: TimeInterval,
    hasPos: Bool = true, hasSize: Bool = true
  ) -> ActiveFoldLayer? {
    let near: (CGFloat, CGFloat) -> Bool = { abs($0 - $1) <= 0.01 }
    let startX = hasPos ? fromPosition.x : layer.position.x
    let startW = hasSize ? fromSize.width : layer.bounds.size.width
    let pos = scheduleComponent(
      layer, keyPath: "position.x", current: layer.position.x, from: startX,
      savedTarget: existing?.position.x, savedFrom: existing?.fromPosition.x,
      live: existing.map { pruneLive($0.posAnims, on: layer) } ?? [:],
      duration: duration, equal: near)
    let size = scheduleComponent(
      layer, keyPath: "bounds.size.width", current: layer.bounds.size.width, from: startW,
      savedTarget: existing?.size.width, savedFrom: existing?.fromSize.width,
      live: existing.map { pruneLive($0.sizeAnims, on: layer) } ?? [:],
      duration: duration, equal: near)
    guard !pos.anims.isEmpty || !size.anims.isEmpty else { return nil }
    return ActiveFoldLayer(
      layer: layer, superlayer: layer.superlayer, paintRoot: paintRoot,
      position: layer.position, size: layer.bounds.size,
      fromPosition: CGPoint(x: pos.from, y: layer.position.y),
      fromSize: CGSize(width: size.from, height: layer.bounds.size.height),
      duration: duration, posAnims: pos.anims, sizeAnims: size.anims)
  }

  private static func pruneLive(
    _ anims: [String: CAAnimation], on layer: CALayer
  ) -> [String: CAAnimation] {
    anims.filter { layer.animation(forKey: $0.key) === $0.value }
  }

  private static func removeVerified(_ anims: [String: CAAnimation], from layer: CALayer) {
    for (k, a) in anims where layer.animation(forKey: k) === a {
      layer.removeAnimation(forKey: k)
    }
  }

  func instantFrame(_ id: UInt32, _ object: UIView, _ target: UIView) -> Bool {
    guard let replaced = animatingReplaced else { return false }
    return object.superview !== target || replaced.contains(id)
  }

  func recordViewFrame(_ id: UInt32, _ view: UIView, _ apply: () -> Void) {
    guard animatingReplaced != nil else { return apply() }
    let layer = view.layer
    var before: [String: CAAnimation] = [:]
    for k in layer.animationKeys() ?? [] {
      if let a = layer.animation(forKey: k) { before[k] = a }
    }
    apply()
    guard let txDelegate = activeTxDelegate else { return }
    var posAnims: [String: CAAnimation] = [:]
    var sizeAnims: [String: CAAnimation] = [:]
    for k in layer.animationKeys() ?? [] {
      guard let a = layer.animation(forKey: k), before[k] !== a,
        let del = a.delegate, (del as AnyObject) === txDelegate
      else { continue }
      switch (a as? CAPropertyAnimation)?.keyPath {
      case "position": posAnims[k] = a
      case "bounds.size", "bounds": sizeAnims[k] = a
      default: break
      }
    }
    if !posAnims.isEmpty || !sizeAnims.isEmpty {
      let lid = ObjectIdentifier(layer)
      if var prev = framedViews[lid], prev.node == id {
        prev.posAnims.merge(posAnims) { _, new in new }
        prev.sizeAnims.merge(sizeAnims) { _, new in new }
        framedViews[lid] = prev
      } else {
        framedViews[lid] = (id, layer, posAnims, sizeAnims)
      }
    }
  }

  func syncVerticalDrag(
    recognizer: AnyObject, node: UInt32, view: UIView?, active: Bool, paint: CALayer?
  ) {
    let key = ObjectIdentifier(recognizer)
    if active, let view {
      verticalDragHolds[key] = VerticalDragHold(view: view, node: node)
      cancelFoldAnimations(on: view.layer, verticalOnly: true)
      if let paint, paint !== view.layer {
        cancelFoldAnimations(on: paint, verticalOnly: true)
      }
    } else {
      verticalDragHolds.removeValue(forKey: key)
    }
  }

  private func isVerticallyHeld(node: UInt32, view: UIView?) -> Bool {
    guard let view else { return false }
    return verticalDragHolds.values.contains { $0.node == node && $0.view === view }
  }

  private func cancelTrackedLayer(_ layer: CALayer, verticalOnly: Bool) {
    let key = ObjectIdentifier(layer)
    guard var entry = activeTargets[key] else { return }
    entry.posAnims = Self.pruneLive(entry.posAnims, on: layer)
    entry.sizeAnims = Self.pruneLive(entry.sizeAnims, on: layer)
    let hasPos = !entry.posAnims.isEmpty
    let hasSize = !entry.sizeAnims.isEmpty
    guard hasPos || hasSize else {
      activeTargets.removeValue(forKey: key)
      return
    }
    guard verticalOnly, #available(iOS 27.1, *), !UIAccessibility.isReduceMotionEnabled else {
      activeTargets.removeValue(forKey: key)
      Self.removeVerified(entry.posAnims, from: layer)
      Self.removeVerified(entry.sizeAnims, from: layer)
      return
    }
    let pres = layer.presentation()
    let curX = pres?.position.x ?? entry.fromPosition.x
    let curW = pres?.bounds.size.width ?? entry.fromSize.width
    activeTargets[key] = Self.scheduleHorizontalOnly(
      layer, fromPosition: CGPoint(x: curX, y: layer.position.y),
      fromSize: CGSize(width: curW, height: layer.bounds.size.height),
      existing: entry, paintRoot: entry.paintRoot, duration: entry.duration,
      hasPos: hasPos, hasSize: hasSize)
  }

  func cancelFoldAnimations(on layer: CALayer, verticalOnly: Bool) {
    let rootKey = ObjectIdentifier(layer)
    cancelTrackedLayer(layer, verticalOnly: verticalOnly)
    for sub in layer.sublayers ?? []
    where activeTargets[ObjectIdentifier(sub)]?.paintRoot == rootKey {
      cancelTrackedLayer(sub, verticalOnly: verticalOnly)
    }
  }

  func cancelPaintTree(_ layer: CALayer) {
    cancelFoldAnimations(on: layer, verticalOnly: false)
  }

  private func reconcileActiveTargets() {
    guard !activeTargets.isEmpty else { return }
    let reduceMotion = UIAccessibility.isReduceMotionEnabled
    var next: [ObjectIdentifier: ActiveFoldLayer] = [:]
    for (key, var target) in activeTargets {
      guard let layer = target.layer else { continue }
      target.posAnims = Self.pruneLive(target.posAnims, on: layer)
      target.sizeAnims = Self.pruneLive(target.sizeAnims, on: layer)
      if reduceMotion || layer.superlayer !== target.superlayer {
        Self.removeVerified(target.posAnims, from: layer)
        Self.removeVerified(target.sizeAnims, from: layer)
        continue
      }
      let posChanged =
        target.posAnims.keys.count == 1 && target.posAnims["exact.fold.position.x"] != nil
        ? layer.position.x != target.position.x : layer.position != target.position
      if posChanged {
        Self.removeVerified(target.posAnims, from: layer)
        target.posAnims.removeAll()
      }
      let sizeChanged =
        target.sizeAnims.keys.count == 1 && target.sizeAnims["exact.fold.bounds.size.width"] != nil
        ? layer.bounds.size.width != target.size.width : layer.bounds.size != target.size
      if sizeChanged {
        Self.removeVerified(target.sizeAnims, from: layer)
        target.sizeAnims.removeAll()
      }
      if !target.posAnims.isEmpty || !target.sizeAnims.isEmpty { next[key] = target }
    }
    activeTargets = next
  }

  // Capture pre-mutation layer geometry before update(id) overwrites model values.
  // Sample presentation() only while interrupting an active fold spring so the first
  // transition animates from the old model value even before a render-server commit.
  func capturePaint(
    for view: SessionView, enabled: Bool, views: [UInt32: UIView] = [:],
    layers: [UInt32: CALayer], sample: ExactViewportSample? = nil
  ) {
    capturedPaint.removeAll(keepingCapacity: false)
    guard let previous = displayed, let sample = sample ?? last?.sample,
      Self.shouldAnimate(from: previous, to: sample),
      eligibleDuration(view, enabled: enabled) != nil
    else { return }
    func record(_ node: UInt32, _ layer: CALayer) {
      let id = ObjectIdentifier(layer)
      let owned = activeTargets[id]
      let hasPos = owned.map { !Self.pruneLive($0.posAnims, on: layer).isEmpty } ?? false
      let hasSize = owned.map { !Self.pruneLive($0.sizeAnims, on: layer).isEmpty } ?? false
      let position =
        (hasPos ? (layer.presentation()?.position ?? owned?.fromPosition) : nil) ?? layer.position
      let size =
        (hasSize ? (layer.presentation()?.bounds.size ?? owned?.fromSize) : nil)
        ?? layer.bounds.size
      capturedPaint[id] = (node, position, size, layer.superlayer)
    }
    for (id, sub) in views { record(id, sub.layer) }
    for (id, paint) in layers {
      record(id, paint)
      paint.sublayers?.forEach { record(id, $0) }
    }
  }

  func applyLayout(
    _ view: SessionView, enabled: Bool, sample: ExactViewportSample? = nil,
    replaced: Set<UInt32> = [], layout: () -> Void,
    viewForNode: (UInt32) -> UIView? = { _ in nil },
    heightPolicy: (UInt32) -> Bool = { _ in false },
    paintLayers: () -> [(node: UInt32, layer: CALayer)]
  ) {
    defer { capturedPaint.removeAll(keepingCapacity: false) }
    verticalDragHolds = verticalDragHolds.filter { $0.value.view != nil }
    guard let sample = sample ?? last?.sample, present(sample),
      let duration = eligibleDuration(view, enabled: enabled), #available(iOS 27.1, *)
    else {
      layout()
      reconcileActiveTargets()
      return
    }

    let captured = capturedPaint
    animatingReplaced = replaced
    framedViews.removeAll(keepingCapacity: true)
    defer {
      animatingReplaced = nil
      framedViews.removeAll(keepingCapacity: false)
    }
    func horizontalOnly(_ node: UInt32) -> Bool {
      heightPolicy(node) || isVerticallyHeld(node: node, view: viewForNode(node))
    }
    func schedulePaint(
      _ node: UInt32, _ layer: CALayer, paintRoot: ObjectIdentifier?, horiz: Bool
    ) -> Bool {
      let id = ObjectIdentifier(layer)
      guard let before = captured[id], before.node == node,
        layer.superlayer === before.superlayer
      else {
        cancelTrackedLayer(layer, verticalOnly: false)
        return false
      }
      let existing = activeTargets[id]
      if horiz {
        activeTargets[id] = Self.scheduleHorizontalOnly(
          layer, fromPosition: before.position, fromSize: before.size,
          existing: existing, paintRoot: paintRoot, duration: duration)
        return true
      }
      let pos = Self.scheduleComponent(
        layer, keyPath: "position", current: layer.position, from: before.position,
        savedTarget: existing?.position, savedFrom: existing?.fromPosition,
        live: existing.map { Self.pruneLive($0.posAnims, on: layer) } ?? [:], duration: duration)
      let size = Self.scheduleComponent(
        layer, keyPath: "bounds.size", current: layer.bounds.size, from: before.size,
        savedTarget: existing?.size, savedFrom: existing?.fromSize,
        live: existing.map { Self.pruneLive($0.sizeAnims, on: layer) } ?? [:], duration: duration)
      if !pos.anims.isEmpty || !size.anims.isEmpty {
        activeTargets[id] = ActiveFoldLayer(
          layer: layer, superlayer: layer.superlayer, paintRoot: paintRoot,
          position: layer.position, size: layer.bounds.size, fromPosition: pos.from,
          fromSize: size.from, duration: duration, posAnims: pos.anims, sizeAnims: size.anims)
      } else {
        activeTargets.removeValue(forKey: id)
      }
      return true
    }
    var ranAnimated = false
    animateFoldLayout(
      duration: duration,
      {
        guard let tx = Self.currentUIKitTransactionDelegate() else {
          UIView.performWithoutAnimation(layout)
          return
        }
        ranAnimated = true
        self.activeTxDelegate = tx
        defer { self.activeTxDelegate = nil }
        layout()
      }
    ) {
      guard ranAnimated else { return }
      for (id, framed) in framedViews {
        guard !replaced.contains(framed.node),
          let before = captured[id], before.node == framed.node,
          framed.layer.superlayer === before.superlayer
        else { continue }
        let existing =
          activeTargets[id].flatMap { $0.superlayer === framed.layer.superlayer ? $0 : nil }
        if horizontalOnly(framed.node) {
          Self.removeVerified(framed.posAnims, from: framed.layer)
          Self.removeVerified(framed.sizeAnims, from: framed.layer)
          activeTargets[id] = Self.scheduleHorizontalOnly(
            framed.layer, fromPosition: before.position, fromSize: before.size,
            existing: existing, paintRoot: nil, duration: duration)
          continue
        }
        let livePos = existing.map { Self.pruneLive($0.posAnims, on: framed.layer) } ?? [:]
        let liveSize = existing.map { Self.pruneLive($0.sizeAnims, on: framed.layer) } ?? [:]
        var posAnims = framed.posAnims
        var sizeAnims = framed.sizeAnims
        var fromPosition = before.position
        var fromSize = before.size
        if let ex = existing {
          if !posAnims.isEmpty {
            posAnims = livePos.merging(posAnims) { _, new in new }
          } else if framed.layer.position == ex.position {
            posAnims = livePos
            fromPosition = ex.fromPosition
          } else {
            Self.removeVerified(livePos, from: framed.layer)
          }
          if !sizeAnims.isEmpty {
            sizeAnims = liveSize.merging(sizeAnims) { _, new in new }
          } else if framed.layer.bounds.size == ex.size {
            sizeAnims = liveSize
            fromSize = ex.fromSize
          } else {
            Self.removeVerified(liveSize, from: framed.layer)
          }
        }
        if !posAnims.isEmpty || !sizeAnims.isEmpty {
          activeTargets[id] = ActiveFoldLayer(
            layer: framed.layer, superlayer: framed.layer.superlayer, paintRoot: nil,
            position: framed.layer.position, size: framed.layer.bounds.size,
            fromPosition: fromPosition, fromSize: fromSize, duration: duration,
            posAnims: posAnims, sizeAnims: sizeAnims)
        } else {
          activeTargets.removeValue(forKey: id)
        }
      }
      for (node, paint) in paintLayers() {
        let rootId = ObjectIdentifier(paint)
        let horiz = horizontalOnly(node)
        guard schedulePaint(node, paint, paintRoot: nil, horiz: horiz) else {
          cancelPaintTree(paint)
          continue
        }
        for sub in paint.sublayers ?? [] {
          _ = schedulePaint(node, sub, paintRoot: rootId, horiz: horiz)
        }
      }
    }
    reconcileActiveTargets()
  }

  static func columnFrames(
    session: UnsafeMutableRawPointer?,
    activeCols: [UInt32],
    height: CGFloat
  ) -> [CGRect] {
    guard let session, !activeCols.isEmpty else { return [] }
    var buffer = [ExactColumnRect](repeating: ExactColumnRect(), count: 4)
    let count = buffer.withUnsafeMutableBufferPointer { ptr in
      exact_session_column_rects(session, ptr.baseAddress, ptr.count)
    }
    guard count >= activeCols.count else { return [] }
    var byColumn: [UInt32: CGRect] = [:]
    for row in buffer.prefix(count) where row.visible {
      byColumn[row.column] = CGRect(
        x: CGFloat(row.x_px), y: 0, width: CGFloat(row.width_px), height: height
      )
    }
    let frames = activeCols.compactMap { byColumn[$0] }
    return frames.count == activeCols.count ? frames : []
  }
}

@inline(__always) private func refreshOwnerKeyboards<T: UIView>(_: T) {}

// Products with no preference reads omit the observers and UIKit queries.
@inline(__always) private func viewportPreferences<T: UIView>(_: T) -> UInt32 { 0 }
@inline(__always) private func watchDocumentEdge<T: UIView>(_: T) -> (() -> Void)? { nil }

@inline(__always) private func observeViewportPreferences<T: UIView>(_: T, active: Bool) {}

@inline(__always) private func splitPreference<T: UIView>(_: T) -> UInt32 { 0 }

@inline(__always) private func arrangementCapability<T: UIView>(_: T) -> UInt32 { 0 }

@inline(__always)
private func documentBands<T: UIView>(_ view: T, matching previous: [ExactNativeBand]?)
  -> [ExactNativeBand]?
{ nil }

@available(iOS 27.1, *)
@MainActor
private func animateFoldLayout(
  duration: TimeInterval, _ layout: () -> Void, paint: () -> Void = {}
) {
  // Assign frames inside one interruptible UIKit spring so configured controls
  // animate their titles, images and backgrounds together with their bounds.
  let previous = UIView.areAnimationsEnabled
  UIView.setAnimationsEnabled(true)
  defer { UIView.setAnimationsEnabled(previous) }
  UIView.animate(
    springDuration: duration,
    options: [.beginFromCurrentState, .allowUserInteraction],
    animations: layout)
  paint()
}
