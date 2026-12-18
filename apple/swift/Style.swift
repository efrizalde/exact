import UIKit

private let disabledLayerActions: [String: CAAction] = Dictionary(
  uniqueKeysWithValues: [
    "position", "bounds", "frame", "contents", "contentsScale", "backgroundColor", "borderColor",
    "borderWidth", "cornerRadius", "cornerCurve", "maskedCorners", "opacity", "hidden", "zPosition",
    "sublayers", "mask", "transform", "path", "fillColor", "strokeColor", "lineWidth",
    "shadowPath", "shadowColor", "shadowOpacity", "shadowRadius", "shadowOffset", "onOrderIn",
    "onOrderOut",
  ].map { ($0, NSNull()) })

func suppressLayerActions(_ layer: CALayer) {
  if layer.actions == nil { layer.actions = disabledLayerActions }
}

final class SceneScroll: SceneScrollBase {
  weak var host: SessionView?
  var hasClipMask = false
  var topPaintRank: CGFloat = 0
  var hasFocusableChildren = false
  override var bounds: CGRect {
    didSet {
      if hasClipMask || bounds.size != oldValue.size { host?.clip(UInt32(tag), self) }
      if bounds.origin != oldValue.origin, let host { notifyScrollRebalanceImages(host) }
    }
  }
  override func layoutSubviews() {
    super.layoutSubviews()
    if hasClipMask { host?.clip(UInt32(tag), self) }
  }
  // A pop can place UIKit's edge below the retained rows. Move only scene layers,
  // keeping their order, including backgrounds on wrappers without a view.
  func lowerBarContent() {
    guard let host, let snapshot = host.snapshot, let stack = layer.sublayers else { return }
    var pending = snapshot.children(UInt32(tag))
    var content = Set<CALayer>()
    while let id = pending.popLast() {
      content.formUnion(outerShadowLayers(host, id))
      if let backing = host.layers[id] { content.insert(backing) }
      if let view = host.views[id] {
        content.insert(view.layer)
      } else {
        pending += snapshot.children(id)
      }
    }
    if stack.prefix(while: content.contains).count == content.count { return }
    for item in stack.reversed() where content.contains(item) {
      layer.insertSublayer(item, at: 0)
    }
  }
  override func hitTest(_ point: CGPoint, with event: UIEvent?) -> UIView? {
    sceneHit(self, point, event)
  }
  override var preferredFocusEnvironments: [any UIFocusEnvironment] {
    if #available(iOS 15.0, *), window?.windowScene?.focusSystem?.focusedItem == nil { return [] }
    return hasFocusableChildren ? super.preferredFocusEnvironments : []
  }
  override func focusItems(in rect: CGRect) -> [any UIFocusItem] {
    guard hasFocusableChildren else { return [] }
    if #available(iOS 15.0, *), window?.windowScene?.focusSystem?.focusedItem == nil { return [] }
    return super.focusItems(in: rect)
  }
}
final class SceneControl: SceneControlBase {
  override func traitCollectionDidChange(_ previous: UITraitCollection?) {
    super.traitCollectionDidChange(previous)
    refreshGradient(self as UIView)
  }
  var slop = UIEdgeInsets.zero
  override func hitTest(_ point: CGPoint, with event: UIEvent?) -> UIView? {
    sceneHit(self, point, event)
  }
  override func point(inside point: CGPoint, with event: UIEvent?) -> Bool {
    bounds.inset(by: slop).contains(point)
  }
}
class SceneBox: UIView {
  override func traitCollectionDidChange(_ previous: UITraitCollection?) {
    super.traitCollectionDidChange(previous)
    refreshGradient(self as UIView)
    refreshScopedPaint(after: previous)
  }
  weak var host: SessionView?
  override func hitTest(_ point: CGPoint, with event: UIEvent?) -> UIView? {
    sceneHit(self, point, event)
  }
}
@MainActor
private func sceneHitChild(
  _ view: UIView, _ child: UIView, _ point: CGPoint, _ event: UIEvent?,
  _ scrollSurface: inout UIView?
) -> UIView? {
  let p = child.convert(point, from: view)
  guard
    let hit =
      child is SceneControl || child is SessionView || (child.tag != 0 && !(child is UIScrollView))
      ? sceneHit(child, p, event) : child.hitTest(p, with: event)
  else { return nil }
  #if VISUAL_STYLE
    guard cssCanReceive(hit) else { return nil }
  #endif
  let panSurface = (event?.type ?? .touches) == .touches && isSceneScrollSurface(hit)
  if panSurface && resolvingLocalDrop(hit) { return hit }
  if (!panSurface && scrollSurface == nil)
    || sequence(first: hit, next: \.superview).prefix(while: { $0 !== view }).contains(where: {
      $0 is UIControl
    })
  {
    return hit
  }
  if panSurface {
    // Keep the front scroll surface for a pan when no control takes the hit.
    scrollSurface = scrollSurface ?? hit
  }
  return nil
}
@MainActor
func sceneHit(_ view: UIView, _ point: CGPoint, _ event: UIEvent?) -> UIView? {
  #if VISUAL_STYLE
    guard cssCanTraverse(view) else { return nil }
  #else
    guard view.isUserInteractionEnabled, !view.isHidden, view.alpha > 0.01 else { return nil }
  #endif
  let inside = view.point(inside: point, with: event)
  if !inside && view.clipsToBounds { return nil }
  let mask = view.layer.mask as? CAShapeLayer
  let clipped =
    mask.flatMap { m in m.path.map { !$0.contains(view.layer.convert(point, to: m)) } } ?? false
  var scrollSurface: UIView?
  if !clipped {
    let subviews = view.subviews
    if subviews.count > 1 && subviews.contains(where: { $0.layer.zPosition != 0 }) {
      let ordered = subviews.enumerated().sorted { a, b in
        let (za, zb) = (a.element.layer.zPosition, b.element.layer.zPosition)
        return za == zb ? a.offset > b.offset : za > zb
      }
      for entry in ordered {
        if let hit = sceneHitChild(view, entry.element, point, event, &scrollSurface) { return hit }
      }
    } else {
      for child in subviews.reversed() {
        if let hit = sceneHitChild(view, child, point, event, &scrollSurface) { return hit }
      }
    }
  }
  if let scrollSurface { return scrollSurface }
  if let drop = localDropHit(view, clipped: clipped) { return inside && drop ? view : nil }
  #if HOVER
    if let hover = view.gestureRecognizers?.first(where: { $0 is SceneHover }) as? SceneHover,
      let host = hover.host, let node = host.snapshot?.node(UInt32(clamping: view.tag))
    {
      if event?.type == .hover {
        #if VISUAL_STYLE
          return inside && cssCanReceive(view) ? view : nil
        #else
          return inside ? view : nil
        #endif
      }
      if view is SceneBox || view is UILabel,
        !(inside && !clipped && hasMenuInteraction(view)),
        node.flags & (SceneFlag.pressable | SceneFlag.editable | SceneFlag.stickyTopHeader) == 0
          && !hasGestureBridge(view)
      {
        return nil
      }
    }
  #endif
  if isInlineLabel(view) { return nil }
  if let box = view as? SceneBox, let host = box.host,
    let n = host.snapshot?.node(UInt32(box.tag)),
    !(inside && !clipped && hasMenuInteraction(view)),
    n.flags & (SceneFlag.pressable | SceneFlag.editable | SceneFlag.stickyTopHeader) == 0
      && !hasGestureBridge(box)
  {
    return nil
  }
  #if VISUAL_STYLE
    return inside && cssCanReceive(view) ? view : nil
  #else
    return inside ? view : nil
  #endif
}
@MainActor func needsFullscreenBackdrop(_ host: SessionView, _ id: UInt32) -> Bool {
  guard let paint: ExactScenePaint = host.snapshot?.row(id, .paint) else { return true }
  return paint.background_light & 255 != 255 || paint.background_dark & 255 != 255
}

