import ObjectiveC.runtime
import UIKit
import UIKit.UIGestureRecognizerSubclass

// Measure travel from the adjusted top, even when a parent obscures it.
@MainActor
private func reorderViewport(
  _ v: UIView, in root: UIView, _ out: UnsafeMutablePointer<Double>, credit: UIEdgeInsets = .zero
)
  -> Bool
{
  let r = v.convert(v.bounds, to: root)
  let scroll = v as? UIScrollView
  let inset = scroll?.adjustedContentInset ?? .zero
  let offset = scroll?.contentOffset ?? .zero
  let height = r.height - inset.top - inset.bottom
  let extent = scroll?.contentSize.height ?? r.height
  guard height.isFinite, extent.isFinite else { return false }
  // Only the visible part can receive a drop or drive edge scrolling.
  // Parent scroll offsets are already included in the conversion to root.
  let top = r.minY + inset.top
  // Padding scrolls away. Restore its credit only at the visible edges.
  var left = r.minX + max(0, inset.left + credit.left)
  var right = r.maxX - max(0, inset.right + credit.right)
  var upper = max(r.minY, top + credit.top)
  var lower = r.maxY - max(0, inset.bottom + credit.bottom)
  guard inset.left.isFinite, inset.right.isFinite, !v.isHidden else { return false }
  var ancestor = v.superview
  while let parent = ancestor {
    if parent.isHidden { return false }
    if parent.clipsToBounds {
      let clip = parent.convert(parent.bounds, to: root)
      left = max(left, clip.minX)
      right = min(right, clip.maxX)
      upper = max(upper, clip.minY)
      lower = min(lower, clip.maxY)
    }
    if parent === root { break }
    ancestor = parent.superview
  }
  out[0] = Double(left)
  out[1] = Double(upper)
  out[2] = Double(max(0, right - left))
  out[3] = Double(max(0, lower - upper))
  out[4] = Double(offset.y + inset.top)
  out[5] = Double(max(0, extent - height))
  out[6] = Double(max(extent, r.height))
  out[7] = Double(r.minX - offset.x)
  out[8] = Double(upper - top)
  return true
}

@MainActor
private func resizeHeightDrag(_ layer: CALayer, to height: CGFloat, pinnedBottom: Bool) {
  guard layer.bounds.height != height else { return }
  func fixedEdge() -> CGPoint {
    let bounds = layer.bounds
    let point = CGPoint(x: bounds.midX, y: pinnedBottom ? bounds.maxY : bounds.minY)
    return layer.convert(point, to: layer.superlayer)
  }
  let before = fixedEdge()
  layer.bounds.size.height = height
  let after = fixedEdge()
  layer.position = CGPoint(
    x: layer.position.x + before.x - after.x, y: layer.position.y + before.y - after.y)
}

@MainActor
private func reorderLiftRect(_ layer: CALayer, in root: UIView, _ out: UnsafeMutablePointer<Double>)
  -> Bool
{
  let rect = layer.convert(layer.bounds, to: root.layer)
  out[0] = rect.minX
  out[1] = rect.minY
  out[2] = rect.width
  out[3] = rect.height
  return true
}

@MainActor
class ReorderGrip: UIGestureRecognizer {
  fileprivate var activeTouch: UITouch?

  func interruptReorder() {
    activeTouch = nil
    switch state {
    case .possible: state = .failed
    case .began, .changed: state = .cancelled
    default: break
    }
  }
}

@MainActor @inline(__always)
private func cancelFoldAnimations<T: UIView>(_: T, _: CALayer, verticalOnly: Bool) {}
@MainActor @inline(__always)
private func syncFoldGestureDrag<T: AnyObject>(_: T, _: AnyObject, height: CGFloat) {}
@MainActor @inline(__always)
private func cancelFoldGestureHeight<T: AnyObject>(_: T, _: UIView, _: CALayer?) {}
@MainActor @inline(__always)
private func clearFoldGestureDrag<T: AnyObject>(_: T, _: AnyObject) {}
@MainActor @inline(__always)
private func syncFoldHeightDrag<T: AnyObject>(_: T, node: UInt32, view: UIView?, active: Bool) {}

// Each grip has its own recognizer, but a reorder session owns one contact.
@MainActor
struct ReorderContact {
  private weak var owner: ReorderGrip?
  private var id: UInt32 = 0
  var allowsAction: Bool { owner == nil }

  // Release before changing UIKit state, which can call reset.
  mutating func retireIfLost(_ live: Bool) -> ReorderGrip? {
    guard !live else { return nil }
    let grip = owner
    owner = nil
    return grip
  }

  mutating func pointer(for grip: ReorderGrip, begin: Bool) -> UInt32? {
    if begin {
      guard owner == nil else { return nil }
      owner = grip
      id &+= 1
    }
    return owner === grip ? id : nil
  }

  @discardableResult
  mutating func release(_ grip: ReorderGrip) -> Bool {
    guard owner === grip else { return false }
    owner = nil
    return true
  }
}

private func finishedReorderScroll(_ current: inout UInt32?, next: UInt32?) -> UInt32? {
  defer { current = next }
  return current == next ? nil : current
}

private let gestureSessionAssocKey = UnsafeRawPointer(bitPattern: 0x6578_6773)!

@MainActor
private final class GestureDisplayLinkProxy: NSObject {
  weak var owner: GestureSessionHost?
  init(_ owner: GestureSessionHost) { self.owner = owner }
  @objc func step(_ link: CADisplayLink) { owner?.tickDisplayLink(link) }
}

/// Session-scoped native gesture host shared by all gesture views in one `SessionView` (`LLP 1215.002` D2, P12).
@MainActor
final class GestureSessionHost {
  private(set) var raw: UnsafeMutableRawPointer?
  private var bridges: [UInt64: ExactGestureBridge] = [:]
  private var touches: [ObjectIdentifier: (id: UInt32, owner: ObjectIdentifier)] = [:]
  private var nextTouchId: UInt32 = 1
  private var displayLink: CADisplayLink?
  private var deadlineTimer: Timer?
  let onCommit: ((UInt64, UInt32, String) -> Void)?
  weak var sessionView: SessionView?
  fileprivate var reorderContact = ReorderContact()
  private var reorderRecognizers: [UInt64: ExactReorderRecognizer] = [:]
  private var reorderDisplaced: Set<UInt32> = []
  private var hiddenRowId: UInt32?
  private var overlayOriginRow: UInt64 = 0
  private var overlayContainer: UIView?
  private var autoScrollListId: UInt32?
  private var lastTickTime: Double = 0
  private var initialScrollReported: Set<UInt32> = []

