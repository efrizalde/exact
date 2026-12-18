// Decoding can complete after the revision that attached the button. Consult the
// current parent so a reused image cannot update its previous owner.
func refreshMacStatusImage(_ host: SessionView, _ child: UInt32) {
  guard let snapshot = host.snapshot, let id = UInt32(exactly: snapshot.parent(child)),
    let button = macStatusButton(host, id), let image = macStatusImage(host, snapshot, id)
  else { return }
  button.image = image
  button.imagePosition = .imageOnly
  button.title = ""
}

func macStatusImage(_ host: SessionView, _ snapshot: Snapshot, _ id: UInt32) -> NSImage? {
  for child in snapshot.children(id) {
    let source: ExactSceneImageSource? = snapshot.row(child, .imagesource)
    let image: NSImage?
    if source?.kind == 2 {
      let name = stringBytes {
        exact_snapshot_side_text(snapshot.raw, SceneTable.imagesource.rawValue, UInt64(child), $0)
      }
      image = NSImage(systemSymbolName: name, accessibilityDescription: nil)?.copy() as? NSImage
    } else if let view = host.views[child] as? SceneImageView, let bitmap = view.currentImage {
      let scale = 18 / CGFloat(max(bitmap.width, bitmap.height))
      image = NSImage(
        cgImage: bitmap,
        size: NSSize(
          width: CGFloat(bitmap.width) * scale, height: CGFloat(bitmap.height) * scale))
    } else if let view = host.views[child], isMacVectorView(view) {
      image = statusVector(view)
    } else {
      continue
    }
    image?.isTemplate = true
    return image
  }
  return nil
}

// Rasterize at twice the menu-bar size, irrespective of the authored canvas size.
private func statusVector(_ view: NSView) -> NSImage? {
  let size = view.bounds.size
  guard size.width > 0, size.height > 0, let layer = view.layer,
    let context = CGContext(
      data: nil, width: 36, height: 36, bitsPerComponent: 8,
      bytesPerRow: 0, space: CGColorSpaceCreateDeviceRGB(),
      bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
  else { return nil }
  view.layoutSubtreeIfNeeded()
  let scale = 36 / max(size.width, size.height)
  context.translateBy(x: 18, y: 18)
  context.scaleBy(x: scale, y: -scale)
  context.translateBy(x: -size.width / 2, y: -size.height / 2)
  layer.render(in: context)
  guard let bitmap = context.makeImage() else { return nil }
  return NSImage(cgImage: bitmap, size: NSSize(width: 18, height: 18))
}
