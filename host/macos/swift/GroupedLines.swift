import AppKit
import QuartzCore

// One shape per card. Row views may be flattened or recycled while the
// committed frames still belong to the same card.
@MainActor struct MacGroupedLines {
  private(set) var shape: CAShapeLayer?

  mutating func clear() {
    shape?.removeFromSuperlayer()
    shape = nil
  }

  func paint(_ layer: CALayer, _ fill: CALayer?, _ dark: Bool) {
    guard let shape else { return }
    if shape.superlayer !== layer {
      if let fill {
        layer.insertSublayer(shape, above: fill)
      } else {
        layer.insertSublayer(shape, at: 0)
      }
    }
    shape.frame = layer.bounds
    shape.fillColor = packedNSColor(dark ? 0xffff_ff0c : 0x0000_000c).cgColor
  }

  mutating func bind(_ card: UInt32, _ snapshot: Snapshot, _ grid: PixelGrid, _ origin: CGPoint) {
    let path = CGMutablePath()
    var previous: CGRect?
    for id in snapshot.children(card) {
      guard let row = snapshot.node(id), row.frame.width > 0, row.frame.height > 0 else { continue }
      guard let site: ExactSceneSite = snapshot.row(id, .site), site.grouped_edges & 1 != 0
      else {
        previous = nil
        continue
      }
      if let previous, site.grouped_edges & 2 == 0 {
        path.addRect(previous)
      }
      previous = nil
      guard site.grouped_edges & 4 == 0, !snapshot.hiddenByAuthor(id) else { continue }
      let frame = row.frame
      let x = grid.snap(origin.x + frame.minX + macGroupedLineInset) - grid.snap(origin.x)
      let end = grid.snap(origin.x + frame.maxX - macGroupedLineInset) - grid.snap(origin.x)
      if end > x {
        let y = grid.snap(origin.y + frame.maxY) - grid.snap(origin.y)
        previous = CGRect(x: x, y: y, width: end - x, height: 1)
      }
    }
    if path.isEmpty {
      clear()
      return
    }
    let layer = shape ?? CAShapeLayer()
    MacBoxBorder.suppress(layer)
    layer.contentsScale = grid.scale
    layer.path = path
    shape = layer
  }
}

@MainActor func applyMacGroupedLines(
  _ host: SessionView, _ snapshot: Snapshot, _ ids: [UInt32]
) {
  func marked(_ id: UInt32) -> Bool {
    let site: ExactSceneSite? = snapshot.row(id, .site)
    return (site?.grouped_edges ?? 0) & 1 != 0
  }
  var cards = Set<UInt32>()
  for id in ids {
    if marked(id), let parent = UInt32(exactly: snapshot.parent(id)) {
      cards.insert(parent)
    }
    if let box = host.views[id] as? SceneBoxView,
      box.groupedLines.shape != nil || snapshot.firstChild(id).map(marked) == true
    {
      cards.insert(id)
    }
  }
  for id in cards {
    guard let box = host.views[id] as? SceneBoxView else { continue }
    let (_, _, origin, grid) = host.placement(id, in: snapshot)
    box.groupedLines.bind(id, snapshot, grid, origin)
    box.needsDisplay = true
  }
}