extension SessionView {
  #if HOVER
    func acceptsPointerInput(_ view: UIView, _ node: ExactSceneNode) -> Bool {
      if isNonInteractiveTextView(view) {
        return node.flags & SceneFlag.nativeHover != 0
      }
      #if FIELD
        if view is UITextField { return node.flags & SceneFlag.editable != 0 }
      #endif
      return true
    }
  #endif
  func packedColour(_ light: UInt32, _ dark: UInt32, in traits: UITraitCollection? = nil) -> UIColor
  {
    let n = (traits ?? traitCollection).userInterfaceStyle == .dark ? dark : light
    return UIColor(
      red: CGFloat(n >> 24 & 255) / 255, green: CGFloat(n >> 16 & 255) / 255,
      blue: CGFloat(n >> 8 & 255) / 255, alpha: CGFloat(n & 255) / 255)
  }
  private func applyNativeCornerClip(_ scroll: SceneScroll, _ layer: CALayer) -> Bool {
    guard layer.mask == nil, layer.cornerRadius > 0 else { return false }
    if scroll.layer.mask != nil { scroll.layer.mask = nil }
    scroll.hasClipMask = false
    if scroll.layer.cornerRadius != layer.cornerRadius {
      scroll.layer.cornerRadius = layer.cornerRadius
    }
    if scroll.layer.cornerCurve != layer.cornerCurve {
      scroll.layer.cornerCurve = layer.cornerCurve
    }
    if scroll.layer.maskedCorners != layer.maskedCorners {
      scroll.layer.maskedCorners = layer.maskedCorners
    }
    return true
  }
  func paintBounds(_ id: UInt32, _ view: UIView) -> CGRect {
    // Boxes and controls get their style before their new bounds. Use the size
    // from the same publication as the clip and paint, even on first mount.
    var bounds = view.bounds
    if view is SceneBox || view is SceneControl, let node = snapshot?.node(id) {
      bounds.size = node.frame.size
    }
    return bounds
  }

  #if NAV_CHROME && VIEWPORT && SCROLL
    // Compare scene coordinates before pixel snapping. Style can run before
    // placement, and a change in title height can leave native bounds unchanged.
    private func fullListClip(_ id: UInt32, _ clip: ExactSceneClipRect) -> Bool {
      guard clip.x == 0, clip.y == 0, let size = snapshot?.node(id)?.frame.size else {
        return false
      }
      return CGFloat(clip.width) == size.width && CGFloat(clip.height) == size.height
    }

