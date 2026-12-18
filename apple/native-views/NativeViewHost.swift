import Foundation
import QuartzCore

#if canImport(UIKit)
  import UIKit
#else
  import AppKit
#endif

#if canImport(UIKit)
  // UIKit looks through an explicit automation list in order. A full-size
  // native subtree listed first can hide the button the window actually hits.
  @MainActor
  func nativeViewAutomation(_ publisher: UIView, _ elements: [Any], candidates: [Any]) -> [Any] {
    guard let window = publisher.window else { return elements }
    let native = candidates.compactMap { $0 as? SceneNativeViewContainer }
    guard !native.isEmpty else { return elements }
    // UIKit may traverse either the surface or the button through an identified
    // group. Keep one path to each and preserve the order of all surface groups.
    let exposed = Set(elements.compactMap { ($0 as? UIView).map(ObjectIdentifier.init) })
    func entry(for view: UIView) -> UIView? {
      var current: UIView? = view
      while let node = current, !exposed.contains(ObjectIdentifier(node)) {
        current = node.superview
      }
      return current
    }
    var surfaces: [UIView] = []
    var owners = Set<ObjectIdentifier>()
    for surface in native {
      guard surface.window === window, !surface.isHidden, !surface.accessibilityElementsHidden,
        let owner = entry(for: surface)
      else { continue }
      surfaces.append(surface)
      owners.insert(ObjectIdentifier(owner))
    }
    guard !surfaces.isEmpty else { return elements }
    var overlays = Set<ObjectIdentifier>()
    for case let control as UIControl in candidates where control.window === window {
      guard let branch = entry(for: control), !owners.contains(ObjectIdentifier(branch)),
        !overlays.contains(ObjectIdentifier(branch))
      else { continue }
      let center = CGPoint(x: control.bounds.midX, y: control.bounds.midY)
      let point = control.convert(center, to: window)
      guard
        surfaces.contains(where: {
          !$0.isDescendant(of: branch) && !branch.isDescendant(of: $0)
            && $0.bounds.contains($0.convert(point, from: window))
        }), let hit = window.hitTest(point, with: nil), hit.isDescendant(of: control)
      else { continue }
      overlays.insert(ObjectIdentifier(branch))
    }
    guard !overlays.isEmpty else { return elements }
    // The route’s full-window identifier can also obscure the control.
    func overlay(_ entry: Any) -> Bool {
      guard let view = entry as? UIView else { return false }
      return overlays.contains(ObjectIdentifier(view))
    }
    return elements.filter(overlay) + elements.filter { !overlay($0) }
  }
#endif

/// The scene owns the container. The module owns its single child.
@MainActor
final class SceneNativeViewContainer: ExactNativeView {
  private let mount = NativeMount()
  var nonce: UInt64 { mount.nonce }
  var instance: ExactNativeInstance? { mount.instance }
  #if !os(macOS)
    func setAccessoryAdopted(_ adopted: Bool) { mount.setAccessoryAdopted(adopted, on: self) }
  #endif
  private var measurementNonce: UInt64 = 0
  private var pendingSize: CGSize?
  private var lastIntrinsicSize = CGSize.zero

  override init(frame: CGRect) {
    super.init(frame: frame)
    #if canImport(UIKit)
      isOpaque = false
    #else
      wantsLayer = true
      clipsToBounds = false
    #endif
  }

  @available(*, unavailable)
  required init?(coder: NSCoder) {
    fatalError("init(coder:) has not been implemented")
  }

  #if canImport(UIKit)
    override func layoutSubviews() {
      super.layoutSubviews()
      fitChild()
    }
  #else
    var blocked = false
    override var isFlipped: Bool { true }
    override func hitTest(_ point: NSPoint) -> NSView? {
      guard !blocked, !isHidden else { return nil }
      let local = convert(point, from: superview)
      guard bounds.contains(local) else { return nil }
      if let mask = layer?.mask as? CAShapeLayer, let path = mask.path,
        !path.contains(local)
      {
        return nil
      }
      return super.hitTest(point)
    }
    override func layout() {
      super.layout()
      if let mask = layer?.mask, mask.frame != bounds { mask.frame = bounds }
      fitChild()
    }
  #endif

  func fitChild() {
    if let child = instance?.view, child.frame != bounds {
      child.frame = bounds
    }
  }

