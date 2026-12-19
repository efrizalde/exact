import UIKit

class ReportingScroll: ReportingScrollBase {
  var reportAxis: UInt32 = 0
}

// Before iOS 17.4 UIKit exposes the animation's end but no in-progress query.
// Observe the native requests without changing their timing or destination.
class CompletionScroll: ReportingScroll {
  var requestedAnimation = false
  override func setContentOffset(_ offset: CGPoint, animated: Bool) {
    requestedAnimation = animated && offset != contentOffset
    super.setContentOffset(offset, animated: animated)
  }
  override func scrollRectToVisible(_ rect: CGRect, animated: Bool) {
    // A reveal with nothing to move has no end callback of its own and
    // can leave an earlier animation running.
    let reachable = rect.intersection(CGRect(origin: .zero, size: contentSize))
    let port = bounds.inset(by: adjustedContentInset)
    if !reachable.isNull && !port.contains(reachable) { requestedAnimation = animated }
    super.scrollRectToVisible(rect, animated: animated)
  }
  var animatingOffset: Bool {
    if #available(iOS 17.4, *) { return isScrollAnimating }
    return requestedAnimation
  }
}

// Each scroller reports its newest offset at most once per run-loop wait (LLP 1172.005 E6).
// The core posts the observation. The companion drains posted input and applies a current report directly.
// The engine decides the list window and edges. UIKit keeps scrolling, deceleration and rubber-banding.
struct ScrollReport {
  weak var view: UIScrollView?
  let session: UInt64, publicationGeneration: UInt32, target: ExactSceneTarget
  let offset: Double, maximum: Double, interactive: Bool, completed: Bool
}
final class ScrollReports {
  var pending: [UInt32: ScrollReport] = [:], observer: CFRunLoopObserver?
  var quiet: [UInt32: (revision: UInt64, bounds: CGSize, lo: Double, hi: Double)] = [:]
  var lastOffset: [UInt32: ScrollOrigins] = [:]
  var moved: [UInt32: UInt32] = [:]
  var applying = false
  func retire(_ id: UInt32) {
    settleWork.removeValue(forKey: id)?.cancel()
    pending.removeValue(forKey: id)
    quiet.removeValue(forKey: id)
    lastOffset.removeValue(forKey: id)
    moved.removeValue(forKey: id)
    skipped.remove(id)
    settle.remove(id)
    scrollingToTop.remove(id)
  }
  var skipped = Set<UInt32>(), scrollingToTop = Set<UInt32>(), settle = Set<UInt32>()
  var settleWork: [UInt32: DispatchWorkItem] = [:]
  #if OBSERVATION || ACCEPTANCE
    var posted = 0
  #endif
  func cancel() {
    observer.map(CFRunLoopObserverInvalidate)
    for work in settleWork.values { work.cancel() }
    (observer, pending, settleWork) = (nil, [:], [:])
  }
}
// A resized scroll view can switch axes. Compare the new position with
// the same coordinate of the preceding sample, before and after adjustment.
struct ScrollOrigins {
  let position: CGPoint
  let raw: CGPoint
  func along(_ across: Bool) -> (position: Double, raw: Double) {
    across ? (Double(position.x), Double(raw.x)) : (Double(position.y), Double(raw.y))
  }
}

@preconcurrency @MainActor
func mainAxis(_ s: UIScrollView) -> (
  offset: Double, maximum: Double, across: Bool, inset: Double, origins: ScrollOrigins, valid: Bool
) {
  let i = s.adjustedContentInset
  let size = s.contentSize
  let port = s.bounds.size
  let raw = s.contentOffset
  // Insets alone can make either axis scroll. Core interprets a listener’s
  // scalar offset on the axis it published with this document.
  let axis = (s as? ReportingScroll)?.reportAxis ?? 0
  let across =
    axis == 0
    ? size.height <= port.height && size.width > stripClipWidth(s as UIView, port.width)
    : axis == 1
  let x = raw.x + i.left
  let y = raw.y + i.top
  let w = size.width + i.left + i.right - port.width
  let h = size.height + i.top + i.bottom - port.height
  let width = max(0, w)
  let height = max(0, h)
  let origins = ScrollOrigins(
    position: CGPoint(x: max(0, min(width, x)), y: max(0, min(height, y))),
    raw: raw)
  return (
    Double(across ? x : y), Double(across ? width : height), across,
    Double(across ? i.left : i.top), origins,
    x.isFinite && y.isFinite && w.isFinite && h.isFinite
  )
}