    // UIKit drives both title sizes from the list under the bar. Extend only
    // at aligned safe edges so the adjusted inset keeps the rows in place.
    func titleBacking(_ id: UInt32, _ parent: UIView, _ rect: CGRect) -> CGRect {
      guard rect.minY > 0, parent is SceneContent, let route = UInt32(exactly: parent.tag),
        let row = chrome(route), row.large == 1, row.scroll == id, row.bar != 2, row.mode != 2,
        !viewportCover, rect.minY == parent.safeAreaInsets.top,
        let clip: ExactSceneClipRect = snapshot?.row(id, .cliprect),
        fullListClip(id, clip)
      else { return rect }
      if (parent.next as? UIViewController)?.inPresentedSheet == true { return rect }
      if (snapshot?.row(id, .scrollpolicy) as ExactSceneScrollPolicy?) != nil { return rect }
      if let paint: ExactScenePaint = snapshot?.row(id, .paint), hasCornerRadii(paint) {
        return rect
      }
      let bottom = parent.bounds.height
      // At 3x, adding the snapped origin and height can round differently
      // from subtracting the safe inset, even at the same physical pixel.
      let safeBottom = bottom - parent.safeAreaInsets.bottom
      let edge = abs(rect.maxY - safeBottom) <= bottom.ulp ? bottom : rect.maxY
      return CGRect(x: rect.minX, y: 0, width: rect.width, height: edge)
    }

    // The choice of a navigation list and its clip can change with no layout delta.
    func addTitleFrames(_ revision: Revision, _ frames: inout [UInt32]) {
      func candidate(_ id: UInt32) {
        guard let list = views[id] as? SceneScroll, let parent = list.superview as? SceneContent,
          let route = UInt32(exactly: parent.tag), let row = chrome(route),
          row.large == 1, row.scroll == id
        else { return }
        frames.append(id)
      }
      for row in revision.chrome {
        let old = chrome(row.node)
        if old?.large == row.large && old?.bar == row.bar && old?.mode == row.mode
          && old?.scroll == row.scroll
        {
          continue
        }
        if let old, old.large == 1, old.scroll != 0 { frames.append(old.scroll) }
        if row.large == 1 && row.scroll != 0 { frames.append(row.scroll) }
      }
      for row in revision.clips { candidate(row.node) }
      for row in revision.paints { candidate(row.node) }
      for row in revision.scroll_policies { candidate(row.node) }
      for row in revision.removals {
        let id = UInt32(truncatingIfNeeded: row.key)
        if row.table == SceneTable.chrome.rawValue {
          if let old = chrome(id), old.large == 1, old.scroll != 0 { frames.append(old.scroll) }
        } else if row.table == SceneTable.cliprect.rawValue
          || row.table == SceneTable.paint.rawValue
          || row.table == SceneTable.scrollpolicy.rawValue
        {
          candidate(id)
        }
      }
    }
  #endif