  private init(_ host: SessionView) {
    sessionView = host
    onCommit = host.gestureCommit
    raw = exact_gesture_session_create()
  }

  static func forHost(_ host: SessionView) -> GestureSessionHost {
    if let existing = objc_getAssociatedObject(host, gestureSessionAssocKey) as? GestureSessionHost
    {
      return existing
    }
    let created = GestureSessionHost(host)
    objc_setAssociatedObject(
      host, gestureSessionAssocKey, created, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
    return created
  }

  static func closeHost(_ host: SessionView) {
    if let h = objc_getAssociatedObject(host, gestureSessionAssocKey) as? GestureSessionHost {
      h.close()
      objc_setAssociatedObject(host, gestureSessionAssocKey, nil, .OBJC_ASSOCIATION_ASSIGN)
    }
  }

  func register(_ bridge: ExactGestureBridge) { bridges[bridge.nodeId] = bridge }

  static func sample(in view: SessionView, for id: UInt32) -> ExactGestureBridge.Sample? {
    guard let host = objc_getAssociatedObject(view, gestureSessionAssocKey) as? GestureSessionHost,
      let bridge = host.bridges[UInt64(id)], bridge.targetDepth == 0
    else { return nil }
    return bridge.sample(now: CACurrentMediaTime())
  }

  func unregister(_ bridge: ExactGestureBridge) {
    if bridges[bridge.nodeId] === bridge { bridges.removeValue(forKey: bridge.nodeId) }
    if let raw { exact_gesture_detach_node(raw, bridge.nodeId) }
    if bridges.isEmpty && reorderRecognizers.isEmpty { setDisplayLink(false) }
  }
  func claimTouch(_ touch: UITouch, owner: ExactGestureBridge) -> UInt32? {
    let (key, ownerKey) = (ObjectIdentifier(touch), ObjectIdentifier(owner))
    if let held = touches[key] { return held.owner == ownerKey ? held.id : nil }
    defer { nextTouchId &+= 1 }
    touches[key] = (nextTouchId, ownerKey)
    return nextTouchId
  }
  func releaseTouch(_ touch: UITouch) {
    touches.removeValue(forKey: ObjectIdentifier(touch))
  }
  func releaseTouches(ownedBy owner: ExactGestureBridge, cancelAt now: Double) {
    for (key, held) in touches where held.owner == ObjectIdentifier(owner) {
      if let raw {
        _ = exact_gesture_step_pointer(raw, held.id, 3, 0, 0, now, .infinity, .infinity, nil, 0)
      }
      touches.removeValue(forKey: key)
    }
  }
  func hasActiveTouches(for owner: ExactGestureBridge) -> Bool {
    touches.values.contains { $0.owner == ObjectIdentifier(owner) }
  }

  func setDisplayLink(_ active: Bool) {
    if active {
      guard displayLink == nil else { return }
      let link = CADisplayLink(
        target: GestureDisplayLinkProxy(self), selector: #selector(GestureDisplayLinkProxy.step(_:))
      )
      if #available(iOS 15.0, *) {
        link.preferredFrameRateRange = CAFrameRateRange(minimum: 60, maximum: 120, preferred: 120)
      }
      link.add(to: .main, forMode: .common)
      displayLink = link
    } else {
      displayLink?.invalidate()
      displayLink = nil
    }
  }

  fileprivate func tickDisplayLink(_ link: CADisplayLink) {
    guard raw != nil else {
      setDisplayLink(false)
      return
    }
    if overlayContainer != nil {
      refreshReorder(now: link.timestamp)
      drainHaptics()
    }
    let dt = lastTickTime > 0 ? min(0.032, max(0, link.timestamp - lastTickTime)) : 0
    var anyActive = applyReorderVisuals(now: link.timestamp, frameDelta: dt)
    for bridge in bridges.values where bridge.sampleAndApply(now: link.timestamp) {
      anyActive = true
    }
    lastTickTime = anyActive ? link.timestamp : 0
    if !anyActive { setDisplayLink(false) }
  }

  func drainHaptics() {
    guard let view = sessionView else { return }
    withUnsafeTemporaryAllocation(of: UInt32.self, capacity: 8) { kinds in
      while let raw {
        let count = exact_gesture_take_haptics(raw, kinds.baseAddress, kinds.count)
        guard count > 0 else { return }
        let feedback = HapticFeedback.forSession(view)
        for kind in kinds.prefix(count) {
          if let cue = HapticCue(gesture: kind) { feedback.play(cue, in: view) }
        }
        if count < kinds.count { return }
      }
    }
  }

  func drainCommits() {
    guard let raw, let onCommit else { return }
    typealias Commit = (UInt64, UInt32, String)
    var items: [Commit] = []
    withUnsafeMutablePointer(to: &items) { ptr in
      _ = exact_gesture_take_commits(raw, ptr) { ctx, node, wire, bytes, len in
        let payload = UnsafeBufferPointer(start: bytes, count: len)
        let value = String(decoding: payload, as: UTF8.self)
        ctx?.assumingMemoryBound(to: [Commit].self).pointee.append((node, wire, value))
      }
    }
    for (node, wire, payload) in items {
      // A timer can commit the hold while UIKit still tracks the original button.
      if wire == SceneNativeEvent.longpress.rawValue, let bridge = bridges[node],
        let root = bridge.view, let origin = bridge.pressOrigin,
        let button = sequence(first: origin, next: \.superview).first(where: { $0 is UIControl })
          as? UIControl,
        button.isTracking, button.isDescendant(of: root),
        button.actions(forTarget: sessionView, forControlEvent: .touchUpInside) != nil
      {
        button.cancelTracking(with: nil)
      }
      onCommit(node, wire, payload)
    }
  }

  func reconcilePhoto(_ node: UInt64) {
    guard let bridge = bridges[node], let id = UInt32(exactly: node),
      let generation = sessionView?.snapshot?.node(id)?.generation
    else { return }
    // Queue behind runPosted. A release can keep the same authored transform,
    // in which case the scene delta has no style change for this bridge.
    DispatchQueue.main.async { [weak self, weak bridge] in
      guard let self, let bridge, self.bridges[node] === bridge, let host = self.sessionView,
        let view = bridge.view, host.views[id] === view,
        host.snapshot?.node(id)?.generation == generation, !self.hasActiveTouches(for: bridge)
      else { return }
      if bridge.targetDepth == 0 {
        host.gestureFace(id)
      } else {
        bridge.syncPhoto(in: host)
      }
    }
  }

