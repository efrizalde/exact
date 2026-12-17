import AppKit

// A sheet is a separate drag destination in the same session.
extension AppRoutePane {
  private var dropHost: SessionView? { (window as? MacRouteSheet)?.host }

  override func viewDidMoveToWindow() {
    super.viewDidMoveToWindow()
    if let host = dropHost { registerForDraggedTypes(host.registeredDraggedTypes) }
  }

  override func draggingEntered(_ sender: NSDraggingInfo) -> NSDragOperation {
    draggingUpdated(sender)
  }

  override func draggingUpdated(_ sender: NSDraggingInfo) -> NSDragOperation {
    dropHost?.draggingUpdated(sender) ?? []
  }

  override func draggingExited(_ sender: NSDraggingInfo?) {
    dropHost?.draggingExited(sender)
    super.draggingExited(sender)
  }

  override func performDragOperation(_ sender: NSDraggingInfo) -> Bool {
    dropHost?.performDragOperation(sender) ?? false
  }
}
