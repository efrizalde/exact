import Foundation
import UIKit

typealias SceneScrollBase = UIScrollView
typealias SceneControlBase = UIControl
extension SceneBox { func refreshScopedPaint(after _: UITraitCollection?) {} }
func isSceneScrollSurface(_ view: UIView) -> Bool { view is SceneScroll }
func hasGestureBridge(_ view: UIView) -> Bool { false }

struct ExactScenePaintOrder {
  var node: UInt32 = 0
  var rank: Int32 = 0
}
struct ExactSceneClipRect {
  var x: Float = 0
  var y: Float = 0
  var width: Float = 0
  var height: Float = 0
}
struct ExactSceneSlop {
  var top: Float = 0
  var left: Float = 0
  var bottom: Float = 0
  var right: Float = 0
}
struct ExactSceneTextColour {
  var light: UInt32 = 0
  var dark: UInt32 = 0
}
struct ExactScenePaint {
  var background_light: UInt32 = 0
  var background_dark: UInt32 = 0
  var top: Float = 0
  var right: Float = 0
  var bottom: Float = 0
  var left: Float = 0
  var top_light: UInt32 = 0
  var top_dark: UInt32 = 0
  var right_light: UInt32 = 0
  var right_dark: UInt32 = 0
  var bottom_light: UInt32 = 0
  var bottom_dark: UInt32 = 0
  var left_light: UInt32 = 0
  var left_dark: UInt32 = 0
  var top_left_x: Float = 0
  var top_left_y: Float = 0
  var top_right_x: Float = 0
  var top_right_y: Float = 0
  var bottom_right_x: Float = 0
  var bottom_right_y: Float = 0
  var bottom_left_x: Float = 0
  var bottom_left_y: Float = 0
}
enum SceneTable: UInt32 {
  case scrollpolicy, chrome
  case paintorder, cliprect, slop, textcolour, paint
}
enum SceneFlag {
  static let pressable: UInt32 = 1 << 0
  static let editable: UInt32 = 1 << 1
  static let stickyTopHeader: UInt32 = 1 << 30
}
struct ExactSceneNode {
  var node: UInt32
  var flags: UInt32
  var frame: CGRect
}
final class Snapshot {
  var policy: ExactSceneScrollPolicy?
  var nodes: [UInt32: ExactSceneNode] = [:]
  var clips: [UInt32: ExactSceneClipRect] = [:]
  var paints: [UInt32: ExactScenePaint] = [:]
  func node(_ id: UInt32) -> ExactSceneNode? { nodes[id] }
  func row<T>(_ id: UInt32, _ table: SceneTable) -> T? {
    switch table {
    case .scrollpolicy: return policy as? T
    case .cliprect: return clips[id] as? T
    case .paint: return paints[id] as? T
    default: return nil
    }
  }
  func parent(_ id: UInt32) -> Int64 { -1 }
  func children(_ id: UInt32) -> [UInt32] { [] }
}
final class SessionView: UIView {
  var viewportCover = false
  var bar = ExactSceneChrome()
  func chrome(_ route: UInt32) -> ExactSceneChrome? { route == 7 ? bar : nil }
  var snapshot: Snapshot? = Snapshot()
  var views: [UInt32: UIView] = [:]
  var layers: [UInt32: CALayer] = [:]
  var paintCache: [ObjectIdentifier: LayerPaint] = [:]
  var inkCache: [UInt64: UIColor] = [:]
  var paintOrderNodes = Set<UInt32>()
  func placement(_ id: UInt32) -> (UIView, CGRect)? {
    snapshot?.node(id).map { (self, $0.frame) }
  }
  func takePooledLayer() -> CALayer? { nil }
  func poolRemovedLayer(_ layer: CALayer) { layer.removeFromSuperlayer() }
  func frameLayer(_ layer: CALayer, _ rect: CGRect) { layer.frame = rect }
  func placeLayer(_ layer: CALayer, below: CALayer, in parent: CALayer) {
    parent.insertSublayer(layer, below: below)
  }
}

@main
@MainActor
struct StyleCornerClipMain {
  static func check(_ cond: Bool, _ msg: String) {
    if !cond {
      fputs("FAIL: \(msg)\n", stderr)
      exit(2)
    }
  }

