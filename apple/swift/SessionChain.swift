import UIKit

@MainActor
func watchDocumentEdge(_ host: SessionView) -> (() -> Void)? {
  guard readsVerticalBarEdge else { return nil }
  return FoldHost.observeBarEdge(host) { [weak host] in host?.scheduleViewportUpdate() }
}

@inline(__always) private func readKeyboardGuide<T: UIView>(_: T, _: inout ExactNativeBand) {}

// The allocation alone carries chrome and keyboard readings.
@MainActor
func ownerBand(_ view: UIView?, kinds: UInt16 = 0, sidebar: UInt8 = 0) -> ExactNativeBand {
  var band = readsNativeHierarchy ? nativeBand(view, kinds: kinds) : ExactNativeBand()
  if sidebar != 0 {
    band.available = 1
    band.sidebar_available = sidebar
  }
  if readsVerticalBarEdge, let view, view.window != nil {
    band.available = 1
    band.vertical_bar_edge = FoldHost.verticalBarEdgeCode(of: view)
  }
  if let view { readKeyboardGuide(view, &band) }
  return band
}

@MainActor
func nativeBand(
  _ view: UIView?, relation: UInt32 = 0, kinds: UInt16 = 0, guide: CGRect? = nil
) -> ExactNativeBand {
  var entry = ExactNativeBand()
  entry.relation = relation
  entry.kinds = kinds
  if let view, let window = (view as? UIWindow) ?? view.window {
    let bounds = view.bounds
    let frame = view.convert(bounds, to: window)
    entry.available = 1
    entry.frame = ExactSegmentRect(
      x: Float(frame.minX), y: Float(frame.minY),
      width: Float(frame.width), height: Float(frame.height))
    let safe =
      guide.map { rect in
        UIEdgeInsets(
          top: max(0, rect.minY - bounds.minY), left: max(0, rect.minX - bounds.minX),
          bottom: max(0, bounds.maxY - rect.maxY), right: max(0, bounds.maxX - rect.maxX))
      } ?? view.safeAreaInsets
    entry.insets = ExactSafeAreaInsets(
      top: Float(safe.top), right: Float(safe.right),
      bottom: Float(safe.bottom), left: Float(safe.left))
  }
  return entry
}

// Sample each view once. An unchanged callback compares three values on
// the stack before allocating an array for a new report.
struct SessionBands {
  let session: ExactNativeBand
  let root: ExactNativeBand?
  let window: ExactNativeBand

  @MainActor init(_ host: SessionView, window: UIWindow?) {
    session = nativeBand(host, relation: 2)
    root = window?.rootViewController.map { nativeBand($0.viewIfLoaded, relation: 3) }
    self.window = nativeBand(window, relation: 4)
  }

  func append(to entries: inout [ExactNativeBand]) {
    entries.append(session)
    if let root { entries.append(root) }
    entries.append(window)
  }

  func matches(_ previous: [ExactNativeBand]) -> Bool {
    guard previous.count == (root == nil ? 3 : 4), sameBand(session, previous[1]),
      sameBand(window, previous[previous.count - 1])
    else { return false }
    return root.map { sameBand($0, previous[2]) } ?? true
  }
}

// This view can lie inside the safe rectangle even when the window has a
// large top inset. Use the session's own bounds for the numbered entry.
@MainActor
func documentBands(_ host: SessionView, matching previous: [ExactNativeBand]?) -> [ExactNativeBand]?
{
  guard readsNativeHierarchy else {
    let owner = ownerBand(host)
    if let first = previous?.first, sameBand(owner, first) { return nil }
    return [owner]
  }
  let bands = SessionBands(host, window: host.window)
  var owner = bands.session
  owner.relation = 0
  readKeyboardGuide(host, &owner)
  if readsVerticalBarEdge && owner.available != 0 {
    owner.vertical_bar_edge = FoldHost.verticalBarEdgeCode(of: host)
  }
  if let previous, bands.matches(previous), sameBand(previous[0], owner) { return nil }
  var entries = [owner]
  bands.append(to: &entries)
  return entries
}

private func sameBand(_ a: ExactNativeBand, _ b: ExactNativeBand) -> Bool {
  a.relation == b.relation && a.available == b.available && a.kinds == b.kinds
    && a.vertical_bar_edge == b.vertical_bar_edge && a.sidebar_available == b.sidebar_available
    && a.keyboard_kind == b.keyboard_kind && a.keyboard_tracking == b.keyboard_tracking
    && a.keyboard_near == b.keyboard_near && a.keyboard_away == b.keyboard_away
    && a.keyboard_frame.x == b.keyboard_frame.x && a.keyboard_frame.y == b.keyboard_frame.y
    && a.keyboard_frame.width == b.keyboard_frame.width
    && a.keyboard_frame.height == b.keyboard_frame.height
    && a.frame.x == b.frame.x && a.frame.y == b.frame.y
    && a.frame.width == b.frame.width && a.frame.height == b.frame.height
    && a.insets.top == b.insets.top && a.insets.right == b.insets.right
    && a.insets.bottom == b.insets.bottom && a.insets.left == b.insets.left
}
