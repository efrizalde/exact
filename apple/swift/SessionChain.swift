import UIKit

@MainActor
func nativeBand(
  _ view: UIView?, relation: UInt32 = 0, kinds: UInt32 = 0, guide: CGRect? = nil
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
  let bands = SessionBands(host, window: host.window)
  if let previous, bands.matches(previous) { return nil }
  var owner = bands.session
  owner.relation = 0
  var entries = [owner]
  bands.append(to: &entries)
  return entries
}

private func sameBand(_ a: ExactNativeBand, _ b: ExactNativeBand) -> Bool {
  a.relation == b.relation && a.available == b.available && a.kinds == b.kinds
    && a.frame.x == b.frame.x && a.frame.y == b.frame.y
    && a.frame.width == b.frame.width && a.frame.height == b.frame.height
    && a.insets.top == b.insets.top && a.insets.right == b.insets.right
    && a.insets.bottom == b.insets.bottom && a.insets.left == b.insets.left
}
