import Foundation
import UIKit

typealias SceneButtonBase = UIButton

enum SceneTable: UInt32 {
  case material = 1
  case effect = 2
  case slop = 3
  case textcolour = 4
}

enum SceneFlag {
  static let pressable: UInt32 = 1 << 0
  static let disabled: UInt32 = 1 << 1
  static let editable: UInt32 = 1 << 2
}

struct ExactSceneNode {
  var node: UInt32
  var generation: UInt32 = 1
  var flags: UInt32 = 0
}

struct ExactSceneMaterial {
  var node: UInt32
  var material: UInt32 = 0
  var group: UInt32 = 0
  var interactive: UInt32 = 0
  var tinted: UInt32 = 0
  var tint_light: UInt32 = 0
  var tint_dark: UInt32 = 0
  var group_spacing: Float = 0
  var button_style: UInt32 = 0
  var control_size: UInt32 = 0
}

struct ExactSceneEffect {
  var node: UInt32
  var opacity: Float = 1
  var interactive: UInt32 = 1
  var disabled_styled: UInt32 = 0
}

struct ExactSceneSlop {
  var top: Float = 0
  var right: Float = 0
  var bottom: Float = 0
  var left: Float = 0
}

struct ExactSceneTextColour {
  var light: UInt32
  var dark: UInt32
}

final class SceneBox: UIView { weak var host: SessionView? }
final class SceneScroll: UIScrollView { weak var host: SessionView? }

final class Snapshot {
  var nodes: [UInt32: ExactSceneNode] = [:]
  var materials: [UInt32: ExactSceneMaterial] = [:]
  var effects: [UInt32: ExactSceneEffect] = [:]
  var slops: [UInt32: ExactSceneSlop] = [:]
  var inks: [UInt32: (light: UInt32, dark: UInt32)] = [:]
  var subtrees: [UInt32: [UInt32]] = [:]
  var captions: [UInt32: (first: UInt32?, title: String)] = [:]
  var fonts: [UInt32: Float] = [:]
  var effectReads = 0

  func node(_ id: UInt32) -> ExactSceneNode? { nodes[id] }
  func children(_ id: UInt32) -> [UInt32] { [] }
  func subtree(_ roots: [UInt32]) -> [UInt32] { roots.flatMap { subtrees[$0] ?? [$0] } }
  func buttonCaption(_ ids: [UInt32]) -> (first: UInt32?, title: String) {
    ids.first.flatMap { captions[$0] } ?? (nil, "")
  }
  func buttonTitleInk(_ caption: UInt32?, button: UInt32) -> (light: UInt32, dark: UInt32)? {
    caption.flatMap { inks[$0] } ?? inks[button]
  }
  func font(_ id: UInt32) -> Float? { fonts[id] }
  func inert(_ id: UInt32) -> Bool { false }
  func acceptsTarget(_ id: UInt32, generation: UInt32) -> Bool { true }
  func row<T>(_ id: UInt32, _ table: SceneTable) -> T? {
    switch table {
    case .material: return materials[id] as? T
    case .effect:
      effectReads += 1
      return effects[id] as? T
    case .slop: return slops[id] as? T
    case .textcolour: return nil
    }
  }
}

final class SessionView: UIView {
  var snapshot: Snapshot?
  var views: [UInt32: UIView] = [:]
  var layers: [UInt32: CALayer] = [:]
  var platformFonts: [UInt32: UIFont] = [:]

  func platformFont(_ id: UInt32) -> UIFont {
    platformFonts[id] ?? .preferredFont(forTextStyle: .body, compatibleWith: traitCollection)
  }
  func packedControlColour(_ light: UInt32, _ dark: UInt32) -> UIColor {
    UIColor { traits in
      let packed = traits.userInterfaceStyle == .dark ? dark : light
      return UIColor(
        red: CGFloat((packed >> 24) & 0xFF) / 255,
        green: CGFloat((packed >> 16) & 0xFF) / 255,
        blue: CGFloat((packed >> 8) & 0xFF) / 255,
        alpha: CGFloat(packed & 0xFF) / 255)
    }
  }
  func isNonInteractiveTextView(_ view: UIView) -> Bool { false }
  func mount(_ id: UInt32, ordering: Bool, framing: Bool) {}
}

