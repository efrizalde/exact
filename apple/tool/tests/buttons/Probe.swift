import UIKit

@main @MainActor
struct Probe {
  private final class Counter { var value = 0 }
  private static let captures = Counter()
  static func didCapture() {
    precondition(Thread.isMainThread)
    captures.value += 1
  }

  // Do not share the production configuration factory with the oracle.
  static func reference(_ face: ButtonFace) -> UIButton.Configuration {
    var config: UIButton.Configuration
    switch face.style {
    case 1: config = .plain()
    case 6: config = .bordered()
    case 8: config = .borderedProminent()
    case 9: config = .glass()
    case 10: config = .prominentGlass()
    case 11: config = .clearGlass()
    case 12: config = .prominentClearGlass()
    default: fatalError("unexpected style")
    }
    config.titleLineBreakMode = .byWordWrapping
    switch face.size {
    case 1: config.buttonSize = .small
    case 2: config.buttonSize = .medium
    case 3: config.buttonSize = .large
    default: fatalError("unexpected size")
    }
    return config
  }

  typealias Answer = (size: CGSize, baseline: CGFloat)

  static func worker(
    _ snapshot: ButtonSnapshot, _ face: ButtonFace, _ text: String,
    _ symbol: CGSize, _ width: CGFloat
  ) async -> Answer {
    await withCheckedContinuation { result in
      DispatchQueue.global(qos: .userInitiated).async {
        precondition(!Thread.isMainThread)
        let answer = snapshot.measure(face, title: text, symbol: symbol, width: Int32(width * 64))!
        result.resume(returning: answer)
      }
    }
  }

