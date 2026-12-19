import UIKit

typealias RowRecyclePlan = [(old: UInt32, new: UInt32)]
typealias RecycledViews = [(new: UInt32, view: UIView?, layer: CALayer?)]
private final class RecyclePool {
  var views: [ObjectIdentifier: [UIView]] = [:], layers: [CALayer] = []
}

extension SessionView {
  private var pool: RecyclePool {
    if let p = recyclePool as? RecyclePool { return p }
    let p = RecyclePool()
    recyclePool = p
    return p
  }
  private func resetRecycledCommon(_ id: UInt32, _ view: UIView, next: UInt32? = nil) {
    if let control = view as? UIControl {
      if control.isTracking { control.cancelTracking(with: nil) }
      (control.isHighlighted, control.isSelected) = (false, false)
    }
    (view.accessibilityIdentifier, view.accessibilityElements) = (nil, nil)
    if #available(iOS 17.0, *) { view.automationElements = nil }
    (view.accessibilityElementsHidden, view.accessibilityLabel) = (false, nil)
    let isLabel = view is UILabel
    (view.isAccessibilityElement, view.accessibilityTraits, view.semanticContentAttribute) = (
      isLabel, isLabel ? .staticText : [], .unspecified
    )
    resetViewMargins(self, view)
    resetRecycledLabel(self, view)
    resetRecycledParagraph(self, view)
    if let label = view as? UILabel {
      (label.numberOfLines, label.lineBreakMode, label.textAlignment) = (
        0, .byWordWrapping, .natural
      )
      // The incoming snapshot is installed before paired views detach.
      var colour = UIColor.label
      #if APPEARANCE
        if let next, !paragraphOwner(self, next) {
          colour = labelInk(snapshot?.row(next, .textcolour))
        }
      #endif
      if label.textColor != colour { label.textColor = colour }
      if label.layer.cornerRadius != 0 { label.layer.cornerRadius = 0 }
      if label.layer.masksToBounds { label.layer.masksToBounds = false }
    }
    resetInspectorCard(self, id, view)
    resetRecycledAccess(id, view)
    resetRecycledHover(view)
    resetRecycledColourScope(id, view)
    resetGradient(view)
    resetRecycledGesture(view)
    resetRecycledGlyphText(view)
    resetRecycledVideo(self, view)
    resetRecycledNativeView(self, view)
    resetRecycledMaterial(self, id, view)
    resetRecycledBoxShadow(self, id)
    resetRecycledTransform(self, id, view)
    resetRecycledScrollEdge(self, id, view)
    resetRecycledRefreshHook(self, id, view)
    resetRecycledMotion(self, id, view)
    cancelFoldViewAnimations(self, view)
  }
  func poolRemovedView(_ id: UInt32, _ view: UIView) -> Bool {
    let vt = type(of: view)
    let k = ObjectIdentifier(vt)
    guard isPoolableView(vt), (pool.views[k]?.count ?? 0) < 128 else { return false }
    resetRecycledCommon(id, view)
    (view as? UIControl)?.isEnabled = true
    (view.isHidden, view.alpha) = (false, 1)
    (view.layer.zPosition, view.layer.mask, view.layer.backgroundColor) = (0, nil, nil)
    if view.layer.cornerRadius != 0 { view.layer.cornerRadius = 0 }
    view.removeFromSuperview()
    pool.views[k, default: []].append(view)
    return true
  }
  func takePooledView(_ type: UIView.Type) -> UIView? {
    (recyclePool as? RecyclePool)?.views[ObjectIdentifier(type)]?.popLast()
  }
  func poolRemovedLayer(_ layer: CALayer) {
    resetPooledLayerMotion(self, layer)
    cancelFoldPaintTree(self, layer)
    layer.removeFromSuperlayer()
    guard pool.layers.count < 128, canPoolLayer(layer) else { return }
    (layer.sublayers, layer.mask, layer.backgroundColor, layer.borderColor) = (nil, nil, nil, nil)
    (layer.borderWidth, layer.cornerRadius, layer.zPosition) = (0, 0, 0)
    layer.maskedCorners = [
      .layerMinXMinYCorner, .layerMaxXMinYCorner, .layerMinXMaxYCorner, .layerMaxXMaxYCorner,
    ]
    (layer.transform, layer.opacity, layer.isHidden) = (CATransform3DIdentity, 1, false)
    resetPooledLayerScope(layer)
    pool.layers.append(layer)
  }
  func takePooledLayer() -> CALayer? { (recyclePool as? RecyclePool)?.layers.popLast() }

