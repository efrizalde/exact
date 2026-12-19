protocol MacAccessibilityLeaf: AnyObject {
  var axHidden: Bool { get set }
}

final class SessionView: NSView {
  var vectorStoreStorage: AnyObject?
}

final class Snapshot {
  var rows: [UInt32: ExactSceneVectorPaint] = [:]
  var sideText: [UInt64: NSData] = [:]
  var raw: UnsafeRawPointer? { UnsafeRawPointer(Unmanaged.passUnretained(self).toOpaque()) }
  func row(_ id: UInt32, _ table: SceneTable) -> ExactSceneVectorPaint? {
    table == .vectorpaint ? rows[id] : nil
  }
  func subtree(_ roots: [UInt32]) -> [UInt32] { Array(rows.keys).sorted() }
  var hidden = false
  func isAccessibilityHidden(_ id: UInt32) -> Bool { hidden }
  func name(_ id: UInt32) -> String { "Dynamic icon" }
}

func stringBytes(_ fetch: (UnsafeMutablePointer<Int>) -> UnsafePointer<UInt8>?) -> String {
  var count = 0
  guard let ptr = fetch(&count), count > 0 else { return "" }
  return String(decoding: UnsafeBufferPointer(start: ptr, count: count), as: UTF8.self)
}

func exact_snapshot_side_text(
  _ raw: UnsafeRawPointer?, _ table: UInt32, _ key: UInt64, _ count: UnsafeMutablePointer<Int>
) -> UnsafePointer<UInt8>? {
  guard let raw, table == SceneTable.vectorpaint.rawValue else {
    count.pointee = 0
    return nil
  }
  let snap = Unmanaged<Snapshot>.fromOpaque(raw).takeUnretainedValue()
  guard let text = snap.sideText[key], text.length > 0 else {
    count.pointee = 0
    return nil
  }
  count.pointee = text.length
  return text.bytes.assumingMemoryBound(to: UInt8.self)
}

func near(_ a: CGFloat, _ b: CGFloat, _ eps: CGFloat = 0.02) -> Bool {
  abs(a - b) <= eps
}

func nearRect(_ a: CGRect, _ b: CGRect) -> Bool {
  near(a.minX, b.minX) && near(a.minY, b.minY) && near(a.width, b.width) && near(a.height, b.height)
}

let store = MacVectorStore(data: catalogueData)
let host = SessionView(frame: .zero)
host.vectorStoreStorage = store

func makeSnapshot(
  dWire: String, strokeWidth: Float, strokeOpacity: Float, radius: Float,
  fillLight: UInt32 = 0xff00_00ff, fillDark: UInt32 = 0x00ff_00ff
) -> Snapshot {
  let snap = Snapshot()
  snap.rows[1] = ExactSceneVectorPaint(
    node: 1, site: rootSite, current: 1, light: 0x1122_33ff, dark: 0xeeff_ffff,
    fill: 0, fill_light: 0, fill_dark: 0, stroke: 0, stroke_light: 0, stroke_dark: 0,
    radius: 0, stroke_width: 0, stroke_opacity: 0, path_offset: 0, path_count: 0)
  snap.rows[2] = ExactSceneVectorPaint(
    node: 2, site: pathSite, current: 0, light: 0, dark: 0,
    fill: 1, fill_light: 0, fill_dark: 0, stroke: 0, stroke_light: 0, stroke_dark: 0,
    radius: 0, stroke_width: strokeWidth, stroke_opacity: strokeOpacity, path_offset: 0,
    path_count: 0)
  snap.rows[3] = ExactSceneVectorPaint(
    node: 3, site: circleSite, current: 0, light: 0, dark: 0,
    fill: 1, fill_light: fillLight, fill_dark: fillDark, stroke: 0, stroke_light: 0, stroke_dark: 0,
    radius: radius, stroke_width: 0, stroke_opacity: 0, path_offset: 0, path_count: 0)
  snap.sideText[2] = Data(dWire.utf8) as NSData
  return snap
}

func shapeLayers(of view: SceneVectorView) -> [CAShapeLayer] {
  (view.layer?.sublayers?.first?.sublayers ?? []).compactMap { $0 as? CAShapeLayer }
}

let view = SceneVectorView(nodeId: 1, frame: CGRect(x: 0, y: 0, width: 24, height: 24))
view.appearance = NSAppearance(named: .aqua)

