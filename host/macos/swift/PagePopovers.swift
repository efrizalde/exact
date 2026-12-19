import AppKit

// NSPopover sizes this view in window points. Its content keeps session points.
private final class MacPagePopover: NSView {
  var factor: CGFloat = 1

  override func setFrameSize(_ points: NSSize) {
    super.setFrameSize(points)
    setBoundsSize(NSSize(width: points.width / factor, height: points.height / factor))
    subviews.first?.frame = bounds
  }

  override func layout() {
    super.layout()
    // Auto Layout can assign the window size again during a popover resize.
    subviews.first?.frame = bounds
  }
}

func macPopoverContent(_ host: SessionView, _ content: NSView, _ anchor: NSView) -> NSView {
  MainActor.assumeIsolated {
    guard anchor.window === host.window else { return content }
    let container = MacPagePopover()
    container.factor = host.pageZoom.factor
    container.addSubview(content)
    container.setFrameSize(host.pageZoom.points(content.frame.size))
    return container
  }
}

@MainActor func zoomMacPresentations(_ host: SessionView) {
  guard let dialogs = host.dialogHostStorage as? MacDialogHost else { return }
  for pop in dialogs.nativePopovers.popovers {
    guard let container = pop.contentViewController?.view as? MacPagePopover else { continue }
    container.factor = host.pageZoom.factor
    pop.contentSize = host.pageZoom.points(container.bounds.size)
  }
}