  func clip(_ id: UInt32, _ view: UIView) {
    let (r, scroll): (ExactSceneClipRect?, SceneScroll?) = (
      snapshot?.row(id, .cliprect), view as? SceneScroll
    )
    if let scroll, scroll.clipsToBounds != (r != nil) { scroll.clipsToBounds = r != nil }
    func clearClip() {
      if view.layer.mask != nil { view.layer.mask = nil }
      if view.layer.cornerRadius != 0 { view.layer.cornerRadius = 0 }
      scroll?.hasClipMask = false
    }
    guard let r else {
      if !isVideoViewHook(self, view) { clearClip() }
      return
    }
    let painted: ExactScenePaint? = snapshot?.row(id, .paint)
    let rounded = painted.map { hasCornerRadii($0) } ?? false
    #if NAV_CHROME && VIEWPORT && SCROLL
      if !rounded, scroll?.superview is SceneContent, fullListClip(id, r) {
        return clearClip()
      }
    #endif
    #if BOX_PAINT
      if let scroll,
        scroll.clipsToBounds && r.x == 0 && r.y == 0
          && CGFloat(r.width) == stripClipWidth(view, view.bounds.width)
          && CGFloat(r.height) == view.bounds.height
      {
        if !rounded { return clearClip() }
        if let layer = layers[id], applyNativeCornerClip(scroll, layer) { return }
      }
    #endif
    let mask = (view.layer.mask as? CAShapeLayer) ?? CAShapeLayer()
    suppressLayerActions(mask)
    let bounds = paintBounds(id, view)
    (mask.frame, mask.path) = (
      bounds,
      CGPath(
        rect: CGRect(
          x: CGFloat(r.x), y: CGFloat(r.y), width: CGFloat(r.width), height: CGFloat(r.height)),
        transform: nil)
    )
    if rounded, let p = painted {
      mask.path = roundedClipPath(p, in: r, size: bounds.size)
    }
    if view.layer.cornerRadius != 0 { view.layer.cornerRadius = 0 }
    if view.layer.mask !== mask { view.layer.mask = mask }
    scroll?.hasClipMask = true
  }
  private func hasCornerRadii(_ p: ExactScenePaint) -> Bool {
    p.top_left_x > 0 || p.top_left_y > 0 || p.top_right_x > 0 || p.top_right_y > 0
      || p.bottom_right_x > 0 || p.bottom_right_y > 0 || p.bottom_left_x > 0
      || p.bottom_left_y > 0
  }
  private func roundedClipPath(_ p: ExactScenePaint, in r: ExactSceneClipRect, size: CGSize)
    -> CGPath
  {
    let radii = paintRadii(p)
    let scale = radiusScale(radii, size.width, size.height)
    let inner = insetRadii(radii, p, scale)
    return roundedBoxPath(CGFloat(r.x), CGFloat(r.y), CGFloat(r.width), CGFloat(r.height), inner)
  }
  private func clipBoxCorners(_ id: UInt32, _ layer: CALayer?, fallbackRadius: CGFloat = 0) {
    guard let view = views[id], view is SceneBox || view is SceneScroll else { return }
    guard let r: ExactSceneClipRect = snapshot?.row(id, .cliprect) else {
      if view.layer.cornerRadius != fallbackRadius { view.layer.cornerRadius = fallbackRadius }
      return
    }
    if let scroll = view as? SceneScroll, scroll.clipsToBounds, let layer,
      r.x == 0 && r.y == 0 && CGFloat(r.width) == view.bounds.width
        && CGFloat(r.height) == view.bounds.height,
      applyNativeCornerClip(scroll, layer)
    {
      return
    }
    clip(id, view)
  }
  func labelInk(_ ink: ExactSceneTextColour?) -> UIColor {
    guard let ink else { return .label }
    let k = (UInt64(ink.light) << 32) | UInt64(ink.dark)
    if let held = inkCache[k] { return held }
    #if COLOUR_SCOPES
      let c = packedControlColour(ink.light, ink.dark)
    #else
      let c = packedColour(ink.light, ink.dark)
    #endif
    if inkCache.count == 64 { inkCache.removeAll(keepingCapacity: true) }
    inkCache[k] = c
    return c
  }
  // UIKit samples the front content at zero for its scroll edges. Positive
  // depths cover the edge, and moving the entire stack below zero changes
  // its material. Translate each scroll's ranks by the highest positive one.
  func preparePaintOrder(_ snapshot: Snapshot, changed: Set<Int64>?) -> Set<Int64> {
    var stacked = Set<Int64>()
    if #available(iOS 26.0, *) {
      if let changed {
        for id in changed where id >= 0 {
          if let scroll = views[UInt32(id)] as? SceneScroll, scroll.topPaintRank != 0 {
            // Reset all siblings even when the last positioned child left.
            stacked.insert(id)
            scroll.topPaintRank = 0
          }
        }
      } else {
        for case let scroll as SceneScroll in views.values { scroll.topPaintRank = 0 }
      }
    }
    for id in paintOrderNodes {
      var at = snapshot.parent(id)
      while at >= 0 && views[UInt32(at)] == nil { at = snapshot.parent(UInt32(at)) }
      if let changed, !changed.contains(at) { continue }
      stacked.insert(at >= 0 ? at : -1)
      if #available(iOS 26.0, *), at >= 0, let scroll = views[UInt32(at)] as? SceneScroll,
        let order: ExactScenePaintOrder = snapshot.row(id, .paintorder)
      {
        scroll.topPaintRank = max(scroll.topPaintRank, CGFloat(order.rank))
      }
    }
    return stacked
  }

  // A transparent positioned wrapper can share its parent's UIKit container.
  // Follow only the same viewless chain as placement. Its first rank applies
  // to an unranked child. A mounted parent starts a new sibling list.
  func mountedRank(_ id: UInt32, _ snapshot: Snapshot) -> CGFloat {
    guard !paintOrderNodes.isEmpty else { return 0 }
    var node = id
    var rank: CGFloat?
    while true {
      if rank == nil, paintOrderNodes.contains(node) {
        rank = CGFloat((snapshot.row(node, .paintorder) as ExactScenePaintOrder?)?.rank ?? 0)
      }
      guard let parent = UInt32(exactly: snapshot.parent(node)) else { return rank ?? 0 }
      if let owner = views[parent] {
        let z = rank ?? 0
        guard let scroll = owner as? SceneScroll else { return z }
        return z - scroll.topPaintRank
      }
      node = parent
    }
  }

  @discardableResult
  func applyPaintOrder(_ id: UInt32, _ snapshot: Snapshot) -> CGFloat {
    let z = mountedRank(id, snapshot)
    #if NAVIGATION
      if let navView = navigation[id]?.view, navView.layer.zPosition != z {
        navView.layer.zPosition = z
      }
    #endif
    if let view = views[id], view.layer.zPosition != z { view.layer.zPosition = z }
    if let layer = layers[id], layer.zPosition != z { layer.zPosition = z }
    return z
  }

  private func removePaintLayer(_ id: UInt32) {
    guard let layer = layers.removeValue(forKey: id) else { return }
    paintCache.removeValue(forKey: ObjectIdentifier(layer))
    detachBackgroundPaint(self, id)
    poolRemovedLayer(layer)
  }
  func style(_ id: UInt32) {
    guard let snapshot = snapshot, let n = snapshot.node(id) else { return }
    defer { paintGroupedLines(self, id) }
    defer { paintFitSheet(self, id) }
    defer { paintInspectorSheet(self, id) }
    defer { syncGradient(self, id, snapshot) }
    defer { boxShadowFaceHook(self, id) }
    let z = applyPaintOrder(id, snapshot)
    if let view = views[id] {
      if !(view is UILabel) { clip(id, view) }
      if let control = view as? SceneControl {
        control.slop =
          (snapshot.row(id, .slop) as ExactSceneSlop?).map {
            UIEdgeInsets(
              top: -CGFloat($0.top), left: -CGFloat($0.left), bottom: -CGFloat($0.bottom),
              right: -CGFloat($0.right))
          } ?? .zero
      }
      applySelectableParagraph(self, id, view)
      if let label = view as? UILabel, !paragraphOwner(self, id) {
        let color = labelInk(snapshot.row(id, .textcolour))
        if label.textColor != color { label.textColor = color }
      }
    }
    let clearDirectBackground = {
      if let view = self.views[id], view is SceneBox || view is UILabel {
        if view.layer.backgroundColor != nil { view.layer.backgroundColor = nil }
        if view is UILabel {
          if view.layer.cornerRadius != 0 { view.layer.cornerRadius = 0 }
          if view.layer.masksToBounds { view.layer.masksToBounds = false }
        }
      }
    }
    guard var p: ExactScenePaint = snapshot.row(id, .paint) else {
      clearAccent(self, id)
      clearDirectBackground()
      removePaintLayer(id)
      #if IMAGES
        (views[id] as? SceneImageView)?.clipCorners(from: nil)
      #endif
      clipVideoCornersHook(self, id, nil)
      clipNativeViewCornersHook(self, id, nil)
      clipMaterialCornersHook(self, id, nil)
      clipBoxCorners(id, nil)
      return
    }
    adjustInspectorPaint(self, id, &p)
    dimAccent(self, id, &p)
    adjustSidebarPaint(self, id, &p)
    #if COLOUR_SCOPES
      let solidDirect = p.background_light == p.background_dark
    #else
      let solidDirect = true
    #endif
    if solidDirect, let view = views[id], view is SceneBox || view is UILabel,
      !separateTextPaint(self, view), view.layer.mask == nil,
      p.top == 0 && p.right == 0 && p.bottom == 0 && p.left == 0
        && p.top_left_x == p.top_left_y && p.top_left_x == p.top_right_x
        && p.top_left_x == p.top_right_y && p.top_left_x == p.bottom_right_x
        && p.top_left_x == p.bottom_right_y && p.top_left_x == p.bottom_left_x
        && p.top_left_x == p.bottom_left_y
    {
      removePaintLayer(id)
      let bg = packedColour(p.background_light, p.background_dark).cgColor
      if view.layer.backgroundColor != bg { view.layer.backgroundColor = bg }
      let r = min(CGFloat(max(0, p.top_left_x)), min(n.frame.width, n.frame.height) / 2)
      if view.layer.cornerRadius != r { view.layer.cornerRadius = r }
      if r > 0 {
        if view.layer.cornerCurve != .circular { view.layer.cornerCurve = .circular }
        if view is UILabel && !view.layer.masksToBounds { view.layer.masksToBounds = true }
      } else if view is UILabel && view.layer.masksToBounds {
        view.layer.masksToBounds = false
      }
      clipMaterialCornersHook(self, id, r > 0 ? view.layer : nil)
      clipBoxCorners(id, nil, fallbackRadius: r)
      return
    }
    clearDirectBackground()
    let current = layers[id]
    #if COLOUR_SCOPES
      let layer =
        (current as? ScopedPaintLayer) ?? (takePooledLayer() as? ScopedPaintLayer)
        ?? ScopedPaintLayer()
      layer.traitOwner = views[id] ?? placement(id)?.0 ?? self
    #else
      let layer = current ?? takePooledLayer() ?? CALayer()
    #endif
    suppressLayerActions(layer)
    layers[id] = layer
    frameLayer(layer, placement(id)?.1 ?? n.frame)
    let scale = window?.screen.scale ?? UIScreen.main.scale
    // A border can create a sibling layer without a transform edit or a gesture tick.
    if presentsTransforms(self), current !== layer, let view = views[id] {
      layer.transform = view.layer.transform
    }
    if layer.contentsScale != scale { layer.contentsScale = scale }
    if layer.zPosition != z { layer.zPosition = z }
    if let view = views[id], let parent = view.layer.superlayer {
      placeLayer(layer, below: view.layer, in: parent)
    }
    paint(p, n.frame.size, on: layer)
    #if IMAGES
      (views[id] as? SceneImageView)?.clipCorners(from: layer)
    #endif
    clipVideoCornersHook(self, id, layer)
    clipNativeViewCornersHook(self, id, layer)
    clipMaterialCornersHook(self, id, layer)
    clipBoxCorners(id, layer)
  }
  func mountOrder(_ roots: [UInt32]) -> [UInt32] {
    guard let snapshot = snapshot else { return [] }
    var (seen, result) = (Set<UInt32>(), [UInt32]())
    let scope = Set(roots)
    var stack = Array(
      roots.filter { snapshot.parent($0) < 0 || !scope.contains(UInt32(snapshot.parent($0))) }
        .reversed())
    while let id = stack.popLast() {
      guard seen.insert(id).inserted else { continue }
      result.append(id)
      let raw = snapshot.children(id)
      if !paintOrderNodes.isEmpty && raw.count > 1 && raw.contains(where: paintOrderNodes.contains)
      {
        let children = raw.enumerated().sorted { a, b in
          let x: ExactScenePaintOrder? = snapshot.row(a.element, .paintorder)
          let y: ExactScenePaintOrder? = snapshot.row(b.element, .paintorder)
          return (x?.rank ?? 0) == (y?.rank ?? 0)
            ? a.offset < b.offset : (x?.rank ?? 0) < (y?.rank ?? 0)
        }.map { $0.element }
        stack.append(contentsOf: children.reversed())
      } else if !raw.isEmpty {
        stack.append(contentsOf: raw.reversed())
      }
    }
    return result
  }
  func refreshStyles() {
    for id in Set(views.keys).union(layers.keys) { style(id) }
    refreshRadioGroups(self)
    refreshHeaderGrounds(self)
    refreshMaterialAppearanceHook(self)
    refreshBoxShadowAppearanceHook(self)
    refreshMotionAppearanceHook(self)
  }
  func paint(_ p: ExactScenePaint, _ size: CGSize, on layer: CALayer) {
    #if COLOUR_SCOPES
      let scoped = layer as? ScopedPaintLayer
      let traits = scoped?.traitOwner?.traitCollection ?? traitCollection
      scoped?.paintedScheme = traits.userInterfaceStyle
    #else
      let traits = traitCollection
    #endif
    let scheme = traits.userInterfaceStyle.rawValue
    let colour: (UInt32, UInt32) -> UIColor = { self.packedColour($0, $1, in: traits) }
    let key = ObjectIdentifier(layer)
    let patterns = borderPatternsHook(self, p)
    if let prev = paintCache[key], prev.size == size, prev.scheme == scheme,
      prev.patterns == patterns, var a = Optional(prev.paint), var b = Optional(p),
      memcmp(&a, &b, MemoryLayout<ExactScenePaint>.size) == 0
    {
      return
    }
    paintCache[key] = (p, patterns, size, scheme)
    let (w, h) = (size.width, size.height)
    let widths = [p.top, p.right, p.bottom, p.left].map { CGFloat(max(0, $0)) }
    let (t, r, b, l) = (widths[0], widths[1], widths[2], widths[3])
    let radii = paintRadii(p)
    let colours = [
      (p.top_light, p.top_dark), (p.right_light, p.right_dark), (p.bottom_light, p.bottom_dark),
      (p.left_light, p.left_dark),
    ]
    let factor = radiusScale(radii, w, h)
    let stroke = borderStrokeHook(self, p, patterns, size, widths, radii)
    #if BOX_PAINT
      let halfShortest = min(w, h) / 2
      let sides = widths.indices.filter { widths[$0] > 0 }
      let (first, radius) = (sides.first ?? 0, radii.map(\.0).max()!)
      let scaled = radius * factor
      let native =
        scaled <= halfShortest.nextUp
        && (radius > 0 || ((t + b <= h || l + r == 0) && (l + r <= w || t + b == 0)))
        && (factor == 1 || widths.allSatisfy { $0 == t })
        && sides.allSatisfy { colours[$0] == colours[first] }
        && radii.allSatisfy { $0.0 == $0.1 && ($0.0 == 0 || $0.0 == radius) }
        && stroke == nil
      let uniform = native && widths.allSatisfy { $0 == t } && t <= halfShortest
      let ink = sides.isEmpty ? nil : colour(colours[first].0, colours[first].1).cgColor
      layer.cornerRadius = native ? min(scaled, halfShortest) : 0
      if native {
        (layer.cornerCurve, layer.mask, layer.backgroundColor) = (
          .circular, nil, colour(p.background_light, p.background_dark).cgColor
        )
      }
      let corners: [CACornerMask] = [
        .layerMinXMinYCorner, .layerMaxXMinYCorner, .layerMaxXMaxYCorner, .layerMinXMaxYCorner,
      ]
      let old = layer.sublayers ?? []
      func place(_ parts: [CALayer]) { if old != parts { layer.sublayers = parts } }
      (layer.borderWidth, layer.borderColor, layer.maskedCorners) = (
        uniform ? t : 0, uniform ? ink : nil,
        corners.indices.reduce(into: []) { if radii[$1].0 > 0 { $0.formUnion(corners[$1]) } }
      )
      if uniform {
        place([])
        return
      }
      if native && radius == 0 {
        let (top, bottom) = (min(t, max(0, h - b)), min(b, max(0, h - t)))
        let (left, right, middle) = (min(l, max(0, w - r)), min(r, max(0, w - l)), h - top - bottom)
        let rects = [
          CGRect(x: 0, y: 0, width: w, height: top),
          CGRect(x: w - right, y: top, width: right, height: middle),
          CGRect(x: 0, y: h - bottom, width: w, height: bottom),
          CGRect(x: 0, y: top, width: left, height: middle),
        ]
        place(
          sides.enumerated().map { index, side in
            let edge =
              index < old.count && type(of: old[index]) == CALayer.self ? old[index] : CALayer()
            suppressLayerActions(edge)
            (edge.frame, edge.backgroundColor) = (rects[side], ink)
            return edge
          })
        return
      }
      let useMask = !native
    #else
      let useMask = true
    #endif
    let pt: (CGFloat, CGFloat) -> CGPoint = CGPoint.init
    func path(_ x: CGFloat, _ y: CGFloat, _ w: CGFloat, _ h: CGFloat, _ r: Radii) -> CGPath {
      let s = radiusScale(r, w, h)
      return roundedBoxPath(x, y, w, h, r.map { ($0.0 * s, $0.1 * s) })
    }
    if useMask {
      let mask = CAShapeLayer()
      suppressLayerActions(mask)
      (mask.frame, mask.contentsScale, mask.path) = (
        layer.bounds, layer.contentsScale, path(0, 0, w, h, radii)
      )
      (layer.mask, layer.backgroundColor) = (
        mask, colour(p.background_light, p.background_dark).cgColor
      )
      layer.sublayers?.forEach { $0.removeFromSuperlayer() }
    }
    let innerRadii = insetRadii(radii, p, factor)
    let ring = CGMutablePath()
    if useMask {
      ring.addRect(CGRect(origin: .zero, size: size))
    } else {
      ring.addPath(path(0, 0, w, h, radii))
    }
    if w > l + r && h > t + b { ring.addPath(path(l, t, w - l - r, h - t - b, innerRadii)) }
    #if BOX_PAINT
      if native {
        let edge = (old.first?.mask == nil ? old.first as? CAShapeLayer : nil) ?? CAShapeLayer()
        suppressLayerActions(edge)
        (edge.frame, edge.contentsScale, edge.path, edge.fillRule, edge.fillColor) = (
          layer.bounds, layer.contentsScale, ring, .evenOdd, ink
        )
        place([edge])
        return
      }
    #endif
    let (across, down, rectangle) = (
      max(0.001, l + r), max(0.001, t + b), [pt(0, 0), pt(w, 0), pt(w, h), pt(0, h)]
    )
    let quads = [
      l + r == 0 ? rectangle : [pt(0, 0), pt(w, 0), pt(l * w / across, t * w / across)],
      t + b == 0 ? rectangle : [pt(w, 0), pt(w, h), pt(w - r * h / down, t * h / down)],
      l + r == 0 ? rectangle : [pt(w, h), pt(0, h), pt(l * w / across, h - b * w / across)],
      t + b == 0 ? rectangle : [pt(0, h), pt(0, 0), pt(l * h / down, t * h / down)],
    ]
    // A wedge reaches past the box's middle when it is wider than tall; each side stops at the opposite band.
    let rc: (CGFloat, CGFloat, CGFloat, CGFloat) -> CGRect = CGRect.init
    let own = [
      rc(0, 0, w, max(0, h - b)), rc(min(l, w), 0, max(0, w - l), h),
      rc(0, min(t, h), w, max(0, h - t)), rc(0, 0, max(0, w - r), h),
    ]
    for i in 0..<4 where widths[i] > 0 {
      let (e, c, g) = (CAShapeLayer(), CAShapeLayer(), CGMutablePath())
      suppressLayerActions(e)
      suppressLayerActions(c)
      g.addLines(between: quads[i])
      g.closeSubpath()
      for x in [e, c] {
        (x.frame, x.bounds, x.contentsScale) = (own[i], own[i], layer.contentsScale)
      }
      (e.masksToBounds, e.path, e.fillRule, c.path, e.mask, e.fillColor) = (
        true, ring, .evenOdd, g, c, colour(colours[i].0, colours[i].1).cgColor
      )
      stroke?(i, e, c)
      layer.addSublayer(e)
    }
  }
}
typealias Radii = [(CGFloat, CGFloat)]