  static func main() async {
    let toggle = UIButton(type: .system)
    toggle.setTitle("Indicators automatic", for: .normal)
    var face = UIButton.Configuration.bordered()
    face.title = "Indicators automatic"
    toggle.applySceneConfiguration(face)
    toggle.layoutIfNeeded()
    toggle.isHighlighted = true
    toggle.layoutIfNeeded()
    face = .filled()
    face.title = "Indicators fixed"
    toggle.applySceneConfiguration(face)
    toggle.layoutIfNeeded()
    toggle.isHighlighted = false
    toggle.layoutIfNeeded()
    precondition(toggle.titleLabel?.text == "Indicators fixed", "stale title after a tap")

    checkButtonStartup()
    let scale = UIScreen.main.scale
    let faces = Set(
      [UInt32(1), 6, 8, 9, 10, 11, 12].flatMap { style in
        [UInt32(1), 2, 3].map { ButtonFace(style: style, size: $0) }
      })
    let captions = [
      ("", false), ("Go", false), ("Save a copy of the changes to this project", false), ("", true),
      ("Save", true), ("Done", false), ("العربية", false), ("שָׁלוֹם", false), ("👩🏽‍💻", false),
      ("مرحبا بكم في هذا التطبيق الجديد والرائع جدا اليوم", false),
      ("שָׁלוֹם עֲלֵיכֶם חֲבֵרִים יְקָרִים מְאֹד", false),
      ("สวัสดีครับ", false), ("नमस्ते दुनिया", false), ("안녕하세요", false),
      ("שלום", false), ("á", false), ("a\u{0301}", false), ("Save العربية", true),
      ("Save العربية", false), ("こんにちは世界のみなさん今日は", false), ("Add a little", false),
    ]
    let container = UIView(frame: CGRect(x: 0, y: 0, width: 390, height: 900))
    var checks = 0
    var failures = 0
    var fontSizes: [CGFloat] = []
    var maxError: CGFloat = 0
    for category in [UIContentSizeCategory.large, .accessibilityExtraLarge] {
      container.traitOverrides.preferredContentSizeCategory = category
      let traits = UITraitCollection(traitsFrom: [
        UITraitCollection(displayScale: scale),
        UITraitCollection(preferredContentSizeCategory: category),
      ])
      let symbol = UIImage(
        systemName: "star.fill",
        withConfiguration: UIImage.SymbolConfiguration(
          font: UIFont.preferredFont(forTextStyle: .body, compatibleWith: traits)))!
      let before = captures.value
      let parts = captions.flatMap { $0.0.components(separatedBy: " ") }.filter { !$0.isEmpty }
      let titles = Dictionary(uniqueKeysWithValues: faces.map { ($0, parts) })
      let snapshot = ButtonSnapshot(faces: titles, traits: traits, symbols: ["star": symbol])!
      precondition(captures.value == before + faces.count)
      precondition(
        ButtonSnapshot(faces: [ButtonFace(style: 4, size: 2): []], traits: traits) == nil)
      precondition(
        snapshot.measure(ButtonFace(style: 1, size: 1), title: "Unknown", symbol: .zero, width: -1)
          == nil)
      for face in faces {
        for (text, image) in captions {
          let dimensions = image ? symbol.size : .zero
          let natural = await worker(snapshot, face, text, dimensions, -1)
          let minimum = await worker(snapshot, face, text, dimensions, 0)
          precondition(minimum.size.width <= natural.size.width + 1 / scale)
          for width: CGFloat in [70, 80, 88.5, 89, 89.5, 112, 115, 148, 320] {
            let first = await worker(snapshot, face, text, dimensions, width)
            let identity = "\(category.rawValue) \(face) \(text) image=\(image) width=\(width)"
            let oracle = UIButton(type: .system)
            oracle.traitOverrides.preferredContentSizeCategory = category
            var config = reference(face)
            let body = UIFont.preferredFont(forTextStyle: .body, compatibleWith: traits)
            config.titleTextAttributesTransformer = UIConfigurationTextAttributesTransformer {
              incoming in
              var out = incoming
              out.font = body
              return out
            }
            config.title = text.isEmpty ? nil : text
            config.image = image ? symbol : nil
            config.preferredSymbolConfigurationForImage = UIImage.SymbolConfiguration(font: body)
            oracle.configuration = config
            let unconstrained = oracle.sizeThatFits(CGSize(width: 4096, height: 4096))
            let naturalError =
              scale
              * max(
                abs(unconstrained.width - natural.size.width),
                abs(unconstrained.height - natural.size.height))
            maxError = max(maxError, naturalError)
            if naturalError > 1.000001 {
              print("NATURAL \(identity) \(natural) vs \(unconstrained)")
              failures += 1
            }
            let fit = oracle.sizeThatFits(CGSize(width: width, height: 4096))
            let expected = CGRect(x: 0, y: 0, width: min(width, fit.width), height: fit.height)
            oracle.frame = expected
            container.addSubview(oracle)
            oracle.layoutIfNeeded()
            var baseline = expected.height
            if !text.isEmpty {
              let label = oracle.titleLabel!
              let font = label.font!
              let firstLine = label.convert(CGPoint.zero, to: oracle).y
              baseline = firstLine + font.ascender
              if category == .accessibilityExtraLarge, face == ButtonFace(style: 1, size: 1),
                width == 320, text == "Done" || text == "العربية"
              {
                print(
                  "\(text) body=\(body.pointSize) face=\(fit.height) label=\(label.bounds.height) baseline=\(baseline)"
                )
              }
              if face == ButtonFace(style: 1, size: 2) && text == "Go" && width == 320 {
                fontSizes.append(font.pointSize)
              }
            }
            let mounted = UIButton(type: .system)
            mounted.traitOverrides.preferredContentSizeCategory = category
            var visible = buttonConfiguration(style: face.style, size: face.size, traits: traits)
            visible.title = config.title
            visible.image = config.image
            visible.preferredSymbolConfigurationForImage =
              config.preferredSymbolConfigurationForImage
            // An authored accent changes the face's color, never its size.
            visible.baseBackgroundColor = .systemPink
            mounted.configuration = visible
            let frame = CGRect(
              x: 0, y: 0, width: min(width, first.size.width), height: first.size.height)
            mounted.frame = frame
            container.addSubview(mounted)
            container.layoutIfNeeded()
            mounted.layoutIfNeeded()
            for (actual, wanted) in [
              (frame.minX, expected.minX), (frame.minY, expected.minY),
              (frame.maxX, expected.maxX), (frame.maxY, expected.maxY), (first.baseline, baseline),
            ] {
              let error = abs(actual - wanted) * scale
              maxError = max(maxError, error)
              if error > 1.000001 {
                print(
                  "ERR \(identity) got \(first) expected \(expected) baseline \(baseline) font \(body.pointSize) label \(oracle.titleLabel!.frame)"
                )
                failures += 1
                break
              }
            }
            let warm = await worker(snapshot, face, text, dimensions, width)
            precondition(captures.value == before + faces.count, "warm capture")
            mounted.setNeedsLayout()
            mounted.layoutIfNeeded()
            let mountedFit = mounted.sizeThatFits(CGSize(width: width, height: 4096))
            let resize = max(
              abs(min(width, mountedFit.width) - mounted.bounds.width),
              abs(mountedFit.height - mounted.bounds.height))
            maxError = max(maxError, resize * scale)
            if warm != first || resize * scale > 1.000001 {
              print("RESIZE \(identity) \(mountedFit) vs \(mounted.bounds)")
              failures += 1
            }
            oracle.removeFromSuperview()
            mounted.removeFromSuperview()
            checks += 1
          }
        }
      }
    }
    precondition(fontSizes.count == 2 && fontSizes[1] > fontSizes[0], "text scale did not change")
    print("scale=\(scale) maxErrorPixels=\(maxError) failures=\(failures)")
    if failures > 0 { return }
    print("BUTTON_METRICS_PASSED \(checks)")
  }
}
