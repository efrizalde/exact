extension ExactMacAppDelegate {
  @MainActor func exerciseWindow() {
    guard let window, !window.isVisible, let host = sessionView, let scene = host.snapshot,
      let range = host.views.values.compactMap({ $0 as? SceneRangeView }).first,
      let cell = range.slider.cell as? NSSliderCell,
      let refine = scene.order.first(where: { scene.name($0) == "Refine" }),
      let anyStep = scene.order.first(where: { scene.name($0) == "Any step" }),
      let lock = scene.order.first(where: { scene.name($0) == "Lock" })
    else { fatalError("missing range controls") }
    let slider = range.slider
    func check(_ value: String, _ actions: Int) {
      let expected = "\(value)/\(value) \(actions)/\(actions)"
      let texts = scene.order.map { scene.text($0) }
      guard texts.contains(expected), slider.doubleValue == Double(value) else {
        fatalError("expected \(expected), got \(texts) and slider \(slider.doubleValue)")
      }
    }
    func arrow(_ key: Int, _ code: UInt16) {
      let chars = String(UnicodeScalar(key)!)
      let event = NSEvent.keyEvent(
        with: .keyDown, location: .zero, modifierFlags: [.function, .numericPad], timestamp: 0,
        windowNumber: window.windowNumber, context: nil, characters: chars,
        charactersIgnoringModifiers: chars, isARepeat: false, keyCode: code)!
      slider.interpretKeyEvents([event])
    }
    check("100", 0)
    _ = cell.accessibilityPerformIncrement()
    check("105", 1)
    _ = cell.accessibilityPerformDecrement()
    check("100", 2)
    arrow(NSRightArrowFunctionKey, 124)
    check("105", 3)
    arrow(NSLeftArrowFunctionKey, 123)
    check("100", 4)
    precondition(host.performAccessiblePress(refine))
    _ = cell.accessibilityPerformIncrement()
    check("100.25", 5)
    _ = cell.accessibilityPerformDecrement()
    check("100", 6)
    precondition(host.performAccessiblePress(lock))
    _ = cell.accessibilityPerformIncrement()
    check("100", 6)
    precondition(host.performAccessiblePress(lock))
    precondition(slider.isContinuous && slider.numberOfTickMarks == 0)
    slider.doubleValue = 100.2
    precondition(slider.doubleValue == 100.2 && slider.sendAction(slider.action, to: slider.target))
    check("100.25", 7)
    precondition(range.setValueFromScript("200"))
    check("200", 8)
    _ = cell.accessibilityPerformDecrement()
    check("199.75", 9)
    precondition(range.setValueFromScript("50"))
    check("50", 10)
    _ = cell.accessibilityPerformIncrement()
    check("50.25", 11)
    precondition(host.performAccessiblePress(anyStep))
    guard slider.altIncrementValue == 0 else {
      fatalError("step=any kept the previous increment of \(slider.altIncrementValue)")
    }
    precondition(host.performAccessiblePress(refine))
    arrow(NSUpArrowFunctionKey, 126)
    check("50.5", 12)
    arrow(NSDownArrowFunctionKey, 125)
    check("50.25", 13)
    range.resetForRecycle(newId: 42)
    precondition(slider.altIncrementValue == 0)
  }
}
