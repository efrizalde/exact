// Transport can request the release before the first window creates the shared app.
@MainActor
private final class WindowDelivery {
  let release: WindowRelease?
  var plan: Data? { release?.plan }

  private init(_ delegate: AppDelegate) {
    DeliveryHost.attach(DeliveryHost.launchBundled(), to: delegate)
    release = WindowRelease(delegate)
  }

  static func selected(for delegate: AppDelegate) -> WindowDelivery {
    let key = unsafeBitCast(WindowDelivery.self, to: UnsafeRawPointer.self)
    if let selected = objc_getAssociatedObject(delegate, key) as? WindowDelivery {
      return selected
    }
    let selected = WindowDelivery(delegate)
    objc_setAssociatedObject(delegate, key, selected, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
    return selected
  }

  static func current() -> WindowDelivery? {
    (UIApplication.shared.delegate as? AppDelegate).map { selected(for: $0) }
  }
}

@MainActor func prepareScreenDeliveryPlan(_ screen: ScreenController) -> Data? {
  WindowDelivery.current()?.plan
}

@MainActor func prepareDeliveryHost(_ view: SessionView) {
  guard let delegate = UIApplication.shared.delegate as? AppDelegate else { return }
  DeliveryHost.attach(DeliveryHost.attached(to: delegate), to: view)
}

@MainActor func loadDeliveryPlan(_ view: SessionView) -> Data? {
  WindowDelivery.current()?.plan
}

func closeDeliveryHost(_ view: SessionView) {
  // Windows borrow the launch. Closing one must not cancel another's health check.
  DeliveryHost.attach(nil, to: view)
}