  func observe(_ id: UInt64, mask: UInt32, values: [(Float, Float)], at time: Double?) {
    guard let raw else { return }
    for (i, pair) in values.enumerated() where mask & (1 << i) != 0 {
      let active = exact_gesture_observe_style(
        raw, id, UInt32(i), Double(pair.0), Double(pair.1), time ?? 0)
      if time != nil && active { setDisplayLink(true) }
    }
  }

  func scheduleDeadline(now: Double) {
    deadlineTimer?.invalidate()
    deadlineTimer = nil
    guard let raw else { return }
    let deadline = exact_gesture_next_deadline(raw)
    guard deadline >= 0 else { return }
    deadlineTimer = Timer.scheduledTimer(
      withTimeInterval: max(0.001, deadline - now), repeats: false
    ) {
      [weak self] _ in
      MainActor.assumeIsolated { self?.fireDeadline(at: deadline) }
    }
  }

  private func fireDeadline(at target: Double) {
    deadlineTimer = nil
    guard let raw else { return }
    _ = exact_gesture_advance(raw, target)
    drainHaptics()
    drainCommits()
    var anyActive = applyReorderVisuals(now: target)
    for bridge in bridges.values where bridge.sampleAndApply(now: target) { anyActive = true }
    if anyActive { setDisplayLink(true) }
    scheduleDeadline(now: target)
  }

  fileprivate func noAnim(_ body: () -> Void) {
    // A per-view commit can display a gesture before the rest of its frame.
    let previous = CATransaction.disableActions()
    CATransaction.setDisableActions(true)
    defer { CATransaction.setDisableActions(previous) }
    body()
  }

  func rejectReorderHold() {
    guard let raw else { return }
    let now = CACurrentMediaTime()
    exact_gesture_reorder_reject_hold(raw, now)
    if applyReorderVisuals(now: now) { setDisplayLink(true) }
  }

  func resetRecycledRow(_ view: UIView) {
    ExactGestureBridge.detach(view)
    let id = UInt32(clamping: view.tag)
    if hiddenRowId == id { hiddenRowId = nil }
    reorderDisplaced.remove(id)
    for case let g as ExactReorderRecognizer in view.gestureRecognizers ?? [] {
      if reorderRecognizers[g.handleNode] === g {
        reorderRecognizers.removeValue(forKey: g.handleNode)
      }
      view.removeGestureRecognizer(g)
    }
    (view.transform, view.alpha, view.accessibilityCustomActions) = (.identity, 1, nil)
  }

  private struct SyncCtx {
    let sv: SessionView
    var reported: Set<UInt32>
    var activeLists: Set<UInt32> = []
    var handles: [(UInt32, Bool)] = []
  }

  func syncReorder(in sv: SessionView) {
    for bridge in bridges.values where bridge.targetDepth != 0 { bridge.syncPhoto(in: sv) }
    guard let raw, let snap = sv.snapshot else { return }
    var ctx = SyncCtx(sv: sv, reported: initialScrollReported)
    let now = CACurrentMediaTime()
    let contactLive = exact_gesture_reorder_sync_snapshot(
      raw, snap.raw,
      { rawSnap, visitCtx, emit in exact_snapshot_visit_reorders(rawSnap, visitCtx, emit) },
      now, &ctx,
      { ptr, lid, out in
        guard let ptr, let out else { return false }
        let p = ptr.assumingMemoryBound(to: SyncCtx.self)
        return MainActor.assumeIsolated {
          guard let v = p.pointee.sv.views[lid] else { return false }
          p.pointee.activeLists.insert(lid)
          if let s = v as? UIScrollView, p.pointee.reported.insert(lid).inserted {
            p.pointee.sv.reorderEnqueueScroll(s, interactive: false)
          }
          let sv = p.pointee.sv
          return reorderViewport(v, in: sv, out, credit: reorderCredit(sv, lid))
        }
      },
      { ptr, hid, disabled in
        ptr?.assumingMemoryBound(to: SyncCtx.self).pointee.handles.append((hid, disabled))
      })
    reorderContact.retireIfLost(contactLive)?.interruptReorder()
    initialScrollReported = ctx.reported.intersection(ctx.activeLists)
    let seen = Set(ctx.handles.map { UInt64($0.0) })
    for (h64, rec) in reorderRecognizers where !seen.contains(h64) {
      rec.view?.accessibilityCustomActions = nil
      rec.view?.removeGestureRecognizer(rec)
      reorderRecognizers.removeValue(forKey: h64)
    }
    for (hid, disabled) in ctx.handles {
      guard let view = sv.views[hid] else { continue }
      let h64 = UInt64(hid)
      let rec = reorderRecognizers[h64] ?? ExactReorderRecognizer(handleNode: h64, host: self)
      if rec.view !== view {
        rec.view?.removeGestureRecognizer(rec)
        view.addGestureRecognizer(rec)
      }
      rec.isEnabled = !disabled
      reorderRecognizers[h64] = rec
      updateHandleActions(view: view, handleNode: h64, disabled: disabled)
    }
    if !ctx.handles.isEmpty || contactLive || overlayContainer != nil || !reorderDisplaced.isEmpty {
      drainHaptics()
      drainCommits()
      if applyReorderVisuals(now: now) || contactLive { setDisplayLink(true) }
      scheduleDeadline(now: now)
    }
  }

  private func updateHandleActions(view: UIView, handleNode: UInt64, disabled: Bool) {
    guard let raw, !disabled else {
      view.accessibilityCustomActions = nil
      return
    }
    var targets: [(UInt64, String)] = []
    let bits = withUnsafeMutablePointer(to: &targets) { ptr in
      exact_gesture_reorder_available_actions(raw, handleNode, ptr) { ctx, lid, bytes, len in
        let name = String(decoding: UnsafeBufferPointer(start: bytes, count: len), as: UTF8.self)
        ctx?.assumingMemoryBound(to: [(UInt64, String)].self).pointee.append((lid, name))
      }
    }
    func make(_ title: String, _ kind: UInt32, _ lid: UInt64, _ msg: String)
      -> UIAccessibilityCustomAction
    {
      UIAccessibilityCustomAction(name: title) { [weak self] _ in
        let now = CACurrentMediaTime()
        guard let self, let raw = self.raw, self.reorderContact.allowsAction,
          self.refreshReorder(now: now, inputHandle: handleNode),
          exact_gesture_reorder_step_action(raw, handleNode, kind, lid, now)
        else { return false }
        self.drainCommits()
        UIAccessibility.post(notification: .announcement, argument: msg)
        return true
      }
    }
    var actions: [UIAccessibilityCustomAction] = []
    if bits & 1 != 0 { actions.append(make("Move up", 0, 0, "Moved up")) }
    if bits & 2 != 0 { actions.append(make("Move down", 1, 0, "Moved down")) }
    for (lid, id) in targets { actions.append(make("Move to \(id)", 2, lid, "Moved to \(id)")) }
    view.accessibilityCustomActions = actions.isEmpty ? nil : actions
  }

