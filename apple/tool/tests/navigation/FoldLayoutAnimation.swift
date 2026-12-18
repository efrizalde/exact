import QuartzCore
import UIKit

@MainActor
private final class PreviewFrameView: UIView {
  var installPreview = false
  override var frame: CGRect {
    get { super.frame }
    set {
      super.frame = newValue
      guard installPreview else { return }
      let preview = CABasicAnimation(keyPath: "position")
      preview.fromValue = CGPoint(x: 0, y: 0)
      preview.duration = 10
      layer.add(preview, forKey: "position-preview")
    }
  }
}

extension FoldHostProbeMain {
  static func foldLayoutAnimation() {
    let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 951, height: 669))
    window.isHidden = false
    let wrapper = UIView(frame: window.bounds)
    let hostView = SessionView(frame: wrapper.bounds)
    window.addSubview(wrapper)
    wrapper.addSubview(hostView)
    window.layoutIfNeeded()
    let host = FoldHost.ensure(on: hostView)

    func sample(_ fold: ExactViewportFold, width: Float = 951, height: Float = 669)
      -> ExactViewportSample
    {
      ExactViewportSample(
        width: width,
        height: height,
        font: 17,
        safe_area: ExactSafeAreaInsets(),
        regions: ExactLayoutRegions(),
        keyboard_height: 0,
        fold: fold,
        preferences: 0
      )
    }

    let flat = FoldHost.computeFold(
      bounds: CGRect(x: 0, y: 0, width: 951, height: 669),
      divisions: [(frame: CGRect(x: 455.5, y: 0, width: 40, height: 669), active: false)],
      hingeFolded: false
    )
    let postureOnly = FoldHost.computeFold(
      bounds: CGRect(x: 0, y: 0, width: 951, height: 669),
      divisions: [(frame: CGRect(x: 455.5, y: 0, width: 40, height: 669), active: false)],
      hingeFolded: true
    )
    let book = FoldHost.computeFold(
      bounds: CGRect(x: 0, y: 0, width: 951, height: 669),
      divisions: [(frame: CGRect(x: 455.5, y: 0, width: 40, height: 669), active: true)],
      hingeFolded: true
    )
    let tabletop = FoldHost.computeFold(
      bounds: CGRect(x: 0, y: 0, width: 669, height: 951),
      divisions: [(frame: CGRect(x: 0, y: 455.5, width: 669, height: 40), active: true)],
      hingeFolded: true
    )

    check(!host.present(sample(flat)), "initial layout animated")
    check(host.present(sample(postureOnly)), "posture-only transition missed animation")
    check(host.present(sample(book)), "entering book fold missed the transition")
    check(!host.present(sample(book)), "repeated book sample restarted the transition")
    check(host.present(sample(flat)), "leaving book fold missed the transition")
    check(!host.present(sample(flat)), "repeated flat sample animated twice")
    check(
      !host.present(sample(tabletop, width: 669, height: 951)),
      "orientation change animated as a same-display fold"
    )
    check(
      !host.present(sample(flat, width: 402, height: 874)),
      "display switch animated as a same-display fold"
    )

    // Verify idle sendSample (result == 0), pendingSample preservation, and settleDisplayed.
    let rawSession = UnsafeMutableRawPointer(bitPattern: 0x1)!
    _ = host.present(sample(book))
    probe_set_sample_result(0)
    let idleResult = host.sendSample(
      session: rawSession,
      view: hostView,
      size: CGSize(width: 951, height: 669),
      font: 17,
      insets: ExactSafeAreaInsets(),
      changed: true
    )
    check(idleResult == 0, "sendSample did not return idle result 0")
    check(!host.present(host.lastSample!), "idle sendSample left a stale fold transition armed")

    // A result == 0 sample arriving behind an untaken result > 0 fold must not drop it.
    _ = host.present(sample(book))
    probe_set_sample_result(1)
    let pendingResult = host.sendSample(
      session: rawSession,
      view: hostView,
      size: CGSize(width: 951, height: 669),
      font: 17,
      insets: ExactSafeAreaInsets(),
      changed: true
    )
    probe_set_sample_result(0)
    let followIdle = host.sendSample(
      session: rawSession,
      view: hostView,
      size: CGSize(width: 951, height: 669),
      font: 17,
      insets: ExactSafeAreaInsets(),
      changed: true
    )
    check(pendingResult == 1 && followIdle == 0, "pending/idle sendSample sequence failed")
    check(
      host.present(host.lastSample!),
      "idle sendSample clobbered an untaken pending fold transition"
    )

    // Empty take() or transform-only apply calls settleDisplayed() to disarm pending fold.
    _ = host.present(sample(book))
    probe_set_sample_result(1)
    _ = host.sendSample(
      session: rawSession,
      view: hostView,
      size: CGSize(width: 951, height: 669),
      font: 17,
      insets: ExactSafeAreaInsets(),
      changed: true
    )
    host.settleDisplayed()
    check(!host.present(host.lastSample!), "settleDisplayed left a stale fold transition armed")

    if #available(iOS 27.1, *) {
      let flatSample = sample(flat)
      let bookSample = sample(book)
      let tabletopSample = sample(tabletop, width: 669, height: 951)

      // Configured top-image button layout, mid-flight reversal, and instantFrame gating.
      final class Control: UIButton {
        var layoutDuration: TimeInterval = 0
        override func layoutSubviews() {
          super.layoutSubviews()
          layoutDuration = UIView.inheritedAnimationDuration
        }
      }
      let control = Control(frame: CGRect(x: 0, y: 0, width: 240, height: 76))
      var configuration = UIButton.Configuration.filled()
      configuration.title = "Action"
      configuration.image = UIImage(systemName: "lock.fill")
      configuration.imagePlacement = .top
      control.configuration = configuration
      hostView.addSubview(control)
      control.layoutIfNeeded()

      check(
        !host.instantFrame(10, control, hostView),
        "instantFrame reported true outside applyLayout"
      )
      _ = host.present(flatSample)
      let before = control.titleLabel!.center.x
      let enabled = UIView.areAnimationsEnabled
      UIView.setAnimationsEnabled(false)
      var duration: TimeInterval = 0
      var existingInstant = true
      var replacedInstant = false
      var freshInstant = false
      let fresh = UIButton(frame: .zero)
      var freshConfig = UIButton.Configuration.filled()
      freshConfig.title = "New"
      fresh.configuration = freshConfig
      host.capturePaint(
        for: hostView, enabled: true, views: [10: control], layers: [:], sample: bookSample)
      host.applyLayout(
        hostView, enabled: true, sample: bookSample, replaced: [11],
        layout: {
          duration = UIView.inheritedAnimationDuration
          existingInstant = host.instantFrame(10, control, hostView)
          replacedInstant = host.instantFrame(11, control, hostView)
          freshInstant = host.instantFrame(12, fresh, hostView)
          control.frame.size.width = 180
          hostView.addSubview(fresh)
          if freshInstant {
            UIView.performWithoutAnimation {
              fresh.frame = CGRect(x: 40, y: 40, width: 140, height: 44)
              fresh.updateConfiguration()
              fresh.layoutIfNeeded()
            }
          } else {
            fresh.frame = CGRect(x: 40, y: 40, width: 140, height: 44)
            fresh.updateConfiguration()
            fresh.layoutIfNeeded()
          }
        },
        paintLayers: { [] })
      check(!UIView.areAnimationsEnabled, "fold animation escaped the mount pass")
      UIView.setAnimationsEnabled(enabled)
      check(
        duration > 0 && control.layoutDuration == duration,
        "the button laid out outside the fold animation"
      )
      check(!existingInstant && replacedInstant && freshInstant, "instantFrame gating failed")
      check(fresh.layer.animationKeys() == nil, "fresh button animated from zero frame")
      check(
        abs(control.titleLabel!.center.x - before + 30) < 1
          && abs(control.imageView!.center.x - control.bounds.midX) < 1,
        "the button title or image did not follow its center"
      )
      fresh.removeFromSuperview()
      control.removeFromSuperview()

      // Capture-to-mount boundary: disabled actions and zero-duration transactions skip springs.
      let boundaryPaint = CALayer()
      boundaryPaint.frame = CGRect(x: 10, y: 10, width: 100, height: 40)
      hostView.layer.addSublayer(boundaryPaint)
      _ = host.present(flatSample)
      host.capturePaint(
        for: hostView, enabled: true, layers: [90: boundaryPaint], sample: bookSample)
      boundaryPaint.frame = CGRect(x: 60, y: 10, width: 100, height: 40)
      var skippedDuration: TimeInterval = -1
      CATransaction.begin()
      CATransaction.setDisableActions(true)
      host.applyLayout(
        hostView, enabled: true, sample: bookSample,
        layout: { skippedDuration = UIView.inheritedAnimationDuration },
        paintLayers: { [(UInt32(90), boundaryPaint)] })
      CATransaction.commit()
      check(
        skippedDuration == 0 && boundaryPaint.animation(forKey: "exact.fold.position") == nil
          && !host.present(bookSample),
        "disableActions transaction ran a fold spring"
      )

      CATransaction.begin()
      CATransaction.setAnimationDuration(0)
      host.applyLayout(
        hostView, enabled: true, sample: flatSample,
        layout: { skippedDuration = UIView.inheritedAnimationDuration },
        paintLayers: { [(UInt32(90), boundaryPaint)] })
      CATransaction.commit()
      check(
        skippedDuration == 0 && boundaryPaint.animation(forKey: "exact.fold.position") == nil
          && !host.present(flatSample),
        "zero-duration transaction ran a fold spring"
      )
      boundaryPaint.removeFromSuperlayer()

      // Paint layer capture, initial transition, untracked/reparented exclusion, and reversal cleanup.
      _ = host.present(flatSample)
      let paint = CALayer()
      paint.frame = CGRect(x: 10, y: 20, width: 200, height: 60)
      let edge = CALayer()
      edge.frame = CGRect(x: 0, y: 59, width: 200, height: 1)
      paint.addSublayer(edge)
      hostView.layer.addSublayer(paint)
      let untracked = CALayer()
      untracked.frame = CGRect(x: 0, y: 0, width: 80, height: 40)
      hostView.layer.addSublayer(untracked)
      let reparented = CALayer()
      reparented.frame = CGRect(x: 5, y: 5, width: 50, height: 50)
      let reparentedEdge = CALayer()
      reparentedEdge.frame = CGRect(x: 0, y: 49, width: 50, height: 1)
      reparented.addSublayer(reparentedEdge)
      hostView.layer.addSublayer(reparented)
      let otherParent = CALayer()
      hostView.layer.addSublayer(otherParent)

      let beforePos = paint.position
      host.capturePaint(
        for: hostView, enabled: true, layers: [1: paint, 3: reparented], sample: bookSample)
      paint.frame = CGRect(x: 50, y: 20, width: 150, height: 60)
      edge.frame = CGRect(x: 0, y: 59, width: 150, height: 1)
      untracked.frame = CGRect(x: 20, y: 20, width: 100, height: 40)
      otherParent.addSublayer(reparented)
      reparented.frame = CGRect(x: 50, y: 50, width: 80, height: 50)
      reparentedEdge.frame = CGRect(x: 0, y: 49, width: 80, height: 1)
      host.applyLayout(
        hostView, enabled: true, sample: bookSample, layout: {},
        paintLayers: { [(UInt32(1), paint), (UInt32(2), untracked), (UInt32(3), reparented)] })
      let posAnim = paint.animation(forKey: "exact.fold.position") as? CASpringAnimation
      let sizeAnim = paint.animation(forKey: "exact.fold.bounds.size") as? CASpringAnimation
      check(posAnim != nil && sizeAnim != nil, "FoldHost.applyLayout missed paint layer springs")
      check(
        (posAnim?.fromValue as? CGPoint) == beforePos,
        "FoldHost.applyLayout animated from wrong pre-mutation position"
      )
      check(
        edge.animation(forKey: "exact.fold.bounds.size") != nil, "border sublayer missed spring")
      check(untracked.animation(forKey: "exact.fold.position") == nil, "untracked layer animated")
      check(
        reparented.animation(forKey: "exact.fold.position") == nil
          && reparentedEdge.animation(forKey: "exact.fold.bounds.size") == nil,
        "reparented layer or its border animated"
      )

      // cancelPaintTree clears fold springs on paint root AND immediate border sublayer.
      host.cancelPaintTree(paint)
      check(
        paint.animation(forKey: "exact.fold.position") == nil
          && edge.animation(forKey: "exact.fold.bounds.size") == nil,
        "cancelPaintTree left border sublayer spring running"
      )

      // Re-arm spring on paint, then test reversal where target equals captured position.
      _ = host.present(flatSample)
      let beforePos2 = paint.position
      host.capturePaint(for: hostView, enabled: true, layers: [1: paint], sample: bookSample)
      paint.frame = CGRect(x: 90, y: 20, width: 150, height: 60)
      host.applyLayout(
        hostView, enabled: true, sample: bookSample, layout: {},
        paintLayers: { [(UInt32(1), paint)] })
      let capturedPos = paint.presentation()?.position ?? beforePos2
      host.capturePaint(for: hostView, enabled: true, layers: [1: paint], sample: flatSample)
      paint.bounds.size = CGSize(width: 200, height: 60)
      paint.position = capturedPos
      host.applyLayout(
        hostView, enabled: true, sample: flatSample, layout: {},
        paintLayers: { [(UInt32(1), paint)] })
      check(
        paint.animation(forKey: "exact.fold.position") == nil
          && paint.animation(forKey: "exact.fold.bounds.size") != nil,
        "FoldHost.applyLayout did not clear unchanged position spring"
      )

      // Untracked custom animation survives; verticalOnly preserves horizontal fold springs.
      let custom = CABasicAnimation(keyPath: "position")
      custom.duration = 10
      untracked.add(custom, forKey: "position-preview")
      host.cancelFoldAnimations(on: untracked, verticalOnly: false)
      check(
        untracked.animation(forKey: "position-preview") != nil,
        "cancelFoldAnimations removed unrelated position-preview animation"
      )

      let sheetView = PreviewFrameView(frame: CGRect(x: 235.5, y: 100, width: 480, height: 400))
      sheetView.installPreview = true
      hostView.addSubview(sheetView)
      let sheetPaint = CALayer()
      sheetPaint.frame = sheetView.frame
      let sheetEdge = CALayer()
      sheetEdge.frame = CGRect(x: 0, y: 399, width: 480, height: 1)
      sheetPaint.addSublayer(sheetEdge)
      hostView.layer.addSublayer(sheetPaint)
      _ = host.present(flatSample)
      host.capturePaint(
        for: hostView, enabled: true, views: [40: sheetView], layers: [40: sheetPaint],
        sample: bookSample)
      sheetPaint.frame = CGRect(x: 495.5, y: 150, width: 455.5, height: 300)
      sheetEdge.frame = CGRect(x: 0, y: 299, width: 455.5, height: 1)
      host.applyLayout(
        hostView, enabled: true, sample: bookSample,
        layout: {
          host.recordViewFrame(40, sheetView) {
            sheetView.frame = CGRect(x: 495.5, y: 150, width: 455.5, height: 300)
          }
        },
        viewForNode: { $0 == 40 ? sheetView : nil },
        paintLayers: { [(UInt32(40), sheetPaint)] })
      let installedPreview = sheetView.layer.animation(forKey: "position-preview")
      check(installedPreview != nil, "PreviewFrameView failed to install position-preview")
      host.cancelFoldAnimations(on: sheetView.layer, verticalOnly: true)
      host.cancelFoldAnimations(on: sheetPaint, verticalOnly: true)
      check(
        sheetView.layer.animation(forKey: "position-preview") === installedPreview,
        "verticalOnly cancel removed synchronous position-preview animation"
      )
      let firstPosX = sheetPaint.animation(forKey: "exact.fold.position.x")
      let firstWidth = sheetPaint.animation(forKey: "exact.fold.bounds.size.width")
      check(
        sheetPaint.animation(forKey: "exact.fold.position") == nil
          && sheetPaint.animation(forKey: "exact.fold.bounds.size") == nil
          && firstPosX != nil && firstWidth != nil
          && sheetView.layer.animation(forKey: "exact.fold.position.x") != nil
          && sheetView.layer.animation(forKey: "exact.fold.bounds.size.width") != nil,
        "verticalOnly height handoff dropped horizontal fold springs"
      )
      // Full cancel must stop fold geometry on sheetView while keeping synchronous position-preview.
      host.cancelFoldAnimations(on: sheetView.layer, verticalOnly: false)
      check(
        sheetView.layer.animation(forKey: "position-preview") === installedPreview
          && sheetView.layer.animation(forKey: "exact.fold.position.x") == nil
          && sheetView.layer.animation(forKey: "exact.fold.bounds.size.width") == nil,
        "full cancel removed synchronous position-preview or left fold springs running"
      )
      sheetView.layer.removeAnimation(forKey: "position-preview")
      sheetView.installPreview = false

      // Replacing a recorded fold key on paint root or edge with an unrelated opacity animation
      // must survive cancelPaintTree AND a subsequent animated retarget.
      let opacityReplace = CABasicAnimation(keyPath: "opacity")
      opacityReplace.duration = 10
      sheetPaint.add(opacityReplace, forKey: "exact.fold.position.x")
      sheetEdge.add(opacityReplace, forKey: "exact.fold.bounds.size.width")
      let installedPaintOpacity = sheetPaint.animation(forKey: "exact.fold.position.x")
      let installedEdgeOpacity = sheetEdge.animation(forKey: "exact.fold.bounds.size.width")
      host.cancelPaintTree(sheetPaint)
      check(
        sheetPaint.animation(forKey: "exact.fold.position.x") === installedPaintOpacity
          && sheetEdge.animation(forKey: "exact.fold.bounds.size.width") === installedEdgeOpacity
          && sheetPaint.animation(forKey: "exact.fold.bounds.size.width") == nil,
        "cancelPaintTree removed foreign animation reusing a fold key"
      )
      let opacityFull = CABasicAnimation(keyPath: "opacity")
      opacityFull.duration = 10
      sheetPaint.add(opacityFull, forKey: "exact.fold.position")
      let installedFullOpacity = sheetPaint.animation(forKey: "exact.fold.position")
      host.capturePaint(for: hostView, enabled: true, layers: [40: sheetPaint], sample: flatSample)
      sheetPaint.frame = CGRect(x: 235.5, y: 100, width: 480, height: 400)
      sheetEdge.frame = CGRect(x: 0, y: 399, width: 480, height: 1)
      host.applyLayout(
        hostView, enabled: true, sample: flatSample, layout: {},
        paintLayers: { [(UInt32(40), sheetPaint)] })
      check(
        sheetPaint.animation(forKey: "exact.fold.position") === installedFullOpacity
          && sheetPaint.animation(forKey: "exact.fold.position.x") === installedPaintOpacity
          && sheetEdge.animation(forKey: "exact.fold.bounds.size.width") === installedEdgeOpacity,
        "schedulePaint overwrote or removed foreign animation reusing a fold key"
      )
      sheetPaint.removeAnimation(forKey: "exact.fold.position")
      sheetPaint.removeAnimation(forKey: "exact.fold.position.x")
      sheetEdge.removeAnimation(forKey: "exact.fold.bounds.size.width")
      host.cancelPaintTree(sheetPaint)
      sheetEdge.removeFromSuperlayer()

      // Re-arm split springs to test repeated verticalOnly stability and unanimated vertical edits.
      _ = host.present(flatSample)
      sheetPaint.frame = CGRect(x: 235.5, y: 100, width: 480, height: 400)
      host.capturePaint(for: hostView, enabled: true, layers: [40: sheetPaint], sample: bookSample)
      sheetPaint.frame = CGRect(x: 495.5, y: 150, width: 455.5, height: 300)
      host.applyLayout(
        hostView, enabled: true, sample: bookSample, layout: {},
        paintLayers: { [(UInt32(40), sheetPaint)] })
      host.cancelFoldAnimations(on: sheetPaint, verticalOnly: true)
      let stablePosX = sheetPaint.animation(forKey: "exact.fold.position.x")
      let stableWidth = sheetPaint.animation(forKey: "exact.fold.bounds.size.width")
      // Repeated verticalOnly cancel must NOT restart horizontal-only springs, and an
      // unanimated Y/height edit must preserve them while an X edit cancels them.
      host.cancelFoldAnimations(on: sheetPaint, verticalOnly: true)
      check(
        sheetPaint.animation(forKey: "exact.fold.position.x") === stablePosX
          && sheetPaint.animation(forKey: "exact.fold.bounds.size.width") === stableWidth,
        "repeated verticalOnly cancel restarted horizontal fold springs"
      )
      host.applyLayout(
        hostView, enabled: true, sample: bookSample,
        layout: {
          sheetPaint.position.y += 24
          sheetPaint.bounds.size.height -= 30
        },
        paintLayers: { [(UInt32(40), sheetPaint)] })
      check(
        sheetPaint.animation(forKey: "exact.fold.position.x") != nil
          && sheetPaint.animation(forKey: "exact.fold.bounds.size.width") != nil,
        "unanimated vertical edit dropped horizontal-only fold springs"
      )
      host.applyLayout(
        hostView, enabled: true, sample: bookSample,
        layout: { sheetPaint.position.x += 12 },
        paintLayers: { [(UInt32(40), sheetPaint)] })
      check(
        sheetPaint.animation(forKey: "exact.fold.position.x") == nil,
        "unanimated horizontal edit did not cancel superseded horizontal fold spring"
      )

      // Superseded width before first vertical claim must NOT restart a width spring (and vice versa for X).
      let freshSheet = UIView(frame: CGRect(x: 235.5, y: 100, width: 480, height: 400))
      hostView.addSubview(freshSheet)
      let freshPaint = CALayer()
      freshPaint.frame = freshSheet.frame
      hostView.layer.addSublayer(freshPaint)
      _ = host.present(flatSample)
      host.capturePaint(
        for: hostView, enabled: true, views: [42: freshSheet], layers: [42: freshPaint],
        sample: bookSample)
      freshPaint.frame = CGRect(x: 495.5, y: 100, width: 455.5, height: 400)
      host.applyLayout(
        hostView, enabled: true, sample: bookSample,
        layout: {
          host.recordViewFrame(42, freshSheet) {
            freshSheet.frame = CGRect(x: 495.5, y: 100, width: 455.5, height: 400)
          }
        },
        viewForNode: { $0 == 42 ? freshSheet : nil },
        paintLayers: { [(UInt32(42), freshPaint)] })
      host.applyLayout(
        hostView, enabled: true, sample: bookSample,
        layout: {
          freshSheet.bounds.size.width = 420
          freshPaint.bounds.size.width = 420
        },
        paintLayers: { [(UInt32(42), freshPaint)] })
      host.cancelFoldAnimations(on: freshSheet.layer, verticalOnly: true)
      host.cancelFoldAnimations(on: freshPaint, verticalOnly: true)
      check(
        freshPaint.animation(forKey: "exact.fold.position.x") != nil
          && freshPaint.animation(forKey: "exact.fold.bounds.size.width") == nil
          && freshSheet.layer.animation(forKey: "exact.fold.position.x") != nil
          && freshSheet.layer.animation(forKey: "exact.fold.bounds.size.width") == nil,
        "vertical handoff restarted a superseded width spring"
      )
      freshSheet.removeFromSuperview()
      freshPaint.removeFromSuperlayer()

      // Parent policy cancellation must NOT cancel an independently moving child node's fold.
      let parentBox = UIView(frame: CGRect(x: 0, y: 0, width: 400, height: 300))
      hostView.addSubview(parentBox)
      let childPaint = CALayer()
      childPaint.frame = CGRect(x: 10, y: 10, width: 100, height: 40)
      parentBox.layer.addSublayer(childPaint)
      _ = host.present(flatSample)
      host.capturePaint(
        for: hostView, enabled: true, views: [50: parentBox], layers: [51: childPaint],
        sample: bookSample)
      childPaint.frame = CGRect(x: 80, y: 60, width: 120, height: 40)
      host.applyLayout(
        hostView, enabled: true, sample: bookSample,
        layout: {
          host.recordViewFrame(50, parentBox) {
            parentBox.frame = CGRect(x: 0, y: 0, width: 400, height: 300)
          }
        },
        viewForNode: { $0 == 50 ? parentBox : nil },
        paintLayers: { [(UInt32(51), childPaint)] })
      host.cancelFoldAnimations(on: parentBox.layer, verticalOnly: false)
      check(
        childPaint.animation(forKey: "exact.fold.position") != nil,
        "parent policy cancellation removed independent child fold spring"
      )
      childPaint.removeFromSuperlayer()
      parentBox.removeFromSuperview()

      // Recognizer-keyed vertical drag claim binds to live node/view, NOT a stale pooled layer.
      let dragRecognizer = NSObject()
      let otherView = UIView(frame: CGRect(x: 10, y: 10, width: 120, height: 80))
      hostView.addSubview(otherView)
      let replacementPaint = CALayer()
      replacementPaint.frame = CGRect(x: 235.5, y: 100, width: 480, height: 400)
      hostView.layer.addSublayer(replacementPaint)
      _ = host.present(flatSample)
      host.capturePaint(
        for: hostView, enabled: true, views: [40: sheetView, 41: otherView],
        layers: [40: sheetPaint], sample: bookSample)
      sheetPaint.frame = CGRect(x: 235.5, y: 100, width: 480, height: 400)
      host.applyLayout(
        hostView, enabled: true, sample: bookSample,
        layout: {
          host.recordViewFrame(40, sheetView) {
            sheetView.frame = CGRect(x: 235.5, y: 100, width: 480, height: 400)
          }
        },
        viewForNode: { $0 == 40 ? sheetView : ($0 == 41 ? otherView : nil) },
        paintLayers: { [(UInt32(40), sheetPaint)] })
      host.syncVerticalDrag(
        recognizer: dragRecognizer, node: 40, view: sheetView, active: true, paint: sheetPaint)
      check(
        sheetPaint.animation(forKey: "exact.fold.position") == nil
          && sheetPaint.animation(forKey: "exact.fold.position.x") != nil,
        "syncVerticalDrag did not cancel vertical fold spring while keeping horizontal"
      )
      // Simulate pooling sheetPaint -> reassigned to node 41, while node 40 receives replacementPaint.
      host.cancelPaintTree(sheetPaint)
      sheetPaint.frame = CGRect(x: 10, y: 10, width: 120, height: 80)
      host.capturePaint(
        for: hostView, enabled: true, views: [40: sheetView, 41: otherView],
        layers: [40: replacementPaint, 41: sheetPaint], sample: flatSample)
      replacementPaint.frame = CGRect(x: 520, y: 180, width: 430, height: 320)
      sheetPaint.frame = CGRect(x: 10, y: 90, width: 120, height: 80)
      host.applyLayout(
        hostView, enabled: true, sample: flatSample,
        layout: {
          host.recordViewFrame(40, sheetView) {
            sheetView.frame = CGRect(x: 520, y: 180, width: 430, height: 320)
          }
        },
        viewForNode: { $0 == 40 ? sheetView : ($0 == 41 ? otherView : nil) },
        paintLayers: { [(UInt32(40), replacementPaint), (UInt32(41), sheetPaint)] })
      check(
        replacementPaint.animation(forKey: "exact.fold.position") == nil
          && replacementPaint.animation(forKey: "exact.fold.bounds.size") == nil
          && replacementPaint.animation(forKey: "exact.fold.position.x") != nil,
        "mid-hold fold animated vertical geometry during active vertical drag"
      )
      check(
        sheetPaint.animation(forKey: "exact.fold.position") != nil,
        "pooled paint reused by another node lost vertical fold motion"
      )
      // Second fold moving only Y while node 40 stays vertically held must preserve BOTH
      // horizontal scalar animations untouched — both before render commit AND mid-flight.
      let heldPaintX = replacementPaint.animation(forKey: "exact.fold.position.x")
      let heldPaintW = replacementPaint.animation(forKey: "exact.fold.bounds.size.width")
      let heldViewX = sheetView.layer.animation(forKey: "exact.fold.position.x")
      let heldViewW = sheetView.layer.animation(forKey: "exact.fold.bounds.size.width")
      check(
        heldPaintX != nil && heldPaintW != nil && heldViewX != nil && heldViewW != nil,
        "held node missing horizontal springs before second fold"
      )
      let postureOnlySample = sample(postureOnly)
      host.capturePaint(
        for: hostView, enabled: true, views: [40: sheetView], layers: [40: replacementPaint],
        sample: postureOnlySample)
      replacementPaint.frame = CGRect(x: 520, y: 220, width: 430, height: 320)
      host.applyLayout(
        hostView, enabled: true, sample: postureOnlySample,
        layout: {
          host.recordViewFrame(40, sheetView) {
            sheetView.frame = CGRect(x: 520, y: 220, width: 430, height: 320)
          }
        },
        viewForNode: { $0 == 40 ? sheetView : nil },
        paintLayers: { [(UInt32(40), replacementPaint)] })
      check(
        replacementPaint.animation(forKey: "exact.fold.position.x") === heldPaintX
          && replacementPaint.animation(forKey: "exact.fold.bounds.size.width") === heldPaintW
          && sheetView.layer.animation(forKey: "exact.fold.position.x") === heldViewX
          && sheetView.layer.animation(forKey: "exact.fold.bounds.size.width") === heldViewW
          && replacementPaint.animation(forKey: "exact.fold.position") == nil
          && sheetView.layer.animation(forKey: "position") == nil,
        "pre-commit second Y-only fold dropped or restarted horizontal springs while held"
      )
      // Wait for real intermediate presentation width, then deliver another Y-only fold mid-flight.
      var sawHeldMidFlight = false
      for _ in 0..<25 {
        RunLoop.main.run(until: Date().addingTimeInterval(0.015))
        if let pw = replacementPaint.presentation()?.bounds.width, pw > 431 && pw < 479 {
          sawHeldMidFlight = true
          break
        }
      }
      check(sawHeldMidFlight, "held paint never reached intermediate width for mid-flight check")
      host.capturePaint(
        for: hostView, enabled: true, views: [40: sheetView], layers: [40: replacementPaint],
        sample: flatSample)
      replacementPaint.frame = CGRect(x: 520, y: 250, width: 430, height: 320)
      host.applyLayout(
        hostView, enabled: true, sample: flatSample,
        layout: {
          host.recordViewFrame(40, sheetView) {
            sheetView.frame = CGRect(x: 520, y: 250, width: 430, height: 320)
          }
        },
        viewForNode: { $0 == 40 ? sheetView : nil },
        paintLayers: { [(UInt32(40), replacementPaint)] })
      check(
        replacementPaint.animation(forKey: "exact.fold.position.x") === heldPaintX
          && replacementPaint.animation(forKey: "exact.fold.bounds.size.width") === heldPaintW
          && sheetView.layer.animation(forKey: "exact.fold.position.x") === heldViewX
          && sheetView.layer.animation(forKey: "exact.fold.bounds.size.width") === heldViewW,
        "mid-flight second Y-only fold restarted horizontal springs while held"
      )
      // Release by recognizer even with view == nil.
      host.syncVerticalDrag(
        recognizer: dragRecognizer, node: 0, view: nil, active: false, paint: nil)
      otherView.removeFromSuperview()
      replacementPaint.removeFromSuperlayer()
      sheetView.removeFromSuperview()
      sheetPaint.removeFromSuperlayer()

      // Authored height policy (bit 3, no bit 4) with NO recognizer must preserve horizontal
      // springs across a second Y-only fold — both before commit and mid-flight — matching an
      // uninterrupted control, while an X-only change retargets only X.
      let policyView = UIView(frame: CGRect(x: 495.5, y: 150, width: 455.5, height: 300))
      hostView.addSubview(policyView)
      let policyPaint = CALayer()
      policyPaint.frame = policyView.frame
      hostView.layer.addSublayer(policyPaint)
      let controlPaint = CALayer()
      controlPaint.frame = policyView.frame
      hostView.layer.addSublayer(controlPaint)
      _ = host.present(bookSample)
      host.capturePaint(
        for: hostView, enabled: true, views: [60: policyView],
        layers: [60: policyPaint, 61: controlPaint], sample: postureOnlySample)
      policyPaint.frame = CGRect(x: 235.5, y: 100, width: 480, height: 400)
      controlPaint.frame = CGRect(x: 235.5, y: 150, width: 480, height: 300)
      host.applyLayout(
        hostView, enabled: true, sample: postureOnlySample,
        layout: {
          host.recordViewFrame(60, policyView) {
            policyView.frame = CGRect(x: 235.5, y: 100, width: 480, height: 400)
          }
        },
        viewForNode: { $0 == 60 ? policyView : nil },
        heightPolicy: { $0 == 60 },
        paintLayers: { [(UInt32(60), policyPaint), (UInt32(61), controlPaint)] })
      // Production TransformHost.finish runs verticalOnly cancellation after each mount.
      host.cancelFoldAnimations(on: policyView.layer, verticalOnly: true)
      host.cancelFoldAnimations(on: policyPaint, verticalOnly: true)
      let policyPaintX = policyPaint.animation(forKey: "exact.fold.position.x")
      let policyPaintW = policyPaint.animation(forKey: "exact.fold.bounds.size.width")
      let policyViewX = policyView.layer.animation(forKey: "exact.fold.position.x")
      let policyViewW = policyView.layer.animation(forKey: "exact.fold.bounds.size.width")
      check(
        policyPaintX != nil && policyPaintW != nil && policyViewX != nil && policyViewW != nil,
        "height-policy first fold missed horizontal scalar springs"
      )
      // Pre-commit second fold moving only Y: all 4 horizontal scalars survive untouched.
      host.capturePaint(
        for: hostView, enabled: true, views: [60: policyView], layers: [60: policyPaint],
        sample: flatSample)
      policyPaint.frame = CGRect(x: 235.5, y: 140, width: 480, height: 360)
      host.applyLayout(
        hostView, enabled: true, sample: flatSample,
        layout: {
          host.recordViewFrame(60, policyView) {
            policyView.frame = CGRect(x: 235.5, y: 140, width: 480, height: 360)
          }
        },
        viewForNode: { $0 == 60 ? policyView : nil },
        heightPolicy: { $0 == 60 },
        paintLayers: { [(UInt32(60), policyPaint)] })
      host.cancelFoldAnimations(on: policyView.layer, verticalOnly: true)
      host.cancelFoldAnimations(on: policyPaint, verticalOnly: true)
      check(
        policyPaint.animation(forKey: "exact.fold.position.x") === policyPaintX
          && policyPaint.animation(forKey: "exact.fold.bounds.size.width") === policyPaintW
          && policyView.layer.animation(forKey: "exact.fold.position.x") === policyViewX
          && policyView.layer.animation(forKey: "exact.fold.bounds.size.width") === policyViewW,
        "pre-commit height-policy Y-only fold restarted horizontal springs"
      )
      // Mid-flight at observed intermediate width: third Y-only fold keeps all 4 scalars and
      // tracks uninterrupted controlPaint's X and width through settlement.
      var sawPolicyMid = false
      for _ in 0..<25 {
        RunLoop.main.run(until: Date().addingTimeInterval(0.015))
        if let pw = policyPaint.presentation()?.bounds.width, pw > 456 && pw < 479 {
          sawPolicyMid = true
          break
        }
      }
      check(sawPolicyMid, "height-policy paint never reached intermediate width")
      host.capturePaint(
        for: hostView, enabled: true, views: [60: policyView], layers: [60: policyPaint],
        sample: postureOnlySample)
      policyPaint.frame = CGRect(x: 235.5, y: 180, width: 480, height: 320)
      host.applyLayout(
        hostView, enabled: true, sample: postureOnlySample,
        layout: {
          host.recordViewFrame(60, policyView) {
            policyView.frame = CGRect(x: 235.5, y: 180, width: 480, height: 320)
          }
        },
        viewForNode: { $0 == 60 ? policyView : nil },
        heightPolicy: { $0 == 60 },
        paintLayers: { [(UInt32(60), policyPaint)] })
      host.cancelFoldAnimations(on: policyView.layer, verticalOnly: true)
      host.cancelFoldAnimations(on: policyPaint, verticalOnly: true)
      check(
        policyPaint.animation(forKey: "exact.fold.position.x") === policyPaintX
          && policyPaint.animation(forKey: "exact.fold.bounds.size.width") === policyPaintW
          && policyView.layer.animation(forKey: "exact.fold.position.x") === policyViewX
          && policyView.layer.animation(forKey: "exact.fold.bounds.size.width") === policyViewW,
        "mid-flight height-policy Y-only fold restarted horizontal springs"
      )
      RunLoop.main.run(until: Date().addingTimeInterval(0.03))
      if let pp = policyPaint.presentation(), let cp = controlPaint.presentation() {
        check(
          abs(pp.position.x - cp.position.x) < 2 && abs(pp.bounds.width - cp.bounds.width) < 2,
          "height-policy horizontal motion drifted from uninterrupted control"
        )
      }
      // Control: X-only fold retargets only X while preserving width scalar untouched.
      host.capturePaint(
        for: hostView, enabled: true, views: [60: policyView], layers: [60: policyPaint],
        sample: bookSample)
      policyPaint.frame = CGRect(x: 300, y: 180, width: 480, height: 320)
      host.applyLayout(
        hostView, enabled: true, sample: bookSample,
        layout: {
          host.recordViewFrame(60, policyView) {
            policyView.frame = CGRect(x: 300, y: 180, width: 480, height: 320)
          }
        },
        viewForNode: { $0 == 60 ? policyView : nil },
        heightPolicy: { $0 == 60 },
        paintLayers: { [(UInt32(60), policyPaint)] })
      check(
        policyPaint.animation(forKey: "exact.fold.position.x") !== policyPaintX
          && policyPaint.animation(forKey: "exact.fold.position.x") != nil
          && policyPaint.animation(forKey: "exact.fold.bounds.size.width") === policyPaintW
          && policyView.layer.animation(forKey: "exact.fold.position.x") !== policyViewX
          && policyView.layer.animation(forKey: "exact.fold.position.x") != nil
          && policyView.layer.animation(forKey: "exact.fold.bounds.size.width") === policyViewW,
        "height-policy X-only fold failed to retarget only X"
      )
      controlPaint.removeFromSuperlayer()
      policyPaint.removeFromSuperlayer()
      policyView.removeFromSuperview()

      // Unrelated revision preserves fold spring; superseding unanimated layout cancels it.
      _ = host.present(flatSample)
      paint.frame = CGRect(x: 0, y: 20, width: 100, height: 60)
      host.capturePaint(for: hostView, enabled: true, layers: [1: paint], sample: bookSample)
      paint.frame = CGRect(x: 200, y: 20, width: 100, height: 60)
      host.applyLayout(
        hostView, enabled: true, sample: bookSample, layout: {},
        paintLayers: { [(UInt32(1), paint)] })
      check(
        paint.animation(forKey: "exact.fold.position") != nil,
        "B7 setup missed initial fold spring"
      )
      host.applyLayout(
        hostView, enabled: true, sample: bookSample, layout: {},
        paintLayers: { [(UInt32(1), paint)] })
      check(
        paint.animation(forKey: "exact.fold.position") != nil,
        "unrelated revision canceled valid fold spring"
      )
      host.applyLayout(
        hostView, enabled: true, sample: tabletopSample,
        layout: { paint.frame = CGRect(x: 80, y: 20, width: 100, height: 60) },
        paintLayers: { [(UInt32(1), paint)] })
      check(
        paint.animation(forKey: "exact.fold.position") == nil,
        "superseding unanimated layout left stale fold spring running"
      )

      // A pooled layer reused by a different node ID must not animate from the old node's geometry.
      _ = host.present(flatSample)
      host.capturePaint(for: hostView, enabled: true, layers: [1: paint], sample: bookSample)
      paint.frame = CGRect(x: 90, y: 40, width: 120, height: 50)
      host.applyLayout(
        hostView, enabled: true, sample: bookSample, layout: {},
        paintLayers: { [(UInt32(2), paint)] })
      check(
        paint.animation(forKey: "exact.fold.position") == nil
          && paint.animation(forKey: "exact.fold.bounds.size") == nil,
        "reused layer animated across different node IDs"
      )

      // Hidden hostView, hidden ancestor wrapper, transparent wrapper, and hidden window skip animation.
      for (label, hide, restore) in [
        ("hidden SessionView", { hostView.isHidden = true }, { hostView.isHidden = false }),
        ("hidden ancestor wrapper", { wrapper.isHidden = true }, { wrapper.isHidden = false }),
        ("transparent ancestor wrapper", { wrapper.alpha = 0 }, { wrapper.alpha = 1 }),
        ("hidden window", { window.isHidden = true }, { window.isHidden = false }),
      ] {
        _ = host.present(bookSample)
        hide()
        var hiddenDuration: TimeInterval = -1
        host.capturePaint(for: hostView, enabled: true, layers: [1: paint], sample: flatSample)
        paint.frame = CGRect(x: 30, y: 40, width: 120, height: 50)
        host.applyLayout(
          hostView, enabled: true, sample: flatSample,
          layout: { hiddenDuration = UIView.inheritedAnimationDuration },
          paintLayers: { [(UInt32(1), paint)] })
        restore()
        check(
          hiddenDuration == 0 && paint.animation(forKey: "exact.fold.position") == nil,
          "\(label) ran a fold spring"
        )
        check(!host.present(flatSample), "\(label) did not advance displayed fold")
      }

      paint.removeFromSuperlayer()
      untracked.removeFromSuperlayer()
      reparented.removeFromSuperlayer()
      otherParent.removeFromSuperlayer()
    }
    FoldHost.detach(from: hostView)
  }
}
