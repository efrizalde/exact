import AppKit
import QuartzCore

private struct VectorDrawing: Hashable {
  let site: UInt32
  let size: CGSize
  let scale: CGFloat
  let dark: Bool
  let tint: UInt32?
  let system: CGColor?
  let rows: [UInt32?]
}

final class MacVectorStore {
  // Catalogue aliases share geometry and a cache identity, including across different sites.
  fileprivate var records: [UInt32: (site: UInt32, record: VectorRecord)] = [:]
  @MainActor fileprivate private(set) var images: [VectorDrawing: CGImage] = [:]
  @MainActor private var order: [VectorDrawing] = []

  @MainActor fileprivate func remember(_ image: CGImage, for key: VectorDrawing) {
    if order.count == 32 { images.removeValue(forKey: order.removeFirst()) }
    order.append(key)
    images[key] = image
  }

  init() {
    guard let url = Bundle.main.url(forResource: "vectors", withExtension: "bin"),
      let data = try? Data(contentsOf: url, options: .mappedIfSafe)
    else { return }
    var at = 0
    func readU32() -> UInt32? {
      guard at + 4 <= data.count else { return nil }
      defer { at += 4 }
      return data.withUnsafeBytes {
        UInt32(littleEndian: $0.loadUnaligned(fromByteOffset: at, as: UInt32.self))
      }
    }
    guard let count = readU32() else { return }
    for _ in 0..<count {
      guard let site = readU32(), let rawLen = readU32() else { break }
      let end = at + Int(rawLen)
      if rawLen == 0 {
        guard let target = readU32(), let shared = records[target] else { break }
        records[site] = shared
        continue
      }
      guard end <= data.count else { break }
      if let (rec, decoded) = try? VectorRecord.decode(data, range: at..<end), decoded == end {
        records[site] = (site, rec)
      }
      at = end
    }
  }
}

final class SceneVectorView: SceneIdentifiedView, MacAccessibilityLeaf {
  var nodeId: UInt32
  var incarnation: UInt64 = 1
  private var store: MacVectorStore?
  private var drawing: VectorDrawing?
  private let rootLayer = CALayer()
  private var shapeLayers: [CALayer] = []
  private var rowColors: [(UInt32, UInt32)?] = []
  private var current: (UInt32, UInt32)?
  private var site: UInt32 = 0
  private var label = ""
  var axHidden: Bool = false

  init(nodeId: UInt32, frame: NSRect = .zero) {
    self.nodeId = nodeId
    super.init(frame: frame)
    wantsLayer = true
    layerContentsRedrawPolicy = .onSetNeedsDisplay
    rootLayer.anchorPoint = .zero
    rootLayer.actions = ["transform": NSNull(), "sublayerTransform": NSNull()]
    layer?.addSublayer(rootLayer)
    layer?.masksToBounds = true
  }

  required init?(coder: NSCoder) {
    preconditionFailure("create SceneVectorView programmatically")
  }

  override var isFlipped: Bool { true }
  override var isOpaque: Bool { false }
  override func hitTest(_ point: NSPoint) -> NSView? { nil }

  func resetForRecycle(newId: UInt32) {
    nodeId = newId
    incarnation &+= 1
    store = nil
    drawing = nil
    rootLayer.contents = nil
    axHidden = false
    label = ""
    setAccessibilityLabel(nil)
    if !axIdentifier.isEmpty { setAccessibilityIdentifier("") }
    if appearance != nil { appearance = nil }
    rootLayer.sublayers = nil
    shapeLayers.removeAll(keepingCapacity: true)
    rowColors.removeAll(keepingCapacity: true)
  }

  func configure(
    site: UInt32, store: MacVectorStore, currentLight: UInt32, currentDark: UInt32,
    hasCurrent: Bool, label: String, rowProvider: (UInt32, UInt8) -> (UInt32, UInt32)?
  ) {
    guard let (id, rec) = store.records[site] else { return }
    if self.store !== store || self.site != id {
      self.store = store
      self.site = id
      drawing = nil
      rootLayer.sublayers = nil
      shapeLayers.removeAll(keepingCapacity: true)
      setAccessibilityRole(.image)
    }
    current = hasCurrent ? (currentLight, currentDark) : nil
    rowColors = rec.rows.map { rowProvider($0.site, $0.what) }
    let ax = label.isEmpty ? (rec.label ?? "") : label
    if !self.label.utf8.elementsEqual(ax.utf8) {
      self.label = ax
      setAccessibilityLabel(ax.isEmpty ? nil : ax)
    }
    repaint()
  }