  @discardableResult
  fileprivate func refreshReorder(now: Double, inputHandle: UInt64 = .max) -> Bool {
    guard let raw, let sv = sessionView else { return false }
    let ctx = Unmanaged.passUnretained(sv).toOpaque()
    let valid = exact_gesture_reorder_refresh(raw, now, inputHandle, ctx) { ptr, lid, out in
      guard let ptr, let out else { return false }
      return MainActor.assumeIsolated {
        let sv = Unmanaged<SessionView>.fromOpaque(ptr).takeUnretainedValue()
        guard let list = sv.views[lid] else { return false }
        return reorderViewport(list, in: sv, out, credit: reorderCredit(sv, lid))
      }
    }
    reorderContact.retireIfLost(valid)?.interruptReorder()
    return valid
  }

  @discardableResult
  fileprivate func applyReorderVisuals(now: Double, frameDelta: Double = 0) -> Bool {
    guard let raw, let sv = sessionView else { return false }
    var (autoList, autoAxis, autoVel) = (UInt64(0), UInt32(0), 0.0)
    var scrolling: UInt32?
    if exact_gesture_reorder_autoscroll(raw, &autoList, &autoAxis, &autoVel), abs(autoVel) > 0.5,
      let s = sv.views[UInt32(autoList)] as? UIScrollView
    {
      let inset = s.adjustedContentInset
      let top = -inset.top
      let maxOff = max(top, s.contentSize.height + inset.bottom - s.bounds.height)
      let nextY = min(maxOff, max(top, s.contentOffset.y + CGFloat(autoVel * frameDelta)))
      if frameDelta > 0 && abs(nextY - s.contentOffset.y) > 0.05 {
        s.contentOffset = CGPoint(x: s.contentOffset.x, y: nextY)
        // UIKit may adjust the requested position as the bar collapses.
        refreshReorder(now: now)
        drainHaptics()
        sv.reorderEnqueueScroll(s, interactive: true)
      }
      scrolling = UInt32(autoList)
    }
    if let prev = finishedReorderScroll(&autoScrollListId, next: scrolling) {
      if let s = sv.views[prev] as? UIScrollView { sv.reorderEnqueueScroll(s, interactive: false) }
    }

    var nodes = [UInt64](repeating: 0, count: 4)
    var vals = [Double](repeating: 0, count: 9)
    let lifted = exact_gesture_reorder_lifted(raw, now, &nodes, &vals)
    if lifted {
      if overlayContainer == nil || overlayOriginRow != nodes[0] {
        mountOverlay(
          originRow: UInt32(nodes[0]), size: CGSize(width: vals[2], height: vals[3]), in: sv)
        overlayOriginRow = nodes[0]
      }
      updateHiddenRow(nodes[2] != 0 ? UInt32(nodes[2]) : nil, in: sv)
      if let box = overlayContainer {
        let rect = CGRect(x: vals[0], y: vals[1], width: vals[2], height: vals[3])
        noAnim {
          (box.bounds, box.center) = (
            CGRect(origin: .zero, size: rect.size), CGPoint(x: rect.midX, y: rect.midY)
          )
          box.transform = CGAffineTransform(translationX: CGFloat(vals[4]), y: CGFloat(vals[5]))
            .scaledBy(x: CGFloat(vals[6]), y: CGFloat(vals[6]))
          box.alpha = CGFloat(min(1.0, max(0.0, vals[8])))
          box.layer.shadowOpacity = Float(0.22 * vals[7])
          box.layer.shadowRadius = CGFloat(12.0 * vals[7])
          box.layer.shadowPath = UIBezierPath(rect: box.bounds).cgPath
        }
      }
    } else {
      clearOverlay(in: sv)
    }

    var offsets: [UInt32: Double] = [:]
    let siblingActive = withUnsafeMutablePointer(to: &offsets) { ptr in
      exact_gesture_reorder_sibling_offsets(raw, now, ptr) { ctx, row, dy in
        ctx?.assumingMemoryBound(to: [UInt32: Double].self).pointee[UInt32(row)] = dy
      }
    }
    var nextDisplaced = Set<UInt32>()
    noAnim {
      for oldId in reorderDisplaced where offsets[oldId] == nil {
        setRowDisplacement(oldId, dy: 0, in: sv)
      }
      for (rowId, dy) in offsets {
        setRowDisplacement(rowId, dy: dy, in: sv)
        if abs(dy) > 1e-4 { nextDisplaced.insert(rowId) }
      }
    }
    reorderDisplaced = nextDisplaced
    return lifted || siblingActive || autoScrollListId != nil
  }

  private func setRowDisplacement(_ rowId: UInt32, dy: Double, in sv: SessionView) {
    if let bridge = bridges[UInt64(rowId)] {
      bridge.reorderOffsetY = dy
      return
    }
    let tr = abs(dy) > 1e-4 ? CGAffineTransform(translationX: 0, y: CGFloat(dy)) : .identity
    sv.views[rowId]?.transform = tr
    sv.reorderPaintLayer(rowId)?.setAffineTransform(tr)
  }

  private func setRowOpacity(_ id: UInt32, _ alpha: CGFloat, in sv: SessionView) {
    sv.views[id]?.alpha = alpha
    sv.reorderPaintLayer(id)?.opacity = Float(alpha)
  }

  private func updateHiddenRow(_ want: UInt32?, in sv: SessionView) {
    guard hiddenRowId != want else { return }
    noAnim {
      if let prev = hiddenRowId { setRowOpacity(prev, 1, in: sv) }
      hiddenRowId = want
      if let next = want { setRowOpacity(next, 0, in: sv) }
    }
  }