  func configure(nodeId: UInt32, payload: String, sessionView: SessionView, accepted: Bool = false)
    throws
  {
    let generation = sessionView.snapshot?.node(nodeId)?.generation ?? 0
    var deferMount: (() -> Void)?
    #if os(macOS)
      if sessionView.firstFrameTime == nil {
        deferMount = { sessionView.deferNativeView(self, nodeId) }
      } else if !accepted, instance == nil, let parent = superview,
        let snapshot = sessionView.snapshot
      {
        // A replacement child sees its viewport as soon as it enters the window.
        let (target, rect, origin) = sessionView.placement(nodeId, in: snapshot)
        let snapped = PixelGrid(scale: sessionView.textScale).snapRect(rect, origin: origin)
        let transform: ExactSceneTransform? = snapshot.row(nodeId, .transform)
        if parent !== target || transform != nil || frameRotation != 0 || frame != snapped
          || bounds != CGRect(origin: .zero, size: snapped.size)
        {
          removeFromSuperview()
        }
      }
    #endif
    try mount.configure(
      owner: sessionView, parent: self, node: nodeId, generation: generation, payload: payload,
      accepted: accepted, deferMount: deferMount,
      measure: { [weak self, weak sessionView] size in
        guard let self, let sessionView else { return }
        self.measure(size, nodeId, sessionView)
      },
      deliver: { [weak self, weak sessionView] kind, value in
        guard let self, let sessionView, sessionView.views[nodeId] === self,
          sessionView.snapshot?.node(nodeId)?.generation == generation
        else { return }
        sessionView.deliverNativeViewEvent(nodeId: nodeId, kind: kind, value: value)
      })
  }

  // Factories and setProps can measure while a revision is being applied.
  // Publish only the last size after its mount has been acknowledged.
  private func measure(_ size: CGSize, _ id: UInt32, _ owner: SessionView) {
    let w = Float(size.width)
    let h = Float(size.height)
    guard size == .zero || (w.isFinite && h.isFinite && w > 0 && h > 0),
      let generation = owner.snapshot?.node(id)?.generation
    else { return }
    if measurementNonce != nonce {
      measurementNonce = nonce
      lastIntrinsicSize = .zero
      pendingSize = nil
    }
    let scheduled = pendingSize != nil
    pendingSize = size
    guard !scheduled else { return }
    let mine = nonce
    queueNativeViewTurn(AppModuleHost.attached(to: owner)) { [weak self, weak owner] in
      guard let self, self.nonce == mine, let latest = self.pendingSize else { return }
      self.pendingSize = nil
      guard latest != self.lastIntrinsicSize, let owner, owner.views[id] === self else { return }
      let value = "\(Float(latest.width)),\(Float(latest.height))"
      #if canImport(UIKit)
        guard let target = owner.snapshot?.nativeTarget(id), target.target.generation == generation
        else { return }
        let accepted = owner.nativeInput(target, .intrinsicsize, value: value, reportError: false)
      #else
        let accepted = owner.postNativeViewInput(id, generation, .intrinsicsize, value)
      #endif
      if accepted, self.nonce == mine {
        self.lastIntrinsicSize = latest
      }
    }
  }

  #if canImport(UIKit)
    func clipCorners(from paintLayer: CALayer?, hasClipRect: Bool = false) {
      // Style installs the scene clip before projecting the paint layer.
      if hasClipRect {
        if layer.cornerRadius != 0 { layer.cornerRadius = 0 }
      } else if let mask = paintLayer?.mask as? CAShapeLayer, let path = mask.path {
        let copy = (layer.mask as? CAShapeLayer) ?? CAShapeLayer()
        (copy.frame, copy.contentsScale, copy.path) = (mask.frame, mask.contentsScale, path)
        if layer.mask !== copy { layer.mask = copy }
        if layer.cornerRadius != 0 { layer.cornerRadius = 0 }
      } else if let l = paintLayer, l.cornerRadius > 0 {
        if layer.mask != nil { layer.mask = nil }
        if layer.cornerRadius != l.cornerRadius { layer.cornerRadius = l.cornerRadius }
        if layer.cornerCurve != l.cornerCurve { layer.cornerCurve = l.cornerCurve }
        if layer.maskedCorners != l.maskedCorners { layer.maskedCorners = l.maskedCorners }
      } else {
        if layer.mask != nil { layer.mask = nil }
        if layer.cornerRadius != 0 { layer.cornerRadius = 0 }
      }
      let clipped = hasClipRect || layer.mask != nil || layer.cornerRadius > 0
      if clipsToBounds != clipped { clipsToBounds = clipped }
    }
  #endif

