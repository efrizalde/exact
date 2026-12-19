import UIKit

let exactModule: ExactModule.Type = ClipModule.self

final class ClipModule: ExactModule {
  override class var views: [String: ExactNativeFactory] {
    [
      "clip-panel": ExactNativeFactory(for: ClipModule.self) { _, _, events in
        ClipPanel(events: events)
      }
    ]
  }
}

final class ClipPanel: ExactNativeInstance {
  private final class Face: UIView {
    private(set) var firstSize: CGSize?

    override func didMoveToWindow() {
      super.didMoveToWindow()
      if window != nil && firstSize == nil { firstSize = bounds.size }
    }
  }

  private let child = Face()
  override var view: UIView { child }

  override init(events: ExactNativeEvents) {
    super.init(events: events)
    DispatchQueue.main.async { [weak self] in
      guard let self, let box = self.child.superview as? SceneNativeViewContainer,
        let parent = box.superview
      else { return }
      let mounted = parent.subviews.compactMap { $0 as? SceneNativeViewContainer }
      guard mounted.first === box else { return }
      guard mounted.count == 4, !box.clipsToBounds, box.layer.mask == nil,
        mounted[1].clipsToBounds, mounted[1].layer.cornerRadius == 12,
        mounted[2].clipsToBounds, mounted[2].layer.mask != nil
      else {
        self.finish("scene clips")
        return
      }
      let rounded = mounted[3]
      guard rounded.clipsToBounds, let mask = rounded.layer.mask as? CAShapeLayer,
        mask.frame == rounded.bounds, let path = mask.path,
        !path.contains(CGPoint(x: 1, y: 1)), path.contains(CGPoint(x: 16, y: 16))
      else {
        self.finish("rounded scene clip")
        return
      }
      for panel in mounted {
        let face = panel.instance?.view as? Face
        guard face?.firstSize == CGSize(width: 200, height: 56) else {
          self.finish("first mount \(String(describing: face?.firstSize))")
          return
        }
      }
      self.finish(Self.check() ?? "visible")
    }
  }

  private func finish(_ result: String) {
    let dir = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
    try? result.write(to: dir.appendingPathComponent("result"), atomically: true, encoding: .utf8)
  }

  @MainActor static func check() -> String? {
    let host = SceneNativeViewContainer(frame: CGRect(x: 8, y: 8, width: 44, height: 32))
    let content = UIView(frame: host.bounds.insetBy(dx: -4, dy: -4))
    host.addSubview(content)
    if host.clipsToBounds || host.layer.mask != nil { return "initial overflow" }
    if host.hitTest(CGPoint(x: 4, y: 34), with: nil) != nil { return "outside touch" }
    let paint = CALayer()
    paint.cornerRadius = 9
    paint.cornerCurve = .continuous
    paint.maskedCorners = [.layerMinXMinYCorner, .layerMaxXMaxYCorner]
    host.clipCorners(from: paint)
    guard host.clipsToBounds, host.layer.cornerRadius == 9,
      host.layer.cornerCurve == .continuous, host.layer.maskedCorners == paint.maskedCorners
    else { return "rounded bounds" }
    let corners = CAShapeLayer()
    corners.frame = host.bounds
    corners.path = UIBezierPath(ovalIn: host.bounds).cgPath
    paint.mask = corners
    host.clipCorners(from: paint)
    guard host.clipsToBounds, let copy = host.layer.mask as? CAShapeLayer, copy !== corners,
      copy.path == corners.path, host.layer.cornerRadius == 0
    else { return "shaped corners" }
    let clip = CAShapeLayer()
    clip.path = UIBezierPath(rect: host.bounds.insetBy(dx: 3, dy: 3)).cgPath
    let path = clip.path
    host.layer.mask = clip
    host.clipCorners(from: paint, hasClipRect: true)
    guard host.clipsToBounds, host.layer.mask === clip, clip.path == path else {
      return "scene clip"
    }
    host.resetRecycledNativeView()
    guard !host.clipsToBounds, host.layer.mask == nil else { return "recycled clip" }
    paint.mask = nil
    host.clipCorners(from: paint)
    host.clipCorners(from: nil)
    guard !host.clipsToBounds, host.layer.cornerRadius == 0 else { return "removed paint" }
    return nil
  }
}