private func paintRadii(_ p: ExactScenePaint) -> Radii {
  [
    (p.top_left_x, p.top_left_y), (p.top_right_x, p.top_right_y),
    (p.bottom_right_x, p.bottom_right_y), (p.bottom_left_x, p.bottom_left_y),
  ].map { (CGFloat(max(0, $0.0)), CGFloat(max(0, $0.1))) }
}
func radiusScale(_ r: Radii, _ w: CGFloat, _ h: CGFloat) -> CGFloat {
  let x = max(r[0].0 + r[1].0, r[3].0 + r[2].0)
  let y = max(r[0].1 + r[3].1, r[1].1 + r[2].1)
  return min(1, x > 0 ? w / x : 1, y > 0 ? h / y : 1)
}
func insetRadii(_ r: Radii, _ p: ExactScenePaint, _ scale: CGFloat) -> Radii {
  r.indices.map { i in
    let x = i == 0 || i == 3 ? p.left : p.right
    let y = i < 2 ? p.top : p.bottom
    return (
      max(0, r[i].0 * scale - CGFloat(max(0, x))), max(0, r[i].1 * scale - CGFloat(max(0, y)))
    )
  }
}
func roundedBoxPath(
  _ x: CGFloat, _ y: CGFloat, _ w: CGFloat, _ h: CGFloat, _ r: Radii
) -> CGPath {
  let factor = radiusScale(r, w, h)
  let (r, b, m) = (
    r.map { ($0.0 * factor, $0.1 * factor) }, UIBezierPath(), CGFloat(1 - 0.552284749831)
  )
  let (x1, y1) = (x + w, y + h)
  b.move(to: CGPoint(x: x + r[0].0, y: y))
  b.addLine(to: CGPoint(x: x1 - r[1].0, y: y))
  b.addCurve(
    to: CGPoint(x: x1, y: y + r[1].1), controlPoint1: CGPoint(x: x1 - r[1].0 * m, y: y),
    controlPoint2: CGPoint(x: x1, y: y + r[1].1 * m))
  b.addLine(to: CGPoint(x: x1, y: y1 - r[2].1))
  b.addCurve(
    to: CGPoint(x: x1 - r[2].0, y: y1), controlPoint1: CGPoint(x: x1, y: y1 - r[2].1 * m),
    controlPoint2: CGPoint(x: x1 - r[2].0 * m, y: y1))
  b.addLine(to: CGPoint(x: x + r[3].0, y: y1))
  b.addCurve(
    to: CGPoint(x: x, y: y1 - r[3].1), controlPoint1: CGPoint(x: x + r[3].0 * m, y: y1),
    controlPoint2: CGPoint(x: x, y: y1 - r[3].1 * m))
  b.addLine(to: CGPoint(x: x, y: y + r[0].1))
  b.addCurve(
    to: CGPoint(x: x + r[0].0, y: y), controlPoint1: CGPoint(x: x, y: y + r[0].1 * m),
    controlPoint2: CGPoint(x: x + r[0].0 * m, y: y))
  b.close()
  return b.cgPath
}
@inline(__always)
private func clipVideoCornersHook<T: UIView>(_: T, _: UInt32, _: CALayer?) {}
@inline(__always)
private func clipNativeViewCornersHook<T: UIView>(_: T, _: UInt32, _: CALayer?) {}
@inline(__always)
private func isVideoViewHook<T: UIView>(_: T, _: UIView) -> Bool { false }
@inline(__always)
private func clipMaterialCornersHook<T: UIView>(_: T, _: UInt32, _: CALayer?) {}
@inline(__always) private func paintInspectorSheet<T: UIView>(_: T, _: UInt32) {}
@inline(__always) private func paintFitSheet<T: UIView>(_: T, _: UInt32) {}
@inline(__always) private func refreshRadioGroups<T: UIView>(_: T) {}
@inline(__always) private func refreshHeaderGrounds<T: UIView>(_: T) {}
@inline(__always)
private func refreshMaterialAppearanceHook<T: UIView>(_: T) {}
@inline(__always)
private func presentsTransforms<T: UIView>(_: T) -> Bool { false }
@inline(__always)
private func boxShadowFaceHook<T: UIView>(_: T, _: UInt32) {}
@inline(__always)
private func outerShadowLayers<T: UIView>(_: T, _: UInt32) -> [CALayer] { [] }
@inline(__always)
private func refreshBoxShadowAppearanceHook<T: UIView>(_: T) {}
@inline(__always)
private func refreshMotionAppearanceHook<T: UIView>(_: T) {}
@inline(__always)
private func notifyScrollRebalanceImages<T: UIView>(_: T) {}
@inline(__always) private func paragraphOwner<T: UIView>(_: T, _: UInt32) -> Bool { false }
@inline(__always) private func isInlineLabel<T: UIView>(_: T) -> Bool { false }
@inline(__always) private func localDropHit<T: UIView>(_: T, clipped: Bool) -> Bool? { nil }
@inline(__always) private func resolvingLocalDrop<T: UIView>(_: T) -> Bool { false }