@inline(__always) private func stripClipWidth<T: UIView>(_: T, _ width: CGFloat) -> CGFloat {
  width
}

extension SessionView: UIScrollViewDelegate {
  // Invert firstVisibleOffset on the reporting axis of the innermost list.
  func restoreRowOffset(_ scroll: UIScrollView, _ rect: CGRect, _ kind: UInt32) {
    let offset = Double(Float(bitPattern: kind ^ Float.infinity.bitPattern))
    let axis = mainAxis(scroll)
    guard offset.isFinite, axis.valid else { return }
    let start = Double(axis.across ? rect.minX : rect.minY)
    let origin = CGFloat(max(0, min(axis.maximum, start + offset)) - axis.inset)
    var next = scroll.contentOffset
    if axis.across { next.x = origin } else { next.y = origin }
    if next != scroll.contentOffset { scroll.setContentOffset(next, animated: false) }
  }

  // The first delegate call may already be a jump. Read the native origin
  // after mounting has established the viewport, extent and adjusted insets.
  func recordMountedScrollOrigins(_ scrolls: Set<UInt32>) {
    for id in scrolls where reports.lastOffset[id] == nil {
      if let scroll = views[id] as? CompletionScroll { recordCompletionOrigin(id, scroll) }
    }
  }
  func recordCompletionOrigin(_ id: UInt32, _ scroll: UIScrollView) {
    // A reach-only list has no velocity sample until its first scroll report.
    guard let node = snapshot?.node(id), node.flags & SceneFlag.scrollCompletion != 0 else {
      return
    }
    let axis = mainAxis(scroll)
    guard axis.valid else { return }
    reports.lastOffset[id] = axis.origins
  }
  func resetRecycledScroll(_ id: UInt32, _ view: UIView) {
    guard let scroll = view as? UIScrollView else { return }
    let delegate = scroll.delegate
    scroll.delegate = nil
    scroll.panGestureRecognizer.isEnabled = false
    if #available(iOS 17.4, *) { scroll.stopScrollingAndZooming() }
    scroll.setContentOffset(.zero, animated: false)
    scroll.panGestureRecognizer.isEnabled = true
    scroll.delegate = delegate
    reports.retire(id)
  }
  func scrollViewWillBeginDragging(_ scroll: UIScrollView) {
    let id = UInt32(clamping: scroll.tag)
    guard views[id] === scroll else { return }
    (scroll as? CompletionScroll)?.requestedAnimation = false
    reports.scrollingToTop.remove(id)
    if reports.pending[id]?.completed == true {
      let generation = snapshot?.node(id)?.generation
      flushReports(finishedOnly: true)
      guard views[id] === scroll, snapshot?.node(id)?.generation == generation else { return }
    }
    reports.settleWork.removeValue(forKey: id)?.cancel()
    beginListGestureHook(self, scroll)
    let axis = mainAxis(scroll)
    if axis.valid { reports.lastOffset[id] = axis.origins }
    scrollDragStartHook(self, id)
  }
  func scrollViewDidScroll(_ scroll: UIScrollView) {
    let id = UInt32(clamping: scroll.tag)
    // A resting touch has no drag-end callback.
    let active = scroll.isDragging || scroll.isDecelerating
    if active { setRowRasterScrollerActive(self, id, true) }
    checkRowRasterPendingScroll(self, scroll)
    rebalanceImagePriorities(self)
    enqueueScroll(
      scroll, allowQuiet: true, interactive: active || reports.scrollingToTop.contains(id))
  }
  func scrollViewDidEndScrollingAnimation(_ scroll: UIScrollView) {
    guard views[UInt32(clamping: scroll.tag)] === scroll, !scroll.isDragging else { return }
    (scroll as? CompletionScroll)?.requestedAnimation = false
    setRowRasterScrollerActive(self, UInt32(clamping: scroll.tag), false)
    flushSkipped(scroll)
  }
  func scrollViewShouldScrollToTop(_ scroll: UIScrollView) -> Bool {
    let id = UInt32(clamping: scroll.tag)
    guard views[id] === scroll else { return false }
    if scroll.contentOffset.y + scroll.adjustedContentInset.top > 0 {
      reports.scrollingToTop.insert(id)
    }
    return true
  }
  func scrollViewDidScrollToTop(_ scroll: UIScrollView) {
    let id = UInt32(clamping: scroll.tag)
    guard views[id] === scroll, reports.scrollingToTop.remove(id) != nil else { return }
    setRowRasterScrollerActive(self, id, false)
    flushSkipped(scroll)
  }
  func scrollViewDidEndDragging(_ scroll: UIScrollView, willDecelerate decelerate: Bool) {
    guard views[UInt32(clamping: scroll.tag)] === scroll else { return }
    if scroll.panGestureRecognizer.state == .cancelled {
      reports.moved.removeValue(forKey: UInt32(clamping: scroll.tag))
    }
    if !decelerate {
      setRowRasterScrollerActive(self, UInt32(clamping: scroll.tag), false)
      flushSkipped(scroll)
    }
  }
  func scrollViewDidEndDecelerating(_ scroll: UIScrollView) {
    guard !scroll.isDragging else { return }
    setRowRasterScrollerActive(self, UInt32(clamping: scroll.tag), false)
    flushSkipped(scroll)
  }
  private func flushSkipped(_ scroll: UIScrollView) {
    let id = UInt32(clamping: scroll.tag)
    guard views[id] === scroll else { return }
    resumeListPlacementsHook(self, scroll)
    reports.settleWork.removeValue(forKey: id)?.cancel()
    setRowRasterScrollerActive(self, id, false)
    if reports.skipped.contains(id) || reports.settle.contains(id) || reports.moved[id] != nil {
      enqueueScroll(scroll, allowQuiet: false, interactive: false, ending: true)
    } else if reports.pending[id]?.completed == true {
      // UIKit can already report the last frame as inactive before this end callback.
      flushReports(finishedOnly: true)
    }
  }
  func enqueueReorderAutoScroll(_ scroll: UIScrollView, interactive: Bool) {
    enqueueScroll(scroll, allowQuiet: interactive, interactive: interactive, ending: !interactive)
  }
  private func scheduleProgrammaticSettle(_ id: UInt32, _ scroll: UIScrollView) {
    // Only schedule one settle timer per idle period; resetting on every 120 Hz scroll
    // tick allocates a DispatchWorkItem + GCD timer 120×/s (~2.7% main CPU).
    guard reports.settleWork[id] == nil else { return }
    let target = mainAxis(scroll).offset
    let item = DispatchWorkItem { [weak self, weak scroll] in
      guard let self, let scroll else { return }
      self.reports.settleWork.removeValue(forKey: id)
      if abs(mainAxis(scroll).offset - target) > 0.5 {
        self.scheduleProgrammaticSettle(id, scroll)
      } else {
        self.flushSkipped(scroll)
      }
    }
    reports.settleWork[id] = item
    DispatchQueue.main.asyncAfter(deadline: .now() + .milliseconds(120), execute: item)
  }
  private func enqueueScroll(
    _ scroll: UIScrollView, allowQuiet: Bool, interactive: Bool, ending: Bool = false
  ) {
    let id = UInt32(clamping: scroll.tag)
    let active = interactive || (!ending && (scroll as? CompletionScroll)?.animatingOffset == true)
    // A new interaction must not absorb the preceding jump, even if it
    // starts before the next run-loop wait. Re-read the snapshot after take.
    if active && reports.pending[id]?.completed == true && views[id] === scroll {
      flushReports(finishedOnly: true)
    }
    guard views[id] === scroll, let snapshot, let node = snapshot.node(id) else { return }
    let (header, axis) = (snapshot.header, mainAxis(scroll))
    guard axis.valid else { return }
    let listens = node.flags & SceneFlag.scrollCompletion != 0
    let offset = listens ? max(0, min(axis.maximum, axis.offset)) : axis.offset
    let port = Double(axis.across ? scroll.bounds.width : scroll.bounds.height)
    let previous = reports.lastOffset.updateValue(axis.origins, forKey: id)?.along(axis.across)
    let delta = previous.map { offset - $0.position } ?? 0
    if allowQuiet && !reports.applying && !axis.across && abs(delta) >= 1 {
      startNearbyImagesHook(self, scroll, delta)
    }
    var completed = false
    if listens {
      // UIKit can keep the raw origin or clamp it when the safe area changes.
      // A distinct jump after a resize still has to finish.
      let old = previous?.position ?? 0
      // Project the previous native origin through the current inset and range.
      // Clamping can hide it while the document is shorter than the port.
      let raw = previous?.raw ?? 0
      let adjusted = max(0, min(axis.maximum, raw + axis.inset))
      let rounding = 4 * max(1, abs(old), abs(raw), abs(axis.inset)).ulp
      if !reports.applying && !ending && abs(offset - min(axis.maximum, old)) > rounding
        && abs(offset - adjusted) > rounding
      {
        reports.moved[id] = node.generation
      }
      // A jump has no end delegate call. Its queued position is already final.
      if !active && !reports.applying {
        completed = reports.moved.removeValue(forKey: id) == node.generation
      }
      if let pending = reports.pending[id], pending.completed,
        pending.view === scroll, pending.session == header.session,
        pending.publicationGeneration == header.generation,
        pending.target.revision == header.revision, pending.target.generation == node.generation
      {
        completed = true
      }
    }
    if allowQuiet, !completed, node.flags & SceneFlag.scrollChanges == 0, let session {
      var q = reports.quiet[id]
      if q?.revision != header.revision || q?.bounds != scroll.bounds.size {
        var (lo, hi) = (0.0, 0.0)
        let ok = exact_session_scroll_quiet(session, id, &lo, &hi)
        q = (header.revision, scroll.bounds.size, ok ? lo : 1, ok ? hi : -1)
        reports.quiet[id] = q
      }
      let lead = abs(delta) > 40 ? delta * (abs(delta) > port * 0.25 ? 4.5 : 2.0) : 0
      let projected = offset + lead
      if let q, offset >= q.lo && offset <= q.hi && projected >= q.lo && projected <= q.hi {
        reports.pending.removeValue(forKey: id)
        reports.skipped.insert(id)
        if !active && !listens { scheduleProgrammaticSettle(id, scroll) }
        return
      }
    }
    let rawLead = abs(delta) > 120 && abs(delta) < port * 2.8 ? delta * 1.15 : 0
    let clampedLead = max(-port * 0.85, min(port * 0.85, rawLead))
    // Prefetch may lead the finger. Authored scroll actions read the view itself.
    let predict =
      allowQuiet && node.flags & (SceneFlag.scrollChanges | SceneFlag.scrollCompletion) == 0
    let reportOffset = predict ? max(0, min(axis.maximum, offset + clampedLead)) : axis.offset
    reports.settleWork.removeValue(forKey: id)?.cancel()
    reports.skipped.remove(id)
    if active || (predict && abs(clampedLead) > 0.5) {
      reports.settle.insert(id)
      if !active { scheduleProgrammaticSettle(id, scroll) }
    } else {
      reports.settle.remove(id)
    }
    reports.pending[id] = ScrollReport(
      view: scroll, session: header.session, publicationGeneration: header.generation,
      target: ExactSceneTarget(revision: header.revision, node: id, generation: node.generation),
      offset: reportOffset, maximum: axis.maximum, interactive: active, completed: completed)
    // A direct jump can follow an end callback before the run loop waits.
    if ending && completed {
      flushReports(finishedOnly: true)
      return
    }
    // Send a lone fast prefetch early. Keep authored offsets coalesced
    // and preserve scene order when more than one scroller has moved.
    if predict && abs(delta) > 60 && reports.pending.count == 1 {
      flushReports()
      return
    }
    guard reports.observer == nil else { return }
    let observer = CFRunLoopObserverCreateWithHandler(
      nil, CFRunLoopActivity.beforeWaiting.rawValue, false, 1_000_000
    ) { [weak self] _, _ in self?.flushReports() }
    reports.observer = observer
    CFRunLoopAddObserver(CFRunLoopGetMain(), observer, .commonModes)
  }
  func flushReports(finishedOnly: Bool = false) {
    let pending: [UInt32: ScrollReport]
    // A take can acknowledge a new scene. Dispatch all finished jumps
    // from this scene together, leaving live positions to coalesce.
    if finishedOnly && reports.pending.count > 1 {
      pending = reports.pending.filter { !$0.value.interactive }
      for key in pending.keys { reports.pending.removeValue(forKey: key) }
    } else {
      pending = reports.pending
      reports.pending.removeAll(keepingCapacity: true)
    }
    if reports.pending.isEmpty {
      reports.observer.map(CFRunLoopObserverInvalidate)
      reports.observer = nil
    }
    guard let session = session else { return }
    var sent = false
    // Reports go in the scene's order, which is every engine's. An id says which node
    // reported and never which reported first; one no longer shown follows the rest.
    let scene = pending.count < 2 ? nil : snapshot
    let placed = pending.map { (scene?.place($0.key) ?? Int.max, $0.key, $0.value) }
    for (_, id, report) in placed.sorted(by: { $0.0 < $1.0 }) {
      guard let scroll = report.view, views[id] === scroll else { continue }
      var target = report.target
      var offset = report.offset
      var maximum = report.maximum
      // An adjacent completion may already have advanced the scene.
      // Sample live motion again only on the surviving native view.
      if report.interactive, let snapshot, snapshot.header.revision != target.revision {
        let header = snapshot.header
        guard header.session == report.session, header.generation == report.publicationGeneration,
          snapshot.node(id)?.generation == target.generation
        else { continue }
        target = ExactSceneTarget(
          revision: header.revision, node: id, generation: target.generation)
        let axis = mainAxis(scroll)
        guard axis.valid else { continue }
        maximum = axis.maximum
        offset = axis.offset
      }
      sent = true
      exact_session_scroll_interactive(session, report.interactive)
      if !postScroll(
        session, report.session, report.publicationGeneration, &target, offset, maximum,
        report.completed)
      {
        refuse(sessionError())
      }
    }
    exact_session_scroll_interactive(session, false)
    if sent { take() }
  }
  func resetRenewedViews(_ touched: Set<UInt32>) {
    guard let session else { return }
    var ids: [UInt32] = []
    withUnsafeMutablePointer(to: &ids) { ptr in
      exact_session_take_renewed(session, ptr) {
        $0?.assumingMemoryBound(to: [UInt32].self).pointee.append($1)
      }
    }
    for id in ids {
      if let scroll = views[id] as? UIScrollView {
        resetRecycledScroll(id, scroll)
        recordCompletionOrigin(id, scroll)
      } else {
        reports.retire(id)
      }
      #if IMAGES
        if touched.contains(id) { (views[id] as? SceneImageView)?.renewed = true }
      #endif
    }
  }
  private func postScroll(
    _ session: UnsafeMutableRawPointer, _ identity: UInt64, _ publicationGeneration: UInt32,
    _ target: inout ExactSceneTarget, _ offset: Double, _ maximum: Double, _ completed: Bool
  ) -> Bool {
    #if OBSERVATION || ACCEPTANCE
      reports.posted += 1
    #endif
    #if RESIDENT
      return exact_host_scrolled(
        session, identity, publicationGeneration, &target, offset, maximum, completed)
    #elseif IMAGE_REPORTS
      return exact_images_scrolled(session, identity, &target, offset, maximum, completed)
    #else
      return exact_session_scrolled(
        session, identity, publicationGeneration, &target, offset, maximum, completed)
    #endif
  }
}
@inline(__always)
private func setRowRasterScrolling<T: UIView>(_: T, _: Bool) {}
@inline(__always)
private func setRowRasterScrollerActive<T: UIView>(_: T, _: UInt32, _: Bool) {}
@inline(__always)
private func checkRowRasterPendingScroll<T: UIView>(_: T, _: UIScrollView) {}
@inline(__always)
private func startNearbyImagesHook<T: UIView>(_: T, _: UIScrollView, _: Double) {}
@inline(__always)
private func rebalanceImagePriorities<T: UIView>(_: T) {}
@inline(__always)
private func scrollDragStartHook<T: UIView>(_: T, _: UInt32) {}
@inline(__always)
private func beginListGestureHook<T: UIView>(_: T, _: UIScrollView) {}
@inline(__always)
private func resumeListPlacementsHook<T: UIView>(_: T, _: UIScrollView) {}