  func prepareRowRecycle(_ snapshot: Snapshot, _ revision: Revision, _ removed: [UInt32])
    -> RowRecyclePlan
  {
    guard revision.header.whole == 0, !revision.replaces.isEmpty, !removed.isEmpty else {
      return []
    }
    let gone = Set(removed)
    var rows: [UInt32: ExactSceneNode] = [:]
    rows.reserveCapacity(revision.nodes.count)
    // Two records for one node: the snapshot refuses the revision before any view moves.
    for n in revision.nodes where rows.updateValue(n, forKey: n.node) != nil { return [] }
    let shapeFlags = viewShapeFlags()
    func children(_ n: ExactSceneNode) -> Slice<UnsafeBufferPointer<UInt32>>? {
      let start = Int(n.children_offset)
      let end = start + Int(n.children_count)
      return end <= revision.children.count ? revision.children[start..<end] : nil
    }
    var (seenOld, seenNew, result) = (Set<UInt32>(), Set<UInt32>(), RowRecyclePlan())
    func matches(_ old: UInt32, _ new: UInt32) -> ExactSceneNode? {
      guard !seenOld.contains(old), !seenNew.contains(new), gone.contains(old),
        !(views[old].map { chromeOwnsReadoutView(self, old, $0) } ?? false),
        let a = snapshot.node(old), let b = rows[new],
        a.kind == b.kind, a.tier == b.tier, (a.flags ^ b.flags) & shapeFlags == 0
      else { return nil }
      if let e = snapshot.node(new), !(gone.contains(new) && e.generation != b.generation) {
        return nil
      }
      return b
    }
    func walk(_ old: UInt32, _ new: UInt32) {
      guard let b = matches(old, new), let newChildren = children(b) else { return }
      seenOld.insert(old)
      seenNew.insert(new)
      result.append((old, new))
      let kids = snapshot.children(old)
      var i = 0
      for y in newChildren {
        if let idx = (i..<kids.count).first(where: { matches(kids[$0], y) != nil }) {
          walk(kids[idx], y)
          i = idx + 1
        }
      }
    }
    for pair in revision.replaces { walk(pair.from, pair.node) }
    return result
  }

  func detachRecycledViews(_ pairs: RowRecyclePlan) -> RecycledViews {
    var detached: RecycledViews = []
    detached.reserveCapacity(pairs.count)
    for (old, new) in pairs {
      let keptView = views.removeValue(forKey: old)
      if let view = keptView {
        containerAccess.remove(ObjectIdentifier(view))
        resetRecycledCommon(old, view, next: new)
        resetRecycledImage(old, view)
        resetRecycledScroll(old, view)
        resetRecycledButton(view)
        resetRecycledSelectHook(self, view)
        resetRecycledVector(old, view)
        resetRecycledInput(old, view)
      }
      let keptLayer = detachRecycledLayer(old)
      if let keptLayer { cancelFoldPaintTree(self, keptLayer) }
      if keptView != nil || keptLayer != nil { detached.append((new, keptView, keptLayer)) }
    }
    return detached
  }

  func adoptRecycledViews(_ detached: RecycledViews) {
    for (new, view, layer) in detached {
      if let view {
        (views[new], view.tag) = (view, Int(new))
        #if REPORTS
          if let scroll = view as? UIScrollView {
            recordCompletionOrigin(new, scroll)
          }
        #endif
        adoptRecycledTestIdentifier(new, view)
        worked("recycled", new)
      }
      if let layer { adoptRecycledLayer(new, layer) }
    }
  }

  func recycledPairedChildren(_ plan: RowRecyclePlan, _ snapshot: Snapshot) -> Set<UInt32> {
    guard !plan.isEmpty else { return [] }
    let pairedNew = Set(plan.map(\.new))
    return pairedNew.filter { id in
      let p = snapshot.parent(id)
      guard p >= 0, pairedNew.contains(UInt32(p)), let parent = views[UInt32(p)] else {
        return false
      }
      return views[id]?.superview === parent
    }
  }
}
private func resetRecycledLabel(_: some UIView, _: UIView) {}
private func resetRecycledVideo(_: some UIView, _: UIView) {}
private func resetRecycledNativeView(_: some UIView, _: UIView) {}
private func resetRecycledMaterial(_: some UIView, _: UInt32, _: UIView) {}
private func resetRecycledBoxShadow(_: some UIView, _: UInt32) {}
private func resetRecycledTransform(_: some UIView, _: UInt32, _: UIView) {}
private func resetRecycledScrollEdge(_: some UIView, _: UInt32, _: UIView) {}
private func resetRecycledRefreshHook(_: some UIView, _: UInt32, _: UIView) {}
private func resetRecycledMotion(_: some UIView, _: UInt32, _: UIView) {}
private func resetPooledLayerMotion(_: some UIView, _: CALayer) {}
private func resetPooledLayerScope<T>(_ layer: T) {}

private func resetRecycledSelectHook(_: some UIView, _: UIView) {}

private func resetGradient(_: some UIView) {}

private func paragraphOwner(_: some UIView, _: UInt32) -> Bool { false }

private func resetRecycledParagraph(_: some UIView, _: UIView) {}
private func resetViewMargins(_: some UIView, _: UIView) {}
@MainActor private func chromeOwnsReadoutView(_: some UIView, _: UInt32, _: UIView) -> Bool {
  false
}
@MainActor private func cancelFoldViewAnimations(_: some UIView, _: UIView) {}
@MainActor private func cancelFoldPaintTree(_: some UIView, _: CALayer) {}

private func resetInspectorCard(_: some UIView, _: UInt32, _: UIView) {}
