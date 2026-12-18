import AppKit

/// Track direct assignments too so row updates need no native identifier lookup.
class SceneIdentifiedView: NSView {
  private(set) var axIdentifier = ""

  override func setAccessibilityIdentifier(_ value: String?) {
    axIdentifier = value ?? ""
    super.setAccessibilityIdentifier(value)
  }

  func syncMacIdentifier(_ identifier: String) {
    if axIdentifier.utf8.elementsEqual(identifier.utf8) { return }
    setAccessibilityIdentifier(identifier)
  }
}
