#![cfg(target_os = "macos")]

//! iOS Simulator regression test for multiline `<text>` measurement with explicit `line-height`
//! in `apple/swift/TextMeasureTypography.swift`.
//!
//! Verifies that `measureStyledText`'s `NSAttributedString.boundingRect` fast path matches
//! `TypographyLabel.sizeThatFits` and rendered `TypographyLabel` line bands across wrapped
//! multiline paragraphs, tall line heights, and tight line heights, paired with a W1 negative
//! control seed that restores positive `baselineOffset` during measurement.

use exact_apple_tool::simulator::{simctl, Simulator};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

fn compile_swift(files: &[&Path], out_bin: &Path) {
    let sdk_out = Command::new("xcrun")
        .args(["--sdk", "iphonesimulator", "--show-sdk-path"])
        .output()
        .expect("xcrun --sdk iphonesimulator --show-sdk-path");
    assert!(sdk_out.status.success());
    let sdk = String::from_utf8(sdk_out.stdout).unwrap().trim().to_owned();
    let arch = if std::env::consts::ARCH == "aarch64" {
        "arm64"
    } else {
        "x86_64"
    };
    let mut args = vec![
        "swiftc".to_owned(),
        "-parse-as-library".to_owned(),
        "-sdk".to_owned(),
        sdk,
        "-target".to_owned(),
        format!("{arch}-apple-ios16.0-simulator"),
        "-swift-version".to_owned(),
        "5".to_owned(),
        "-D".to_owned(),
        "TYPOGRAPHY".to_owned(),
        "-D".to_owned(),
        "NATIVE_HINTS".to_owned(),
    ];
    for file in files {
        if file.extension().is_some_and(|ext| ext == "h") {
            args.push("-import-objc-header".to_owned());
        }
        args.push(file.to_str().unwrap().to_owned());
    }
    args.push("-o".to_owned());
    args.push(out_bin.to_str().unwrap().to_owned());
    let out = Command::new("xcrun")
        .args(&args)
        .output()
        .expect("run swiftc");
    assert!(
        out.status.success(),
        "swiftc failed:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

const HARNESS: &str = r#"
import CoreText
import UIKit

private var tokenizations = 0
func countTokenization(
  _ allocator: CFAllocator?, _ text: CFString, _ range: CFRange,
  _ options: CFOptionFlags, _ locale: CFLocale?
) -> CFStringTokenizer? {
  tokenizations += 1
  return CFStringTokenizerCreate(allocator, text, range, options, locale)
}

struct ExactSceneMetrics {
  var width: Float = 0
  var height: Float = 0
  var baseline: Float = 0
}
struct ExactSceneResolvedStyle {
  var size: Float = 17
  var weight: UInt32 = 400
  var slant: UInt32 = 0
  var stretch: Float = 100
  var optical: UInt32 = 0
  var family: UInt32 = 0
  var line_height_set: UInt32 = 0
  var line_height: Float = 0
  var spacing: Float = 0
  var numeric: UInt32 = 0
  var ligatures: UInt32 = 0
  var bold: UInt32 = 0
  var variations_offset: UInt32 = 0
  var variations_count: UInt32 = 0
  var features_offset: UInt32 = 0
  var features_count: UInt32 = 0
}
struct ExactSceneMeasureRun {
  var style: ExactSceneResolvedStyle = ExactSceneResolvedStyle()
  var text_offset: UInt32 = 0
  var text_count: UInt32 = 0
}
struct ExactSceneMeasureParagraph {
  var strut: ExactSceneResolvedStyle = ExactSceneResolvedStyle()
  var markup: UInt32 = 0
  var direction: UInt32 = 0
  var alignment: UInt32 = 0
  var clamp: UInt32 = 0
  var overflow: UInt32 = 0
  var wrap: UInt32 = 0
  var whitespace: UInt32 = 0
  var wrap_style: UInt32 = 0
  var indent: Float = 0
  var hyphens: UInt32 = 0
  var trim: UInt32 = 0
  var edge: UInt32 = 0
}
enum SceneKernelDirection: UInt32 { case ltr = 0, rtl = 1 }
enum SceneKernelFontStyle: UInt32 { case normal = 0, italic = 1 }
enum SceneKernelFontVariantNumeric: UInt32 { case normal = 0, tabularnums = 1 }
enum SceneKernelHyphens: UInt32 { case none, manual, auto }
enum SceneKernelWhiteSpace: UInt32 { case normal = 0, prewrap = 1, nowrap = 2, preline = 3, pre = 4 }
enum SceneKernelTextOverflow: UInt32 { case clip = 0, ellipsis = 1 }
func textAlignment(_ raw: UInt32) -> NSTextAlignment { .natural }
func textDecoration(_ raw: UInt32) -> [NSAttributedString.Key: Any] { [:] }
func clampBaseline(_ baseline: CGFloat, height: Float) -> Float {
  let b = Float(baseline)
  guard b.isFinite, height.isFinite, height > 0 else { return 0 }
  return min(max(0, b), height)
}
enum SceneKernelTextBoxTrim: UInt32 { case none, trimstart, trimend, trimboth }
enum SceneKernelTextBoxEdge: UInt32 {
  case auto, text, cap, ex, textalphabetic, capalphabetic, exalphabetic
}
enum SceneTable: UInt32 { case textstyle, font, fieldinsets }
struct ExactSceneFieldInsets {
  var node: UInt32 = 1
  var top: Float = 8, right: Float = 0, bottom: Float = 8, left: Float = 0
}
struct SceneRevision {
  var field_insets: [ExactSceneFieldInsets] = []
  var typography: [ExactSceneTextStyle] = []
  var fonts: [ExactSceneTextStyle] = []
  var removals: [(table: UInt32, key: UInt32)] = []
}
enum SceneKind: UInt32 { case box = 0, text = 1, button = 2, field = 3, select = 4 }
struct ExactSceneNode { var kind: UInt32 = 0 }
final class Snapshot {
  var style = ExactSceneTextStyle()
  var insets: ExactSceneFieldInsets?
  func row<T>(_ id: UInt32, _ table: SceneTable) -> T? {
    table == .fieldinsets ? insets as? T : style as? T
  }
  func text(_ id: UInt32) -> String { "" }
  func parent(_ id: UInt32) -> Int32 { -1 }
  func parent(_ id: Int32) -> Int32 { -1 }
  func node(_ id: Int32) -> ExactSceneNode? { nil }
}
final class SessionView: UIView {
  var snapshot: Snapshot? = Snapshot()
  var views: [UInt32: UIView] = [:]
  var typographyCache: AnyObject?
  func platformFont(_ id: UInt32) -> UIFont { .systemFont(ofSize: 17) }
}
struct ExactSceneTextStyle {
  var node: UInt32 = 1
  var trim: UInt32 = 0
  var edge: UInt32 = 0
  var hyphens: UInt32 = 1
  var weight: UInt32 = 0; var slant: UInt32 = 0; var numeric: UInt32 = 0
  var alignment: UInt32 = 0; var line_height_set: UInt32 = 0; var line_height: Float = 0
  var whitespace: UInt32 = 0; var clamp: UInt32 = 0; var overflow: UInt32 = 0
  var spacing: Float = 0; var direction: UInt32 = 0; var decoration: UInt32 = 0
}

func countDrawnLineBands(
  _ text: String, font: UIFont, lineHeight: CGFloat, width: CGFloat, height: CGFloat
) -> Int {
  let attrs = lineAttributes(font, lineHeight, .natural, .byWordWrapping, 0, .leftToRight)
  let label = TypographyLabel(frame: CGRect(x: 0, y: 0, width: width, height: height))
  label.numberOfLines = 0
  label.lineBreakMode = .byWordWrapping
  label.lineBreakStrategy = []
  label.font = font
  label.textColor = .black
  label.attributedText = NSAttributedString(string: text, attributes: attrs)
  let w = Int(ceil(width))
  let h = Int(ceil(height))
  let format = UIGraphicsImageRendererFormat()
  format.scale = 1
  format.opaque = false
  let image = UIGraphicsImageRenderer(size: CGSize(width: w, height: h), format: format).image { _ in
    label.drawText(in: label.bounds)
  }
  guard let cg = image.cgImage, let data = cg.dataProvider?.data, let ptr = CFDataGetBytePtr(data) else {
    return 0
  }
  let bpr = cg.bytesPerRow
  let bpp = cg.bitsPerPixel / 8
  var bands = 0
  var inBand = false
  for y in 0..<h {
    let row = ptr + y * bpr
    var hasInk = false
    for x in 0..<w where row[x * bpp + (bpp - 1)] > 10 {
      hasInk = true
      break
    }
    if hasInk && !inBand {
      bands += 1
      inBand = true
    } else if !hasInk && inBand {
      inBand = false
    }
  }
  return bands
}

@main
@MainActor
struct MultilineLineHeightMain {
  static func check(_ cond: Bool, _ msg: String) {
    if !cond {
      fputs("FAIL: \(msg)\n", stderr)
      exit(2)
    }
  }

  static func measure(
    _ text: String, fontSize: Float, lineHeight: Float?, width: Float,
    whitespace: UInt32 = SceneKernelWhiteSpace.normal.rawValue, hyphens: SceneKernelHyphens = .manual,
    wrap: UInt32 = 0, numeric: UInt32 = 0,
    trim: SceneKernelTextBoxTrim = .none, edge: SceneKernelTextBoxEdge = .auto
  ) -> ExactSceneMetrics {
    let arena = Array(text.utf8)
    var style = ExactSceneResolvedStyle()
    style.size = fontSize
    style.weight = 400
    style.numeric = numeric
    if let lineHeight {
      style.line_height_set = 1
      style.line_height = lineHeight
    }
    var run = ExactSceneMeasureRun(style: style, text_offset: 0, text_count: UInt32(arena.count))
    var p = ExactSceneMeasureParagraph()
    p.strut = style
    p.whitespace = whitespace
    p.wrap = wrap
    p.hyphens = hyphens.rawValue
    p.trim = trim.rawValue
    p.edge = edge.rawValue
    var out = ExactSceneMetrics()
    arena.withUnsafeBufferPointer { buf in
      measureStyledText(&run, 1, &p, buf.baseAddress, buf.count, width, &out)
    }
    return out
  }

  static func preformattedPath() {
    let view = SessionView()
    let label = TypographyLabel()
    label.font = .systemFont(ofSize: 16)
    let first = NSAttributedString(string: "🌏/", attributes: [.foregroundColor: UIColor.red])
    let second = NSAttributedString(string: "a/ b/人/\n/", attributes: [.foregroundColor: UIColor.blue])
    let runs = NSMutableAttributedString(attributedString: first)
    runs.append(second)
    let layout = prewrappedLayout(runs)
    check(layout.string == "🌏/\u{2060}a/ b/人/\n/", "path boundary or hard break")
    check(layout.attribute(.foregroundColor, at: first.length + 1, effectiveRange: nil) as? UIColor == .blue,
      "path projection lost the next run's attributes")
    check(runs.string == first.string + second.string, "projection changed the inline source")
    let flags = "release-42 -fast -32 (-1) x:+value 3-7"
    let expectedFlags = "release-\u{200B}42 -\u{200B}fast -32 (-1) x:\u{2060}+value 3-\u{200B}7"
    let identifiers = prewrappedLayout(NSAttributedString(string: flags))
    check(identifiers.string == expectedFlags, "wrong breaks in pre-wrapped identifiers")
    let path = "  SDK_DIR=/data/test/.sdk/versions/node/bin/node/start"
    let size = CGSize(width: 236, height: 500)
    let prewrap = SceneKernelWhiteSpace.prewrap.rawValue
    view.snapshot?.style.line_height_set = 1
    view.snapshot?.style.line_height = 25
    for whitespace in [prewrap, SceneKernelWhiteSpace.normal.rawValue, prewrap] {
      view.snapshot?.style.whitespace = whitespace
      view.applyTypography(label, 1, text: path)
      let expected = whitespace == prewrap ? path : String(path.dropFirst(2))
      // UIKit synthesizes an accessibility label in a running app, but can
      // return nil for a bare simulator process. Compare the same environment
      // with an unmodified label and always check the public text.
      let spoken = UILabel()
      spoken.text = expected
      check(label.text == expected, "layout characters escaped into the text")
      check(label.accessibilityLabel == spoken.accessibilityLabel, "path changed in VoiceOver")
      let raw = measure(path, fontSize: 16, lineHeight: 25, width: Float(size.width),
        whitespace: whitespace)
      let reference = UILabel()
      reference.numberOfLines = 0
      let wrapped = whitespace == prewrap ? expected.replacingOccurrences(of: "/", with: "/\u{2060}") : expected
      reference.attributedText = NSAttributedString(string: wrapped,
        attributes: lineAttributes(label.font, 25, .natural))
      let fit = reference.sizeThatFits(size).height
      check(label.attributedText?.string == expected, "layout characters escaped into the label")
      check(abs(CGFloat(raw.height) - fit) < 1, "path height measured \(raw.height), expected \(fit)")
      check(abs(label.sizeThatFits(size).height - fit) < 1, "the displayed path wraps differently")
      var breaks = [Int]()
      let content = label.layoutText(runs) { breaks.append($0) }
      check(breaks == (whitespace == prewrap ? [3] : []), "wrong UTF-16 insertion offsets")
      check(content.string == (whitespace == prewrap ? layout.string : runs.string),
        "selection and rendering disagree at a path boundary")

      view.applyTypography(label, 1, text: flags)
      breaks.removeAll()
      let projected = label.layoutText(NSAttributedString(string: flags)) { breaks.append($0) }
      check(projected.string == (whitespace == prewrap ? expectedFlags : flags),
        "identifier wrapping leaked across reuse")
      check(label.attributedText?.string == flags, "an identifier gained invisible characters")
      let restored = NSMutableString(string: projected.string)
      for (n, i) in breaks.enumerated().reversed() {
        restored.deleteCharacters(in: NSRange(location: i + n, length: 1))
      }
      check(restored as String == flags, "break offsets did not recover the source")
    }
  }

  static func textBoxes() {
    let view = SessionView()
    view.snapshot!.style.trim = SceneKernelTextBoxTrim.trimboth.rawValue
    let label = textBoxType(view, 1, PlainTypographyLabel.self).init() as! UILabel
    view.views[1] = label
    check(separateTextPaint(view, label), "trimmed background follows the layout box")
    check(!separateTextPaint(view, TypographyLabel()), "ordinary label keeps direct paint")
    let font = UIFont.systemFont(ofSize: 24)
    label.font = font
    for height: CGFloat in [40, 24.5] {
      for lines in 1...3 {
        let text = Array(repeating: "ÁHgTy", count: lines).joined(separator: "\n")
        let baseline = floor((height + font.ascender.rounded() + font.descender.rounded()) / 2)
        for (trim, edge, over, under): (SceneKernelTextBoxTrim, SceneKernelTextBoxEdge, CGFloat, CGFloat) in [
          (.trimboth, .capalphabetic, font.capHeight, 0),
          (.trimend, .textalphabetic, baseline, 0),
          (.trimstart, .ex, font.xHeight, height - baseline),
          (.trimboth, .auto, font.ascender, -font.descender),
          (.none, .capalphabetic, baseline, height - baseline),
        ] {
          let metrics = measure(text, fontSize: 24, lineHeight: Float(height), width: 300,
            whitespace: SceneKernelWhiteSpace.preline.rawValue, trim: trim, edge: edge)
          let want = CGFloat(lines - 1) * height + over + under
          check(abs(CGFloat(metrics.height) - want) < 0.001, "trimmed height \(metrics.height), expected \(want)")
          check(abs(CGFloat(metrics.baseline) - over) < 0.001, "trimmed baseline")
          var row = ExactSceneTextStyle()
          row.trim = trim.rawValue
          row.edge = edge.rawValue
          row.line_height_set = 1
          row.line_height = Float(height)
          var ids: [UInt32] = []
          let wasTrimmed = view.snapshot!.style.trim != 0
          addTextBoxFrames(view, SceneRevision(typography: [row]), &ids)
          check(ids == (wasTrimmed || trim != .none ? [1] : []), "trim delta")
          view.snapshot!.style = row
          let sceneHeight = (want * 64).rounded() / 64
          let frame = labelFrame(view, 1, label, CGRect(x: 0, y: 35, width: 300, height: sceneHeight))
          check(abs(frame.height - CGFloat(lines) * height) < 0.001, "complete label height")
          check(abs(frame.minY + baseline - 35 - over) < 0.001, "displayed baseline")
          label.frame = frame
          let bottom = 35 + sceneHeight - frame.minY
          check(!label.point(inside: CGPoint(x: 2, y: bottom + 0.01), with: nil), "hit below")
          check(label.point(inside: CGPoint(x: 2, y: bottom - 0.01), with: nil), "hit at bottom")
          check(label.point(inside: CGPoint(x: 2, y: 36 - frame.minY), with: nil), "hit inside")
          check(!label.point(inside: CGPoint(x: 2, y: 34 - frame.minY), with: nil), "hit above")
          check(textBoxType(view, 1, TypographyLabel.self) == type(of: label), "preserve identity")
        }
      }
    }
    // A rounded-down padded label used to lose its last line in drawText(in:).
    let insets = ExactSceneFieldInsets()
    view.snapshot!.insets = insets
    for (height, lines): (CGFloat, CGFloat) in [(21, 2), (34.5, 3)] {
      var row = ExactSceneTextStyle()
      row.trim = SceneKernelTextBoxTrim.trimboth.rawValue
      row.edge = SceneKernelTextBoxEdge.capalphabetic.rawValue
      row.line_height_set = 1
      row.line_height = Float(height)
      view.snapshot!.style = row
      let h = 16 + (lines - 1) * height + font.capHeight - 1.0 / 256
      let frame = labelFrame(view, 1, label, CGRect(x: 0, y: 35, width: 268, height: h))
      check(frame.height == lines * height + 16, "padded text needs the full last line")
      var ids: [UInt32] = []
      addTextBoxFrames(view, SceneRevision(field_insets: [insets]), &ids)
      check(ids == [1], "inset-only update must reframe a trimmed label")
      ids.removeAll()
      addTextBoxFrames(view, SceneRevision(removals: [(SceneTable.fieldinsets.rawValue, 1)]), &ids)
      check(ids == [1], "inset removal must reframe a trimmed label")
    }
  }

  static func groupedParagraphs() {
    let view = SessionView()
    let label = TypographyLabel()
    let text = "Guest Anderson photographs extraordinary mountains near Yosemite"
    for size: Float in [17, 33] {
      let font = UIFont.systemFont(ofSize: CGFloat(size))
      label.font = font
      for setting in [SceneKernelHyphens.manual, .auto, .manual, .auto] {
        view.snapshot?.style.hyphens = setting.rawValue
        view.applyTypography(label, 1, text: text)
        let expected: Float = setting == .auto ? 1 : 0
        let actual = label.attributedText?.attribute(.paragraphStyle, at: 0, effectiveRange: nil)
          as? NSParagraphStyle
        check((actual?.hyphenationFactor ?? 0) == expected, "reused label hyphenation")
        let reference = UILabel()
        reference.numberOfLines = 0
        reference.lineBreakMode = .byWordWrapping
        reference.font = font
        let paragraph = NSMutableParagraphStyle()
        paragraph.lineBreakMode = .byWordWrapping
        paragraph.lineBreakStrategy = []
        paragraph.hyphenationFactor = expected
        reference.attributedText = NSAttributedString(
          string: text, attributes: [.font: font, .paragraphStyle: paragraph])
        for width: Float in [107, 137, 165, 222] {
          let box = CGSize(width: CGFloat(width), height: .greatestFiniteMagnitude)
          let measured = measure(text, fontSize: size, lineHeight: nil, width: width, hyphens: setting)
          let fit = label.sizeThatFits(box)
          let native = reference.sizeThatFits(box)
          if setting == .auto {
            check(fit == native, "native label \(fit) vs \(native)")
            check(measured.height == Float(native.height),
              "native height \(native) vs \(measured.height), width \(width), size \(size)")
          }
        }
      }
    }
  }

  // Extra block height belongs below the paragraph. It must not center the ink.
  static func tallerBoxes() {
    // Some runtimes leave the first caret at the top even when selection used
    // the full label height. Check the final text rectangle request as well.
    final class BoundsProbe: PlainTypographyLabel {
      var requested: CGFloat = .infinity
      override func textRect(forBounds bounds: CGRect, limitedToNumberOfLines lines: Int) -> CGRect {
        requested = bounds.height
        return super.textRect(forBounds: bounds, limitedToNumberOfLines: lines)
      }
    }
    let scale = UIScreen.main.scale
    func checkHeight(_ label: UILabel, _ description: String) {
      let text = label.attributedText ?? NSAttributedString(
        string: label.text ?? "", attributes: [.font: label.font as Any])
      let expected = inkBottom(label, scale)
      let selection = SelectionLayout(label, text).caret(0)
      label.bounds.size.height += 18
      let actual = inkBottom(label, scale)
      check(expected > 0 && actual == expected,
        "extra height moved ink \(expected) to \(actual), \(description)")
      let caret = SelectionLayout(label, text).caret(0)
      if let probe = label as? BoundsProbe {
        check(probe.requested < label.bounds.height, "extra height moved caret layout, \(description)")
      }
      check(!caret.isEmpty && !selection.isEmpty && abs(caret.minY - selection.minY) <= 1 / scale,
        "extra height moved caret \(selection) to \(caret), \(description)")
    }
    for label in [BoundsProbe(), TypographyLabel()] as [UILabel] {
      let view = SessionView()
      label.font = .systemFont(ofSize: 17, weight: .medium)
      label.textColor = .black
      for explicit in [false, true] {
        for wrapped in [false, true] {
          for padded in [false, true] where !padded || label is TypographyLabel {
            let width: CGFloat = wrapped ? 34 : 130
            view.snapshot?.insets = padded ? ExactSceneFieldInsets() : nil
            view.snapshot?.style.line_height_set = explicit ? 1 : 0
            view.snapshot?.style.line_height = 25.5
            view.applyTypography(label, 1, text: "H H H H")
            let fit = label.sizeThatFits(CGSize(width: width, height: .greatestFiniteMagnitude))
            let h = ceil(fit.height * scale) / scale + (padded ? 16 : 0)
            label.bounds = CGRect(x: 0, y: 0, width: width, height: h)
            checkHeight(label, "explicit \(explicit), wrap \(wrapped), padded \(padded)")
          }
        }
      }
    }
    // Pre-wrapped identifiers and tracking draw a projected label.
    let label = TypographyLabel()
    let view = SessionView()
    label.font = .systemFont(ofSize: 17)
    label.textColor = .black
    view.snapshot?.style.whitespace = SceneKernelWhiteSpace.prewrap.rawValue
    for spacing: Float in [0, 1, 0] {
      view.snapshot?.style.spacing = spacing
      view.applyTypography(label, 1, text: "abc/def/ghi")
      let height = label.sizeThatFits(CGSize(width: 54, height: CGFloat.greatestFiniteMagnitude)).height
      label.bounds = CGRect(x: 0, y: 0, width: 54, height: height)
      checkHeight(label, "projected, tracking \(spacing)")
    }
  }

  static func naturalHeights() {
    let heading = "Landmarks"
    for size: Float in [17, 33] {
      let font = UIFont.systemFont(ofSize: CGFloat(size))
      for text in [heading, "A🧩Z", "Guest Anderson photographs extraordinary mountains near Yosemite"] {
        let label = UILabel()
        label.numberOfLines = 0
        label.attributedText = NSAttributedString(string: text, attributes: [.font: font])
        for width: Float in [137, 2200] {
          let fit = label.sizeThatFits(CGSize(width: CGFloat(width), height: .greatestFiniteMagnitude))
          let measured = measure(text, fontSize: size, lineHeight: nil, width: width)
          check(measured.height == Float(fit.height),
            "natural height \(text) size \(size) width \(width) measured \(measured.height) native \(fit.height)")
        }
      }
    }

    // Reuse the same request across display changes, including a return to the first screen.
    let font = UIFont.systemFont(ofSize: 17)
    let raw = (heading as NSString).size(withAttributes: [.font: font]).height
    for scale: CGFloat in [3, 2, 1, 3] {
      UITraitCollection(displayScale: scale).performAsCurrent {
        let measured = measure(heading, fontSize: 17, lineHeight: nil, width: 2200)
        check(measured.height == Float(ceil(raw * scale) / scale), "natural height at scale \(scale)")
      }
    }
  }

  // Compare the last opaque row of the label with a Core Text line placed
  // directly at the expected baseline. Both have the same raster scale.
  static func inkBottom(_ label: UILabel, _ scale: CGFloat, baseline: CGFloat? = nil) -> CGFloat {
    let format = UIGraphicsImageRendererFormat()
    format.scale = scale
    format.preferredRange = .standard
    let image = UIGraphicsImageRenderer(size: label.bounds.size, format: format).image { renderer in
      if let baseline {
        let context = renderer.cgContext
        context.translateBy(x: 0, y: baseline)
        context.scaleBy(x: 1, y: -1)
        context.textMatrix = .identity
        context.textPosition = .zero
        let text = NSAttributedString(string: "H", attributes: [.font: label.font!])
        CTLineDraw(CTLineCreateWithAttributedString(text), context)
      } else {
        label.drawText(in: label.bounds)
      }
    }.cgImage!
    let data = image.dataProvider!.data!
    let bytes = CFDataGetBytePtr(data)!
    for y in (0..<image.height).reversed() {
      let row = bytes + y * image.bytesPerRow
      if (0..<image.width).contains(where: { row[$0 * 4 + 3] >= 128 }) {
        return CGFloat(y + 1) / scale
      }
    }
    return 0
  }

  // Compare every line of a label with Core Text drawn on the nearest
  // physical pixel. Vary the number of visible lines to sample every phase
  // of a fractional line height, including a half-pixel tie.
  static func paintedBaselines() {
    let scale = UIScreen.main.scale
    for (size, height): (CGFloat, CGFloat) in [(12.75, 21.25), (13.8125, 19.125), (17, 25.5), (21.25, 29.75)] {
      let font = UIFont.systemFont(ofSize: size)
      let ascent = CTFontGetAscent(font as CTFont).rounded()
      let descent = CTFontGetDescent(font as CTFont).rounded()
      let first = ascent + floor((height - ascent - descent) / 2)
      let attrs = lineAttributes(font, height, .left)
      for label in [PlainTypographyLabel(), TypographyLabel()] as [UILabel] {
        label.font = font
        label.textColor = .black
        for lines in 1...8 {
          let baseline = ((first + CGFloat(lines - 1) * height) * scale).rounded() / scale
          for wrap in [false, true] {
            let text = Array(repeating: "H", count: lines).joined(separator: wrap ? " " : "\n")
            let backing = ceil(height * CGFloat(lines) * scale) / scale
            label.bounds = CGRect(x: 0, y: 0, width: wrap ? size * 1.35 : 100, height: backing)
            label.numberOfLines = 0
            label.lineBreakMode = .byWordWrapping
            label.attributedText = NSAttributedString(string: text, attributes: attrs)
            let drawn = inkBottom(label, scale)
            let expected = inkBottom(label, scale, baseline: baseline)
            check(expected > 0 && drawn == expected,
              "painted line \(lines) at \(size)/\(height) wrap \(wrap): \(drawn), expected \(expected)")
          }
          label.bounds.size.width = size * 4
          label.numberOfLines = lines
          label.lineBreakMode = .byTruncatingTail
          let prefix = String(repeating: "H\n", count: lines - 1)
          label.attributedText = NSAttributedString(string: prefix + String(repeating: "H", count: 18),
            attributes: attrs)
          let drawn = inkBottom(label, scale)
          let expected = inkBottom(label, scale, baseline: baseline)
          check(expected > 0 && drawn == expected,
            "truncated line \(lines) at \(size)/\(height): \(drawn), expected \(expected)")
        }
      }
    }
  }

  // CSS computes an explicit line's baseline in logical pixels. The display
  // scale affects rasterization, but not the layout of the next line.
  static func explicitBaselines() {
    for (size, height): (CGFloat, CGFloat) in [(14.875, 21.25), (17, 25.5), (13, 19.125), (24, 23), (33, 51)] {
      let font = UIFont.systemFont(ofSize: size)
      let ascent = CTFontGetAscent(font as CTFont).rounded()
      let descent = CTFontGetDescent(font as CTFont).rounded()
      let above = ascent + floor((height - ascent - descent) / 2)
      for scale: CGFloat in [1, 2, 3] {
        UITraitCollection(displayScale: scale).performAsCurrent {
          let m = measure("H", fontSize: Float(size), lineHeight: Float(height), width: 100)
          check(m.height == Float(height) && m.baseline == Float(above),
            "explicit line size \(size) height \(height) scale \(scale) got \(m.baseline), expected \(above)")
          let attributes = lineAttributes(font, height, .left)
          let native = UILabel()
          let style = NSMutableParagraphStyle()
          style.minimumLineHeight = height
          style.maximumLineHeight = height
          let expected = NSAttributedString(string: "H", attributes: [
            .font: font, .paragraphStyle: style,
            .baselineOffset: height - CTFontGetDescent(font as CTFont) - above,
          ])
          for label: UILabel in [native, PlainTypographyLabel(), TypographyLabel()] {
            label.bounds = CGRect(x: 0, y: 0, width: 100, height: height)
            label.font = font
            label.numberOfLines = 0
            label.textColor = .black
            label.attributedText = label === native
              ? expected : NSAttributedString(string: "H", attributes: attributes)
            if label === native { continue }
            let bottom = inkBottom(label, scale)
            let reference = inkBottom(label, scale, baseline: above)
            // The painted baseline follows the layout. An unadjusted
            // UILabel may differ by one physical pixel.
            check(bottom == reference && reference > 0
              && abs(bottom - inkBottom(native, scale)) * scale <= 1.001,
              "baseline ink height \(height) size \(size) scale \(scale) got \(bottom), expected \(reference)")
          }
          let offset = (attributes[.baselineOffset] as? NSNumber)?.doubleValue ?? .nan
          check(abs(height - CTFontGetDescent(font as CTFont) - offset - above) < 0.001,
            "drawn baseline disagrees with measured baseline at \(height)")
        }
      }
    }
  }

  static func fractionalAdvances() {
    let numeric = SceneKernelFontVariantNumeric.tabularnums.rawValue
    let font = typographyFont(.systemFont(ofSize: 13.8125), 0, numeric)
    var fractional = false
    for text in ["7d ago", "22h ago", "1,234", "72.50%"] {
      let line = CTLineCreateWithAttributedString(
        NSAttributedString(string: text, attributes: [.font: font]))
      let advance = CTLineGetTypographicBounds(line, nil, nil, nil)
      let expected = Float(ceil(advance * 64) / 64)
      fractional = fractional || expected < ceil(expected)
      // Ask at the exact boundary before the cache knows the unbounded answer.
      for width: Float in [expected, .infinity] {
        let m = measure(text, fontSize: 13.8125, lineHeight: 19.125,
          width: width, numeric: numeric)
        check(m.width == expected && m.height == 19.125,
          "fractional advance \(m) vs \(expected) for \(text)")
      }
    }
    check(fractional, "the advance cases must distinguish layout units from whole points")
  }

  static func intrinsicWordBreaks() {
    let font = UIFont.systemFont(ofSize: 15)
    let bold = UIFont.boldSystemFont(ofSize: 20)
    let plain = ["Message 42 on the timeline.", "00m ago", "123 456", "V8", "a  b", "  2  ",
      "1234.", "a.", " ", "99m 10d"]
    let complex = ["o\u{308} x", "a\u{a0}b", "a\u{200b}b", "हिन्दी", "日本語", "中文",
      "สวัสดี", "مرحبا بكم", "🇯🇵 👨‍👩‍👧‍👦", "1.23", "abc-def", "a\tb", "a\nb", "a .", ".", "a/b", "12:45"]
    let resources = TextMeasurementResources()
    for text in plain + complex {
      let value = NSMutableAttributedString(string: text, attributes: [.font: font])
      if text.hasPrefix("Message") {
        value.addAttributes([.font: bold, .kern: 1.5], range: NSRange(location: 4, length: 7))
      }
      let tokens = CFStringTokenizerCreate(
        nil, text as CFString, CFRange(location: 0, length: value.length),
        kCFStringTokenizerUnitLineBreak, nil)!
      let setter = CTTypesetterCreateWithAttributedString(value)
      var widest = 0.0
      while !CFStringTokenizerAdvanceToNextToken(tokens).isEmpty {
        let line = CTTypesetterCreateLine(setter, CFStringTokenizerGetCurrentTokenRange(tokens))
        let width = CTLineGetTypographicBounds(line, nil, nil, nil)
        widest = max(widest, width - CTLineGetTrailingWhitespaceWidth(line))
      }
      for wrap: UInt32 in [0, 1] {
        let calls = tokenizations
        let actual = fittingWidth(-0.0, value, wrap, TextMeasurementResources())
        check(actual == layoutAdvance(widest), "line breaks for \(text)")
        if plain.contains(text) {
          check(calls == tokenizations, "simple words allocated a tokenizer")
        } else {
          check(calls + 1 == tokenizations, "native line breaks required for \(text)")
        }
        check(fittingWidth(237.5, value, wrap, resources) == 237.5, "finite width changed")
        check(fittingWidth(-0.0, value, wrap, resources) == actual, "reused stale breaks for \(text)")
      }
    }
    let native = resources.breaks!
    check(CFStringTokenizerGoToTokenAtIndex(native, 0).isEmpty, "retained the last paragraph")
    let reuse = NSMutableAttributedString(string: "one two")
    let narrow = fittingWidth(-0.0, reuse, 0, resources)
    reuse.mutableString.setString("one\u{a0}two")
    check(fittingWidth(-0.0, reuse, 0, resources) > narrow, "retained stale breaks after editing")
    reuse.mutableString.setString("one two")
    check(fittingWidth(-0.0, reuse, 0, resources) == narrow, "retained the edited string")
  }

  static func intrinsicWordReuse() {
    let changed = NSLocale.currentLocaleDidChangeNotification
    NotificationCenter.default.post(name: changed, object: nil)
    let before = tokenizations
    for text in ["Éditeur 123 記事", "مرحبا 456", "e\u{301} 7 👩🏽‍🔧"] {
      let m = measure(text, fontSize: 16, lineHeight: nil, width: -0.0)
      check(m.width > 0, "nonempty word lost its advance")
    }
    check(tokenizations - before == 1, "different rows rebuilt the native tokenizer")
    NotificationCenter.default.post(name: changed, object: nil)
    _ = measure("Éditeur 123 記事", fontSize: 16, lineHeight: nil, width: -0.0)
    check(tokenizations - before == 2, "locale change kept the line breaker")
  }

  static func intrinsicWidths() {
    func metrics(_ text: String, _ width: Float, _ wrap: UInt32 = 0) -> ExactSceneMetrics {
      measure(text, fontSize: 28, lineHeight: 42, width: width, wrap: wrap)
    }
    let text = "The widestword in the group"
    let word = metrics("widestword", .infinity)
    let natural = metrics(text, .infinity)
    for wrap: UInt32 in [0, 1] {
      let minimum = metrics(text, -0.0, wrap)
      check(minimum.width == word.width && minimum.height > word.height,
        "min-content \(minimum) vs word \(word)")
      check(metrics(text, 0, wrap).width == natural.width, "positive zero reused min-content")
      check(metrics(text, -0.0, wrap).width == word.width, "min-content reused max-content")
      let fitted = metrics(text, 230, wrap)
      check(fitted.width <= 230 && fitted.height == 84, "finite offer \(fitted)")
    }
    let emoji = "👨‍👩‍👧‍👦"
    let anywhere = metrics("i\(emoji)i", -0.0, 2)
    check(anywhere.width == metrics(emoji, .infinity).width, "cluster width \(anywhere)")
    let joined = "one\u{a0}two"
    check(metrics("i \(joined) i", -0.0).width == metrics(joined, .infinity).width,
      "nonbreaking space split")
    let short = "hi mid"
    let long = "word i"
    let bytes = Array((short + long).utf8)
    var p = ExactSceneMeasureParagraph()
    p.strut.size = 28
    p.strut.weight = 400
    var bold = p.strut
    bold.weight = 700
    let runs = [
      ExactSceneMeasureRun(style: p.strut, text_offset: 0, text_count: UInt32(short.utf8.count)),
      ExactSceneMeasureRun(style: bold, text_offset: UInt32(short.utf8.count),
        text_count: UInt32(long.utf8.count))
    ]
    var result = ExactSceneMetrics()
    measureStyledText(runs, runs.count, &p, bytes, bytes.count, -0.0, &result)
    let combined = NSMutableAttributedString(
      string: "mid", attributes: [.font: UIFont.systemFont(ofSize: 28)])
    combined.append(NSAttributedString(string: "word",
      attributes: [.font: UIFont.systemFont(ofSize: 28, weight: .bold)]))
    let native = UILabel()
    native.numberOfLines = 0
    native.attributedText = combined
    let naturalWord = native.sizeThatFits(CGSize(width: CGFloat.infinity,
      height: .greatestFiniteMagnitude))
    check(result.width == Float(ceil(naturalWord.width)),
      "word crossing runs \(result.width) vs \(naturalWord.width)")
  }

  static func editorRectangles() {
    let font = UIFont.systemFont(ofSize: 16)
    let pixel = 1 / UIScreen.main.scale
    for pitch: CGFloat? in [nil, 12, 28] {
      for inset in [UIEdgeInsets.zero, UIEdgeInsets(top: 4, left: 9, bottom: 8, right: 5)] {
        for count in [1, 4] {
          let text = Array(repeating: "Composer", count: count).joined(separator: "\n")
          let width: CGFloat = 180 - inset.left - inset.right
          let measured = measure(text, fontSize: 16, lineHeight: pitch.map(Float.init),
            width: Float(width), whitespace: SceneKernelWhiteSpace.prewrap.rawValue)
          let height = CGFloat(measured.height) + inset.top + inset.bottom
          let editor = UITextView(frame: CGRect(x: 0, y: 0, width: 180, height: height))
          editor.textContainerInset = inset
          editor.textContainer.lineFragmentPadding = 0
          editor.isScrollEnabled = false
          editor.font = font
          editor.text = text
          applyEditorLineMetrics(editor, font, pitch)
          editor.layoutIfNeeded()
          guard let layout = editor.textLayoutManager, let content = layout.textContentManager else {
            check(false, "composer has no TextKit layout manager")
            return
          }
          layout.ensureLayout(for: content.documentRange)
          var box = CGRect.null
          var lines = 0
          layout.enumerateTextLayoutFragments(from: content.documentRange.location, options: [.ensuresLayout]) { fragment in
            box = box.union(fragment.layoutFragmentFrame)
            lines += fragment.textLineFragments.count
            return true
          }
          let fitted = editor.sizeThatFits(CGSize(width: 180, height: CGFloat.greatestFiniteMagnitude))
          check(lines == count && abs(box.minY) <= pixel && abs(box.height - CGFloat(measured.height)) <= pixel
            && abs(box.minX) <= pixel && abs(box.width - CGFloat(measured.width)) <= pixel
            && abs(fitted.height - height) <= pixel,
            "editor lines=\(lines), TextKit=\(box), measured=\(measured), fitted=\(fitted), insets=\(inset)")
        }
      }
    }
  }

  static func main() {
    intrinsicWordBreaks()
    intrinsicWidths()
    intrinsicWordReuse()
    // Stack a body and caption across many rows. Rounding each box changes the last baseline.
    for scale: CGFloat in [3, 2, 1, 3] {
      UITraitCollection(displayScale: scale).performAsCurrent {
        let body = measure("Body", fontSize: 17, lineHeight: 25.5, width: 320)
        let caption = measure("Caption", fontSize: 13, lineHeight: 19.125, width: 320)
        check(8 * (body.height + caption.height) == 357,
          "fractional rows at scale \(scale) measured \(8 * (body.height + caption.height))")
      }
    }
    // Check width after the row-height mutation has exercised its own diagnostic.
    fractionalAdvances()
    explicitBaselines()
    paintedBaselines()
    tallerBoxes()
    naturalHeights()
    preformattedPath()
    textBoxes()
    groupedParagraphs()
    let paragraph =
      "Drag the handle or list to move the sheet between three stops. At the top, dragging down lowers the sheet; dragging up expands it before scrolling. Grab it while settling to interrupt."

    // 1. Wrapped multiline paragraph must match TypographyLabel.sizeThatFits across widths and line heights.
    for fontSize: Float in [15.058824, 16.0] {
      let font = UIFont.systemFont(ofSize: CGFloat(fontSize), weight: .regular)
      for mult: Float in [0.8, 1.5625, 2.5] {
        let lh = fontSize * mult
        let lhCG = CGFloat(lh)
        let attrs = lineAttributes(font, lhCG, .natural, .byWordWrapping, 0, .leftToRight)
        let ascent = CTFontGetAscent(font as CTFont).rounded()
        let descent = CTFontGetDescent(font as CTFont)
        let above = ascent + floor((lhCG - ascent - descent.rounded()) / 2)
        let expectedBaselineOffset = lhCG - descent - above
        let actualOffset = (attrs[.baselineOffset] as? CGFloat) ?? .nan
        check(
          abs(actualOffset - expectedBaselineOffset) < 0.001,
          "drawn lineAttributes must preserve baselineOffset: got=\(actualOffset) exp=\(expectedBaselineOffset)"
        )
        let attrStr = NSAttributedString(string: paragraph, attributes: attrs)
        for w in stride(from: 280, through: 360, by: 2) {
          let wF = Float(w)
          let metrics = measure(paragraph, fontSize: fontSize, lineHeight: lh, width: wF)
          let label = TypographyLabel()
          label.numberOfLines = 0
          label.lineBreakMode = .byWordWrapping
          label.lineBreakStrategy = []
          label.font = font
          label.attributedText = attrStr
          let fit = label.sizeThatFits(CGSize(width: CGFloat(w), height: .greatestFiniteMagnitude))
          let expectedH = Float(fit.height)
          let expectedW = Float(ceil(fit.width))
          check(
            metrics.height == expectedH,
            "height mismatch fs=\(fontSize) mult=\(mult) w=\(w): measured=\(metrics.height) labelFit=\(expectedH)"
          )
          check(
            metrics.width == expectedW,
            "width mismatch fs=\(fontSize) mult=\(mult) w=\(w): measured=\(metrics.width) labelFit=\(expectedW)"
          )
          let expectedBase = clampBaseline(above, height: expectedH)
          check(
            abs(metrics.baseline - expectedBase) < 0.001,
            "baseline mismatch fs=\(fontSize) mult=\(mult) w=\(w): got=\(metrics.baseline) exp=\(expectedBase)"
          )
        }
      }
    }

    // 2. Pixel readback at card content width 318pt (16pt / 1.5625 line-height -> 5 wrapped lines = 125pt):
    //    drawing TypographyLabel into the measured box must render all 5 lines without clipping.
    let cardMetrics = measure(paragraph, fontSize: 16.0, lineHeight: 25.0, width: 318.0)
    check(cardMetrics.height == 125.0, "expected 5 lines (125pt) at w=318, got \(cardMetrics.height)")
    let font16 = UIFont.systemFont(ofSize: 16.0, weight: .regular)
    let bands = countDrawnLineBands(
      paragraph, font: font16, lineHeight: 25.0, width: 318.0, height: CGFloat(cardMetrics.height)
    )
    check(bands == 5, "expected 5 drawn line bands at measured height \(cardMetrics.height), got \(bands)")

    // Keep whole words together, then break a token wider than the available line.
    let token = "alpha beta\n" + String(repeating: "W", count: 30)
    let wrapped = measure(token, fontSize: 16, lineHeight: 25, width: 100,
      whitespace: SceneKernelWhiteSpace.prewrap.rawValue)
    let drawn = countDrawnLineBands(token, font: font16, lineHeight: 25, width: 100,
      height: CGFloat(wrapped.height))
    check(wrapped.width <= 100 && drawn > 2 && wrapped.height == Float(drawn * 25),
      "overlong token measured \(wrapped) with \(drawn) visible lines")

    // 3. Explicit 10-line text with tall line-height (2.5x = 40pt) must measure 400pt, not 360pt.
    let tenLines = Array(repeating: "Ag 12", count: 10).joined(separator: "\n")
    let tenMetrics = measure(
      tenLines, fontSize: 16.0, lineHeight: 40.0, width: 300.0,
      whitespace: SceneKernelWhiteSpace.preline.rawValue
    )
    check(tenMetrics.height == 400.0, "10 lines at 40pt must measure 400pt, got \(tenMetrics.height)")

    // Run the editor comparison after the targeted checks so each deliberately
    // broken measurement still fails at its own diagnostic.
    editorRectangles()
    print("MULTILINE_LINE_HEIGHT_MEASURE_PASSED")
    exit(0)
  }
}
"#;

#[test]
#[ignore = "uses a dedicated iOS simulator for UIKit measurement and pixel readback"]
fn multiline_line_height_measurement_matches_rendered_label() {
    let tm_src = fs::read_to_string(repo_root().join("apple/swift/TextMeasurement.swift")).unwrap();
    // Observe the platform call only in the compiled test copy.
    assert_eq!(tm_src.matches("CFStringTokenizerCreate(").count(), 1);
    let tm_src = tm_src.replace("CFStringTokenizerCreate(", "countTokenization(");
    let tmt_src =
        fs::read_to_string(repo_root().join("apple/swift/TextMeasureTypography.swift")).unwrap();
    let typo_src = fs::read_to_string(repo_root().join("apple/swift/Typography.swift")).unwrap();
    let ts_src = fs::read_to_string(repo_root().join("apple/swift/TextStyle.swift")).unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let tm_path = tmp.path().join("TextMeasurement.swift");
    let tmt_path = tmp.path().join("TextMeasureTypography.swift");
    let typo_path = tmp.path().join("Typography.swift");
    let ts_path = tmp.path().join("TextStyle.swift");
    let harness_path = tmp.path().join("Harness.swift");
    let bin = tmp.path().join("multiline_measure_check");

    fs::write(&tm_path, &tm_src).unwrap();
    fs::write(&tmt_path, &tmt_src).unwrap();
    let box_src = fs::read_to_string(repo_root().join("apple/swift/TextBox.swift")).unwrap();
    let selection =
        fs::read_to_string(repo_root().join("apple/swift/TextSelectionLayout.swift")).unwrap();
    let typo_src = format!("{typo_src}\n{box_src}\n{selection}");
    fs::write(&typo_path, &typo_src).unwrap();
    fs::write(&ts_path, &ts_src).unwrap();
    fs::write(&harness_path, HARNESS).unwrap();
    compile_swift(
        &[&tm_path, &tmt_path, &typo_path, &ts_path, &harness_path],
        &bin,
    );

    let sim = Simulator::fresh_named("multiline-height").expect("owned simulator");
    let run = |path: &Path| simctl(&["spawn", &sim.id, path.to_str().unwrap()]);
    let stdout = run(&bin).expect("multiline measurement and label geometry agree");
    assert!(
        stdout.contains("MULTILINE_LINE_HEIGHT_MEASURE_PASSED"),
        "missing pass marker in {stdout}"
    );

    for (find, replace, failure_text) in [
        (
            "if fit > 0, content.height - fit > tolerance {",
            "if fit > 0, false {",
            "FAIL: extra height moved ink",
        ),
        (
            "bounds = styled.selectionBounds(for: display)",
            "bounds = styled.textContentBounds",
            "FAIL: extra height moved caret",
        ),
        (
            "over = font.capHeight",
            "over = font.ascender",
            "FAIL: trimmed height",
        ),
        (
            "insets.map { CGFloat($0.top) + CGFloat($0.bottom) }",
            "insets.map { _ in CGFloat.zero }",
            "FAIL: padded text needs the full last line",
        ),
    ] {
        let seed = typo_src.replace(find, replace);
        assert_ne!(seed, typo_src);
        fs::write(&typo_path, seed).unwrap();
        let changed = tmp.path().join("changed_text_box");
        compile_swift(
            &[&tm_path, &tmt_path, &typo_path, &ts_path, &harness_path],
            &changed,
        );
        let failure = run(&changed).expect_err("text box regression").to_string();
        assert!(failure.contains(failure_text), "{failure}");
    }
    let shifted = typo_src.replace("context.translateBy(x: 0, y: offset)", "_ = offset");
    assert_ne!(shifted, typo_src);
    fs::write(&typo_path, shifted).unwrap();
    let unaligned = tmp.path().join("unaligned");
    compile_swift(
        &[&tm_path, &tmt_path, &typo_path, &ts_path, &harness_path],
        &unaligned,
    );
    let failure = run(&unaligned).expect_err("unadjusted descent").to_string();
    assert!(failure.contains("FAIL: baseline ink"), "{failure}");

    let split_leading = typo_src.replace(
        "floor((height + font.ascender.rounded() + font.descender.rounded()) / 2)",
        "(height + font.ascender + font.descender) / 2",
    );
    assert_ne!(split_leading, typo_src);
    let fractional = tmp.path().join("fractional");
    fs::write(&typo_path, split_leading).unwrap();
    compile_swift(
        &[&tm_path, &tmt_path, &typo_path, &ts_path, &harness_path],
        &fractional,
    );
    let failure = run(&fractional)
        .expect_err("fractional half-leading must shift the first baseline")
        .to_string();
    assert!(failure.contains("FAIL: explicit line"), "{failure}");
    fs::write(&typo_path, &typo_src).unwrap();

    let admission = "else if (0..<text.length).allSatisfy";
    for (find, replace, expected) in [
        (
            admission,
            "else if false && (0..<text.length).allSatisfy",
            "simple words allocated a tokenizer",
        ),
        (
            admission,
            "else if true || (0..<text.length).allSatisfy",
            "native line breaks required",
        ),
        (
            "if let held = resources.breaks {",
            "if let held = resources.breaks, false {",
            "different rows rebuilt the native tokenizer",
        ),
        (
            "CFStringTokenizerSetString(held, text, range)",
            "",
            "reused stale breaks",
        ),
        (
            "defer { CFStringTokenizerSetString(tokens, \"\" as CFString, CFRange()) }",
            "",
            "retained the last paragraph",
        ),
    ] {
        let changed = tm_src.replace(find, replace);
        assert_ne!(changed, tm_src);
        fs::write(&tm_path, changed).unwrap();
        let breaks = tmp.path().join("changed_breaks");
        compile_swift(
            &[&tm_path, &tmt_path, &typo_path, &ts_path, &harness_path],
            &breaks,
        );
        let message = run(&breaks).expect_err("changed line breaking").to_string();
        assert!(message.contains(expected), "{message}");
    }

    let folded = tm_src.replace("offer == 0 && offer.sign == .plus", "offer == 0");
    assert_ne!(folded, tm_src);
    let unbounded = tmp.path().join("unbounded");
    fs::write(&tm_path, folded).unwrap();
    compile_swift(
        &[&tm_path, &tmt_path, &typo_path, &ts_path, &harness_path],
        &unbounded,
    );
    let failure = run(&unbounded)
        .expect_err("an unconstrained min-content offer must keep the paragraph on one line")
        .to_string();
    assert!(failure.contains("FAIL: min-content"), "{failure}");
    fs::write(&tm_path, &tm_src).unwrap();

    let rounded_boxes = tmt_src.replace("return Float(value) }", "return Float(ceil(value)) }");
    assert_ne!(rounded_boxes, tmt_src);
    let boxes = tmp.path().join("rounded_boxes");
    fs::write(&tmt_path, rounded_boxes).unwrap();
    compile_swift(
        &[&tm_path, &tmt_path, &typo_path, &ts_path, &harness_path],
        &boxes,
    );
    let failure = run(&boxes)
        .expect_err("rounding individual line boxes must move the last row")
        .to_string();
    assert!(failure.contains("FAIL: fractional rows"), "{failure}");

    let whole_points = tmt_src.replace("ceil(value * scale) / scale", "ceil(value)");
    assert_ne!(whole_points, tmt_src);
    let rounded = tmp.path().join("whole_points");
    fs::write(&tmt_path, whole_points).unwrap();
    compile_swift(
        &[&tm_path, &tmt_path, &typo_path, &ts_path, &harness_path],
        &rounded,
    );
    let failure = run(&rounded)
        .expect_err("rounding to points must change the natural height")
        .to_string();
    assert!(failure.contains("FAIL: natural height"), "{failure}");

    let no_breaks = tmt_src.replace("hyphenate: hyphenate)", "hyphenate: false)");
    assert_ne!(no_breaks, tmt_src);
    let without_breaks = tmp.path().join("without_breaks");
    fs::write(&tmt_path, no_breaks).unwrap();
    compile_swift(
        &[&tm_path, &tmt_path, &typo_path, &ts_path, &harness_path],
        &without_breaks,
    );
    let failure = run(&without_breaks)
        .expect_err("measurement must hyphenate")
        .to_string();
    assert!(failure.contains("FAIL: native height"), "{failure}");

    // W1 seed: restoring positive baselineOffset in measurement attributes must fail.
    let seed_anchor = "if useBounds, height != nil { built[.baselineOffset] = 0 }";
    let seeded_tmt = tmt_src.replacen(seed_anchor, "", 1);
    assert_ne!(
        seeded_tmt, tmt_src,
        "W1 TextMeasureTypography baselineOffset seed anchor must exist"
    );
    let seeded_tmt_path = tmp.path().join("TextMeasureTypographySeed.swift");
    let seeded_bin = tmp.path().join("multiline_measure_seed");
    fs::write(&seeded_tmt_path, &seeded_tmt).unwrap();
    compile_swift(
        &[
            &tm_path,
            &seeded_tmt_path,
            &typo_path,
            &ts_path,
            &harness_path,
        ],
        &seeded_bin,
    );
    let failure = run(&seeded_bin)
        .expect_err("the old measurement must miscount lines")
        .to_string();
    assert!(
        failure.contains("exit status: 2") && failure.contains("FAIL: height mismatch"),
        "unexpected failure with the old measurement: {failure}"
    );
}

#[test]
#[ignore = "measures native text selection rectangles on a dedicated iOS simulator"]
fn selection_tracks_characters_and_excludes_newline_and_leading() {
    let tmp = tempfile::tempdir().unwrap();
    let source = repo_root().join("apple/swift/TextSelectionLayout.swift");
    let interaction = repo_root().join("apple/swift/TextSelection.swift");
    let header = tmp.path().join("Scene.h");
    let scene = tmp.path().join("Scene.swift");
    fs::write(&header, exact_scene::NATIVE_C_HEADER).unwrap();
    fs::write(&scene, exact_scene::NATIVE_SWIFT).unwrap();
    let harness = tmp.path().join("SelectionCheck.swift");
    let bin = tmp.path().join("selection");
    fs::write(&harness, r#"
import UIKit

class PlainTypographyLabel: UILabel {
  func selectionBounds(for display: UILabel) -> CGRect { bounds.insetBy(dx: 6, dy: 3) }
}

final class TypographyLabel: PlainTypographyLabel {
  var projectsText: Bool { true }
  func layoutText(_ source: NSAttributedString, insertedAt: (Int) -> Void) -> NSAttributedString {
    let projected = NSMutableAttributedString(attributedString: source)
    for (n, offset) in [4, 9].enumerated() {
      insertedAt(offset)
      projected.insert(NSAttributedString(string: "\u{200B}",
        attributes: source.attributes(at: offset - 1, effectiveRange: nil)), at: offset + n)
    }
    return projected
  }
}

final class PathLabel: UILabel, NSLayoutManagerDelegate {
  func layoutManager(
    _ layoutManager: NSLayoutManager, shouldBreakLineByWordBeforeCharacterAt i: Int
  ) -> Bool {
    guard let raw = layoutManager.textStorage?.mutableString, i > 0, i < raw.length else { return true }
    return raw.character(at: i - 1) != 0x2F
  }
}

final class Snapshot {
  var mounted = true
  func children(_ id: UInt32) -> [UInt32] {
    switch id {
    case 1: return mounted ? [2, 3, 5] : [2, 5]
    case 3: return [4]
    default: return []
    }
  }
  func inert(_ id: UInt32) -> Bool { false }
  func node(_ id: UInt32) -> ExactSceneNode? {
    var node = ExactSceneNode()
    node.node = id
    node.kind = (id == 1 || id == 3 || id == 6 ? SceneKind.box : .text).rawValue
    return node
  }
  func row<T>(_ id: UInt32, _ table: SceneTable) -> T? {
    guard table == .textselection, id == 1 || id == 3 && mounted else { return nil }
    return ExactSceneTextSelection(node: id, enabled: id == 1 ? 1 : 0) as? T
  }
}

final class SessionView: UIView {
  var snapshot: Snapshot?
  var views: [UInt32: UIView] = [:]
}

@MainActor
final class SelectionUpdates: NSObject, UITextInputDelegate {
  var ends = [CGFloat]()
  func selectionWillChange(_ textInput: UITextInput?) {}
  func textWillChange(_ textInput: UITextInput?) {}
  func textDidChange(_ textInput: UITextInput?) {}
  @available(iOS 18.4, *)
  func conversationContext(_ context: UIConversationContext?, didChange input: UITextInput?) {}
  func selectionDidChange(_ input: UITextInput?) {
    if let input, let range = input.selectedTextRange,
      let last = input.selectionRects(for: range).last {
      ends.append(last.rect.midY)
    }
  }
}

@MainActor
func checkSelectionGroup() {
  let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 240, height: 160))
  let scene = Snapshot()
  let host = SessionView(frame: window.bounds)
  host.snapshot = scene
  window.addSubview(host)
  let owner = UIView(frame: host.bounds)
  host.views[1] = owner
  host.addSubview(owner)
  for (id, tier): (UInt32, SceneTier) in [(1, .view), (3, .nothing), (6, .nothing)] {
    let row: ExactSceneTextSelection? = scene.row(id, .textselection)
    let node = scene.node(id)!
    let actual = node.tier { table in
      guard table == .textselection, var value = row else { return table.raisesTier(nil) }
      return withUnsafePointer(to: &value) { table.raisesTier($0) }
    }
    guard actual == tier else { print("wrong selection tier \(id)"); exit(8) }
  }
  for (index, pair) in [(2, "Body"), (4, "Caption"), (5, "Conclusion")].enumerated() {
    let label = UILabel(frame: CGRect(x: 0, y: index * 40, width: 200, height: 32))
    label.text = pair.1
    host.views[UInt32(pair.0)] = label
    owner.addSubview(label)
  }
  applyTextSelection(host, 1, owner, true)
  guard let view = owner.subviews.first(where: { $0 is UITextInput }),
    let input = view as? UITextInput,
    let touch = view.interactions.compactMap({ $0 as? UITextInteraction }).first,
    touch.delegate?.interactionShouldBegin?(touch, at: CGPoint(x: 10, y: 10)) == true,
    !view.point(inside: CGPoint(x: 10, y: 50), with: nil),
    let range = input.textRange(from: input.beginningOfDocument, to: input.endOfDocument),
    input.text(in: range) == "Body\n\nConclusion"
  else { print("wrong selection document"); exit(9) }
  let updates = SelectionUpdates()
  input.inputDelegate = updates
  guard let end = input.position(from: range.start, offset: 4) else { exit(10) }
  for idleRefresh in [false, true] {
    updates.ends.removeAll()
    input.selectedTextRange = input.textRange(from: range.start, to: end)
    scene.mounted = false
    host.views[4]!.removeFromSuperview()
    host.views[5]!.frame.origin.y -= 40
    refreshTextSelection(host)
    guard updates.ends.isEmpty else { print("unselected paragraph triggered an update"); exit(10) }
    input.selectedTextRange = range
    guard let before = input.selectionRects(for: range).last?.rect.midY else { exit(10) }
    if idleRefresh { refreshTextSelection(host) }
    guard updates.ends.isEmpty else { print("idle refresh triggered an update"); exit(10) }
    scene.mounted = true
    owner.addSubview(host.views[4]!)
    host.views[5]!.frame.origin.y += 40
    refreshTextSelection(host)
    refreshTextSelection(host)
    guard let kept = input.selectedTextRange, input.text(in: kept) == "Body\n\nConclusion",
      updates.ends.count == 1, abs(updates.ends[0] - before - 40) < 0.01
    else { print("stale selection after remount \(updates.ends)"); exit(10) }
  }
  scene.mounted = false
  host.views.removeValue(forKey: 4)?.removeFromSuperview()
  host.views[5]!.frame.origin.y -= 40
  refreshTextSelection(host)
  guard updates.ends.count == 2, abs(updates.ends[0] - updates.ends[1] - 40) < 0.01
  else { print("stale selection after unmount \(updates.ends)"); exit(10) }
  retireTextSelection(host, owner)
  guard view.superview == nil else { exit(11) }
  withExtendedLifetime(window) {}
}

@main
@MainActor
struct SelectionCheck {
  static func main() {
    let font = UIFont.monospacedSystemFont(ofSize: 15, weight: .regular)
    let paragraph = NSMutableParagraphStyle()
    paragraph.minimumLineHeight = 24
    paragraph.maximumLineHeight = 24
    let text = NSAttributedString(string: "Hi\nBuilding the project\nReady", attributes: [
      .font: font, .paragraphStyle: paragraph, .baselineOffset: 24 + font.descender - 17,
    ])
    let label = UILabel(frame: CGRect(x: 0, y: 0, width: 310, height: 72))
    label.numberOfLines = 0
    label.attributedText = text
    let layout = SelectionLayout(label, text)
    let all = NSRange(location: 0, length: text.length)
    let rows = layout.rectangles(all)
    let word = layout.rectangles(NSRange(location: 0, length: 2))
    guard rows.count == 3, word.count == 1, rows[0] == word[0], rows[0].width < 40,
      rows.allSatisfy({ abs($0.height - (font.ascender - font.descender)) < 0.1 }),
      abs(rows[0].minY + font.ascender - 17) < 0.35
    else { print("bad selection bounds \(rows)"); exit(2) }
    let visible = CGRect(x: 0, y: 48, width: 310, height: 24)
    guard layout.rectangles(all, firstIn: visible) == [rows[2]] else { exit(3) }
    let emoji = NSAttributedString(string: "👩‍💻", attributes: [.font: font])
    label.attributedText = emoji
    let other = SelectionLayout(label, emoji)
    guard let box = other.rectangles(NSRange(location: 0, length: emoji.length)).first else { exit(4) }
    for x in stride(from: box.minX, through: box.maxX, by: 0.5) {
      let offset = other.index(CGPoint(x: x, y: box.midY))
      guard offset == 0 || offset == emoji.length else { exit(5) }
    }
    let path = NSAttributedString(string: "Output abc/def/ghi", attributes: [.font: font])
    let custom = PathLabel(frame: CGRect(x: 0, y: 0, width: 125, height: 120))
    custom.numberOfLines = 0
    custom.lineBreakMode = .byWordWrapping
    custom.attributedText = path
    let wrapped = SelectionLayout(custom, path)
    let lines = wrapped.rectangles(NSRange(location: 0, length: path.length))
    guard lines.count == 2, lines[0].width < lines[1].width,
      wrapped.index(CGPoint(x: lines[1].minX + 0.1, y: lines[1].midY)) == 7,
      wrapped.storage.string == path.string
    else { print("bad custom break"); exit(6) }
    let code = NSAttributedString(string: "abc-1234-5678👩‍💻", attributes: [.font: font])
    let hinted = TypographyLabel(frame: CGRect(x: 0, y: 0, width: 99, height: 78))
    hinted.numberOfLines = 0
    hinted.attributedText = code
    let trace = SelectionLayout(hinted, code)
    let number = NSRange(location: 9, length: 4)
    let digits = trace.rectangles(number)
    guard let box = digits.first, digits.count == 1, abs(box.minX - 6) < 1,
      abs(trace.caret(9).minX - box.minX) < 1,
      trace.index(CGPoint(x: box.minX + 0.2, y: box.midY)) == 9,
      trace.index(CGPoint(x: box.maxX - 0.2, y: box.midY)) == 13,
      trace.direction(9) == .leftToRight,
      trace.caret(code.length).minX > box.maxX,
      hinted.attributedText?.string == code.string
    else { print("bad projected selection \(digits)"); exit(7) }
    checkSelectionGroup()
    print("SELECTION_BOUNDS_PASSED")
  }
}
"#).unwrap();
    let compile = |layout: &Path, input: &Path| {
        compile_swift(&[&header, &scene, input, layout, &harness], &bin);
    };
    compile(&source, &interaction);
    let sim = Simulator::fresh_named("selection-bounds").expect("owned simulator");
    let run = || simctl(&["spawn", &sim.id, bin.to_str().unwrap()]);
    assert!(run().unwrap().contains("SELECTION_BOUNDS_PASSED"));

    let input = fs::read_to_string(&interaction).unwrap();
    let stale = input.replace(" || geometryChanged", "");
    assert_ne!(input, stale);
    let original = tmp.path().join("Stale.swift");
    fs::write(&original, stale).unwrap();
    compile(&source, &original);
    let error = run()
        .expect_err("the highlight must follow a moved paragraph")
        .to_string();
    assert!(error.contains("stale selection after remount"), "{error}");

    let layout = fs::read_to_string(&source).unwrap();
    let unclipped = layout.replace("rect.intersection(used)", "rect");
    assert_ne!(layout, unclipped);
    let seeded = tmp.path().join("Unclipped.swift");
    fs::write(&seeded, unclipped).unwrap();
    compile(&seeded, &interaction);
    let error = run()
        .expect_err("the newline extends beyond the ink")
        .to_string();
    assert!(error.contains("bad selection bounds"), "{error}");

    let native = layout.replace("layout.delegate = label as? NSLayoutManagerDelegate", "");
    assert_ne!(layout, native);
    fs::write(&seeded, native).unwrap();
    compile(&seeded, &interaction);
    let error = run()
        .expect_err("a slash produces a premature word break")
        .to_string();
    assert!(error.contains("bad custom break"), "{error}");

    for (correct, wrong) in [
        ("forCharacterRange: mapped", "forCharacterRange: range"),
        (
            "return source(fraction > 0.5 ? NSMaxRange(cluster) : cluster.location)",
            "return fraction > 0.5 ? NSMaxRange(cluster) : cluster.location",
        ),
    ] {
        let shifted = layout.replace(correct, wrong);
        assert_ne!(layout, shifted);
        fs::write(&seeded, shifted).unwrap();
        compile(&seeded, &interaction);
        let error = run()
            .expect_err("a hint displaced the selection")
            .to_string();
        assert!(error.contains("bad projected selection"), "{error}");
    }
}
