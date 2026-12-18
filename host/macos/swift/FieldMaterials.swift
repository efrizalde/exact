// A child would cover the field's own drawing. Keep the effect immediately
// behind the editor, outside the text area's scrolling document.
@MainActor struct MacFieldMaterials {
  private var backgrounds: [UInt32: MacMaterialView] = [:]

  subscript(_ id: UInt32) -> NSView? { backgrounds[id] }

  mutating func remove(_ id: UInt32) {
    backgrounds.removeValue(forKey: id)?.removeFromSuperview()
  }

  mutating func place(_ field: NSView, _ node: ExactSceneNode, _ snapshot: Snapshot) {
    let id = node.node
    guard let row: ExactSceneMaterial = snapshot.row(id, .material),
      let material = macBackdrop(row), let parent = field.superview
    else {
      remove(id)
      return
    }
    let background: MacMaterialView
    if let mounted = backgrounds[id] {
      background = mounted
    } else {
      background = MacMaterialView(frame: field.frame)
      background.behindField = true
      background.appearance = field.appearance
      background.wantsLayer = true
      backgrounds[id] = background
    }
    if background.superview !== parent {
      parent.addSubview(background, positioned: .below, relativeTo: field)
    }
    if background.frameRotation != field.frameRotation {
      background.frameRotation = field.frameRotation
    }
    if background.frame != field.frame { background.frame = field.frame }
    if background.bounds.size != field.bounds.size { background.setBoundsSize(field.bounds.size) }
    if background.isHidden != field.isHidden { background.isHidden = field.isHidden }
    if background.alphaValue != field.alphaValue { background.alphaValue = field.alphaValue }
    let rank = field.layer?.zPosition ?? 0
    if background.layer?.zPosition != rank { background.layer?.zPosition = rank }
    let paint: ExactScenePaint? = snapshot.row(id, .paint)
    background.configure(material, row: row, radius: CGFloat(paint?.top_left_x ?? 0), active: false)
  }
}