  private func rebuildLayers(for rec: VectorRecord) {
    for node in rec.nodes {
      let l: CALayer =
        node.shape.map { s in
          let shape = CAShapeLayer()
          shape.path = s.path
          shape.fillRule = s.evenOdd ? .evenOdd : .nonZero
          shape.lineWidth = s.width
          shape.lineCap = s.cap == .round ? .round : (s.cap == .square ? .square : .butt)
          shape.lineJoin = s.join == .round ? .round : (s.join == .bevel ? .bevel : .miter)
          shape.miterLimit = s.miter
          if !s.dashes.isEmpty {
            shape.lineDashPattern = s.dashes.map { NSNumber(value: Double($0)) }
            shape.lineDashPhase = s.dashOffset
          }
          shape.actions = ["fillColor": NSNull(), "strokeColor": NSNull(), "path": NSNull()]
          return shape
        } ?? CALayer()
      l.anchorPoint = .zero
      l.opacity = node.opacity
      if let t = node.transform { l.setAffineTransform(t) }
      (node.parent.map { shapeLayers[$0] } ?? rootLayer).addSublayer(l)
      shapeLayers.append(l)
    }
  }

  func repaint() {
    guard let store, !isHiddenOrHasHiddenAncestor, !bounds.isEmpty else { return }
    let appearance = macViewAppearance(self)
    let dark = appearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
    let scale = window?.backingScaleFactor ?? rootLayer.contentsScale
    let tint = current.map { dark ? $0.1 : $0.0 }
    let rows = rowColors.map { pair in pair.map { dark ? $0.1 : $0.0 } }
    let key = VectorDrawing(
      site: site, size: bounds.size, scale: scale, dark: dark, tint: tint,
      system: tint == nil || rows.contains(nil) ? macLabelInk(appearance) : nil, rows: rows)
    guard key != drawing else { return }
    drawing = key
    CATransaction.begin()
    CATransaction.setDisableActions(true)
    defer { CATransaction.commit() }
    rootLayer.bounds = CGRect(origin: .zero, size: key.size)
    rootLayer.contentsScale = scale
    if let image = store.images[key] {
      display(image)
      return
    }
    rootLayer.contents = nil
    guard let rec = store.records[key.site]?.record else { return }
    rootLayer.sublayerTransform = CATransform3DMakeAffineTransform(rec.viewBoxTransform(key.size))
    if shapeLayers.isEmpty { rebuildLayers(for: rec) }
    func resolve(_ paint: VectorPaint, opacity: CGFloat) -> CGColor? {
      let rgba: UInt32?
      switch paint {
      case .none: return nil
      case .current: rgba = key.tint
      case .color(let l, let d): rgba = dark ? d : l
      case .row(let idx): rgba = key.rows[idx]
      }
      guard let base = rgba.map(packedCGColor) ?? key.system else { return nil }
      return opacity < 0.999 ? base.copy(alpha: base.alpha * opacity) : base
    }
    for (node, layer) in zip(rec.nodes, shapeLayers) {
      layer.contentsScale = scale
      guard let s = node.shape, let shape = layer as? CAShapeLayer else { continue }
      shape.fillColor = resolve(s.fill, opacity: s.fillOpacity)
      shape.strokeColor = resolve(s.stroke, opacity: s.strokeOpacity)
    }

    // Keep system ink and fractional geometry live. At most 32 RGBA icons of 64² pixels.
    guard key.system == nil, key.rows.count <= 8,
      let w = Int(exactly: key.size.width * scale), let h = Int(exactly: key.size.height * scale),
      (1...64).contains(w), (1...64).contains(h),
      let ctx = CGContext(
        data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4,
        space: CGColorSpaceCreateDeviceRGB(),
        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
    else { return }
    ctx.translateBy(x: 0, y: CGFloat(h))
    ctx.scaleBy(x: scale, y: -scale)
    rootLayer.render(in: ctx)
    guard let image = ctx.makeImage() else { return }
    store.remember(image, for: key)
    display(image)
  }

  private func display(_ image: CGImage?, keepingCapacity: Bool = true) {
    rootLayer.contents = image
    rootLayer.sublayers = nil
    shapeLayers.removeAll(keepingCapacity: keepingCapacity)
  }

  override func viewDidHide() {
    super.viewDidHide()
    drawing = nil
    display(nil, keepingCapacity: false)
  }

  override func viewDidUnhide() {
    super.viewDidUnhide()
    repaint()
  }

  override func viewDidMoveToWindow() {
    super.viewDidMoveToWindow()
    repaint()
  }

  override func viewDidChangeBackingProperties() {
    super.viewDidChangeBackingProperties()
    repaint()
  }

  override func layout() {
    super.layout()
    if drawing?.size != bounds.size { repaint() }
  }

  override func viewDidChangeEffectiveAppearance() {
    super.viewDidChangeEffectiveAppearance()
    repaint()
  }

  override func isAccessibilityElement() -> Bool {
    !axHidden && !(accessibilityLabel() ?? "").isEmpty
  }
}
