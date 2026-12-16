import UIKit

// The card's background and its separator path share one coordinate system.
// Moving the scroll view or its adjusted edge never moves individual lines.
@MainActor final class GroupedLines {
  let sidebars = SidebarLists()
  private var shapes: [UInt32: CAShapeLayer] = [:]

  func retire(_ id: UInt32, _ departing: Bool) {
    let old = shapes.removeValue(forKey: id)
    if !departing { old?.removeFromSuperlayer() }
  }

  func paint(_ host: SessionView, _ id: UInt32) {
    guard let shape = shapes[id] else { return }
    guard let layer = host.layers[id] ?? host.views[id]?.layer else {
      shape.removeFromSuperlayer()
      return
    }
    let owner = host.views[id] ?? host.placement(id)?.0 ?? host
    if layer !== shape.superlayer {
      layer.insertSublayer(shape, at: 0)
    }
    shape.frame = layer.bounds
    shape.contentsScale = layer.contentsScale
    shape.fillColor = UIColor.separator.resolvedColor(with: owner.traitCollection).cgColor
  }

  func apply(
    _ host: SessionView, _ snapshot: Snapshot, _ touched: Set<UInt32>, _ ancestors: Set<UInt32>
  ) {
    var cards = Set<UInt32>()
    func changed(_ id: UInt32) {
      if shapes[id] != nil { cards.insert(id) }
      if let site: ExactSceneSite = snapshot.row(id, .site), site.grouped_edges & 1 != 0,
        let card = UInt32(exactly: snapshot.parent(id))
      {
        cards.insert(card)
      }
    }
    for id in touched { changed(id) }
    for id in ancestors where !touched.contains(id) { changed(id) }
    updateSidebars(host, touched, ancestors)
    draw(host, snapshot, cards)
  }

  func draw(_ host: SessionView, _ snapshot: Snapshot, _ cards: Set<UInt32>) {
    for card in cards {
      if sidebarCard(host, card) {
        retire(card, false)
        continue
      }
      let path = CGMutablePath()
      var pending: CGRect?
      for id in snapshot.children(card) {
        guard let row = snapshot.node(id), !row.frame.isEmpty else { continue }
        guard let site: ExactSceneSite = snapshot.row(id, .site), site.grouped_edges & 1 != 0
        else {
          pending = nil
          continue
        }
        if let pending, site.grouped_edges & 2 == 0 {
          path.addRect(pending)
        }
        pending = nil
        guard site.grouped_edges & 4 == 0 else { continue }
        #if ACCESSIBILITY
          if host.accessState(id) & SceneState.hidden != 0 { continue }
        #endif
        let frame = row.frame
        let rtl = row.flags & SceneFlag.layoutRtl != 0
        let lead = contentEdge(row, snapshot, rtl)
        let left = frame.minX + (rtl ? groupedSeparatorEnd : lead)
        let right = frame.maxX - (rtl ? lead : groupedSeparatorEnd)
        guard right > left else { continue }
        let line = CGRect(x: left, y: frame.maxY - 1, width: right - left, height: 1)
        pending = snapshot.pixelRect(line, in: Int64(card))
      }
      if path.isEmpty {
        retire(card, false)
        continue
      }
      let shape = shapes[card] ?? CAShapeLayer()
      suppressLayerActions(shape)
      if shape.path != path { shape.path = path }
      shapes[card] = shape
      paint(host, card)
    }
  }

  // Follow the first content box after a leading symbol. Its position includes
  // the current text size, the row's gap and any padding the author supplied.
  private func contentEdge(_ row: ExactSceneNode, _ snapshot: Snapshot, _ rtl: Bool) -> CGFloat {
    for id in snapshot.children(row.node) {
      guard let child = snapshot.node(id), !child.frame.isEmpty else { continue }
      if child.kind == SceneKind.image.rawValue,
        let source: ExactSceneImageSource = snapshot.row(id, .imagesource), source.kind == 2
      {
        continue
      }
      return rtl ? row.frame.width - child.frame.maxX : child.frame.minX
    }
    return groupedSeparatorEnd
  }
}

@MainActor func paintGroupedLines(_ host: SessionView, _ id: UInt32) {
  host.groupedLines.paint(host, id)
}

@MainActor func listSymbolConfiguration(_ snapshot: Snapshot, _ id: UInt32) -> UIImage
  .SymbolConfiguration?
{
  guard let site: ExactSceneSite = snapshot.row(id, .site), site.grouped_edges & 8 != 0 else {
    return nil
  }
  return UIListContentConfiguration.cell().imageProperties.preferredSymbolConfiguration
}

@inline(__always) private func sidebarCard<T: UIView>(_: T, _: UInt32) -> Bool { false }
@inline(__always) private func updateSidebars<T: UIView>(_: T, _: Set<UInt32>, _: Set<UInt32>) {}