func nativeSearchField(_ view: UIView) -> Bool { false }
func applyTextAreaGate(_ host: SessionView, _ view: UIView, enabled: Bool, node: ExactSceneNode) {}

@MainActor
private func check(_ cond: Bool, _ msg: String) {
  if !cond {
    fputs("FAIL: \(msg)\n", stderr)
    exit(1)
  }
}

private func rgba(_ color: UIColor?, _ traits: UITraitCollection) -> (
  CGFloat, CGFloat, CGFloat, CGFloat
) {
  guard let color else { return (-1, -1, -1, -1) }
  let resolved = color.resolvedColor(with: traits)
  var r: CGFloat = 0
  var g: CGFloat = 0
  var b: CGFloat = 0
  var a: CGFloat = 0
  if resolved.getRed(&r, green: &g, blue: &b, alpha: &a) { return (r, g, b, a) }
  var w: CGFloat = 0
  if resolved.getWhite(&w, alpha: &a) { return (w, w, w, a) }
  return (-1, -1, -1, -1)
}

@MainActor
private func samplePixels(_ view: UIView) -> (dark: Int, bright: Int) {
  let width = max(1, Int(ceil(view.bounds.width)))
  let height = max(1, Int(ceil(view.bounds.height)))
  let cs = CGColorSpaceCreateDeviceRGB()
  let info = CGImageAlphaInfo.premultipliedLast.rawValue
  guard
    let ctx = CGContext(
      data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: width * 4,
      space: cs, bitmapInfo: info),
    let raw = ctx.data
  else {
    fputs("FAIL: failed to allocate CGContext for pixel probe\n", stderr)
    exit(1)
  }
  ctx.clear(CGRect(x: 0, y: 0, width: width, height: height))
  view.layer.render(in: ctx)
  let bytesPerRow = ctx.bytesPerRow
  return withExtendedLifetime(ctx) {
    let bytes = raw.assumingMemoryBound(to: UInt8.self)
    var dark = 0
    var bright = 0
    for y in 0..<height {
      let row = y * bytesPerRow
      for x in 0..<width {
        let i = row + x * 4
        let a = bytes[i + 3]
        if a > 200 {
          if bytes[i] < 64 && bytes[i + 1] < 64 && bytes[i + 2] < 64 { dark += 1 }
          if bytes[i] > 192 && bytes[i + 1] > 192 && bytes[i + 2] > 192 { bright += 1 }
        }
      }
    }
    return (dark, bright)
  }
}

@MainActor
private func refreshButton(_ button: UIButton) {
  button.setNeedsUpdateConfiguration()
  button.layoutIfNeeded()
}