  static func main() {
    navigationList()
    let host = SessionView(frame: CGRect(x: 0, y: 0, width: 300, height: 300))
    let s = host.snapshot!

    // 1. SceneScroll with uniform border-radius=20 and full-bounds ClipRect (no border):
    //    uses native cornerRadius=20 + clipsToBounds=true (zero CAShapeLayer mask overhead).
    let scroll = SceneScroll(frame: CGRect(x: 0, y: 0, width: 120, height: 80))
    scroll.host = host
    scroll.tag = 1
    host.views[1] = scroll
    host.addSubview(scroll)
    s.nodes[1] = ExactSceneNode(node: 1, flags: 0, frame: scroll.frame)
    s.clips[1] = ExactSceneClipRect(x: 0, y: 0, width: 120, height: 80)
    var uniformPaint = ExactScenePaint()
    uniformPaint.background_light = 0x153f_6aff
    uniformPaint.background_dark = 0x153f_6aff
    uniformPaint.top_left_x = 20
    uniformPaint.top_left_y = 20
    uniformPaint.top_right_x = 20
    uniformPaint.top_right_y = 20
    uniformPaint.bottom_right_x = 20
    uniformPaint.bottom_right_y = 20
    uniformPaint.bottom_left_x = 20
    uniformPaint.bottom_left_y = 20
    s.paints[1] = uniformPaint
    host.style(1)

    check(scroll.clipsToBounds == true, "rounded SceneScroll must have clipsToBounds=true")
    check(
      scroll.layer.cornerRadius == 20,
      "uniform rounded SceneScroll must apply cornerRadius=20; got \(scroll.layer.cornerRadius)"
    )
    check(
      scroll.layer.mask == nil,
      "uniform rounded SceneScroll should use native cornerRadius without CAShapeLayer mask")

    // Removing paint clears cornerRadius back to 0 cleanly!
    s.paints[1] = nil
    host.style(1)
    check(
      scroll.layer.cornerRadius == 0,
      "removing paint must clear SceneScroll cornerRadius; got \(scroll.layer.cornerRadius)")

    // 2. SceneScroll with unequal per-corner radii (elliptical 24x12 + 0 on other corners):
    //    applies rounded CAShapeLayer mask whose path excludes the clipped outer corner (1, 1)!
    var elliptical = ExactScenePaint()
    elliptical.background_light = 0x153f_6aff
    elliptical.background_dark = 0x153f_6aff
    elliptical.top_left_x = 24
    elliptical.top_left_y = 16
    s.paints[1] = elliptical
    host.style(1)
    guard let scrollMask = scroll.layer.mask as? CAShapeLayer, let scrollPath = scrollMask.path
    else {
      check(false, "elliptical rounded SceneScroll must install a CAShapeLayer clip mask")
      return
    }
    check(
      !scrollPath.contains(CGPoint(x: 1, y: 1)),
      "elliptical rounded SceneScroll mask must exclude top-left outer corner (1,1)"
    )
    check(
      scrollPath.contains(CGPoint(x: 60, y: 40)),
      "elliptical rounded SceneScroll mask must include interior center (60,40)"
    )
    check(
      scrollPath.boundingBoxOfPath == CGRect(x: 0, y: 0, width: 120, height: 80),
      "rounded mask boundingBoxOfPath must still match ClipRect for SceneChecks; got \(scrollPath.boundingBoxOfPath)"
    )

    // 3. SceneBox with ClipRect and border-radius=20:
    //    applies rounded CAShapeLayer mask excluding outer corner (1, 1) and rejecting hitTest at corner!
    let box = SceneBox(frame: CGRect(x: 0, y: 100, width: 120, height: 80))
    box.host = host
    box.tag = 2
    host.views[2] = box
    host.addSubview(box)
    let childBtn = SceneControl(frame: CGRect(x: 0, y: 0, width: 120, height: 80))
    childBtn.tag = 3
    box.addSubview(childBtn)
    s.nodes[2] = ExactSceneNode(node: 2, flags: 0, frame: box.frame)
    s.clips[2] = ExactSceneClipRect(x: 0, y: 0, width: 120, height: 80)
    s.paints[2] = uniformPaint
    // The applier styles a box before assigning its first frame.
    let frame = box.frame
    box.frame = .zero
    host.style(2)
    box.frame = frame

    guard let boxMask = box.layer.mask as? CAShapeLayer, let boxPath = boxMask.path else {
      check(false, "rounded clipped SceneBox must install a CAShapeLayer clip mask")
      return
    }
    check(
      !boxPath.contains(CGPoint(x: 1, y: 1)),
      "rounded SceneBox clip mask must exclude clipped corner (1,1)"
    )
    check(
      boxPath.contains(CGPoint(x: 60, y: 40)),
      "rounded SceneBox clip mask must include interior (60,40)"
    )
    check(
      box.hitTest(CGPoint(x: 1, y: 1), with: nil) == nil,
      "hitTest inside clipped rounded corner of SceneBox must return nil"
    )
    check(
      box.hitTest(CGPoint(x: 60, y: 40), with: nil) === childBtn,
      "hitTest inside rounded SceneBox interior must hit child control"
    )

    // A link around an image also receives its clip before its frame.
    host.views[3] = childBtn
    for width: CGFloat in [120, 196] {
      let size = CGSize(width: width, height: 80)
      let rect = CGRect(origin: .zero, size: size)
      s.nodes[3] = ExactSceneNode(node: 3, flags: SceneFlag.pressable, frame: rect)
      s.clips[3] = ExactSceneClipRect(width: Float(width), height: 80)
      s.paints[3] = uniformPaint
      if width == 120 { childBtn.frame = .zero }
      host.style(3)
      childBtn.frame = rect
      let mask = childBtn.layer.mask as? CAShapeLayer
      check(mask?.frame == rect, "control clip retained its previous bounds")
      check(mask?.path?.contains(CGPoint(x: 1, y: 1)) == false, "control lost its corner")
      check(mask?.path?.contains(CGPoint(x: width - 1, y: 40)) == true, "control lost its edge")
    }

    // 4. Plain SceneScroll with ClipRect and NO border-radius keeps zero masks & zero cornerRadius!
    let plainScroll = SceneScroll(frame: CGRect(x: 150, y: 0, width: 100, height: 48))
    plainScroll.host = host
    plainScroll.tag = 4
    host.views[4] = plainScroll
    host.addSubview(plainScroll)
    s.nodes[4] = ExactSceneNode(node: 4, flags: 0, frame: plainScroll.frame)
    s.clips[4] = ExactSceneClipRect(x: 0, y: 0, width: 100, height: 48)
    host.style(4)
    check(
      plainScroll.clipsToBounds && plainScroll.layer.mask == nil
        && plainScroll.layer.cornerRadius == 0,
      "unrounded SceneScroll must pay zero masks and zero cornerRadius"
    )

    print("STYLE_ROUNDED_CORNER_CLIP_PASSED")
    exit(0)
  }
}

