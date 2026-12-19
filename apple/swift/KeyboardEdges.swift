import UIKit

// Track UIKit's decisions without constraining the keyboard or the page.
// Each marker fixes the same empty guide to zero width.
@MainActor
private final class KeyboardEdges: UILayoutGuide {
  private var markers: [(near: NSLayoutConstraint, away: NSLayoutConstraint)] = []
  private var lastLayout: (UInt8, UInt8) = (0, 0)

  private static func attached(to root: UIView) -> KeyboardEdges? {
    root.layoutGuides.first { $0 is KeyboardEdges } as? KeyboardEdges
  }

  private func install(in root: UIView) {
    root.addLayoutGuide(self)
    let guide = root.keyboardLayoutGuide
    NSLayoutConstraint.activate([
      leadingAnchor.constraint(equalTo: root.leadingAnchor),
      topAnchor.constraint(equalTo: root.topAnchor),
      heightAnchor.constraint(equalToConstant: 0),
      widthAnchor.constraint(equalToConstant: 0),
    ])
    for edge: NSDirectionalRectEdge in [.top, .trailing, .bottom, .leading] {
      let close = widthAnchor.constraint(equalToConstant: 0)
      let far = widthAnchor.constraint(equalToConstant: 0)
      markers.append((close, far))
      guide.setConstraints(
        guide.constraints(activeWhenNearEdge: edge) + [close], activeWhenNearEdge: edge)
      guide.setConstraints(
        guide.constraints(activeWhenAwayFrom: edge) + [far], activeWhenAwayFrom: edge)
    }
  }

  static func update(_ root: UIView) -> Bool {
    let edges = attached(to: root) ?? KeyboardEdges()
    let first = edges.owningView == nil
    if first { edges.install(in: root) }
    let sample = edges.measure(in: root)
    guard sample != edges.lastLayout else { return false }
    edges.lastLayout = sample
    return !first
  }

  private func measure(in root: UIView) -> (UInt8, UInt8) {
    let rtl = root.effectiveUserInterfaceLayoutDirection == .rightToLeft
    var near: UInt8 = 0
    var away: UInt8 = 0
    for (index, pair) in markers.enumerated() {
      let bit: UInt8 = 1 << (rtl && index % 2 == 1 ? 4 - index : index)
      if pair.near.isActive { near |= bit }
      if pair.away.isActive { away |= bit }
    }
    return (near, away)
  }

  static func read(_ view: UIView, into band: inout ExactNativeBand) {
    guard let root = view.window?.rootViewController?.viewIfLoaded,
      let edges = attached(to: root)
    else { return }
    band.keyboard_tracking = 1
    // UIKit can move a floating keyboard without laying out the window root.
    (band.keyboard_near, band.keyboard_away) = edges.measure(in: root)
  }
}
