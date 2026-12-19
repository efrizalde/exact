import UIKit

let groupedSeparatorEnd: CGFloat = 20

func suppressLayerActions(_ layer: CALayer) {}

enum SceneTable: UInt32 { case site, imagesource, href, entry }
struct ExactSceneEntry { var visit: UInt64 }
struct ExactSceneChrome {
  let scroll: UInt32 = 9
  var implicit_backgrounds: UInt32 = 3
}
struct ExactScenePaint {
  var top_left_x: Float = 26
  var background_light: UInt32 = 1
  var background_dark: UInt32 = 2
}
struct ExactSceneHref { var external: UInt32 }
func stringBytes(_ read: (Int) -> String) -> String { read(0) }
func exact_snapshot_side_text(_ scene: Snapshot, _ code: UInt32, _ id: UInt64, _: Int) -> String {
  if code == SceneTable.entry.rawValue { return id == scene.visit ? scene.path : "" }
  return scene.links[id] ?? ""
}
struct ExactSceneImageSource {
  var kind: UInt32
}
enum SceneFlag { static let layoutRtl: UInt32 = 1 }
enum SceneKind: UInt32 { case box, text, image }
enum SceneState { static let hidden: UInt32 = 1 }

struct ExactSceneSite {
  let grouped_edges: UInt32
}

struct ExactSceneNode {
  let node: UInt32
  var kind: UInt32
  var flags: UInt32 = 0
  var frame: CGRect
}

final class Snapshot {
  var raw: Snapshot { self }
  let visit = UInt64.max - 7
  var path = "/one"
  var links: [UInt64: String] = [2: "/one", 3: "/two"]
  var rows: [UInt32] = [2, 3, 4]
  var marks: [UInt32: UInt32] = [2: 1, 3: 1, 4: 1]
  var nodes: [UInt32: ExactSceneNode] = [:]
  var reads = 0
  func children(_ id: UInt32) -> [UInt32] {
    switch id {
    case 9:
      reads += 1
      return [8]
    case 8: return [1]
    case 1: return rows
    case 2: return arrow ? [7, 5] : [5]
    case 3: return [6, 7]
    default: return []
    }
  }
  func node(_ id: UInt32) -> ExactSceneNode? { nodes[id] }
  var arrow = false
  var sourceKind: UInt32 = 2
  func row<T>(_ id: UInt32, _ table: SceneTable) -> T? {
    switch table {
    case .entry: return nil
    case .href: return links[UInt64(id)].map { _ in ExactSceneHref(external: 0) } as? T
    case .site: return marks[id].map(ExactSceneSite.init) as? T
    case .imagesource:
      return id == 6 || id == 5 && arrow ? ExactSceneImageSource(kind: sourceKind) as? T : nil
    }
  }
  func parent(_ id: UInt32) -> Int64 { 1 }
  func pixelRect(_ rect: CGRect, in parent: Int64) -> CGRect {
    precondition(parent == 1)
    return rect
  }
}

final class SessionView: UIView {
  var snapshot: Snapshot?
  var entryByNode: [UInt32: ExactSceneEntry] = [:]
  var chromeRow = ExactSceneChrome()
  func chrome(_ id: UInt32) -> ExactSceneChrome? { id == 10 ? chromeRow : nil }
  func currentImageSource(_ scene: Snapshot, _ id: UInt32) -> String {
    id == 5 ? "chevron.forward" : "building.columns"
  }
  var backgrounds: [UInt32: UInt32] = [:]
  func style(_ id: UInt32) {
    var paint = ExactScenePaint()
    adjustSidebarPaint(self, id, &paint)
    precondition(
      paint.background_light == 0 ? paint.background_dark == 0 : paint.background_dark == 2)
    backgrounds[id] = paint.background_light
  }
  let groupedLines = GroupedLines()
  var layers: [UInt32: CALayer] = [:]
  var views: [UInt32: UIView] = [:]
  var hiddenRow: UInt32?
  func accessState(_ id: UInt32) -> UInt32 { id == hiddenRow ? SceneState.hidden : 0 }
  func placement(_ id: UInt32) -> (UIView, CGRect)? { nil }
}