  private func mountOverlay(originRow: UInt32, size: CGSize, in sv: SessionView) {
    overlayContainer?.removeFromSuperview()
    guard size.width > 0, size.height > 0 else { return }
    let img = UIGraphicsImageRenderer(size: size).image { ctx in
      for layer in [sv.reorderPaintLayer(originRow), sv.views[originRow]?.layer].compactMap({ $0 })
      {
        let saved = layer.opacity
        layer.opacity = 1
        layer.render(in: ctx.cgContext)
        layer.opacity = saved
      }
    }
    let box = UIView(frame: CGRect(origin: .zero, size: size))
    box.isUserInteractionEnabled = false
    box.layer.contents = img.cgImage
    box.layer.contentsScale = img.scale
    (box.layer.zPosition, box.layer.shadowColor, box.layer.shadowOffset) = (
      10_000, UIColor.black.cgColor, CGSize(width: 0, height: 6)
    )
    sv.addSubview(box)
    overlayContainer = box
  }

  private func clearOverlay(in sv: SessionView) {
    overlayContainer?.removeFromSuperview()
    (overlayContainer, overlayOriginRow) = (nil, 0)
    updateHiddenRow(nil, in: sv)
  }

  func close() {
    deadlineTimer?.invalidate()
    deadlineTimer = nil
    setDisplayLink(false)
    if let sv = sessionView {
      clearOverlay(in: sv)
      for id in reorderDisplaced { setRowDisplacement(id, dy: 0, in: sv) }
    }
    for grip in reorderRecognizers.values { grip.view?.removeGestureRecognizer(grip) }
    reorderRecognizers.removeAll()
    reorderDisplaced.removeAll()
    bridges.removeAll()
    touches.removeAll()
    if let ptr = raw {
      raw = nil
      exact_gesture_session_free(ptr)
    }
  }

  deinit {
    deadlineTimer?.invalidate()
    displayLink?.invalidate()
    if let ptr = raw { exact_gesture_session_free(ptr) }
  }
}

/// Hybrid UIKit shell over session-scoped Rust `AppleGestureSession` (`LLP 1215.002` D2, P9, P12).
@MainActor
final class ExactGestureBridge: UIGestureRecognizer, UIGestureRecognizerDelegate {
  private let hostSession: GestureSessionHost
  let nodeId: UInt64
  let dsl: String
  private var primaryGestureId: UInt32 = 1
  private var lastTime: Double = 0
  private var currentTy: Double = 0
  private var dragOriginCenter: CGPoint?
  private var handoffBounds: (Double, Double)?
  fileprivate weak var pressOrigin: UIView?
  private weak var handoffScroll: UIScrollView?
  private var handoffLastY: Double = 0
  private var handoffConsumedY: Double = 0
  private var handoffLockedOffset: CGFloat = 0
  private var handoffSheetOwns: Bool = false
  fileprivate var reorderOffsetY: Double = 0
  fileprivate var targetDepth: UInt32 = 0
  private weak var photo: UIView?
  private var geometry: [Double]?
  private var visual: UIView? { targetDepth == 0 ? view : photo }

  fileprivate func syncPhoto(in host: SessionView) {
    guard let snap = host.snapshot, let id = dragTarget(host, nodeId, targetDepth),
      let target = host.views[id], let image = snap.node(id),
      let parent = UInt32(exactly: snap.parent(id)), let clip = snap.node(parent),
      let handle = snap.node(UInt32(nodeId))
    else { return }
    if photo !== target { geometry = nil }
    photo = target
    paintLayer = host.reorderPaintLayer(id)
    let transform: ExactSceneTransform? = snap.row(id, .transform)
    hostSession.observe(
      nodeId, mask: 3,
      values: [(transform?.tx ?? 0, transform?.ty ?? 0), (transform?.scale ?? 1, 0)],
      at: max(lastTime, CACurrentMediaTime()))
    let size = [Double(clip.width), Double(clip.height), Double(image.width), Double(image.height)]
    guard size != geometry else { return }
    geometry = size
    // Applying a revision cannot re-enter the input path. Coalesce resizes
    // and reject callbacks from recycled handles before delivering the fact.
    let generation = handle.generation
    DispatchQueue.main.async { [weak self, weak host] in
      guard let self, let host, self.geometry == size, self.view != nil,
        host.views[UInt32(self.nodeId)] === self.view,
        host.snapshot?.node(UInt32(self.nodeId))?.generation == generation
      else { return }
      self.hostSession.onCommit?(
        self.nodeId, SceneNativeEvent.transformgeometry.rawValue,
        size.map { String($0) }.joined(separator: ","))
    }
  }
  weak var paintLayer: CALayer?

  private init(nodeId: UInt64, dsl: String, session: GestureSessionHost) {
    self.nodeId = nodeId
    self.dsl = dsl
    hostSession = session
    super.init(target: nil, action: nil)
    if let raw = hostSession.raw {
      var copy = dsl
      let gid = copy.withUTF8 { exact_gesture_register_dsl(raw, nodeId, $0.baseAddress, $0.count) }
      if gid > 0 { primaryGestureId = gid }
      var lo = 0.0
      var hi = 0.0
      if exact_gesture_handoff_bounds(raw, nodeId, &lo, &hi) {
        handoffBounds = (lo, hi)
      }
    }
    hostSession.register(self)
    delegate = self
    cancelsTouchesInView = false
  }

  static func sync(_ view: UIView, in host: SessionView, row: ExactSceneGesture, dsl: String) {
    let session = GestureSessionHost.forHost(host)
    let id = UInt64(row.node)
    let depth = row.target_depth
    let recognizers = (view.gestureRecognizers ?? []).filter {
      $0 is ExactHeightDrag || $0 is ExactGestureBridge
    }
    let only = recognizers.count == 1 ? recognizers.first : nil
    if depth != 0 && dsl.isEmpty {
      if let pan = only as? ExactHeightDrag, pan.session === session, pan.node == id,
        pan.depth == depth
      {
        return
      }
      detach(view)
      view.addGestureRecognizer(ExactHeightDrag(session, id, depth))
      return
    }
    let values: [(Float, Float)]
    if row.style_mask == 0 {
      values = []
    } else {
      values = [
        (row.tx, row.ty), (row.scale, 0), (row.rotate, 0), (row.opacity, 0), (row.height, 0),
      ]
    }
    let current = only as? ExactGestureBridge
    let bridge: ExactGestureBridge
    if let current, current.hostSession === session, current.nodeId == id, current.dsl == dsl,
      current.targetDepth == depth
    {
      bridge = current
    } else {
      detach(view)
      view.isMultipleTouchEnabled = true
      // Seed the pose before registration installs the spring for later edits.
      if depth == 0 { session.observe(id, mask: row.style_mask & 15, values: values, at: nil) }
      bridge = ExactGestureBridge(nodeId: id, dsl: dsl, session: session)
      bridge.targetDepth = depth
      view.addGestureRecognizer(bridge)
    }
    guard depth == 0 else { return }
    bridge.paintLayer = host.reorderPaintLayer(row.node)
    guard row.style_mask != 0 else { return }
    let now = max(bridge.lastTime, CACurrentMediaTime())
    session.observe(id, mask: row.style_mask, values: values, at: now)
    if current !== bridge || row.style_mask & 16 != 0 { bridge.sampleAndApply(now: now) }
  }

