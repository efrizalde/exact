extension SceneScrollView {
  var displayBand: NSRect {
    contentView.bounds.insetBy(dx: -120, dy: -max(240, contentView.bounds.height * 0.5))
  }

  func flushDeferredDisplays() {
    guard let deferred = deferredDisplays else { return }
    preparedBand = displayBand
    for view in deferred.allObjects
    where view.enclosingScrollView !== self
      || view.convert(view.bounds, to: contentView).intersects(preparedBand)
    {
      deferred.remove(view)
      view.needsDisplay = true
    }
    if deferred.count == 0 { deferredDisplays = nil }
  }
}

@MainActor func deferMacScrollText(_ view: NSView) -> Bool {
  guard let s = view.enclosingScrollView as? SceneScrollView,
    !s.contentView.bounds.isEmpty
  else { return false }
  let band = s.displayBand
  guard !view.convert(view.bounds, to: s.contentView).intersects(band) else { return false }
  // A small clip move within the prepared area needs no scan of distant labels.
  if s.deferredDisplays == nil {
    s.deferredDisplays = .weakObjects()
    s.preparedBand = band
  } else {
    s.preparedBand = s.preparedBand.intersection(band)
  }
  s.deferredDisplays?.add(view)
  return true
}
