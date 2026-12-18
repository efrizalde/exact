import UIKit

// Only ports named by a reader bind to a host. UIKit can adjust the inset
// between scene publications, including during a navigation bar transition.
class GeometryScroll: GeometryScrollBase {
  fileprivate weak var geometryHost: SessionView?
  private var pendingSample = false

  override func adjustedContentInsetDidChange() {
    super.adjustedContentInsetDidChange()
    requestSample()
  }

  override func didMoveToWindow() {
    super.didMoveToWindow()
    requestSample()
  }

  private func requestSample() {
    guard !pendingSample, let host = geometryHost, host.acknowledgement == nil,
      let node = UInt32(exactly: tag), let generation = host.snapshot?.node(node)?.generation
    else { return }
    pendingSample = true
    DispatchQueue.main.async { [weak self, weak host] in
      guard let self else { return }
      self.pendingSample = false
      guard let host, self.geometryHost === host, host.acknowledgement == nil,
        host.views[node] === self, host.snapshot?.node(node)?.generation == generation
      else { return }
      if self.report(host, ExactContentOwnerId(node: node, generation: generation)) {
        host.take()
      }
    }
  }

  fileprivate func report(_ host: SessionView, _ id: ExactContentOwnerId) -> Bool {
    guard let session = host.session, let revision = host.snapshot?.header.revision else {
      return false
    }
    guard window != nil else {
      return exact_session_update_scroll_geometry(session, revision, id, nil) > 0
    }
    let edges = adjustedContentInset
    var sample = ExactSafeAreaInsets(
      top: Float(edges.top), right: Float(edges.right), bottom: Float(edges.bottom),
      left: Float(edges.left))
    return exact_session_update_scroll_geometry(session, revision, id, &sample) > 0
  }
}

// The acknowledgement already schedules a take. Sample once after layout,
// including first mounts and readers that changed targets.
@MainActor func sampleScrollGeometry(_ host: SessionView) {
  guard let session = host.session else { return }
  var cursor = 0
  var id = ExactContentOwnerId()
  while exact_session_next_scroll_geometry(session, &cursor, &id) {
    guard let port = host.views[id.node] as? GeometryScroll,
      host.snapshot?.node(id.node)?.generation == id.generation
    else { continue }
    port.geometryHost = host
    _ = port.report(host, id)
  }
}