  static func detach(_ view: UIView, returningTo host: SessionView? = nil) {
    for case let pan as ExactHeightDrag in view.gestureRecognizers ?? [] {
      pan.cancelHold()
      view.removeGestureRecognizer(pan)
    }
    for case let bridge as ExactGestureBridge in view.gestureRecognizers ?? [] {
      bridge.close(returningTo: host)
      view.removeGestureRecognizer(bridge)
    }
  }

  private func setVisual(_ transform: CATransform3D?, alpha: CGFloat) {
    hostSession.noAnim {
      if let transform {
        visual?.layer.transform = transform
        paintLayer?.transform = transform
      }
      guard targetDepth == 0 else { return }
      if let transform { syncGestureShadow(hostSession, nodeId, transform) }
      if let view, abs(view.alpha - alpha) > 1e-4 { view.alpha = alpha }
      paintLayer?.opacity = Float(alpha)
    }
  }

  func close(returningTo host: SessionView? = nil) {
    clearFoldGestureDrag(hostSession, self)
    (handoffScroll, dragOriginCenter) = (nil, nil)
    let id = UInt32(nodeId)
    // Style may have created or recycled the paint layer earlier in this revision.
    if targetDepth == 0, let owner = hostSession.sessionView, let view {
      paintLayer = owner.views[id] === view ? owner.reorderPaintLayer(id) : nil
    }
    // A live box applies its matrix later in this revision. Resetting opacity
    // to one in the meantime would expose a fully opaque frame.
    let snapshot = targetDepth == 0 ? host?.snapshot : nil
    let box: ExactSceneTransform? = snapshot?.row(id, .transform)
    let effect: ExactSceneEffect? = snapshot?.row(id, .effect)
    setVisual(box == nil ? CATransform3DIdentity : nil, alpha: CGFloat(effect?.opacity ?? 1))
    hostSession.releaseTouches(ownedBy: self, cancelAt: max(lastTime, CACurrentMediaTime()))
    hostSession.unregister(self)
  }

  struct Sample {
    let offset: CGPoint
    let scale: CGFloat
    let angle: CGFloat
    let alpha: CGFloat
    let height: CGFloat
    let active: Bool
  }

  fileprivate func sample(now: Double) -> Sample? {
    guard let raw = hostSession.raw, view != nil else { return nil }
    var vals = [Double](repeating: 0.0, count: 6)
    let active = exact_gesture_sample_transform(raw, nodeId, now, &vals)
    currentTy = vals[1]
    return Sample(
      offset: CGPoint(x: vals[0], y: vals[1] + reorderOffsetY), scale: CGFloat(vals[2]),
      angle: CGFloat(vals[3]), alpha: CGFloat(min(1.0, max(0.0, vals[4]))),
      height: CGFloat(vals[5]), active: active
    )
  }

  @discardableResult
  fileprivate func sampleAndApply(now: Double) -> Bool {
    guard let pose = sample(now: now) else { return false }
    if targetDepth == 0,
      let (matrix, alpha) = gestureMotionVisual(hostSession.sessionView, nodeId, pose)
    {
      setVisual(matrix, alpha: alpha)
    } else {
      let transform = CGAffineTransform(translationX: pose.offset.x, y: pose.offset.y)
        .rotated(by: pose.angle * .pi / 180.0)
        .scaledBy(x: pose.scale, y: pose.scale)
      setVisual(CATransform3DMakeAffineTransform(transform), alpha: pose.alpha)
    }
    syncFoldGestureDrag(hostSession, self, height: pose.height)
    if let view, pose.height.isFinite, pose.height >= 0, pose.height != view.bounds.height {
      let offset = (pose.height - view.bounds.height) / 2
      hostSession.noAnim {
        let paint = paintLayer
        cancelFoldGestureHeight(hostSession, view, paint)
        view.bounds.size.height = pose.height
        view.center.y += offset
        paint?.bounds.size.height = pose.height
        paint?.position.y += offset
      }
    }
    return pose.active
  }

  private func ancestorHitChain() -> [UInt64] {
    guard let parent = view?.superview else { return [nodeId] }
    return [nodeId]
      + sequence(first: parent, next: \.superview).flatMap { ancestor in
        (ancestor.gestureRecognizers ?? []).compactMap { ($0 as? ExactGestureBridge)?.nodeId }
      }
  }

  private func edgeDistances(for point: CGPoint) -> (Double, Double) {
    guard let window = view?.window else { return (.infinity, .infinity) }
    let left = max(0.0, Double(point.x))
    let right = max(0.0, Double(window.bounds.width) - Double(point.x))
    return view?.effectiveUserInterfaceLayoutDirection == .rightToLeft
      ? (right, left) : (left, right)
  }

