import UIKit

enum SceneFlag { static let fieldSubmit: UInt32 = 1 }
@MainActor final class SessionView {
  var snapshot: SessionView? { self }
  func node(_ id: UInt32) -> SessionView? { self }
  var flags = SceneFlag.fieldSubmit
}

extension UITextField {
  @objc func submitFromAccessory() {}
}

private final class PhoneField: UITextField {
  override var traitCollection: UITraitCollection { UITraitCollection(userInterfaceIdiom: .phone) }
}

@main struct PadAccessory {
  @MainActor static func main() {
    let host = SessionView()
    let field = PhoneField()
    for pad: UIKeyboardType in [.numberPad, .decimalPad] {
      field.keyboardType = pad
      field.textContentType = nil
      _ = host.updateFieldAccessory(field, refreshing: false)
      guard field.inputAccessoryView is UIToolbar else {
        print("missing Done")
        return
      }
      field.textContentType = .oneTimeCode
      _ = host.updateFieldAccessory(field, refreshing: false)
      guard field.inputAccessoryView == nil else {
        print("unexpected OTP toolbar")
        return
      }
    }
    print("accessory-ok")
  }
}
