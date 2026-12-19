// A worker frame can supersede a queued report. Start each revision with
// what the engine actually saw and sample after AppKit has tiled the clip.
@MainActor final class MacScrollGeometry {
  private enum Reading: Equatable {
    case detached
    case mounted(SIMD4<Float>, SIMD4<Float>, SIMD4<Float>)

    static func mounted(_ sample: ExactScrollMeasurement) -> Reading {
      let e = sample.adjusted
      let f = sample.frame
      let c = sample.content
      return .mounted(
        SIMD4(e.top, e.right, e.bottom, e.left), SIMD4(f.x, f.y, f.width, f.height),
        SIMD4(c.x, c.y, c.width, c.height))
    }
  }

  private var pending = false
  private var refused = false
  private var revision: UInt64?
  private var reported: [UInt32: Reading] = [:]

  func schedule(_ host: SessionView, node: UInt32? = nil) {
    guard !pending else { return }
    if let node, reported[node] == nil { return }
    pending = true
    DispatchQueue.main.async { [weak host] in
      self.pending = false
      guard let host, !host.retired else { return }
      self.sample(host)
    }
  }

  func retry(_ host: SessionView) {
    if refused { schedule(host) }
  }

  private func sample(_ host: SessionView) {
    guard let session = host.session, let current = host.snapshot?.header.revision else { return }
    if current != revision {
      revision = current
      reported.removeAll(keepingCapacity: true)
    }
    refused = false
    var cursor = 0
    var id = ExactContentOwnerId()
    var fields: UInt8 = 0
    var prior = ExactScrollMeasurement()
    var changed = false
    while true {
      let target = nextMacScrollGeometry(session, &cursor, &id, &fields, &prior)
      guard target != 0 else { break }
      guard let port = host.views[id.node] as? SceneScrollView,
        host.snapshot?.node(id.node)?.generation == id.generation
      else { continue }
      if macCoreOffMain && reported[id.node] == nil {
        reported[id.node] = target == 2 ? .mounted(prior) : .detached
      }
      let reading: Reading
      var sample = ExactScrollMeasurement()
      if port.window != nil {
        func rect(_ r: CGRect) -> ExactSegmentRect {
          ExactSegmentRect(
            x: Float(r.origin.x), y: Float(r.origin.y), width: Float(r.width),
            height: Float(r.height))
        }
        if fields & 1 != 0 {
          let e = port.contentView.contentInsets
          sample.adjusted = ExactSafeAreaInsets(
            top: Float(e.top), right: Float(e.right), bottom: Float(e.bottom), left: Float(e.left))
        }
        if fields & 2 != 0 {
          sample.frame = rect(port.bounds)
          if fields & 8 == 0 { sample.frame.x = 0 }
          if fields & 16 == 0 { sample.frame.y = 0 }
        }
        if fields & 4 != 0 { sample.content = rect(port.documentView?.frame ?? .zero) }
        reading = .mounted(sample)
      } else {
        reading = .detached
      }
      guard reading != reported[id.node] else { continue }
      let status: Int32
      switch reading {
      case .mounted:
        status = exact_session_update_scroll_geometry(session, current, id, &sample)
      case .detached:
        status = exact_session_update_scroll_geometry(session, current, id, nil)
      }
      if status >= 0 { reported[id.node] = reading }
      if status == -2 { refused = true }
      if status > 0 { changed = true }
    }
    if changed && !macCoreOffMain { host.take() }
  }
}