  private func feed(_ touches: Set<UITouch>, phase: UInt32) {
    guard let raw = hostSession.raw else { return }
    let window = view?.window
    let hit = phase == 0 ? ancestorHitChain() : []
    var latestTime: Double?
    for touch in touches {
      guard let id = hostSession.claimTouch(touch, owner: self) else { continue }
      let winPt = touch.location(in: window)
      let rawPt: CGPoint
      if handoffBounds == nil, let view = visual, let parent = view.superview {
        if phase == 0 && dragOriginCenter == nil { dragOriginCenter = view.center }
        let anchor = dragOriginCenter ?? view.center
        let p = touch.location(in: parent)
        rawPt = CGPoint(x: p.x - anchor.x, y: p.y - anchor.y)
      } else {
        rawPt = winPt
      }
      latestTime = touch.timestamp
      lastTime = max(lastTime, touch.timestamp)
      var feedY = Double(rawPt.y)
      var skipStep = false
      if let (minDetent, _) = handoffBounds {
        if phase == 0 {
          if let scroll = sheetScroll(at: touch.view, within: view) {
            handoffScroll = scroll
            handoffLastY = feedY
            handoffConsumedY = 0
            handoffLockedOffset = max(scroll.contentOffset.y, -scroll.adjustedContentInset.top)
            handoffSheetOwns = currentTy > minDetent + 0.5
          } else {
            handoffScroll = nil
            handoffSheetOwns = false
          }
        } else if let scroll = handoffScroll {
          let dy = feedY - handoffLastY
          handoffLastY = feedY
          let topY = -scroll.adjustedContentInset.top
          let atTop = scroll.contentOffset.y <= topY + 0.5
          let expanded = currentTy <= minDetent + 0.5
          if phase == 1 {
            let sheetOwns = !expanded || (atTop && dy > 0)
            handoffSheetOwns = sheetOwns
            if sheetOwns {
              let lockY = atTop ? topY : handoffLockedOffset
              handoffLockedOffset = lockY
              scroll.contentOffset = CGPoint(x: scroll.contentOffset.x, y: lockY)
              scroll.panGestureRecognizer.setTranslation(.zero, in: scroll)
              feedY -= handoffConsumedY
            } else {
              handoffConsumedY += dy
              handoffLockedOffset = max(scroll.contentOffset.y, topY)
              skipStep = true
            }
          } else if phase == 2 {
            if handoffSheetOwns {
              scroll.setContentOffset(
                CGPoint(x: scroll.contentOffset.x, y: handoffLockedOffset), animated: false)
            }
            feedY -= handoffConsumedY
            handoffScroll = nil
          } else {
            handoffScroll = nil
          }
        }
      }
      if phase >= 2 { hostSession.releaseTouch(touch) }
      if skipStep { continue }
      let (leading, trailing) = phase == 0 ? edgeDistances(for: winPt) : (.infinity, .infinity)
      let nextState = hit.withUnsafeBufferPointer {
        exact_gesture_step_pointer(
          raw, id, phase, Double(rawPt.x), feedY, touch.timestamp, leading, trailing,
          phase == 0 ? $0.baseAddress : nil, phase == 0 ? $0.count : 0)
      }
      applyState(nextState, phase: phase)
    }
    guard let latestTime else { return }
    if phase >= 2 && !hostSession.hasActiveTouches(for: self) {
      dragOriginCenter = nil
      if state == .possible { state = .failed }
    }
    if state != .possible && state != .failed {
      if sampleAndApply(now: latestTime) { hostSession.setDisplayLink(true) }
      hostSession.drainHaptics()
    }
    hostSession.drainCommits()
    hostSession.scheduleDeadline(now: latestTime)
  }

  private func applyState(_ code: UInt32, phase: UInt32) {
    switch code {
    case 1 where state == .possible: state = .began
    case 2 where state == .began || state == .changed: state = .changed
    case 3, 4:
      guard !hostSession.hasActiveTouches(for: self) || phase == 3 else { break }
      clearFoldGestureDrag(hostSession, self)
      if state == .began || state == .changed {
        state = code == 3 ? .ended : .cancelled
      } else if state == .possible {
        state = .failed
      }
    default: break
    }
  }

  override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent) {
    if pressOrigin == nil { pressOrigin = touches.first?.view }
    feed(touches, phase: 0)
  }
  override func touchesMoved(_ touches: Set<UITouch>, with event: UIEvent) {
    feed(touches, phase: 1)
  }
  override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent) {
    feed(touches, phase: 2)
  }
  override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent) {
    feed(touches, phase: 3)
  }
  override func reset() {
    clearFoldGestureDrag(hostSession, self)
    (pressOrigin, handoffScroll, dragOriginCenter) = (nil, nil, nil)
    hostSession.releaseTouches(ownedBy: self, cancelAt: max(lastTime, CACurrentMediaTime()))
    super.reset()
  }

  private func scrollMask(_ other: UIGestureRecognizer) -> UInt32 {
    guard let raw = hostSession.raw, let scroll = other.view as? UIScrollView,
      scroll.panGestureRecognizer === other
    else { return 0 }
    let axes = gestureScrollAxes(scroll)
    return axes == 0 ? 0 : exact_gesture_scroll_arbitration(raw, primaryGestureId, axes)
  }

  func gestureRecognizer(
    _ gestureRecognizer: UIGestureRecognizer,
    shouldRecognizeSimultaneouslyWith other: UIGestureRecognizer
  ) -> Bool { (scrollMask(other) & 1) != 0 }

  func gestureRecognizer(
    _ gestureRecognizer: UIGestureRecognizer,
    shouldRequireFailureOf other: UIGestureRecognizer
  ) -> Bool { (scrollMask(other) & 2) != 0 }

  func gestureRecognizer(
    _ gestureRecognizer: UIGestureRecognizer,
    shouldBeRequiredToFailBy other: UIGestureRecognizer
  ) -> Bool { (scrollMask(other) & 4) != 0 }
}

@MainActor
final class ExactReorderRecognizer: ReorderGrip, UIGestureRecognizerDelegate {
  let handleNode: UInt64
  private unowned let hostSession: GestureSessionHost

  init(handleNode: UInt64, host: GestureSessionHost) {
    (self.handleNode, self.hostSession) = (handleNode, host)
    super.init(target: nil, action: nil)
    (delegate, cancelsTouchesInView) = (self, true)
  }

