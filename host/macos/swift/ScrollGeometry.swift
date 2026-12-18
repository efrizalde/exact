// A worker frame can supersede a queued report. Start each revision with
// what the engine actually saw and sample after AppKit has tiled the clip.
@MainActor final class MacScrollGeometry {
  private enum Reading: Equatable {
    case detached
    case mounted(SIMD4<Float>)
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
    var prior = ExactSafeAreaInsets()
    var changed = false
    while true {
      let target = nextMacScrollGeometry(session, &cursor, &id, &prior)
      guard target != 0 else { break }
      guard let port = host.views[id.node] as? SceneScrollView,
        host.snapshot?.node(id.node)?.generation == id.generation
      else { continue }
      if macCoreOffMain && reported[id.node] == nil {
        reported[id.node] =
          target == 2
          ? .mounted(SIMD4(prior.top, prior.right, prior.bottom, prior.left)) : .detached
      }
      let e = port.contentView.contentInsets
      let reading: Reading =
        port.window == nil
        ? .detached : .mounted(SIMD4(Float(e.top), Float(e.right), Float(e.bottom), Float(e.left)))
      guard reading != reported[id.node] else { continue }
      let status: Int32
      switch reading {
      case .mounted(let edges):
        var sample = ExactSafeAreaInsets(
          top: edges.x, right: edges.y, bottom: edges.z, left: edges.w)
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