@inline(__always) private func detachBackgroundPaint<T: UIView>(_: T, _: UInt32) {}

@inline(__always) private func applySelectableParagraph<T: UIView>(_: T, _: UInt32, _: UIView) {}
@inline(__always) private func refreshGradient<T: UIView>(_: T) {}
@inline(__always) private func syncGradient<T: UIView>(_: T, _: UInt32, _: Snapshot) {}
@inline(__always) private func separateTextPaint<T: UIView>(_: T, _: UIView) -> Bool { false }

typealias LayerPaint = (paint: ExactScenePaint, patterns: UInt32, size: CGSize, scheme: Int)
typealias BorderStroke = (Int, CAShapeLayer, CAShapeLayer) -> Void

@inline(__always)
private func borderPatternsHook<T: UIView>(_: T, _: ExactScenePaint) -> UInt32 { 0 }

@inline(__always)
private func borderStrokeHook<T: UIView>(
  _: T, _: ExactScenePaint, _: UInt32, _: CGSize, _: [CGFloat], _: Radii
) -> BorderStroke? { nil }
@inline(__always)
private func adjustInspectorPaint<T: UIView>(_: T, _: UInt32, _: inout ExactScenePaint) {}

@inline(__always)
private func adjustSidebarPaint<T: UIView>(_: T, _: UInt32, _: inout ExactScenePaint) {}

@inline(__always) private func paintGroupedLines<T: UIView>(_: T, _: UInt32) {}
@inline(__always) private func clearAccent<T: UIView>(_: T, _: UInt32) {}
@inline(__always) private func dimAccent<T: UIView>(_: T, _: UInt32, _: inout ExactScenePaint) {}

@inline(__always) private func stripClipWidth<T: UIView>(_: T, _ width: CGFloat) -> CGFloat {
  width
}
@MainActor @inline(__always) private func hasMenuInteraction<T: UIView>(_: T) -> Bool { false }