extension UIViewController {
  var inPresentedSheet: Bool { modalPresentationStyle == .pageSheet }
}

final class SceneContent: UIView {
  var top: CGFloat = 153
  var bottom: CGFloat = 34
  override var safeAreaInsets: UIEdgeInsets { .init(top: top, left: 0, bottom: bottom, right: 0) }
}

struct ExactSceneChrome {
  var node: UInt32 = 7
  var scroll: UInt32 = 11
  var bar: UInt32 = 1
  var mode: UInt32 = 0
  var large: UInt32 = 1
}
struct ExactSceneScrollPolicy {}
struct Revision {
  var chrome: [ExactSceneChrome] = []
  var clips: [Change] = []
  var paints: [Change] = []
  var scroll_policies: [Change] = []
  var removals: [Removal] = []
  struct Change { var node: UInt32 }
  struct Removal {
    var table: UInt32
    var key: UInt64
  }
}
extension StyleCornerClipMain {
  static func navigationList() {
    let parent = SceneContent(frame: CGRect(x: 0, y: 0, width: 390, height: 844))
    parent.tag = 7
    let host = SessionView(frame: parent.bounds)
    let scroll = SceneScroll()
    scroll.tag = 11
    host.views[11] = scroll
    parent.addSubview(scroll)
    func frames(_ revision: Revision) -> [UInt32] {
      var changed: [UInt32] = []
      host.addTitleFrames(revision, &changed)
      return changed
    }
    check(frames(Revision(chrome: [host.bar])).isEmpty, "unchanged title moved the list")
    check(
      frames(Revision(chrome: [ExactSceneChrome(scroll: 12)])) == [11, 12],
      "changing the selected list missed a frame")
    check(
      frames(Revision(scroll_policies: [.init(node: 11)])) == [11],
      "policy edit missed the selected list")
    check(frames(Revision(clips: [.init(node: 11)])) == [11], "clip edit missed the selected list")
    check(frames(Revision(paints: [.init(node: 12)])).isEmpty, "unrelated paint moved the list")
    check(
      frames(Revision(removals: [.init(table: SceneTable.chrome.rawValue, key: 7)])) == [11],
      "removing navigation left the native list under the bar")
    let snapshot = host.snapshot!
    let frame = CGRect(x: 0, y: 153, width: 390, height: 657)
    snapshot.nodes[11] = ExactSceneNode(node: 11, flags: 0, frame: frame)
    snapshot.clips[11] = ExactSceneClipRect(width: 390, height: 657)
    func place(_ rect: CGRect) -> CGRect {
      scroll.frame = host.titleBacking(11, parent, rect)
      host.clip(11, scroll)
      return scroll.frame
    }
    let full = parent.bounds
    check(place(frame).minY == 0, "selected list stopped below the large title")
    check(scroll.frame == full, "list stopped above the home indicator")
    check(scroll.clipsToBounds && scroll.layer.mask == nil, "logical clip cut off the last rows")
    // Style can apply the new clip before the frame pass, which skips unchanged bounds.
    parent.top = 358.0 / 3
    snapshot.nodes[11]?.frame.size.height = 690.671875
    snapshot.clips[11]?.height = 690.671875
    host.clip(11, scroll)
    let between = CGRect(x: 0, y: parent.top, width: 390, height: 810 - parent.top)
    let moving = host.titleBacking(11, parent, between)
    check(moving == full, "pixel rounding interrupted the title transition")
    if moving != scroll.frame { scroll.frame = moving }
    check(scroll.layer.mask == nil && !scroll.hasClipMask, "retained bounds kept a short mask")
    // At 3x the origin and height arrive as separate pixel counts.
    parent.top = 460.0 / 3
    parent.bottom = 103.0 / 3
    let fractional = CGRect(x: 0, y: parent.top, width: 390, height: 1969.0 / 3)
    snapshot.nodes[11]?.frame.size.height = 656.328125
    snapshot.clips[11]?.height = 656.328125
    check(
      host.titleBacking(11, parent, fractional) == full,
      "fractional safe bottom interrupted the title transition")
    let gap = CGRect(x: 0, y: parent.top, width: 390, height: 656)
    snapshot.nodes[11]?.frame.size.height = 656
    snapshot.clips[11]?.height = 656
    check(
      host.titleBacking(11, parent, gap).maxY == gap.maxY,
      "authored bottom gap was removed")
    parent.bottom = 34
    parent.top = 101
    snapshot.nodes[11]?.frame.size.height = 709
    snapshot.clips[11]?.height = 709
    let small = CGRect(x: 0, y: 101, width: 390, height: 709)
    check(place(small) == full && scroll.layer.mask == nil, "collapse resized the native list")
    let short = CGRect(x: 0, y: 101, width: 390, height: 650)
    snapshot.nodes[11]?.frame.size.height = 650
    snapshot.clips[11]?.height = 650
    check(place(short).maxY == short.maxY, "authored bottom gap was removed")
    snapshot.nodes[11]?.frame.size.height = 709
    snapshot.clips[11]?.height = 709
    host.bar.scroll = 12
    check(place(small) == small, "unselected list moved under the bar")
    host.bar.scroll = 11
    host.bar.large = 0
    check(place(small) == small, "inline list moved under the bar")
    host.bar.large = 1
    host.bar.bar = 2
    check(place(small) == small, "hidden bar changed the list frame")
    host.bar.bar = 1
    host.bar.mode = 2
    check(place(small) == small, "transparent bar changed the list frame")
    host.bar.mode = 0
    host.viewportCover = true
    check(place(small) == small, "covered list moved under the bar")
    host.viewportCover = false
    snapshot.policy = ExactSceneScrollPolicy()
    check(place(small) == small, "authored scroll policy lost its frame")
    snapshot.policy = nil
    snapshot.clips[11]?.height = 300
    check(place(small) == small && scroll.layer.mask != nil, "partial clip was expanded")
    snapshot.clips[11]?.height = 709
    snapshot.paints[11] = ExactScenePaint(top_left_x: 12)
    check(place(small) == small, "rounded list lost its boundary")
    snapshot.paints[11] = nil
    let page = UIViewController()
    page.view = parent
    page.modalPresentationStyle = .pageSheet
    check(place(small) == small, "sheet list moved outside the controller safe area")
    page.modalPresentationStyle = .fullScreen
    check(place(small) == full, "full screen list stopped below the large title")
    parent.top = 60
    check(place(small) == small, "authored gap was removed")
  }
}