@main
@MainActor
struct GlassButtonProbeMain {
  static func main() {
    let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 390, height: 844))
    let host = SessionView(frame: window.bounds)
    window.addSubview(host)
    window.isHidden = false

    let snap = Snapshot()
    host.snapshot = snap
    let btn = SceneButton(type: .system)
    btn.frame = CGRect(x: 20, y: 80, width: 200, height: 48)
    btn.host = host
    host.addSubview(btn)
    host.views[1] = btn

    // Self-check scoped pixel reader on known black, white, and transparent views.
    let swatch = UIView(frame: CGRect(x: 0, y: 0, width: 12, height: 12))
    swatch.backgroundColor = .black
    let blackSwatch = samplePixels(swatch)
    check(blackSwatch.dark == 144 && blackSwatch.bright == 0, "black swatch count wrong")
    swatch.backgroundColor = .white
    let whiteSwatch = samplePixels(swatch)
    check(whiteSwatch.bright == 144 && whiteSwatch.dark == 0, "white swatch count wrong")
    swatch.backgroundColor = .clear
    let clearSwatch = samplePixels(swatch)
    check(clearSwatch.dark == 0 && clearSwatch.bright == 0, "clear swatch count wrong")

    // 1. Live config replacement keeps configuration non-nil, invokes handler, and responds to tintColorDidChange.
    //    Also verify enabled .filled() performs zero effect table reads (B3).
    snap.nodes[1] = ExactSceneNode(node: 1, flags: SceneFlag.pressable)
    snap.materials[1] = ExactSceneMaterial(node: 1, button_style: 4)
    snap.captions[1] = (first: 2, title: "First")
    host.platformFonts[2] = .systemFont(ofSize: 22, weight: .bold)
    snap.effectReads = 0
    host.syncMaterialFace(1)
    check(snap.effectReads == 0, "enabled filled button must not read effect table")
    btn.layoutIfNeeded()

    #if !VISUAL_STYLE
      // Without VISUAL_STYLE, even a disabled filled button must not read effect rows (B3).
      snap.nodes[1] = ExactSceneNode(node: 1, flags: SceneFlag.pressable | SceneFlag.disabled)
      snap.effects[1] = ExactSceneEffect(node: 1, opacity: 1, interactive: 1, disabled_styled: 1)
      snap.effectReads = 0
      host.syncMaterialFace(1)
      check(
        snap.effectReads == 0, "without VISUAL_STYLE applyButtonStyle must not read effect table")
      host.detachMaterialHost()
      print("GLASS_BUTTON_NO_VISUAL_STYLE_PASSED")
      exit(0)
    #else

      var sawNilConfig = false
      var handlerCalls = 0
      btn.configurationUpdateHandler = { button in
        handlerCalls += 1
        if button.configuration == nil { sawNilConfig = true }
      }
      refreshButton(btn)
      handlerCalls = 0
      // Re-sync with identical configuration properties; handler must still re-run.
      host.syncMaterialFace(1)
      btn.layoutIfNeeded()
      check(!sawNilConfig, "configurationUpdateHandler saw nil configuration")
      check(handlerCalls > 0, "handler did not re-run on live configuration update")
      handlerCalls = 0
      snap.captions[1] = (first: 2, title: "Second")
      host.syncMaterialFace(1)
      btn.layoutIfNeeded()
      check(!sawNilConfig, "configurationUpdateHandler saw nil configuration")
      check(handlerCalls > 0, "handler did not re-run on title update")

      handlerCalls = 0
      host.tintAdjustmentMode = .dimmed
      btn.layoutIfNeeded()
      check(handlerCalls > 0, "tintColorDidChange did not schedule configuration update")
      host.tintAdjustmentMode = .automatic
      btn.layoutIfNeeded()
      btn.configurationUpdateHandler = nil

      // 2. Removing caption must not read back stale titleLabel.font into the next configuration.
      snap.captions.removeValue(forKey: 1)
      host.syncMaterialFace(1)
      btn.layoutIfNeeded()
      let transformed = btn.configuration?.titleTextAttributesTransformer?.transform(
        AttributeContainer())
      check(
        transformed?.uiKit.font == nil,
        "removing caption carried stale titleLabel.font into configuration")

      // 3. Button.swift legacy title writes must leave configured buttons alone while updating slop.
      snap.captions[1] = (first: 2, title: "LegacyOverwrite")
      snap.slops[1] = ExactSceneSlop(top: 5, right: 6, bottom: 5, left: 6)
      var existing = UIButton.Configuration.filled()
      existing.title = "Configured"
      btn.configuration = existing
      refreshButton(btn)
      host.buttonFace(1)
      refreshButton(btn)
      check(
        btn.configuration?.title == "Configured" && btn.titleLabel?.text == "Configured",
        "legacy title writes must leave configured buttons alone"
      )
      check(
        btn.slop == UIEdgeInsets(top: -5, left: -6, bottom: -5, right: -6),
        "configured buttons must still update hit slop"
      )

      // 4. Disabled .filled() and .borderedProminent() with disabled_styled == 1 preserve fill,
      //    contrasting foreground (both explicit and implicit textcolour), and template symbol tint.
      let star = UIImage(systemName: "star.fill")!.withRenderingMode(.alwaysTemplate)
      for style in [UInt32(4), UInt32(8)] {
        // 4a. Implicit textcolour on inherited dark tint (black) -> solid black fill, white text & symbol,
        //     both while isEnabled == true (before gates flip) and after isEnabled = false.
        btn.setImage(star, for: .normal)
        btn.tintColor = .black
        btn.isEnabled = true
        snap.nodes[1] = ExactSceneNode(node: 1, flags: SceneFlag.pressable | SceneFlag.disabled)
        snap.materials[1] = ExactSceneMaterial(node: 1, button_style: style)
        snap.effects[1] = ExactSceneEffect(
          node: 1, opacity: 0.5, interactive: 1, disabled_styled: 1)
        snap.captions[1] = (first: 2, title: "Dark")
        snap.inks.removeValue(forKey: 1)
        snap.inks.removeValue(forKey: 2)
        host.syncMaterialFace(1)
        refreshButton(btn)
        let enabledFg = rgba(btn.titleLabel?.textColor, btn.traitCollection)
        check(
          enabledFg.0 > 0.9 && enabledFg.1 > 0.9 && enabledFg.2 > 0.9,
          "enabled phase lost white foreground on black fill")
        btn.isEnabled = false
        refreshButton(btn)
        let darkBg = rgba(btn.configuration?.resolvedBackgroundColor(for: btn), btn.traitCollection)
        let darkFg = rgba(btn.titleLabel?.textColor, btn.traitCollection)
        let darkImg = rgba(btn.imageView?.tintColor, btn.traitCollection)
        check(
          darkBg.0 < 0.1 && darkBg.1 < 0.1 && darkBg.2 < 0.1 && darkBg.3 > 0.9,
          "disabled filled button lost fill")
        check(
          darkFg.0 > 0.9 && darkFg.1 > 0.9 && darkFg.2 > 0.9 && darkFg.3 > 0.9,
          "disabled filled button lost contrasting foreground")
        check(
          darkImg.0 > 0.9 && darkImg.1 > 0.9 && darkImg.2 > 0.9 && darkImg.3 > 0.9,
          "disabled styled symbol washed out")

        // 4b. Implicit textcolour on explicit white fill -> solid white fill, black text & symbol.
        snap.materials[1] = ExactSceneMaterial(
          node: 1, tinted: 1, tint_light: 0xFFFF_FFFF, tint_dark: 0xFFFF_FFFF, button_style: style)
        host.syncMaterialFace(1)
        refreshButton(btn)
        let lightBg = rgba(
          btn.configuration?.resolvedBackgroundColor(for: btn), btn.traitCollection)
        let lightFg = rgba(btn.titleLabel?.textColor, btn.traitCollection)
        check(
          lightBg.0 > 0.9 && lightBg.1 > 0.9 && lightBg.2 > 0.9 && lightBg.3 > 0.9,
          "disabled filled button lost explicit white fill")
        check(
          lightFg.0 < 0.1 && lightFg.1 < 0.1 && lightFg.2 < 0.1 && lightFg.3 > 0.9,
          "disabled filled button lost dark foreground on white fill")

        // 4b2. Midtone gray #666666 has sRGB 0.4 > 0.1791 but linear luminance ~0.1329 < 0.1791,
        //      so linear sRGB selects white foreground while unconverted sRGB wrongly selects black.
        snap.materials[1] = ExactSceneMaterial(
          node: 1, tinted: 1, tint_light: 0x6666_66FF, tint_dark: 0x6666_66FF, button_style: style)
        host.syncMaterialFace(1)
        refreshButton(btn)
        let midFg = rgba(btn.titleLabel?.textColor, btn.traitCollection)
        let midImg = rgba(btn.imageView?.tintColor, btn.traitCollection)
        check(
          midFg.0 > 0.9 && midFg.1 > 0.9 && midFg.2 > 0.9 && midImg.0 > 0.9 && midImg.1 > 0.9
            && midImg.2 > 0.9,
          "midtone #666666 must select white foreground via linear sRGB luminance")

        // 4c. Dynamic ancestor tint resolving to pure #00FF00 in light mode and black in dark mode (B1).
        //     Pure green has linear luminance 0.7152 > 0.1791, so light mode requires black foreground;
        //     flipping to dark mode requires white; flipping back to light restores black.
        btn.tintColor = nil
        host.tintColor = UIColor { traits in
          traits.userInterfaceStyle == .dark
            ? .black : UIColor(red: 0, green: 1, blue: 0, alpha: 1)
        }
        snap.materials[1] = ExactSceneMaterial(node: 1, button_style: style)
        snap.effects[1] = ExactSceneEffect(node: 1, opacity: 1, interactive: 1, disabled_styled: 1)
        snap.captions[1] = (first: 2, title: "Green")
        host.syncMaterialFace(1)
        for (step, scheme, expectBlack): (String, UIUserInterfaceStyle, Bool) in [
          ("initial light green", .light, true),
          ("dark black", .dark, false),
          ("restored light green", .light, true),
        ] {
          window.overrideUserInterfaceStyle = scheme
          window.layoutIfNeeded()
          refreshButton(btn)
          let bg = rgba(btn.configuration?.resolvedBackgroundColor(for: btn), btn.traitCollection)
          let fg = rgba(btn.titleLabel?.textColor, btn.traitCollection)
          let img = rgba(btn.imageView?.tintColor, btn.traitCollection)
          let titlePx = btn.titleLabel.map(samplePixels) ?? (dark: 0, bright: 0)
          let starPx = btn.imageView.map(samplePixels) ?? (dark: 0, bright: 0)
          if expectBlack {
            check(
              bg.0 < 0.1 && bg.1 > 0.9 && bg.2 < 0.1 && bg.3 > 0.9,
              "\(step) lost green fill (style=\(style))")
            check(
              fg.0 < 0.1 && fg.1 < 0.1 && fg.2 < 0.1 && img.0 < 0.1 && img.1 < 0.1 && img.2 < 0.1,
              "\(step) chose non-black foreground on bright green (style=\(style))")
            check(
              titlePx.dark > 40 && titlePx.bright == 0 && starPx.dark > 40 && starPx.bright == 0,
              "\(step) rendered wrong foreground pixels on bright green (title=\(titlePx), star=\(starPx))"
            )
          } else {
            check(
              bg.0 < 0.1 && bg.1 < 0.1 && bg.2 < 0.1 && bg.3 > 0.9,
              "\(step) lost black fill (style=\(style))")
            check(
              fg.0 > 0.9 && fg.1 > 0.9 && fg.2 > 0.9 && img.0 > 0.9 && img.1 > 0.9 && img.2 > 0.9,
              "\(step) chose non-white foreground on black fill (style=\(style))")
            check(
              titlePx.bright > 40 && titlePx.dark == 0 && starPx.bright > 40 && starPx.dark == 0,
              "\(step) rendered wrong foreground pixels on black fill (title=\(titlePx), star=\(starPx))"
            )
          }
        }
        window.overrideUserInterfaceStyle = .unspecified
        host.tintColor = nil

        // 4d. Explicit authored textcolour (red) -> red text & symbol on explicit blue fill.
        snap.materials[1] = ExactSceneMaterial(
          node: 1, tinted: 1, tint_light: 0x0000_FFFF, tint_dark: 0x0000_FFFF, button_style: style)
        snap.inks[2] = (light: 0xFF00_00FF, dark: 0xFF00_00FF)
        host.syncMaterialFace(1)
        refreshButton(btn)
        let explicitFg = rgba(btn.titleLabel?.textColor, btn.traitCollection)
        let explicitImg = rgba(btn.imageView?.tintColor, btn.traitCollection)
        check(
          explicitFg.0 > 0.9 && explicitFg.1 < 0.1 && explicitFg.2 < 0.1,
          "disabled styled button lost authored foreground")
        check(
          explicitImg.0 > 0.9 && explicitImg.1 < 0.1 && explicitImg.2 < 0.1,
          "disabled styled symbol washed out")
      }

      // 5. disabled_styled == 0 lets UIKit apply its default disabled wash-out.
      snap.effects[1] = ExactSceneEffect(node: 1, opacity: 1, interactive: 1, disabled_styled: 0)
      snap.inks.removeValue(forKey: 2)
      snap.materials[1] = ExactSceneMaterial(
        node: 1, tinted: 1, tint_light: 0x0000_FFFF, tint_dark: 0x0000_FFFF, button_style: 4)
      host.syncMaterialFace(1)
      refreshButton(btn)
      let washedBg = rgba(btn.configuration?.resolvedBackgroundColor(for: btn), btn.traitCollection)
      check(washedBg.3 < 0.5, "disabled_styled == 0 must keep UIKit disabled wash-out")

      // 6. Plain disabled_styled == 1 -> configured button resets tintAdjustmentMode to .automatic
      //    (inheriting a dimmed superview), and NativeAppearance skips configured buttons.
      host.tintAdjustmentMode = .dimmed
      snap.materials.removeValue(forKey: 1)
      host.prepareButtonMaterial(1)
      snap.effects[1] = ExactSceneEffect(node: 1, opacity: 1, interactive: 1, disabled_styled: 1)
      host.applyNativeAppearance(1)
      check(
        btn.tintAdjustmentMode == .normal,
        "plain disabled_styled button must keep tintAdjustmentMode = .normal under dimmed host")
      snap.materials[1] = ExactSceneMaterial(node: 1, button_style: 4)
      snap.effects[1] = ExactSceneEffect(node: 1, opacity: 1, interactive: 1, disabled_styled: 0)
      host.syncMaterialFace(1)
      check(
        btn.tintAdjustmentMode == .dimmed,
        "configured button must reset tintAdjustmentMode to .automatic and inherit dimming")
      snap.effects[1] = ExactSceneEffect(node: 1, opacity: 1, interactive: 1, disabled_styled: 1)
      host.applyNativeAppearance(1)
      check(btn.tintAdjustmentMode == .dimmed, "NativeAppearance must skip configured buttons")
      host.tintAdjustmentMode = .automatic

      // 7. Live plain-to-configured button transition keeps legacy title untouched before configuration
      //    (N1), then clears stale legacy title so UIKit does not overwrite the configuration title.
      snap.materials.removeValue(forKey: 1)
      host.prepareButtonMaterial(1)
      btn.isEnabled = true
      snap.nodes[1] = ExactSceneNode(node: 1, flags: SceneFlag.pressable)
      snap.captions[1] = (first: 2, title: "Old Plain Title")
      host.buttonFace(1)
      check(btn.title(for: .normal) == "Old Plain Title", "plain setup must write legacy title")
      snap.materials[1] = ExactSceneMaterial(node: 1, button_style: 4)
      snap.captions[1] = (first: 2, title: "New Configured Title")
      host.buttonFace(1)
      check(
        btn.title(for: .normal) == "Old Plain Title",
        "buttonFace must not overwrite legacy title before material configuration")
      host.syncMaterialFace(1)
      refreshButton(btn)
      check(
        btn.configuration?.title == "New Configured Title"
          && btn.titleLabel?.text == "New Configured Title",
        "plain-to-configured transition kept stale legacy title")
      btn.isHighlighted = true
      refreshButton(btn)
      btn.isHighlighted = false
      refreshButton(btn)
      check(
        btn.configuration?.title == "New Configured Title"
          && btn.titleLabel?.text == "New Configured Title",
        "plain-to-configured transition kept stale legacy title")

      // 8. Inherited ancestor tintColor flip redraws disabled .filled() text & symbol pixels
      //    without re-running syncMaterialFace (verified both before and after the tint change).
      btn.tintColor = nil
      host.tintColor = .black
      btn.setImage(star, for: .normal)
      btn.isEnabled = false
      snap.nodes[1] = ExactSceneNode(node: 1, flags: SceneFlag.pressable | SceneFlag.disabled)
      snap.materials[1] = ExactSceneMaterial(node: 1, button_style: 4)
      snap.effects[1] = ExactSceneEffect(node: 1, opacity: 1, interactive: 1, disabled_styled: 1)
      snap.captions[1] = (first: 2, title: "Tint")
      snap.inks.removeValue(forKey: 1)
      snap.inks.removeValue(forKey: 2)
      host.syncMaterialFace(1)
      refreshButton(btn)
      let beforeLabel = btn.titleLabel.map(samplePixels) ?? (dark: 0, bright: 0)
      let beforeImage = btn.imageView.map(samplePixels) ?? (dark: 0, bright: 0)
      check(
        beforeLabel.bright > 50 && beforeLabel.dark == 0 && beforeImage.bright > 50
          && beforeImage.dark == 0,
        "initial black ancestor tint must render bright foreground (label=\(beforeLabel), image=\(beforeImage))"
      )
      host.tintColor = .white
      btn.layoutIfNeeded()
      let afterLabel = btn.titleLabel.map(samplePixels) ?? (dark: 0, bright: 0)
      let afterImage = btn.imageView.map(samplePixels) ?? (dark: 0, bright: 0)
      check(
        afterLabel.dark > 50 && afterLabel.bright == 0 && afterImage.dark > 50
          && afterImage.bright == 0,
        "ancestor tint flip left disabled filled button foreground undrawn (label=\(afterLabel), image=\(afterImage))"
      )

      host.detachMaterialHost()
      print("GLASS_BUTTON_PROBE_PASSED")
      exit(0)
    #endif
  }
}

extension UIButton.Configuration {
  @MainActor
  fileprivate func resolvedBackgroundColor(for button: UIButton) -> UIColor? {
    let updated = self.updated(for: button)
    return updated.background.resolvedBackgroundColor(for: button.tintColor)
  }
}
