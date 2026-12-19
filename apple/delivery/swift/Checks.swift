@MainActor
private func publishCheck(
  _ view: SessionView, _ status: DeliveryHost.CheckStatus, _ sequence: UInt64, _ staged: Bool
) {
  guard let session = view.session else { return }
  if deliveryChecked(session, status.code, sequence, staged) {
    view.take()
  } else {
    view.refuse("Could not deliver the update check to exactDelivery()")
  }
}

@MainActor
func markDeliveryFirstPixel(_ view: SessionView) {
  guard let host = DeliveryHost.attached(to: view) else { return }
  host.observeChecks(view) { [weak view, weak host] status, sequence, staged in
    guard let view, let host, DeliveryHost.attached(to: view) === host else { return }
    publishCheck(view, status, sequence, staged)
  }
  host.notifyFirstPixelAndScheduleHealth()
}

@MainActor
func drainDeliveryChecks(_ view: SessionView) {
  guard let session = view.session, takeDeliveryCheck(session) else { return }
  if let host = DeliveryHost.attached(to: view) {
    host.checkForUpdate()
  } else {
    // A refused bootstrap can leave the embedded plan running without an updater.
    DispatchQueue.main.async { [weak view] in
      guard let view, DeliveryHost.attached(to: view) == nil else { return }
      publishCheck(view, .failed, 0, false)
    }
  }
}