@main struct Probe {
  @MainActor static func main() {
    let scene = Snapshot()
    let host = SessionView()
    let card = UIView(frame: CGRect(x: 0, y: 0, width: 362, height: 159))
    host.views[1] = card
    let painter = host.groupedLines
    for id in scene.rows {
      scene.nodes[id] = ExactSceneNode(
        node: id, kind: SceneKind.box.rawValue,
        frame: CGRect(x: 0, y: 53 * Int(id - 2), width: 362, height: 53))
    }
    scene.nodes[5] = ExactSceneNode(
      node: 5, kind: SceneKind.text.rawValue, frame: CGRect(x: 20, y: 16, width: 322, height: 21))
    scene.nodes[6] = ExactSceneNode(
      node: 6, kind: SceneKind.image.rawValue, frame: CGRect(x: 20, y: 16, width: 24, height: 21))
    scene.nodes[7] = ExactSceneNode(
      node: 7, kind: SceneKind.text.rawValue, frame: CGRect(x: 60, y: 16, width: 282, height: 21))
    painter.apply(host, scene, [1, 2, 3, 4], [])
    let shape = card.layer.sublayers!.first as! CAShapeLayer
    @MainActor func check(_ a: Range<Int>?, _ b: Range<Int>?) {
      let path = shape.path!
      for y in [51, 52, 53, 104, 105, 106, 158] {
        for x in 0..<362 {
          let expected = (y == 52 && a?.contains(x) == true) || (y == 105 && b?.contains(x) == true)
          precondition(path.contains(CGPoint(x: CGFloat(x) + 0.5, y: CGFloat(y) + 0.5)) == expected)
        }
      }
    }
    check(20..<342, 60..<342)
    let original = shape.path
    painter.apply(host, scene, [99], [98])
    precondition(shape.path === original)
    scene.sourceKind = 1
    painter.apply(host, scene, [6], [1, 3])
    check(20..<342, 20..<342)
    scene.sourceKind = 2
    scene.nodes[3]?.flags = SceneFlag.layoutRtl
    scene.nodes[7]?.frame.origin.x = 20
    painter.apply(host, scene, [7], [1, 3])
    check(20..<342, 20..<302)
    scene.marks[3] = 3
    painter.apply(host, scene, [3], [])
    check(nil, 20..<302)
    scene.marks[3] = 5
    painter.apply(host, scene, [3], [])
    check(20..<342, nil)
    scene.marks[3] = 1
    host.hiddenRow = 3
    painter.apply(host, scene, [3], [])
    check(20..<342, nil)
    host.hiddenRow = nil
    let fill = CALayer()
    fill.bounds = card.bounds
    host.layers[1] = fill
    for style in [UIUserInterfaceStyle.dark, .light] {
      card.overrideUserInterfaceStyle = style
      paintGroupedLines(host, 1)
      precondition(shape.superlayer === fill)
      precondition(
        shape.fillColor == UIColor.separator.resolvedColor(with: card.traitCollection).cgColor)
    }
    scene.rows = [2]
    painter.apply(host, scene, [1], [])
    precondition(shape.superlayer == nil)
    scene.rows = [2, 3]
    painter.apply(host, scene, [2, 3], [1])
    precondition(fill.sublayers?.count == 1)
    painter.retire(1, false)
    precondition(fill.sublayers?.isEmpty != false)
    scene.marks = [:]
    painter.apply(host, scene, [1, 2, 3], [])
    precondition(fill.sublayers?.isEmpty != false)
    if #available(iOS 26.0, *) {
      host.snapshot = scene
      scene.nodes[5]?.kind = SceneKind.image.rawValue
      scene.arrow = true
      scene.sourceKind = 2
      scene.marks = [2: 1, 3: 1]
      for id: UInt32 in [2, 3, 5, 6] { host.views[id] = UIView() }
      let home = UIViewController()
      home.view.tag = 10
      home.view.backgroundColor = .red
      home.view.isOpaque = true
      let page = UIViewController()
      page.view.tag = 20
      let primary = UINavigationController(rootViewController: home)
      let detail = UINavigationController(rootViewController: page)
      host.entryByNode[20] = ExactSceneEntry(visit: scene.visit)
      painter.apply(host, scene, [2, 3], [])
      precondition(fill.sublayers?.count == 1)
      refreshSidebar(host, primary, detail, force: false)
      precondition(home.view.backgroundColor == .clear && !home.view.isOpaque)
      precondition(host.backgrounds == [1: 0, 9: 0, 10: 0])
      precondition(fill.sublayers?.isEmpty != false)
      precondition(host.views[5]!.isHidden && !host.views[6]!.isHidden)
      let first = host.views[2]!
      let second = host.views[3]!
      let plate = first.subviews.first
      precondition(plate != nil && first.accessibilityTraits.contains(.selected))
      let reads = scene.reads
      painter.apply(host, scene, [9], [10])
      precondition(reads > 0 && scene.reads == reads)
      detail.pushViewController(UIViewController(), animated: false)
      refreshSidebar(host, primary, detail, force: false)
      precondition(first.subviews.first === plate)
      host.chromeRow.implicit_backgrounds = 1
      scene.links[3] = "/one"
      painter.apply(host, scene, [3], [9])
      precondition(host.backgrounds[9] == 1 && host.backgrounds[10] == 0)
      precondition(first.subviews.isEmpty && second.subviews.isEmpty)
      scene.links[2] = "/other"
      painter.apply(host, scene, [2], [9])
      precondition(!first.accessibilityTraits.contains(.selected))
      precondition(second.accessibilityTraits.contains(.selected))
      refreshSidebar(host, primary, nil, force: false)
      precondition(!second.accessibilityTraits.contains(.selected) && second.subviews.isEmpty)
      precondition(home.view.backgroundColor == .red && home.view.isOpaque)
      precondition(host.backgrounds == [1: 1, 9: 1, 10: 1])
      precondition(!host.views[5]!.isHidden && fill.sublayers?.count == 1)

      // A single-row card has no separator layer. The view still needs a live system color.
      scene.rows = [2]
      host.layers[1] = nil
      refreshInspectorCards(host, 9)
      precondition(card.subviews.first?.backgroundColor == .secondarySystemGroupedBackground)
      let cardPlate = card.subviews.first!
      precondition(!cardPlate.isUserInteractionEnabled && cardPlate.layer.cornerRadius == 26)
      precondition(host.backgrounds[1] == 0 && host.views[2]?.backgroundColor == nil)
      card.bounds.size.height += 20
      precondition(cardPlate.frame == card.bounds)
      resetInspectorCard(host, 1, card)
      precondition(card.subviews.isEmpty)
      host.style(1)
      precondition(card.subviews.first?.backgroundColor == .secondarySystemGroupedBackground)
      precondition(card.subviews.first === cardPlate && card.subviews.count == 1)
      let attachedReads = scene.reads
      refreshInspectorCards(host, 9)
      painter.apply(host, scene, [9], [10])
      precondition(scene.reads == attachedReads)
      scene.marks.removeAll()
      painter.apply(host, scene, [2], [9])
      precondition(card.subviews.isEmpty && host.backgrounds[1] == 1)
      scene.marks = [2: 1]
      painter.apply(host, scene, [2], [9])
      precondition(card.subviews.first?.backgroundColor == .secondarySystemGroupedBackground)
      refreshInspectorCards(host, 12)
      precondition(card.subviews.isEmpty && host.backgrounds[1] == 1)
      refreshInspectorCards(host, 9)
      precondition(card.subviews.first?.backgroundColor == .secondarySystemGroupedBackground)
      refreshInspectorCards(host, 0)
      precondition(card.subviews.isEmpty && host.backgrounds[1] == 1)
    }
    print("grouped rows passed")
  }
}
