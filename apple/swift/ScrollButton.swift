import UIKit

class SceneButtonBase: UIButton, ScrollPressTracking {
  var pressOrigin: CGPoint?

  override func beginTracking(_ touch: UITouch, with event: UIEvent?) -> Bool {
    beginPress(touch)
    return super.beginTracking(touch, with: event)
  }

  override func continueTracking(_ touch: UITouch, with event: UIEvent?) -> Bool {
    continuePress(touch, with: event) && super.continueTracking(touch, with: event)
  }
}