  private func feed(_ touches: Set<UITouch>, phase: UInt32) {
    guard let raw = hostSession.raw, let sv = hostSession.sessionView else { return }
    guard let touch = phase == 0 ? (activeTouch == nil ? touches.first : nil) : activeTouch,
      touches.contains(touch)
    else { return }
    guard let pointerId = hostSession.reorderContact.pointer(for: self, begin: phase == 0) else {
      state = .failed
      return
    }
    if !hostSession.refreshReorder(now: touch.timestamp, inputHandle: handleNode) {
      if hostSession.applyReorderVisuals(now: touch.timestamp) { hostSession.setDisplayLink(true) }
      return
    }
    if phase == 0 { activeTouch = touch }
    let pt = touch.location(in: sv)
    var hit = handleNode
    let bits = exact_gesture_reorder_step_pointer(
      raw, pointerId, phase, Double(pt.x), Double(pt.y), touch.timestamp, &hit, phase == 0 ? 1 : 0,
      Unmanaged.passUnretained(sv).toOpaque()
    ) { ptr, row, out in
      guard let ptr, let out else { return false }
      return MainActor.assumeIsolated {
        let sv = Unmanaged<SessionView>.fromOpaque(ptr).takeUnretainedValue()
        guard let layer = sv.views[row]?.layer ?? sv.reorderPaintLayer(row) else { return false }
        return reorderLiftRect(layer, in: sv, out)
      }
    }
    if phase >= 2 {
      activeTouch = nil
      hostSession.reorderContact.release(self)
    }
    let (active, dragging) = ((bits & 2) != 0, (bits & 4) != 0)
    if dragging {
      state =
        state == .possible ? .began : (state == .began || state == .changed ? .changed : state)
    } else if phase >= 2 {
      state = (state == .began || state == .changed) ? (phase == 2 ? .ended : .cancelled) : .failed
    } else if !active {
      hostSession.reorderContact.release(self)
      interruptReorder()
    }
    hostSession.drainHaptics()
    hostSession.drainCommits()
    if hostSession.applyReorderVisuals(now: touch.timestamp) || active {
      hostSession.setDisplayLink(true)
    }
    hostSession.scheduleDeadline(now: touch.timestamp)
  }

  override func touchesBegan(_ t: Set<UITouch>, with e: UIEvent) { feed(t, phase: 0) }
  override func touchesMoved(_ t: Set<UITouch>, with e: UIEvent) { feed(t, phase: 1) }
  override func touchesEnded(_ t: Set<UITouch>, with e: UIEvent) { feed(t, phase: 2) }
  override func touchesCancelled(_ t: Set<UITouch>, with e: UIEvent) { feed(t, phase: 3) }

  override func reset() {
    if activeTouch != nil {
      activeTouch = nil
      if hostSession.reorderContact.release(self), let raw = hostSession.raw {
        let now = CACurrentMediaTime()
        if hostSession.refreshReorder(now: now, inputHandle: handleNode) {
          exact_gesture_reorder_cancel(raw, now)
        }
      }
    }
    super.reset()
  }

  func gestureRecognizer(
    _ g: UIGestureRecognizer, shouldBeRequiredToFailBy other: UIGestureRecognizer
  ) -> Bool { (other.view as? UIScrollView)?.panGestureRecognizer === other }
}

// The handle owns delivery. Every lookup walks the mounted scene, so two
// keyed sheets with the same authored id cannot move each other's contents.
@MainActor
private func dragTarget(_ host: SessionView, _ id: UInt64, _ depth: UInt32) -> UInt32? {
  guard let snap = host.snapshot, depth > 0 else { return nil }
  var node = UInt32(id)
  for _ in 0..<depth {
    guard let next = UInt32(exactly: snap.parent(node)) else { return nil }
    node = next
  }
  return node
}

@MainActor
final class ExactHeightDrag: UIPanGestureRecognizer, UIGestureRecognizerDelegate {
  weak var session: GestureSessionHost?
  let node: UInt64
  let depth: UInt32
  private weak var touchedView: UIView?
  private weak var sheet: UIView?
  private var targetNode: UInt32 = 0
  private var pinnedBottom = false
  private var start: CGFloat = 0

  init(_ session: GestureSessionHost, _ node: UInt64, _ depth: UInt32) {
    self.session = session
    self.node = node
    self.depth = depth
    super.init(target: nil, action: nil)
    maximumNumberOfTouches = 1
    delegate = self
    addTarget(self, action: #selector(step))
  }

  func gestureRecognizer(_ recognizer: UIGestureRecognizer, shouldReceive touch: UITouch) -> Bool {
    touchedView = touch.view
    return true
  }

  func gestureRecognizerShouldBegin(_ recognizer: UIGestureRecognizer) -> Bool {
    sheetCanBegin(velocity(in: view?.window), at: touchedView, within: view)
  }

  func gestureRecognizer(
    _ gestureRecognizer: UIGestureRecognizer, shouldBeRequiredToFailBy other: UIGestureRecognizer
  ) -> Bool { (other.view as? UIScrollView)?.panGestureRecognizer === other }

  private func display(_ height: CGFloat) {
    guard let sheet else { return }
    let sheetLayer = sheet.layer
    let host = session?.sessionView
    let paint = host.flatMap {
      $0.views[targetNode] === sheet ? $0.reorderPaintLayer(targetNode) : nil
    }
    if let host {
      cancelFoldAnimations(host, sheetLayer, verticalOnly: true)
      if let paint, paint !== sheetLayer {
        cancelFoldAnimations(host, paint, verticalOnly: true)
      }
    }
    CATransaction.begin()
    CATransaction.setDisableActions(true)
    resizeHeightDrag(sheetLayer, to: height, pinnedBottom: pinnedBottom)
    if let paint, paint !== sheetLayer {
      resizeHeightDrag(paint, to: height, pinnedBottom: pinnedBottom)
    }
    CATransaction.commit()
  }

  func cancelHold() {
    if sheet != nil { display(start) }
    syncFoldHeightDrag(self, node: targetNode, view: nil, active: false)
    sheet = nil
    targetNode = 0
  }

  @objc private func step() {
    guard let host = session?.sessionView, host.views[UInt32(node)] === view,
      let id = dragTarget(host, node, depth), let target = host.views[id]
    else {
      cancelHold()
      return
    }
    switch state {
    case .began:
      guard let row = host.snapshot?.node(id) else { return }
      pinnedBottom = row.flags & SceneFlag.heightDragPinnedBottom != 0
      sheet = target
      targetNode = id
      start = target.bounds.height
      syncFoldHeightDrag(self, node: id, view: target, active: true)
      display(max(0, start - translation(in: target.window).y))
    case .changed:
      guard target === sheet else {
        cancelHold()
        return
      }
      display(max(0, start - translation(in: target.window).y))
    case .ended:
      guard target === sheet else {
        cancelHold()
        return
      }
      let height = max(0, start - translation(in: target.window).y)
      let payload = "\(Double(height)),\(Double(-velocity(in: target.window).y))"
      cancelHold()
      session?.onCommit?(node, SceneNativeEvent.heightrelease.rawValue, payload)
    case .cancelled, .failed: cancelHold()
    default: break
    }
  }
}
