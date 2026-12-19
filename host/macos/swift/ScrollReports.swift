import AppKit

// Vertical track endpoints use top and bottom. Horizontal endpoints use left and right.
struct MacScrollPolicy: Equatable {
  var manual, automaticIndicators: Bool
  var content, track: NSEdgeInsets

  // AppKit adds the content inset to each endpoint.
  func offsets(safe: NSEdgeInsets, inset: NSEdgeInsets) -> NSEdgeInsets {
    let base = automaticIndicators ? safe : NSEdgeInsets()
    return NSEdgeInsets(
      top: base.top + track.top - inset.top, left: base.left + track.left - inset.left,
      bottom: base.bottom + track.bottom - inset.bottom,
      right: base.right + track.right - inset.right)
  }

  static func == (a: Self, b: Self) -> Bool {
    a.manual == b.manual && a.automaticIndicators == b.automaticIndicators
      && NSEdgeInsetsEqual(a.content, b.content) && NSEdgeInsetsEqual(a.track, b.track)
  }
}

struct MacWheelState {
  var unsentBegan: NSEvent?
  var dragging = false
  weak var parent: SceneScrollView?
  // A retired parent must not hand its remaining events to a different list.
  var parentIncarnation: UInt64?
}

/// Sequence zero signals a gesture epoch. Sample the clip when sending the answer.
struct MacPlacementAnswer {
  weak var view: SceneScrollView?
  let node, generation, sequence, epoch, run: UInt32
  let applied: Double
  let cancelled: Bool
}

struct MacScrollReport {
  weak var view: SceneScrollView?
  let session: UInt64
  let publicationGeneration: UInt32
  let target: ExactSceneTarget
  let offset: Double, maximum: Double
  let across: Bool, interactive: Bool
  var completed: Bool
}

final class MacScrollReports {
  var deferredDocuments: [ObjectIdentifier: FlippedDocumentView] = [:]

  var pending: [UInt32: MacScrollReport] = [:]
  var answers: [MacPlacementAnswer] = []
  var observer: CFRunLoopObserver?
  var needsFlushAfterDrain = false, flushingAfterDrain = false
  var quiet: [UInt32: (revision: UInt64, bounds: CGSize, lo: Double, hi: Double)] = [:]
  enum Settlement { case quiet, interactive }
  var due: [UInt32: Settlement] = [:]
  var quietHitCount = 0, postedCount = 0

  // Recheck the new geometry on every revision, even if only a label changed.
  @MainActor func revisitOrder(_ parents: inout [ObjectIdentifier: NSView]) {
    for (key, doc) in deferredDocuments {
      doc.pendingOrder = nil
      parents[key] = doc
    }
    deferredDocuments.removeAll(keepingCapacity: true)
  }

  func cancel() {
    if let obs = observer { CFRunLoopObserverInvalidate(obs) }
    observer = nil
    needsFlushAfterDrain = false
    pending.removeAll(keepingCapacity: true)
  }
}

@discardableResult
func flushAppScrollReports(_ host: SessionView, beforeDrop: Bool = false) -> Bool {
  guard let reports = host.scrollReportsStorage as? MacScrollReports else { return true }
  guard !reports.flushingAfterDrain else { return false }
  let needsFlush = beforeDrop ? !reports.pending.isEmpty : reports.needsFlushAfterDrain
  guard needsFlush || !reports.answers.isEmpty else { return true }
  reports.flushingAfterDrain = true
  defer { reports.flushingAfterDrain = false }
  host.flushMacScrollReports()
  return reports.pending.isEmpty && reports.answers.isEmpty
}

/// Count displacement once per node generation (LLP 1172.002.001 D2, D3).
struct MacAppliedPlacement {
  let generation: UInt32
  var sequence: UInt32 = 0, run: UInt32 = 0, epoch: UInt32 = 0
  var total = 0.0
  var gesture = false
  enum DeferredEnd { case none, held, left }
  var end = DeferredEnd.none
  /// The clip offset when a gesture deferred a displacement.
  var deferred: (run: UInt32, offset: CGFloat)?
}

extension SessionView {
  var scrollReports: MacScrollReports {
    if let existing = scrollReportsStorage as? MacScrollReports { return existing }
    let created = MacScrollReports()
    scrollReportsStorage = created
    return created
  }

  func clearMacScrollReports(for id: UInt32) {
    guard let reports = scrollReportsStorage as? MacScrollReports else { return }
    reports.pending.removeValue(forKey: id)
    reports.answers.removeAll { $0.node == id }
    reports.quiet.removeValue(forKey: id)
    reports.due.removeValue(forKey: id)
  }

  func armMacScrollFlush() {
    guard scrollReports.observer == nil else { return }
    // A busy loop may skip sleep. Give the worker the latest clip before the next input.
    let activities: CFRunLoopActivity =
      macCoreOffMain ? [.beforeSources, .beforeWaiting] : .beforeWaiting
    let obs = CFRunLoopObserverCreateWithHandler(nil, activities.rawValue, false, 1_000_000) {
      [weak self] _, _ in
      self?.flushMacScrollReports()
    }
    scrollReports.observer = obs
    CFRunLoopAddObserver(CFRunLoopGetMain(), obs, .commonModes)
  }

  func flushMacScrollSettled(_ scroll: SceneScrollView) {
    if scrollReports.due[scroll.nodeId] != nil || scroll.movedGeneration != nil {
      enqueueMacScroll(scroll, allowQuiet: false, interactive: false)
      flushMacScrollReports(finishedOnly: true)
    }
    // The pointer can stay still as the row beneath it changes.
    refreshPointerTarget()
  }

  /// Send placement answers in order with the offset a report of each list carries,
  /// so core recognises its echo (LLP 1172.002.001 D2). A full worker queue keeps the rest.
  func flushMacListPlacements() -> Bool {
    guard let session, let snapshot, !scrollReports.answers.isEmpty else { return false }
    let h = snapshot.header
    var sent = false
    var consumed = 0
    for answer in scrollReports.answers {
      if let view = answer.view, views[answer.node] === view, view.nodeId == answer.node,
        snapshot.node(answer.node)?.generation == answer.generation
      {
        var target = ExactSceneTarget(
          revision: h.revision, node: answer.node, generation: answer.generation)
        let placed = appListPlaced(
          session, h.session, h.generation, &target, answer.sequence, answer.epoch, answer.run,
          answer.applied, view.mainAxis().offset, answer.cancelled)
        // A direct session records its refusal for the next take.
        guard placed || !macCoreOffMain else { break }
        sent = sent || placed
      }
      consumed += 1
    }
    scrollReports.answers.removeFirst(consumed)
    return sent
  }
}
