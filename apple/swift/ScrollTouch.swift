import UIKit

protocol SceneTapTarget: AnyObject {}

@MainActor
protocol ScrollPressTracking: UIControl, SceneTapTarget {
  var pressOrigin: CGPoint? { get set }
}

extension ScrollPressTracking {
  func beginPress(_ touch: UITouch) {
    let inScroll = sequence(first: self as UIView, next: \.superview).contains {
      $0 is SceneTapScroll
    }
    pressOrigin = inScroll ? touch.location(in: nil) : nil
  }

  // A scroll view can decline a pan that stays inside one wide row.
  func continuePress(_ touch: UITouch, with event: UIEvent?) -> Bool {
    guard let pressOrigin else { return true }
    let point = touch.location(in: nil)
    guard hypot(point.x - pressOrigin.x, point.y - pressOrigin.y) > 22 else { return true }
    cancelTracking(with: event)
    isHighlighted = false
    return false
  }
}

class SceneControlBase: UIControl, ScrollPressTracking {
  var pressOrigin: CGPoint?

  override func beginTracking(_ touch: UITouch, with event: UIEvent?) -> Bool {
    beginPress(touch)
    return super.beginTracking(touch, with: event)
  }

  override func continueTracking(_ touch: UITouch, with event: UIEvent?) -> Bool {
    continuePress(touch, with: event) && super.continueTracking(touch, with: event)
  }
}

class SceneTapScroll: UIScrollView {
  // https://developer.apple.com/documentation/uikit/uiscrollview/touchesshouldcancel(in:)
  override func touchesShouldCancel(in view: UIView) -> Bool {
    view is SceneTapTarget || super.touchesShouldCancel(in: view)
  }
}