let s1 = makeSnapshot(dWire: wire1, strokeWidth: 2.0, strokeOpacity: 0.4, radius: 6.0)
precondition(configureMacVectorView(view, 1, s1, host, "icon"))
precondition(view.isAccessibilityElement() && view.accessibilityLabel() == "Dynamic icon")
precondition(view.axIdentifier == "icon")
let layers = shapeLayers(of: view)
precondition(layers.count == 2, "expected path + circle layers")
let pathLayer = layers[0]
let circleLayer = layers[1]
precondition(pathLayer.actions?["path"] is NSNull)
precondition(pathLayer.actions?["lineWidth"] is NSNull)
precondition(nearRect(pathLayer.path!.boundingBoxOfPath, CGRect(x: 0, y: 0, width: 12, height: 12)))
precondition(near(pathLayer.lineWidth, 2.0))
precondition(near(pathLayer.strokeColor!.alpha, 0.4))
precondition(circleLayer.fillColor == packedCGColor(0xff00_00ff))
precondition(
  nearRect(circleLayer.path!.boundingBoxOfPath, CGRect(x: 6, y: 6, width: 12, height: 12)))

let faded = makeSnapshot(dWire: wire1, strokeWidth: 2, strokeOpacity: 0.9995, radius: 6)
precondition(configureMacVectorView(view, 1, faded, host, "icon"))
precondition(near(pathLayer.strokeColor!.alpha, 0.9995, 0.00001), "preserve near-opaque strokes")

let s2 = makeSnapshot(
  dWire: wire2, strokeWidth: 4.5, strokeOpacity: 1.0, radius: 0.0,
  fillLight: 0x0000_ffff, fillDark: 0x0000_ffff)
s2.hidden = true
precondition(configureMacVectorView(view, 1, s2, host, "icon"))
precondition(!view.isAccessibilityElement())
precondition(shapeLayers(of: view).first === pathLayer)
precondition(nearRect(pathLayer.path!.boundingBoxOfPath, CGRect(x: 2, y: 4, width: 18, height: 14)))
precondition(near(pathLayer.lineWidth, 4.5))
precondition(near(pathLayer.strokeColor!.alpha, 1.0))
precondition(circleLayer.path!.isEmpty, "radius 0 must clear circle geometry")

// The circle keeps its original centre after its radius passes through zero.
let s3 = makeSnapshot(dWire: wire2, strokeWidth: 4.5, strokeOpacity: 1.0, radius: 9.0)
precondition(configureMacVectorView(view, 1, s3, host, "icon"))
precondition(view.isAccessibilityElement())
precondition(
  nearRect(circleLayer.path!.boundingBoxOfPath, CGRect(x: 3, y: 3, width: 18, height: 18)))

// A missing row or an invalid wire clears only the affected shape.
let missing = makeSnapshot(dWire: wire2, strokeWidth: 4.5, strokeOpacity: 1, radius: 9)
missing.rows[2] = nil
precondition(configureMacVectorView(view, 1, missing, host, "icon"))
precondition(pathLayer.path!.isEmpty && !circleLayer.path!.isEmpty, "removed path stays visible")
let oversized = Data(repeating: 0, count: 65_537).base64EncodedString()
for badWire in ["", "not-valid-base64!!!", "AAAA", oversized] {
  precondition(configureMacVectorView(view, 1, s3, host, "icon"))
  precondition(!pathLayer.path!.isEmpty)
  let badSnap = makeSnapshot(dWire: badWire, strokeWidth: 4.5, strokeOpacity: 1.0, radius: 9.0)
  precondition(configureMacVectorView(view, 1, badSnap, host, "icon"))
  precondition(pathLayer.path!.isEmpty, "an invalid outline must clear the previous path")
  precondition(!circleLayer.path!.isEmpty)
}
precondition(configureMacVectorView(view, 1, s1, host, "icon"))
precondition(nearRect(pathLayer.path!.boundingBoxOfPath, CGRect(x: 0, y: 0, width: 12, height: 12)))

