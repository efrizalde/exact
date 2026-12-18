import UIKit

@inline(__always)
private func outerShadowLayers<T: UIView>(_: T, _: UInt32) -> [CALayer] { [] }

private func cssPolicy(_ view: UIView) -> (SessionView, UInt32)? {
  var at: UIView? = view
  var candidates: [UIView] = []
  while let v = at {
    if v.tag > 0 { candidates.append(v) }
    var host = v as? SessionView
    if let box = v as? SceneBox { host = box.host }
    if let scroll = v as? SceneScroll { host = scroll.host }
    #if NAVIGATION || ALERTS
      if let content = v as? SceneContent { host = content.host }
    #endif
    #if BUTTON
      if let button = v as? SceneButton { host = button.host }
    #endif
    if let host = host,
      let source = candidates.first(where: { host.views[UInt32(clamping: $0.tag)] === $0 })
    {
      return (host, UInt32(source.tag))
    }
    at = v.superview
  }
  return nil
}
func cssCanTraverse(_ view: UIView) -> Bool {
  guard !view.isHidden else { return false }
  guard let (host, id) = cssPolicy(view), let s = host.snapshot else {
    return view.isUserInteractionEnabled && view.alpha > 0.01
  }
  if view.isUserInteractionEnabled { return true }
  guard let node = s.node(id) else { return false }
  let effect: ExactSceneEffect? = s.row(id, .effect)
  return effect?.interactive == 0 && !s.inert(id) && node.flags & SceneFlag.disabled == 0
}
func cssCanReceive(_ view: UIView) -> Bool {
  guard let (host, id) = cssPolicy(view), let s = host.snapshot else { return true }
  guard let node = s.node(id) else { return false }
  let effect: ExactSceneEffect? = s.row(id, .effect)
  guard effect?.interactive != 0, node.flags & SceneFlag.disabled == 0 else { return false }
  // The scene admits a native editor through its own header cover only.
  if node.flags & SceneFlag.editable != 0 {
    return s.acceptsTarget(id, generation: node.generation)
  }
  return !s.inert(id)
}
extension SessionView {
  func applyNativeAppearances(_ touched: Set<UInt32>, _ gates: Set<UInt32>) {
    for id in touched.union(gates) { applyNativeAppearance(id, gated: gates.contains(id)) }
  }

  func applyNativeAppearance(_ id: UInt32, gated: Bool = false) {
    guard let s = snapshot, let n = s.node(id) else { return }
    let r: ExactSceneEffect? = s.row(id, .effect)
    let alpha = CGFloat(r?.opacity ?? 1)
    if let view = views[id] {
      if view.alpha != alpha { view.alpha = alpha }
      if !nativeSearchField(view) && !(gated && r == nil) {
        let interactive = r?.interactive != 0
        #if HOVER
          let enabled =
            interactive && !s.inert(id) && n.flags & SceneFlag.disabled == 0
            && acceptsPointerInput(view, n)
        #else
          let enabled =
            interactive && !s.inert(id) && n.flags & SceneFlag.disabled == 0
            && !isNonInteractiveTextView(view)
        #endif
        if view.isUserInteractionEnabled != enabled { view.isUserInteractionEnabled = enabled }
        applyTextAreaGate(self, view, enabled: enabled, node: n)
      }
      #if BUTTON
        if let button = view as? SceneButton, button.configuration == nil {
          let styled = r?.disabled_styled == 1
          (button.adjustsImageWhenDisabled, button.tintAdjustmentMode) = (
            !styled, styled ? .normal : .automatic
          )
          button.setTitleColor(
            styled ? button.titleColor(for: .normal) ?? button.tintColor : nil, for: .disabled)
        }
      #endif
    }
    if let layer = layers[id], layer.opacity != Float(alpha) { layer.opacity = Float(alpha) }
    for shadow in outerShadowLayers(self, id) where shadow.opacity != Float(alpha) {
      shadow.opacity = Float(alpha)
    }
  }
}
