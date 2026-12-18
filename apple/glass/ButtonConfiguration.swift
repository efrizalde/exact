import UIKit

@MainActor
func buttonConfiguration(style: UInt32, size: UInt32, traits: UITraitCollection)
  -> UIButton.Configuration
{
  var configuration = platformConfiguration(style)
  if size != 0 {
    configuration.titleLineBreakMode = .byWordWrapping
    let body = UIFont.preferredFont(forTextStyle: .body, compatibleWith: traits)
    configuration.titleTextAttributesTransformer = UIConfigurationTextAttributesTransformer {
      incoming in
      var out = incoming
      out.font = body
      return out
    }
  }
  switch size {
  case 1: configuration.buttonSize = .small
  case 2: configuration.buttonSize = .medium
  case 3: configuration.buttonSize = .large
  default: break
  }
  return configuration
}

@MainActor
private func platformConfiguration(_ style: UInt32) -> UIButton.Configuration {
  // Ordinals match 1 + index in `kernel/tables/schema.json` `buttonStyles`:
  // 1 plain, 2 gray, 3 tinted, 4 filled, 5 borderless, 6 bordered,
  // 7 bordered-tinted, 8 bordered-prominent, 9 glass, 10 prominent-glass,
  // 11 clear-glass, 12 prominent-clear-glass.
  switch style {
  case 1: return .plain()
  case 2: return .gray()
  case 3: return .tinted()
  case 4: return .filled()
  case 5: return .borderless()
  case 6: return .bordered()
  case 7: return .borderedTinted()
  case 8: return .borderedProminent()
  case 9:
    if #available(iOS 26.0, *) { return .glass() }
    return .bordered()
  case 10:
    if #available(iOS 26.0, *) { return .prominentGlass() }
    return .borderedProminent()
  case 11:
    if #available(iOS 26.0, *) { return .clearGlass() }
    return .bordered()
  case 12:
    if #available(iOS 26.0, *) { return .prominentClearGlass() }
    return .borderedProminent()
  default: return .plain()
  }
}

extension UIButton {
  func applySceneConfiguration(_ face: UIButton.Configuration) {
    // A legacy state title overrides later configuration titles on highlight.
    if configuration == nil && title(for: .normal) != nil {
      setTitle(nil, for: .normal)
    }
    configuration = face
  }
}
