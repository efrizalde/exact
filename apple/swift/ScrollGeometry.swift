import UIKit

// Only ports named by a reader bind to a host. UIKit can adjust the inset
// between scene publications, including during a navigation bar transition.
class GeometryScroll: GeometryScrollBase {
  fileprivate weak var geometryHost: SessionView?
  fileprivate var geometryFields: UInt8 = 0
  private var pendingSample = false
  private var lastGuides: (CGRect, CGRect)?

  // UIKit moves the frame guide with the bounds. A size-only reader should
  // not send a report for every change in content offset.
  private func guides() -> (CGRect, CGRect) {
    var frame = CGRect.zero
    var content = CGRect.zero
    if geometryFields & 2 != 0 {
      frame = frameLayoutGuide.layoutFrame
      if frame.size == .zero && bounds.size != .zero {
        frame = CGRect(origin: .zero, size: bounds.size)
      }
      if geometryFields & 8 == 0 { frame.origin.x = 0 }
      if geometryFields & 16 == 0 { frame.origin.y = 0 }
    }
    if geometryFields & 4 != 0 {
      content = contentLayoutGuide.layoutFrame
      // With manual content sizing UIKit can leave the guide unallocated.
      if content.size == .zero && contentSize != .zero {
        content = CGRect(origin: .zero, size: contentSize)
      }
    }
    return (frame, content)
  }

  override func layoutSubviews() {
    super.layoutSubviews()
    if let lastGuides, !pendingSample, guides() != lastGuides { requestSample() }
  }

  override func adjustedContentInsetDidChange() {
    super.adjustedContentInsetDidChange()
    if geometryFields & 1 != 0 { requestSample() }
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
    var sample = ExactScrollMeasurement()
    if geometryFields & 1 != 0 {
      let edges = adjustedContentInset
      sample.adjusted = ExactSafeAreaInsets(
        top: Float(edges.top), right: Float(edges.right), bottom: Float(edges.bottom),
        left: Float(edges.left))
    }
    if geometryFields & 6 != 0 {
      func rect(_ r: CGRect) -> ExactSegmentRect {
        ExactSegmentRect(
          x: Float(r.origin.x), y: Float(r.origin.y),
          width: Float(r.width), height: Float(r.height))
      }
      let measured = guides()
      lastGuides = measured
      sample.frame = rect(measured.0)
      sample.content = rect(measured.1)
    } else {
      lastGuides = nil
    }
    return exact_session_update_scroll_geometry(session, revision, id, &sample) > 0
  }
}

// The acknowledgement already schedules a take. Sample once after layout,
// including first mounts and readers that changed targets.
@MainActor func sampleScrollGeometry(_ host: SessionView) {
  guard let session = host.session else { return }
  var cursor = 0
  var id = ExactContentOwnerId()
  while true {
    let fields = exact_session_next_scroll_geometry(session, &cursor, &id)
    guard fields != 0 else { break }
    guard let port = host.views[id.node] as? GeometryScroll,
      host.snapshot?.node(id.node)?.generation == id.generation
    else { continue }
    port.geometryHost = host
    port.geometryFields = fields
    _ = port.report(host, id)
  }
}
