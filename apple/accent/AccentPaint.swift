import ObjectiveC
import UIKit

// UIKit dims the tint of the views behind a presentation and restores it when the
// presentation ends (UIView.tintAdjustmentMode). A paint layer holds a resolved colour,
// so a view that paints the accent keeps a marker: UIKit reports each change to it.
@MainActor private final class AccentMarker: UIView {
  private final class Key {}
  private static let token = Key()
  private static func key() -> UnsafeRawPointer {
    UnsafeRawPointer(Unmanaged.passUnretained(token).toOpaque())
  }

  private weak var host: SessionView?
  private weak var owner: UIView?
  var painted = UIView.TintAdjustmentMode.normal

  static func ensure(in view: UIView, _ host: SessionView) -> AccentMarker {
    let held = objc_getAssociatedObject(view, key()) as? AccentMarker
    let marker = held ?? AccentMarker(frame: .zero)
    if held == nil {
      (marker.host, marker.owner) = (host, view)
      (marker.isUserInteractionEnabled, marker.accessibilityElementsHidden) = (false, true)
      objc_setAssociatedObject(view, key(), marker, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
    }
    // Glass moves a box's subviews into its effect view, and retiring that view takes the
    // marker along. A marker anywhere below the view hears the same tint.
    if !marker.isDescendant(of: view) {
      // The next paint follows the hierarchy the marker joins.
      marker.painted = view.tintAdjustmentMode
      // A visual effect view accepts subviews in its content view only.
      ((view as? UIVisualEffectView)?.contentView ?? view).insertSubview(marker, at: 0)
    }
    return marker
  }

  static func clear(_ view: UIView) {
    guard let marker = objc_getAssociatedObject(view, key()) as? AccentMarker else { return }
    objc_setAssociatedObject(view, key(), nil, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
    marker.removeFromSuperview()
  }

  override func tintColorDidChange() {
    super.tintColorDidChange()
    repaint()
  }

  // A view can join a hierarchy that a presentation already dims.
  override func didMoveToWindow() {
    super.didMoveToWindow()
    repaint()
  }

  private func repaint() {
    guard window != nil, tintAdjustmentMode != painted, let host, let owner else { return }
    let id = UInt32(truncatingIfNeeded: owner.tag)
    // A recycled view can carry the marker to a node that paints no accent. Its next style
    // removes the marker: UIKit is walking these subviews now.
    guard host.views[id] === owner, let paint: ExactScenePaint = host.snapshot?.row(id, .paint),
      paint.accent != 0
    else { return }
    host.style(id)
  }
}

// Ask UIKit for the dimmed variant, so a themed accent dims as a native control does.
@MainActor private func dimmedTint(_ rgba: UInt32) -> UInt32 {
  let probe = UIView()
  probe.tintColor = UIColor(
    red: CGFloat(rgba >> 24 & 255) / 255, green: CGFloat(rgba >> 16 & 255) / 255,
    blue: CGFloat(rgba >> 8 & 255) / 255, alpha: CGFloat(rgba & 255) / 255)
  probe.tintAdjustmentMode = .dimmed
  var (red, green, blue, alpha) = (CGFloat(0), CGFloat(0), CGFloat(0), CGFloat(0))
  guard probe.tintColor.getRed(&red, green: &green, blue: &blue, alpha: &alpha) else { return rgba }
  let byte = { (part: CGFloat) in UInt32((min(max(part, 0), 1) * 255).rounded()) }
  return byte(red) << 24 | byte(green) << 16 | byte(blue) << 8 | byte(alpha)
}

/// A raster tile holds resolved colours, so a row that paints the accent keeps its views.
func paintsAccent(_ host: SessionView, _ paint: ExactScenePaint) -> Bool {
  paint.accent != 0
}

@MainActor func clearAccent(_ host: SessionView, _ id: UInt32) {
  if let view = host.views[id] { AccentMarker.clear(view) }
}

/// Replace each pair the scene marks as the accent while UIKit dims this view's tint.
/// A literal colour carries no mark and keeps its pair.
@MainActor func dimAccent(_ host: SessionView, _ id: UInt32, _ paint: inout ExactScenePaint) {
  guard let view = host.views[id] else { return }
  guard paint.accent != 0 else { return AccentMarker.clear(view) }
  let marker = AccentMarker.ensure(in: view, host)
  marker.painted = marker.tintAdjustmentMode
  guard marker.painted == .dimmed else { return }
  typealias Ink = WritableKeyPath<ExactScenePaint, UInt32>
  let pairs: [(Ink, Ink)] = [
    (\.background_light, \.background_dark), (\.top_light, \.top_dark),
    (\.right_light, \.right_dark), (\.bottom_light, \.bottom_dark), (\.left_light, \.left_dark),
  ]
  for (bit, (light, dark)) in pairs.enumerated() where paint.accent >> UInt32(bit) & 1 != 0 {
    paint[keyPath: light] = dimmedTint(paint[keyPath: light])
    paint[keyPath: dark] = dimmedTint(paint[keyPath: dark])
  }
}
