let macGroupedLineInset: CGFloat = 10

struct ExactSceneSite {
  var grouped_edges: UInt32
}

enum SceneTable { case site }
enum MacBoxBorder {
  static func suppress(_ layer: CALayer) {}
}

func packedNSColor(_ value: UInt32) -> NSColor {
  switch value {
  case 0x0000_000c: return .black
  case 0xffff_ff0c: return .white
  default: fatalError("unexpected separator colour")
  }
}

struct PixelGrid {
  let scale: CGFloat
  func snap(_ y: CGFloat) -> CGFloat { floor(y * scale + 0.5) / scale }
}

final class SceneBoxView: NSView {
  var groupedLines = MacGroupedLines()
}

@MainActor final class SessionView {
  var views: [UInt32: NSView] = [:]
  func placement(_ id: UInt32, in snapshot: Snapshot) -> (NSView, CGRect, CGPoint) {
    (views[id]!, .zero, CGPoint(x: 20, y: 46.25))
  }
}

struct ExactSceneNode {
  let frame: CGRect
}

final class Snapshot {
  var children: [UInt32] = [2, 3, 4, 5]
  var policies: [UInt32: UInt32] = [2: 1, 3: 1, 4: 1, 5: 1]
  var hidden: UInt32?
  func children(_ id: UInt32) -> [UInt32] { id == 1 ? children : [] }
  func firstChild(_ id: UInt32) -> UInt32? { children(id).first }
  func parent(_ id: UInt32) -> Int64 { id == 1 ? -1 : 1 }
  func hiddenByAuthor(_ id: UInt32) -> Bool { hidden == id }
  func row(_ id: UInt32, _ table: SceneTable) -> ExactSceneSite? {
    policies[id].map(ExactSceneSite.init)
  }
  func node(_ id: UInt32) -> ExactSceneNode? {
    guard let i = children.firstIndex(of: id) else { return nil }
    return ExactSceneNode(frame: CGRect(x: 0, y: 65 * i, width: 370, height: 64))
  }
}

MainActor.assumeIsolated {
  let scene = Snapshot()
  let host = SessionView()
  let card = SceneBoxView(frame: CGRect(x: 0, y: 0, width: 370, height: 259))
  host.views[1] = card
  let layer = CALayer()
  layer.bounds = card.bounds
  let grid = PixelGrid(scale: 2)
  @MainActor func paint(_ ids: [UInt32], _ dark: Bool) {
    applyMacGroupedLines(host, scene, ids, grid)
    card.groupedLines.paint(layer, nil, dark)
  }
  paint([1, 2, 3, 4, 5], false)
  let lines = card.groupedLines.shape!
  precondition(lines.fillColor == NSColor.black.cgColor)
  @MainActor func check(_ expected: [Int]) {
    guard let path = lines.path else { fatalError("missing separator path") }
    precondition(layer.sublayers?.count == 1 && card.groupedLines.shape === lines)
    for y in 0..<259 {
      for x in 0..<370 {
        let inside = x >= 10 && x < 360 && expected.contains(y)
        precondition(path.contains(CGPoint(x: CGFloat(x) + 0.5, y: CGFloat(y) + 0.5)) == inside)
      }
    }
  }
  check([64, 129, 194])
  scene.policies[3] = 7
  paint([3], true)
  check([194])
  precondition(lines.fillColor == NSColor.white.cgColor)
  scene.children = [3, 2, 4, 5]
  paint([1], true)
  check([129, 194])
  scene.hidden = 4
  paint([4], true)
  check([129])
  scene.children = [2]
  paint([1], false)
  precondition(card.groupedLines.shape == nil && lines.superlayer == nil)
  scene.children = [2, 4]
  scene.policies = [:]
  paint([1, 2, 4], false)
  precondition(card.groupedLines.shape == nil)
}