  func teardown() {
    mount.teardown()
    lastIntrinsicSize = .zero
    pendingSize = nil
  }

  #if canImport(UIKit)
    func resetRecycledNativeView() {
      frame = .zero
      teardown()
      accessibilityLabel = nil
      isAccessibilityElement = false
      clipCorners(from: nil)
    }
  #endif

}

extension SessionView {
  func syncNativeViewFace(_ id: UInt32, accepted: Bool = false) throws {
    guard let snapshot, let container = views[id] as? SceneNativeViewContainer else { return }
    let payload = stringBytes {
      exact_snapshot_side_text(snapshot.raw, SceneTable.nativeviewdata.rawValue, UInt64(id), $0)
    }
    guard !payload.isEmpty else {
      container.teardown()
      return
    }
    let label = snapshot.name(id)
    let axLabel = label.isEmpty ? nil : label
    // A label alone must leave the module's own controls reachable.
    let element = axLabel != nil && snapshot.role(id) != .none
    #if canImport(UIKit)
      if container.accessibilityLabel != axLabel { container.accessibilityLabel = axLabel }
      if container.isAccessibilityElement != element { container.isAccessibilityElement = element }
    #else
      container.setAccessibilityLabel(axLabel)
      container.setAccessibilityRole(.group)
      container.setAccessibilityElement(element && !snapshot.isAccessibilityHidden(id))
    #endif
    try container.configure(nodeId: id, payload: payload, sessionView: self, accepted: accepted)
  }

  #if os(macOS)
    var nativeViewWorkPending: Bool {
      (AppModuleHost.attached(to: self)?.queuedViewTurns ?? 0) > 0
    }
  #endif

  #if canImport(UIKit)
    func deliverNativeViewEvent(nodeId: UInt32, kind: SceneNativeEvent, value: String) {
      guard let snapshot, let target = snapshot.nativeTarget(nodeId) else { return }
      nativeInput(target, kind, value: value)
    }

    func clipNativeViewCorners(_ id: UInt32, _ layer: CALayer?) {
      let hasClipRect: Bool = (snapshot?.row(id, .cliprect) as ExactSceneClipRect?) != nil
      (views[id] as? SceneNativeViewContainer)?.clipCorners(from: layer, hasClipRect: hasClipRect)
    }

    func retireNativeViewChild(_ view: UIView) {
      (view as? SceneNativeViewContainer)?.teardown()
    }

    func resetRecycledNativeViewChild(_ view: UIView) {
      (view as? SceneNativeViewContainer)?.resetRecycledNativeView()
    }
  #endif

  func disposeAllNativeViews() {
    for view in views.values { (view as? SceneNativeViewContainer)?.teardown() }
    AppModuleHost.detach(from: self)
  }
}

#if canImport(UIKit)
  // Adding, reparenting, or removing either a native view container or an ordinary
  // scroll view can change whether a route has a lone native root scroll candidate.
  @MainActor func affectsNativeRootScroll(_ session: SessionView, _ view: UIView) -> Bool {
    view is SceneNativeViewContainer || view is UIScrollView
  }

  // A lone native list directly under a route with no competing scroll view is
  // the screen's scroll view. Leave mixed or ambiguous layouts to UIKit or navigationScroll.
  @MainActor func nativeRootScrollView(_ session: SessionView, _ root: UIView?) -> UIScrollView? {
    if let container = root as? SceneNativeViewContainer {
      return container.instance?.view as? UIScrollView
    }
    if root is UIScrollView { return nil }
    var candidate: UIScrollView?
    for view in root?.subviews ?? [] {
      if view is UIScrollView { return nil }
      guard let container = view as? SceneNativeViewContainer,
        let scroll = container.instance?.view as? UIScrollView
      else { continue }
      if candidate != nil { return nil }
      candidate = scroll
    }
    return candidate
  }
#endif