for badWidth in [Float(-1), Float(100), Float.nan] {
  let snap = makeSnapshot(dWire: wire1, strokeWidth: badWidth, strokeOpacity: 0.5, radius: 200_000)
  precondition(configureMacVectorView(view, 1, snap, host, "icon"))
  precondition(pathLayer.lineWidth == 0, "out-of-range stroke-width must clamp to 0")
  precondition(circleLayer.path!.isEmpty, "out-of-range radius must clear path")
}
precondition(near(pathLayer.strokeColor!.alpha, 0.5))
view.appearance = NSAppearance(named: .darkAqua)
view.repaint()
precondition(circleLayer.fillColor == packedCGColor(0x00ff_00ff))
precondition(near(pathLayer.strokeColor!.alpha, 0.5), "dark repaint must preserve stroke-opacity")

let clampedLow = makeSnapshot(dWire: wire1, strokeWidth: 2.0, strokeOpacity: -0.5, radius: 4.0)
precondition(configureMacVectorView(view, 1, clampedLow, host, "icon"))
precondition(near(pathLayer.strokeColor!.alpha, 0.0))
let clampedHigh = makeSnapshot(dWire: wire1, strokeWidth: 2.0, strokeOpacity: 1.5, radius: 4.0)
precondition(configureMacVectorView(view, 1, clampedHigh, host, "icon"))
precondition(near(pathLayer.strokeColor!.alpha, 1.0))

// Recycling at the same site must still populate the new layers.
view.resetForRecycle(newId: 99)
precondition(shapeLayers(of: view).isEmpty)
precondition(!view.isAccessibilityElement() && view.axIdentifier.isEmpty)
let recycledSnap = makeSnapshot(dWire: wire1, strokeWidth: 2.0, strokeOpacity: 0.4, radius: 6.0)
precondition(configureMacVectorView(view, 1, recycledSnap, host, "recycled"))
let recycledLayers = shapeLayers(of: view)
precondition(recycledLayers.count == 2)
precondition(
  nearRect(recycledLayers[0].path!.boundingBoxOfPath, CGRect(x: 0, y: 0, width: 12, height: 12)))
precondition(near(recycledLayers[0].lineWidth, 2.0))
precondition(near(recycledLayers[0].strokeColor!.alpha, 0.4))

// Two views share a baked record but update their layers independently.
let peer = SceneVectorView(nodeId: 200)
let peerSnap = makeSnapshot(dWire: wire2, strokeWidth: 5.0, strokeOpacity: 0.8, radius: 3.0)
precondition(configureMacVectorView(peer, 1, peerSnap, host, "peer"))
peer.frame = view.frame
peer.updateLayer()
let peerLayers = shapeLayers(of: peer)
precondition(peerLayers.count == 2 && peer.layer?.contents == nil)
precondition(
  nearRect(peerLayers[0].path!.boundingBoxOfPath, CGRect(x: 2, y: 4, width: 18, height: 14)))
precondition(near(peerLayers[0].lineWidth, 5.0))
precondition(near(peerLayers[0].strokeColor!.alpha, 0.8))
precondition(
  nearRect(recycledLayers[0].path!.boundingBoxOfPath, CGRect(x: 0, y: 0, width: 12, height: 12)))
precondition(near(recycledLayers[0].lineWidth, 2.0))
precondition(near(recycledLayers[0].strokeColor!.alpha, 0.4))

func checkRestoredShapes(_ expected: [CAShapeLayer]) {
  let restored = shapeLayers(of: peer)
  precondition(restored.count == 2)
  precondition(restored[0].path == expected[0].path, "lost bound path")
  precondition(restored[1].path == expected[1].path, "lost bound radius")
  precondition(restored[0].lineWidth == expected[0].lineWidth, "lost stroke width")
  precondition(restored[0].strokeColor == expected[0].strokeColor, "lost stroke opacity")
}

peer.isHidden = true
precondition(shapeLayers(of: peer).isEmpty, "hidden icon kept its layers")
peer.isHidden = false
checkRestoredShapes(peerLayers)
peer.isHidden = true
precondition(configureMacVectorView(peer, 1, recycledSnap, host, "peer"))
precondition(shapeLayers(of: peer).isEmpty, "hidden update allocated layers")
peer.isHidden = false
checkRestoredShapes(recycledLayers)
peer.setFrameSize(.zero)
peer.layout()
precondition(shapeLayers(of: peer).isEmpty, "collapsed icon kept its layers")
peer.setFrameSize(view.frame.size)
peer.layout()
checkRestoredShapes(recycledLayers)
