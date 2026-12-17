import ObjectiveC
import UIKit

@MainActor private final class ListPlacementKey {
  static let token = ListPlacementKey()
}

/// What a list's scroll view applied, per node generation: a reused node starts afresh.
private final class AppliedPlacement {
  let generation: UInt32
  var sequence: UInt32 = 0
  var run: UInt32 = 0
  var total: Double = 0
  var epoch: UInt32 = 0
  var gesture = false
  var deferred: (run: UInt32, offset: Double)?

  init(_ generation: UInt32) { self.generation = generation }
}

/// The UIKit consumer of windowed lists' placement requests (LLP 1172.002.001 D2, D3),
/// session-scoped on `Snapshot` (P12). It applies a request after layout, at most
/// once per sequence of a node generation, and answers it with the offset it observed.
/// A live gesture writes nothing: an end published before the gesture began is
/// cancelled, and a displacement waits for rest.
@MainActor private final class ListPlacementHost {
  var states: [UInt32: AppliedPlacement] = [:]

  func state(_ id: UInt32, _ generation: UInt32) -> AppliedPlacement {
    if let state = states[id], state.generation == generation { return state }
    let state = AppliedPlacement(generation)
    states[id] = state
    return state
  }

  private static func key() -> UnsafeRawPointer {
    UnsafeRawPointer(Unmanaged.passUnretained(ListPlacementKey.token).toOpaque())
  }

  static func on(_ snapshot: Snapshot) -> ListPlacementHost {
    if let host = objc_getAssociatedObject(snapshot, key()) as? ListPlacementHost { return host }
    let host = ListPlacementHost()
    objc_setAssociatedObject(snapshot, key(), host, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
    return host
  }
}

extension SessionView {
  /// Track the lists whose placement rows a revision upserted or removed.
  func noteListPlacements(_ nodes: [UInt32]) {
    guard let snapshot else { return }
    let host = ListPlacementHost.on(snapshot)
    // Acknowledging a request removes its row, but the list keeps its input epoch.
    for (id, state) in host.states where snapshot.node(id)?.generation != state.generation {
      host.states.removeValue(forKey: id)
    }
    for id in nodes {
      guard let _: ExactSceneScrollPlacement = snapshot.row(id, .scrollplacement),
        let node = snapshot.node(id)
      else { continue }
      _ = host.state(id, node.generation)
    }
  }

  /// A gesture begins a new input epoch for its list, which core stamps on later requests.
  func beginListGesture(_ scroll: UIScrollView) {
    let id = UInt32(clamping: scroll.tag)
    guard views[id] === scroll, let session, let snapshot, let node = snapshot.node(id) else {
      return
    }
    let state = ListPlacementHost.on(snapshot).state(id, node.generation)
    state.epoch &+= 1
    state.gesture = true
    answer(
      session, snapshot, scroll, node.generation,
      (sequence: 0, epoch: state.epoch, run: 0, applied: 0, cancelled: false))
  }

  /// Deliver rest after the last report. The same scroll view can start another drag
  /// or be recycled before the queued callback runs.
  func resumeListPlacements(_ scroll: UIScrollView) {
    let id = UInt32(clamping: scroll.tag)
    guard let snapshot, let state = ListPlacementHost.on(snapshot).states[id] else { return }
    let epoch = state.epoch
    DispatchQueue.main.async { [weak self, weak scroll, weak snapshot, weak state] in
      guard let self, let scroll, let snapshot, self.snapshot === snapshot,
        let state, state.epoch == epoch, self.views[id] === scroll, let session = self.session,
        !scroll.isDragging, !scroll.isDecelerating
      else { return }
      if state.gesture {
        state.gesture = false
        self.answer(
          session, snapshot, scroll, state.generation,
          (sequence: 0, epoch: epoch, run: 0, applied: 0, cancelled: false))
      }
      self.applyListPlacements()
    }
  }

  /// Apply each outstanding request the shown snapshot carries.
  func applyListPlacements() {
    guard let session, let snapshot else { return }
    let host = ListPlacementHost.on(snapshot)
    var answered = false
    for id in host.states.keys.sorted() {
      guard let state = host.states[id], let scroll = views[id] as? UIScrollView,
        let node = snapshot.node(id), state.generation == node.generation
      else { continue }
      guard let row: ExactSceneScrollPlacement = snapshot.row(id, .scrollplacement) else {
        state.deferred = nil
        continue
      }
      guard row.sequence > state.sequence else { continue }
      let epoch = state.epoch
      // A resting touch has no drag-end callback to retry a deferred request.
      let live = state.gesture || scroll.isDragging || scroll.isDecelerating
      let stale = row.kind == 0 && row.input_epoch < epoch
      if state.deferred?.run != row.run { state.deferred = nil }
      if live && !stale {
        if row.kind == 1, state.deferred == nil {
          state.deferred = (row.run, mainAxis(scroll).offset)
        }
        continue
      }
      // Measure from UIKit’s adjusted origin at both ends, as in a scroll report.
      let departed =
        state.deferred.map {
          abs(mainAxis(scroll).offset - $0.offset) > Double(scroll.bounds.height)
        } ?? false
      state.deferred = nil
      let cancelled = stale || (row.kind == 1 && departed)
      let inset = scroll.adjustedContentInset
      let start = -inset.top
      let end = max(start, scroll.contentSize.height - scroll.bounds.height + inset.bottom)
      if cancelled {
        // Answer without moving: the request no longer holds.
      } else if row.kind == 0 {
        place(scroll, end, start, end)
      } else {
        let done = state.run == row.run ? state.total : 0
        place(scroll, scroll.contentOffset.y + CGFloat(Double(row.total) - done), start, end)
        (state.run, state.total) = (row.run, Double(row.total))
      }
      state.sequence = row.sequence
      answer(
        session, snapshot, scroll, node.generation,
        (
          sequence: row.sequence, epoch: epoch, run: state.run, applied: state.total,
          cancelled: cancelled
        ))
      answered = true
    }
    if answered {
      DispatchQueue.main.async { [weak self, weak snapshot] in
        guard let self, let snapshot, self.snapshot === snapshot else { return }
        self.take()
      }
    }
  }

  private func place(_ scroll: UIScrollView, _ y: CGFloat, _ start: CGFloat, _ end: CGFloat) {
    let y = min(max(y, start), end)
    if y != scroll.contentOffset.y {
      scroll.setContentOffset(CGPoint(x: scroll.contentOffset.x, y: y), animated: false)
    }
  }

  private func answer(
    _ session: UnsafeMutableRawPointer, _ snapshot: Snapshot, _ scroll: UIScrollView,
    _ generation: UInt32,
    _ answer: (sequence: UInt32, epoch: UInt32, run: UInt32, applied: Double, cancelled: Bool)
  ) {
    let h = snapshot.header
    var target = ExactSceneTarget(
      revision: h.revision, node: UInt32(clamping: scroll.tag), generation: generation)
    // The offset a report of this position carries, so its echo is recognised.
    let axis = mainAxis(scroll)
    let offset = max(0, min(axis.maximum, axis.offset))
    if !exact_session_placed(
      session, h.session, h.generation, &target, answer.sequence, answer.epoch, answer.run,
      answer.applied, offset, answer.cancelled)
    {
      refuse(sessionError())
    }
  }
}
