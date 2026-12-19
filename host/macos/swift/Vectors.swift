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

  convenience init() {
    let data =
      Bundle.main.url(forResource: "vectors", withExtension: "bin")
      .flatMap { url in try? Data(contentsOf: url, options: .mappedIfSafe) } ?? Data()
    self.init(data: data)
  }

  init(data: Data) {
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
  // The view can receive new geometry while its layers are absent.
  private struct BoundShape {
    var wire: String?
    var radius, strokeWidth, strokeOpacity: CGFloat?
    var path: CGPath?
  }

  private static let noActions: NSDictionary = [
    "transform": NSNull(), "sublayerTransform": NSNull(),
    "fillColor": NSNull(), "strokeColor": NSNull(), "path": NSNull(), "lineWidth": NSNull(),
  ]

  var nodeId: UInt32
  var incarnation: UInt64 = 1
  private var store: MacVectorStore?
  private var drawing: VectorDrawing?
  private var rootLayer: CALayer?
  private var shapeLayers: [CALayer] = []
  private var rowColors: [(UInt32, UInt32)?] = []
  private var bindings: [Int: BoundShape] = [:]
  private var current: (UInt32, UInt32)?
  private var site: UInt32 = 0
  private var label = ""
  var axHidden: Bool = false

  init(nodeId: UInt32, frame: NSRect = .zero) {
    self.nodeId = nodeId
    super.init(frame: frame)
    translatesAutoresizingMaskIntoConstraints = false
    wantsLayer = true
    layerContentsRedrawPolicy = .onSetNeedsDisplay
  }

  required init?(coder: NSCoder) { preconditionFailure("create SceneVectorView programmatically") }

  override var isFlipped: Bool { true }
  override var isOpaque: Bool { false }
  override var wantsUpdateLayer: Bool { true }
  override func hitTest(_ point: NSPoint) -> NSView? { nil }

  private func clearLayers() {
    guard let rootLayer else { return }
    rootLayer.removeFromSuperlayer()
    self.rootLayer = nil
    shapeLayers.removeAll(keepingCapacity: true)
  }

  private func clearDisplay(resetBindings: Bool = false) {
    drawing = nil
    layer?.contents = nil
    clearLayers()
    if resetBindings { bindings.removeAll() }
  }

  func resetForRecycle(newId: UInt32) {
    nodeId = newId
    incarnation &+= 1
    store = nil
    axHidden = false
    label = ""
    setAccessibilityLabel(nil)
    if !axIdentifier.isEmpty { setAccessibilityIdentifier("") }
    if appearance != nil { appearance = nil }
    rowColors.removeAll(keepingCapacity: true)
    clearDisplay(resetBindings: true)
  }

  func configure(
    site: UInt32, store: MacVectorStore, currentLight: UInt32, currentDark: UInt32,
    hasCurrent: Bool, label: String, rowProvider: (UInt32, UInt8, Int?) -> (UInt32, UInt32)?
  ) {
    guard let (id, rec) = store.records[site] else { return }
    if self.store !== store || self.site != id {
      self.store = store
      self.site = id
      clearDisplay(resetBindings: true)
    }
    current = hasCurrent ? (currentLight, currentDark) : nil
    rowColors = rec.rows.enumerated().map { index, row in
      rowProvider(row.site, row.what, rec.boundShapes[index])
    }
    let ax = label.isEmpty ? (rec.label ?? "") : label
    if !self.label.utf8.elementsEqual(ax.utf8) {
      self.label = ax
      setAccessibilityLabel(ax.isEmpty ? nil : ax)
    }
    if !bounds.isEmpty && (window != nil || !rec.boundShapes.isEmpty) {
      repaint()
    } else {
      needsDisplay = true
    }
  }

  private func setOutline(_ node: Int, _ path: CGPath) {
    bindings[node, default: BoundShape()].path = path
    if !shapeLayers.isEmpty { (shapeLayers[node] as? CAShapeLayer)?.path = path }
  }

  func setPath(_ node: Int, _ wire: String) {
    guard bindings[node]?.wire != wire else { return }
    bindings[node, default: BoundShape()].wire = wire
    guard let data = Data(base64Encoded: wire), let decoded = try? VectorRecord.decodeRuntime(data),
      decoded.nodes.count == 1, let shape = decoded.nodes[0].shape
    else { return setOutline(node, CGMutablePath()) }
    setOutline(node, shape.path)
  }

  func setRadius(_ node: Int, _ radius: CGFloat) {
    // The baked unit circle retains its centre even when the live path is empty.
    guard bindings[node]?.radius != radius,
      let box = store?.records[site]?.record.nodes[node].shape?.path.boundingBoxOfPath
    else { return }
    bindings[node, default: BoundShape()].radius = radius
    guard radius > 0, max(abs(box.midX), abs(box.midY)) + radius <= runtimeMaxCoord else {
      return setOutline(node, CGMutablePath())
    }
    let rect = CGRect(
      x: box.midX - radius, y: box.midY - radius, width: 2 * radius, height: 2 * radius)
    setOutline(node, CGPath(ellipseIn: rect, transform: nil))
  }

  func setStrokeWidth(_ node: Int, _ value: CGFloat) {
    let width = value >= 0 && value <= runtimeMaxStrokeWidth ? value : 0
    guard bindings[node]?.strokeWidth != width else { return }
    bindings[node, default: BoundShape()].strokeWidth = width
    if !shapeLayers.isEmpty { (shapeLayers[node] as? CAShapeLayer)?.lineWidth = width }
  }

  func setStrokeOpacity(_ node: Int, _ value: CGFloat) {
    let opacity = value.isFinite ? min(1, max(0, value)) : 0
    guard bindings[node]?.strokeOpacity != opacity else { return }
    bindings[node, default: BoundShape()].strokeOpacity = opacity
    drawing = nil
  }

  private func makeLayers(for rec: VectorRecord) -> CALayer {
    let root = CALayer()
    root.anchorPoint = .zero
    root.setValue(Self.noActions, forKey: #keyPath(CALayer.actions))
    for (index, node) in rec.nodes.enumerated() {
      let l: CALayer =
        node.shape.map { s in
          let bound = bindings[index]
          let shape = CAShapeLayer()
          shape.path = bound?.path ?? s.path
          shape.fillRule = s.evenOdd ? .evenOdd : .nonZero
          shape.lineWidth = bound?.strokeWidth ?? s.width
          shape.lineCap = s.cap == .round ? .round : (s.cap == .square ? .square : .butt)
          shape.lineJoin = s.join == .round ? .round : (s.join == .bevel ? .bevel : .miter)
          shape.miterLimit = s.miter
          shape.lineDashPattern =
            s.dashes.isEmpty ? nil : s.dashes.map { NSNumber(value: Double($0)) }
          shape.lineDashPhase = s.dashOffset
          shape.setValue(Self.noActions, forKey: #keyPath(CALayer.actions))
          return shape
        } ?? CALayer()
      l.anchorPoint = .zero
      l.opacity = node.opacity
      if let t = node.transform { l.setAffineTransform(t) }
      (node.parent.map { shapeLayers[$0] } ?? root).addSublayer(l)
      shapeLayers.append(l)
    }
    return root
  }

  private var rasterScale: CGFloat {
    window.map { macRasterScale(self, $0.backingScaleFactor) } ?? layer?.contentsScale ?? 1
  }

  override func updateLayer() { repaint() }

  func repaint() {
    guard let store, !isHiddenOrHasHiddenAncestor, let layer else { return }
    guard !bounds.isEmpty else { return clearDisplay() }
    let appearance = macViewAppearance(self)
    let dark = appearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
    let scale = rasterScale
    let tint = current.map { dark ? $0.1 : $0.0 }
    let rows = rowColors.isEmpty ? [] : rowColors.map { pair in pair.map { dark ? $0.1 : $0.0 } }
    let key = VectorDrawing(
      site: site, size: bounds.size, scale: scale, dark: dark, tint: tint,
      system: tint == nil || rows.contains(nil) ? macLabelInk(appearance) : nil, rows: rows)
    guard key != drawing else { return }
    drawing = key
    CATransaction.begin()
    CATransaction.setDisableActions(true)
    defer { CATransaction.commit() }
    layer.contentsScale = scale
    guard let rec = store.records[key.site]?.record else { return }
    if rec.boundShapes.isEmpty, let image = store.images[key] {
      display(image, on: layer)
      return
    }
    layer.contents = nil
    let root = rootLayer ?? makeLayers(for: rec)
    if root.superlayer !== layer {
      rootLayer = root
      layer.addSublayer(root)
      layer.masksToBounds = true
    }
    root.bounds = CGRect(origin: .zero, size: key.size)
    root.contentsScale = scale
    root.sublayerTransform = CATransform3DMakeAffineTransform(rec.viewBoxTransform(key.size))
    func resolve(_ paint: VectorPaint, opacity: CGFloat) -> CGColor? {
      let rgba: UInt32?
      switch paint {
      case .none: return nil
      case .current: rgba = key.tint
      case .color(let l, let d): rgba = dark ? d : l
      case .row(let idx): rgba = key.rows[idx]
      }
      guard let base = rgba.map(packedCGColor) ?? key.system else { return nil }
      return opacity < 1 ? base.copy(alpha: base.alpha * opacity) : base
    }
    for (index, layer) in shapeLayers.enumerated() {
      layer.contentsScale = scale
      guard let s = rec.nodes[index].shape, let shape = layer as? CAShapeLayer else { continue }
      shape.fillColor = resolve(s.fill, opacity: s.fillOpacity)
      shape.strokeColor = resolve(
        s.stroke, opacity: bindings[index]?.strokeOpacity ?? s.strokeOpacity)
    }

    // Keep bound shapes, system ink and fractional geometry live. At most 32 RGBA icons of 64² pixels.
    guard rec.boundShapes.isEmpty, key.system == nil, key.rows.count <= 8,
      let w = Int(exactly: key.size.width * scale), let h = Int(exactly: key.size.height * scale),
      (1...64).contains(w), (1...64).contains(h),
      let ctx = CGContext(
        data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4,
        space: CGColorSpaceCreateDeviceRGB(),
        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
    else { return }
    ctx.translateBy(x: 0, y: CGFloat(h))
    ctx.scaleBy(x: scale, y: -scale)
    root.render(in: ctx)
    guard let image = ctx.makeImage() else { return }
    store.remember(image, for: key)
    display(image, on: layer)
  }

  private func display(_ image: CGImage, on layer: CALayer) {
    layer.contentsGravity = .resize
    layer.contents = image
    clearLayers()
  }

  override func viewDidHide() {
    super.viewDidHide()
    clearDisplay()
  }

  override func viewDidUnhide() {
    super.viewDidUnhide()
    repaint()
  }

  override func viewDidMoveToWindow() {
    super.viewDidMoveToWindow()
    if window != nil { needsDisplay = true }
  }
  override func viewDidChangeBackingProperties() {
    super.viewDidChangeBackingProperties()
    if window != nil { needsDisplay = true }
  }
  override func layout() {
    super.layout()
    if bounds.isEmpty {
      clearDisplay()
    } else if drawing?.size != bounds.size || drawing?.scale != rasterScale {
      if !bindings.isEmpty { repaint() } else { needsDisplay = true }
    }
  }
  override func viewDidChangeEffectiveAppearance() {
    super.viewDidChangeEffectiveAppearance()
    if !bounds.isEmpty { needsDisplay = true }
  }
  override func accessibilityRole() -> NSAccessibility.Role? { .image }
  override func isAccessibilityElement() -> Bool { !axHidden && !label.isEmpty }
}
