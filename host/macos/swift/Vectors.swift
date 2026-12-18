import AppKit
import QuartzCore

/// Native macOS AppKit `CAShapeLayer` vector view reusing `VectorRecord` verbatim (`LLP 1252` Slice 1c).
/// Never parses SVG at runtime; reads baked `Resources/vectors.bin` once per session (`P12`).
final class MacVectorStore {
  private var records: [UInt32: VectorRecord] = [:]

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
      let length = Int(rawLen)
      if length == 0 {
        guard let targetSite = readU32(), let shared = records[targetSite] else { break }
        records[site] = shared
        continue
      }
      guard at + length <= data.count else { break }
      if let (rec, end) = try? VectorRecord.decode(data, range: at..<(at + length)),
        end == at + length
      {
        records[site] = rec
      }
      at += length
    }
  }

  func record(forSite site: UInt32) -> VectorRecord? {
    records[site]
  }
}

final class SceneVectorView: NSView, MacAccessibilityLeaf {
  var nodeId: UInt32
  var incarnation: UInt64 = 1
  private var record: VectorRecord?
  private let rootLayer = CALayer()
  private var shapeLayers: [CALayer] = []
  private var rowColors: [(UInt32, UInt32)?] = []
  private var currentColorLight: UInt32 = 0x0000_00ff
  private var currentColorDark: UInt32 = 0xffff_ffff
  private var hasAuthoredCurrent = false
  private var lastSite: UInt32 = UInt32.max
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
    lastSite = UInt32.max
    record = nil
    axHidden = false
    setAccessibilityLabel(nil)
    setAccessibilityIdentifier("")
    appearance = nil
    for sub in rootLayer.sublayers ?? [] { sub.removeFromSuperlayer() }
    shapeLayers.removeAll(keepingCapacity: true)
    rowColors.removeAll(keepingCapacity: true)
  }

  func configure(
    site: UInt32, store: MacVectorStore, currentLight: UInt32, currentDark: UInt32,
    hasCurrent: Bool, label: String, rowProvider: (UInt32, UInt8) -> (UInt32, UInt32)?
  ) {
    self.currentColorLight = currentLight
    self.currentColorDark = currentDark
    self.hasAuthoredCurrent = hasCurrent
    if let rec = store.record(forSite: site) {
      if site != lastSite || record == nil {
        lastSite = site
        record = rec
        rebuildLayers(for: rec)
      }
      var nextRows: [(UInt32, UInt32)?] = []
      nextRows.reserveCapacity(rec.rows.count)
      for r in rec.rows {
        nextRows.append(rowProvider(r.site, r.what))
      }
      rowColors = nextRows
      let ax = label.isEmpty ? (rec.label ?? "") : label
      setAccessibilityLabel(ax.isEmpty ? nil : ax)
      setAccessibilityRole(.image)
      repaint()
      updateTransform()
    }
  }

  private func rebuildLayers(for rec: VectorRecord) {
    CATransaction.begin()
    CATransaction.setDisableActions(true)
    defer { CATransaction.commit() }
    for sub in rootLayer.sublayers ?? [] { sub.removeFromSuperlayer() }
    shapeLayers.removeAll(keepingCapacity: true)
    for node in rec.nodes {
      let l: CALayer
      if let s = node.shape {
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
        l = shape
      } else {
        l = CALayer()
      }
      l.contentsScale = rootLayer.contentsScale
      l.anchorPoint = .zero
      l.opacity = node.opacity
      if let t = node.transform { l.setAffineTransform(t) }
      (node.parent.map { shapeLayers[$0] } ?? rootLayer).addSublayer(l)
      shapeLayers.append(l)
    }
  }

  func repaint() {
    guard let rec = record else { return }
    let drawing = macViewAppearance(self)
    let dark = drawing.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
    let current =
      hasAuthoredCurrent
      ? packedNSColor(dark ? currentColorDark : currentColorLight).cgColor : macLabelInk(drawing)
    func resolve(_ paint: VectorPaint, opacity: CGFloat) -> CGColor? {
      switch paint {
      case .none:
        return nil
      case .current:
        return opacity < 0.999 ? current.copy(alpha: current.alpha * opacity) : current
      case .color(let l, let d):
        let base = packedNSColor(dark ? d : l).cgColor
        return opacity < 0.999 ? base.copy(alpha: base.alpha * opacity) : base
      case .row(let idx):
        guard idx < rowColors.count, let pair = rowColors[idx] else { return nil }
        let rgba = dark ? pair.1 : pair.0
        guard (rgba & 255) != 0 else { return nil }
        let base = packedNSColor(rgba).cgColor
        return opacity < 0.999 ? base.copy(alpha: base.alpha * opacity) : base
      }
    }
    CATransaction.begin()
    CATransaction.setDisableActions(true)
    for (node, layer) in zip(rec.nodes, shapeLayers) {
      guard let s = node.shape, let shape = layer as? CAShapeLayer else { continue }
      shape.fillColor = resolve(s.fill, opacity: s.fillOpacity)
      shape.strokeColor = resolve(s.stroke, opacity: s.strokeOpacity)
    }
    CATransaction.commit()
  }

  private func updateTransform() {
    guard let rec = record, bounds.width > 0, bounds.height > 0 else { return }
    CATransaction.begin()
    CATransaction.setDisableActions(true)
    rootLayer.setAffineTransform(rec.viewBoxTransform(bounds.size))
    CATransaction.commit()
  }

  override func viewDidMoveToWindow() {
    super.viewDidMoveToWindow()
    updateDisplayScale()
  }

  override func viewDidChangeBackingProperties() {
    super.viewDidChangeBackingProperties()
    updateDisplayScale()
  }

  private func updateDisplayScale() {
    guard let scale = window?.backingScaleFactor, scale != rootLayer.contentsScale else { return }
    CATransaction.begin()
    CATransaction.setDisableActions(true)
    rootLayer.contentsScale = scale
    for layer in shapeLayers { layer.contentsScale = scale }
    CATransaction.commit()
  }

  override func layout() {
    super.layout()
    updateTransform()
  }

  override func viewDidChangeEffectiveAppearance() {
    super.viewDidChangeEffectiveAppearance()
    repaint()
  }

  override func isAccessibilityElement() -> Bool {
    !axHidden && !(accessibilityLabel() ?? "").isEmpty
  }
}
