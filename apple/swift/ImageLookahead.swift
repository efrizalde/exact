import UIKit

@MainActor func renewNearbyImagesHook(_ view: SessionView) {
  view.renewNearbyImages()
}

@MainActor func startNearbyImagesHook(_ view: SessionView, _ scroll: UIScrollView, _ delta: Double)
{
  view.startNearbyImages(scroll, delta)
}

extension SessionView {
  private func clearNearbyImages() {
    imageLoader.lastLookahead = nil
    imageLoader.nearby.replace([], start: nil, cancel: imageLoader.cancel)
  }

  // A publication can retire a list or replace its data without another scroll callback.
  func renewNearbyImages() {
    guard !imageLoader.nearby.isEmpty else { return }
    guard let last = imageLoader.lastLookahead, let scroll = views[last.list] as? UIScrollView
    else {
      return clearNearbyImages()
    }
    startNearbyImages(scroll, last.forward ? 1 : -1, retainOnly: true)
  }

  func startNearbyImages(_ scroll: UIScrollView, _ delta: Double, retainOnly: Bool = false) {
    guard !imageLoader.nearby.exhausted, let slow = imageLoader.slowSite else { return }
    guard let session, let snapshot else { return clearNearbyImages() }
    let list = UInt32(clamping: scroll.tag)
    guard slow.deadline > ProcessInfo.processInfo.systemUptime,
      abs(delta) < scroll.bounds.height / 4
    else {
      if imageLoader.lastLookahead?.list == list {
        clearNearbyImages()
      }
      return
    }
    let forward = delta > 0
    let revision = snapshot.header.revision
    if let last = imageLoader.lastLookahead, last == (list, revision, forward) { return }
    if !retainOnly { imageLoader.lastLookahead = (list, revision, forward) }
    for (id, item) in views {
      guard let photo = item as? SceneImageView, !photo.isHidden,
        photo.bounds.width >= scroll.bounds.width / 2,
        photo.bounds.height >= scroll.bounds.height / 6,
        photo.isDescendant(of: scroll),
        photo.convert(photo.bounds, to: scroll).intersects(scroll.bounds),
        let spec = photo.nearbySpec, spec.url.host == slow.host, let node = snapshot.node(id)
      else { continue }
      var target = ExactSceneTarget(revision: revision, node: id, generation: node.generation)
      var sources = [String]()
      withUnsafeMutablePointer(to: &sources) { context in
        exact_images_ahead(session, list, &target, forward, context) { opaque, bytes, count in
          guard let bytes, let opaque else { return }
          opaque.assumingMemoryBound(to: [String].self).pointee.append(
            String(decoding: UnsafeBufferPointer(start: bytes, count: count), as: UTF8.self))
        }
      }
      guard !sources.isEmpty else { continue }
      let urls = sources.compactMap { nearbyImageURL($0, from: spec.url) }
      let loader = imageLoader
      loader.nearby.replace(
        urls,
        start: retainOnly
          ? nil
          : { url, done in
            loader.load(
              url, pixels: spec.pixels, fit: spec.fit, scale: spec.scale, priority: .nearby
            ) { _ in done() }
          }, cancel: loader.cancel)
      return
    }
    imageLoader.nearby.replace([], start: nil, cancel: imageLoader.cancel)
  }
}
