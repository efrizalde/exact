#![cfg(target_os = "macos")]

//! Automated iOS Simulator regression tests for recycled UILabel attributedText / typography state
//! (`apple/swift/RowRecycle.swift`, `apple/swift/Typography.swift`, `apple/swift/TextStyle.swift`,
//! `apple/swift/Button.swift`, and `apple/swift/Href.swift`).
//!
//! Runs inside the `text_styles` simulator-qualified unit (`--ignored`) on an owned simulator via
//! bounded `simctl` invocations and verifies that:
//! 1. `poolRemovedView` -> `takePooledView` clears `attributedText`, `text`, `applied`,
//!    `layer.cornerRadius`, and `layer.masksToBounds`, so reusing a pooled label for plain text
//!    drops any prior `NSParagraphStyle` lineHeight/baselineOffset. Pooled labels return to
//!    the default colour. Paired labels take the incoming colour without redundant writes.
//! 2. `detachRecycledViews` (row recycling) resets attributed text, typography cache, and rounded
//!    layer clipping while preserving `inSelfDrawingControl` for a mounted button child label AND
//!    preserving `TypographyLabel.hadTracking` so `needsTypographyDraw` keeps view identity on
//!    post-recycle `update` (LLP 1251.000).
//! 3. Direct attributed -> plain transitions on `PlainTypographyLabel` and `TypographyLabel`
//!    (including same alignment/mode, changed alignment only, changed lineBreakMode only, and
//!    attributed -> attributed alignment/mode updates followed by pooling) never poison UILabel's
//!    internal default `NSParagraphStyle`.
//! 4. `SceneButton` and `LinkTextControl` attributed -> plain transitions and button recycling
//!    drop stale `NSAttributedString` lineHeight/baselineOffset/underline.
//! 5. Paired W1 negative controls (omitting `resetRecycledLabel`, omitting `attributedText = nil`
//!    separately for `PlainTypographyLabel` and `TypographyLabel`, reading before clearing,
//!    omitting `clearAttributedForTypography` before `textAlignment`, and omitting
//!    `clearAttributedWithoutKernScan` before `lineBreakMode`) MUST each fail independently.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use exact_apple_tool::simulator::{simctl, Simulator};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

fn compile_swift(files: &[&Path], defines: &[&str], out_bin: &Path) {
    let sdk = String::from_utf8(
        Command::new("xcrun")
            .args(["--sdk", "iphonesimulator", "--show-sdk-path"])
            .output()
            .expect("xcrun sdk")
            .stdout,
    )
    .unwrap()
    .trim()
    .to_owned();
    let triple = if cfg!(target_arch = "aarch64") {
        "arm64-apple-ios16.0-simulator"
    } else {
        "x86_64-apple-ios16.0-simulator"
    };
    let mut args = vec![
        "swiftc".to_owned(),
        "-parse-as-library".to_owned(),
        "-sdk".to_owned(),
        sdk,
        "-target".to_owned(),
        triple.to_owned(),
        "-swift-version".to_owned(),
        "5".to_owned(),
    ];
    for def in defines {
        args.push("-D".to_owned());
        args.push((*def).to_owned());
    }
    for f in files {
        args.push(f.to_str().unwrap().to_owned());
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

const RECYCLED_LABEL_HARNESS: &str = r##"
import Foundation
import UIKit

enum SceneKernelDirection: UInt32 { case ltr = 0, rtl = 1 }
enum SceneKernelHyphens: UInt32 { case none, manual, auto }
enum SceneKernelWhiteSpace: UInt32 { case normal = 0, pre = 1, nowrap = 2, prewrap = 3, preline = 4 }
enum SceneKernelTextOverflow: UInt32 { case clip = 0, ellipsis = 1 }
enum SceneKernelFontStyle: UInt32 { case normal = 0, italic = 1 }
enum SceneKernelFontVariantNumeric: UInt32 { case normal = 0, tabularnums = 1 }
enum SceneKind: UInt32 { case box = 1, text = 2, button = 3, field = 4, select = 5 }
enum SceneTable: UInt32 { case textcolour = 1, slop = 2, href = 3, textstyle = 4, fieldinsets = 5, material = 6 }
struct ExactSceneMaterial { var button_style: UInt32 }
@MainActor
func usesButtonMaterialStyle(_ session: SessionView, _ id: UInt32) -> Bool {
  (session.snapshot?.row(id, .material) as ExactSceneMaterial?)?.button_style ?? 0 != 0
}
struct ExactSceneFieldInsets { let top, right, bottom, left: Float }
enum SceneNativeEvent: UInt32 { case navigate = 1 }

struct ExactSceneTextStyle {
  var hyphens: UInt32 = 1
  var weight: UInt32 = 0
  var alignment: UInt32 = 0
  var line_height: Float = 0
  var line_height_set: UInt32 = 0
  var spacing: Float = 0
  var direction: UInt32 = 0
  var decoration: UInt32 = 0
  var clamp: UInt32 = 0
  var overflow: UInt32 = 0
  var whitespace: UInt32 = 0
  var slant: UInt32 = 0
  var numeric: UInt32 = 0
}

struct ExactSceneTextColour { var light: UInt32 = 0; var dark: UInt32 = 0 }
struct ExactSceneSlop { var top: Float = 0; var left: Float = 0; var bottom: Float = 0; var right: Float = 0 }
struct ExactSceneHref { var external: UInt32 = 0 }
struct NativeTarget {}

struct ExactSceneNode {
  var node: UInt32 = 0
  var generation: UInt32 = 1
  var kind: UInt32 = 2
  var tier: UInt32 = 2
  var flags: UInt32 = 0
  var children_offset: UInt32 = 0
  var children_count: UInt32 = 0
}

struct ExactSceneReplace { var from: UInt32 = 0; var node: UInt32 = 0 }
struct ExactSceneHeader { var whole: UInt32 = 0 }

final class Revision {
  var header = ExactSceneHeader()
  var nodes: [ExactSceneNode] = []
  var children: UnsafeBufferPointer<UInt32> = UnsafeBufferPointer(start: nil, count: 0)
  var replaces: [ExactSceneReplace] = []
}

final class Snapshot {
  let raw = UnsafeMutableRawPointer.allocate(byteCount: 1, alignment: 1)
  deinit { raw.deallocate() }
  var colours: [UInt32: ExactSceneTextColour] = [:]
  var texts: [UInt32: String] = [:]
  var materials: [UInt32: ExactSceneMaterial] = [:]
  var slops: [UInt32: ExactSceneSlop] = [:]
  var styles: [UInt32: ExactSceneTextStyle] = [:]
  var insets: [UInt32: ExactSceneFieldInsets] = [:]
  var subtrees: [UInt32: [UInt32]] = [:]
  var parents: [UInt32: Int64] = [:]
  var nodesMap: [UInt32: ExactSceneNode] = [:]
  func node(_ id: UInt32) -> ExactSceneNode? { nodesMap[id] }
  func node(_ id: Int64) -> ExactSceneNode? { id >= 0 ? nodesMap[UInt32(id)] : nil }
  func children(_ id: UInt32) -> [UInt32] { [] }
  func parent(_ id: UInt32) -> Int64 { parents[id] ?? -1 }
  func parent(_ id: Int64) -> Int64 { id >= 0 ? (parents[UInt32(id)] ?? -1) : -1 }
  func text(_ id: UInt32) -> String { texts[id] ?? "" }
  func font(_ id: UInt32) -> Float? { 14 }
  func subtree(_ roots: [UInt32]) -> [UInt32] {
    roots.flatMap { subtrees[$0] ?? [$0] }
  }
  func nativeTarget(_ id: UInt32) -> NativeTarget? { nil }
  func row<T>(_ id: UInt32, _ table: SceneTable) -> T? {
    if table == .textcolour { return colours[id] as? T }
    if table == .material { return materials[id] as? T }
    if table == .slop { return slops[id] as? T }
    if table == .fieldinsets { return insets[id] as? T }
    if table == .textstyle { return styles[id] as? T }
    return nil
  }
}

func exact_snapshot_side_text(_ r: UnsafeRawPointer?, _ t: UInt32, _ k: UInt64, _ n: UnsafeMutablePointer<Int>?) -> UnsafePointer<UInt8>? {
  n?.pointee = 0
  return nil
}
func stringBytes(_ read: (UnsafeMutablePointer<Int>) -> UnsafePointer<UInt8>?) -> String { "" }

func textAlignment(_ raw: UInt32) -> NSTextAlignment {
  switch raw {
  case 0: return .left
  case 1: return .center
  case 2: return .right
  default: return .natural
  }
}

func textDecoration(_ dec: UInt32) -> [NSAttributedString.Key: Any] {
  dec != 0 ? [.underlineStyle: NSUnderlineStyle.single.rawValue] : [:]
}

func drawsItsOwnText(_ view: UIView) -> Bool { view is UIButton }

typealias PlatformLabel = TypographyLabel
typealias SceneControlBase = UIControl
typealias SceneButtonBase = UIButton
final class SessionView: UIView {
  var recyclePool: AnyObject?
  var typographyCache: AnyObject?
  var snapshot: Snapshot?
  var views: [UInt32: UIView] = [:]
  var containerAccess: Set<ObjectIdentifier> = []

  func platformFont(_ id: UInt32) -> UIFont { UIFont.systemFont(ofSize: 14) }
  func packedControlColour(_ light: UInt32, _ dark: UInt32) -> UIColor { .label }
  func worked(_ name: String, _ id: UInt32) {}
  func refuse(_ msg: String) {}
  func notifyExternalHrefCompleted(_ dest: String, _ opened: Bool) {}
  func nativeInput(_ target: NativeTarget, _ event: SceneNativeEvent, value: String) {}
  func labelInk(_ ink: ExactSceneTextColour?) -> UIColor {
    guard let ink else { return .label }
    return ink.light == 1 ? .systemBlue : .systemRed
  }
  func isPoolableView(_ vt: UIView.Type) -> Bool {
    vt == PlainTypographyLabel.self
  }
  func canPoolLayer(_ layer: CALayer) -> Bool { true }
  func viewShapeFlags() -> UInt32 { 0 }
  var barOwnedReadout: UIView?
  func rowRecycleShapeFlags() -> UInt32 { 0 }
  func resetRecycledAccess(_ id: UInt32, _ view: UIView) {}
  func resetRecycledHover(_ view: UIView) {}
  func resetRecycledColourScope(_ id: UInt32, _ view: UIView) {}
  func resetRecycledGesture(_ view: UIView) {}
  func resetRecycledGlyphText(_ view: UIView) {}
  func resetRecycledImage(_ id: UInt32, _ view: UIView) {}
  func resetRecycledScroll(_ id: UInt32, _ view: UIView) {}
  func resetRecycledVector(_ id: UInt32, _ view: UIView) {}
  func resetRecycledInput(_ id: UInt32, _ view: UIView) {}
  func detachRecycledLayer(_ id: UInt32) -> CALayer? { nil }
  func adoptRecycledLayer(_ id: UInt32, _ layer: CALayer) {}
  func adoptRecycledTestIdentifier(_ id: UInt32, _ view: UIView) {}
}

@MainActor @inline(__always)
func clearAttributedForTypography(_ view: SessionView, _ label: UILabel) {
  view.clearAttributedWithoutKernScan(label)
}

@MainActor @inline(__always)
func chromeOwnsReadoutView(_ view: SessionView, _ id: UInt32, _ child: UIView) -> Bool {
  view.barOwnedReadout === child
}

@MainActor @inline(__always)
func resetRecycledLabel(_ view: SessionView, _ child: UIView) {
  view.resetRecycledTypography(child)
}

@MainActor func paragraphOwner(_ host: SessionView, _ id: UInt32) -> Bool {
  host.snapshot?.subtrees[id] != nil
}

final class RecycleProbeLabel: PlainTypographyLabel {
  var colourWrites = 0
  override var textColor: UIColor! {
    didSet { colourWrites += 1 }
  }
  var reads = 0
  override var attributedText: NSAttributedString? {
    get {
      reads += 1
      return super.attributedText
    }
    set { super.attributedText = newValue }
  }
}

@main
@MainActor
struct RecycledLabelMain {
  static func check(_ cond: Bool, _ msg: String) {
    if !cond {
      fputs("FAIL: \(msg)\n", stderr)
      exit(2)
    }
  }

  static func checkNoStaleAttributes(_ label: UILabel, context: String) {
    let attrs = label.attributedText?.attributes(at: 0, effectiveRange: nil) ?? [:]
    let para = attrs[.paragraphStyle] as? NSParagraphStyle
    let minLH = para?.minimumLineHeight ?? 0
    let maxLH = para?.maximumLineHeight ?? 0
    check((para?.hyphenationFactor ?? 0) == 0, "\(context): stale automatic hyphenation")
    let baseline = (attrs[.baselineOffset] as? NSNumber)?.doubleValue ?? 0
    let kern = (attrs[.kern] as? NSNumber)?.doubleValue ?? 0
    let ul = (attrs[.underlineStyle] as? NSNumber)?.intValue ?? 0
    check(
      minLH == 0 && maxLH == 0,
      "\(context): stale NSParagraphStyle lineHeight retained (min=\(minLH), max=\(maxLH))"
    )
    check(abs(baseline) < 0.001, "\(context): stale baselineOffset retained (\(baseline))")
    check(abs(kern) < 0.001, "\(context): stale kern retained (\(kern))")
    check(ul == 0, "\(context): stale underlineStyle retained (\(ul))")
  }

  static func renderedAlphaSum(_ view: UIView) -> Int {
    let fmt = UIGraphicsImageRendererFormat()
    fmt.scale = 1
    let img = UIGraphicsImageRenderer(size: view.bounds.size, format: fmt).image { ctx in
      view.layer.render(in: ctx.cgContext)
    }
    guard let cg = img.cgImage, let data = cg.dataProvider?.data,
      let ptr = CFDataGetBytePtr(data)
    else { return 0 }
    let count = CFDataGetLength(data)
    var total = 0
    var i = 3
    while i < count {
      total += Int(ptr[i])
      i += 4
    }
    return total
  }

  static func main() {
    let onlyCase = CommandLine.arguments.first(where: { $0.hasPrefix("--only=") })?
      .replacingOccurrences(of: "--only=", with: "")
    let shouldRun: (String) -> Bool = { name in onlyCase == nil || onlyCase == name }

    let host = SessionView(frame: CGRect(x: 0, y: 0, width: 320, height: 480))
    let snap = Snapshot()
    host.snapshot = snap
    let font = UIFont.systemFont(ofSize: 14)

    // Node 1: explicit line-height 36pt, left-aligned, 1-line ellipsis clamp.
    snap.styles[1] = ExactSceneTextStyle(
      alignment: 1, line_height: 36, line_height_set: 1, clamp: 1, overflow: 1)
    snap.texts[1] = "Tall Heading"
    // Node 2: plain text, centered, unwrapped (changes BOTH textAlignment and lineBreakMode).
    snap.styles[2] = ExactSceneTextStyle(alignment: 2)
    snap.texts[2] = "Compact Label"
    // Node 3: tracked text with spacing=2.0 + line-height=32pt.
    snap.styles[3] = ExactSceneTextStyle(line_height: 32, line_height_set: 1, spacing: 2.0)
    snap.texts[3] = "Tracked Heading"
    // Node 4: attributed text with alignment=center (changes alignment without changing line-height).
    snap.styles[4] = ExactSceneTextStyle(
      hyphens: SceneKernelHyphens.auto.rawValue, alignment: 2, line_height: 36, line_height_set: 1, clamp: 1, overflow: 1)
    snap.texts[4] = "Centered Tall"
    // Node 5: plain text with default alignment & word-wrap.
    snap.styles[5] = ExactSceneTextStyle()
    snap.texts[5] = "Plain Default"
    // Node 6: underlined tall style for button/link tests.
    snap.styles[6] = ExactSceneTextStyle(
      alignment: 1, line_height: 36, line_height_set: 1, decoration: 1)
    snap.texts[6] = "Styled Action"
    // Node 7: explicit line-height 36pt with default alignment & word-wrap (same align & mode as Node 5).
    snap.styles[7] = ExactSceneTextStyle(line_height: 36, line_height_set: 1)
    snap.texts[7] = "Default Tall"
    // Node 8: explicit line-height 36pt, default alignment, 1-line ellipsis clamp (same align as Node 5, different lineBreakMode).
    snap.styles[8] = ExactSceneTextStyle(
      line_height: 36, line_height_set: 1, clamp: 1, overflow: 1)
    snap.texts[8] = "Clamped Default Tall"

    if shouldRun("ink") {
      let label = RecycleProbeLabel()
      label.textColor = .systemBlue
      host.views[100] = label
      func reuse(_ id: UInt32, _ expected: UIColor, _ writes: Int) {
        label.colourWrites = 0
        let detached = host.detachRecycledViews([(old: id - 1, new: id)])
        host.adoptRecycledViews(detached)
        check(host.views[id] === label, "expected the paired label")
        check(label.textColor == expected, "wrong recycled colour at \(id)")
        check(label.colourWrites == writes, "unexpected colour writes at \(id)")
      }
      snap.colours[101] = ExactSceneTextColour(light: 1)
      reuse(101, .systemBlue, 0)
      snap.colours[102] = ExactSceneTextColour(light: 2)
      reuse(102, .systemRed, 1)
      reuse(103, .label, 1)
      snap.colours[104] = ExactSceneTextColour(light: 1)
      snap.subtrees[104] = [105]
      reuse(104, .label, 0)
      let pooled = PlainTypographyLabel()
      pooled.textColor = .systemBlue
      check(host.poolRemovedView(100, pooled), "expected a poolable label")
      check(pooled.textColor == .label, "pooled label must lose its colour")
    }

    if shouldRun("reset") {
      let label = RecycleProbeLabel()
      host.applyLabel(label, 5)
      label.reads = 0
      host.resetRecycledTypography(label)
      check(label.reads == 0, "recycling must not request an attributed copy of plain text")
      check(label.text == nil && label.attributedText == nil, "recycled text must be empty")
      host.applyLabel(label, 5)
      check(label.text == "Plain Default", "same title must be restored after recycling")
    }

    // --- Case 1: PlainTypographyLabel attributed -> attributed(align change) -> pool -> plain ---
    if shouldRun("pool") {
      let plain = PlainTypographyLabel(frame: CGRect(x: 0, y: 0, width: 200, height: 18))
      plain.font = font
      plain.layer.cornerRadius = 9
      plain.layer.masksToBounds = true
      host.addSubview(plain)
      host.applyLabel(plain, 1)
      let tallPara = plain.attributedText?.attribute(.paragraphStyle, at: 0, effectiveRange: nil)
        as? NSParagraphStyle
      check((tallPara?.maximumLineHeight ?? 0) == 36, "setup must apply 36pt line-height")
      // Change alignment while attributed (poisons _defaultAttributes unless cleared before textAlignment write).
      host.applyLabel(plain, 4)

      let pooledOk = host.poolRemovedView(4, plain)
      check(pooledOk, "PlainTypographyLabel must enter recycle pool")
      check(plain.layer.cornerRadius == 0, "poolRemovedView must clear label cornerRadius")
      check(!plain.layer.masksToBounds, "poolRemovedView must clear label masksToBounds")
      check(plain.attributedText == nil, "poolRemovedView must clear attributedText")
      check(plain.text == nil, "poolRemovedView must clear text")

      guard let reused = host.takePooledView(PlainTypographyLabel.self) as? PlainTypographyLabel else {
        check(false, "expected pooled PlainTypographyLabel")
        return
      }
      check(reused === plain, "takePooledView should return the pooled instance")
      host.applyLabel(reused, 5)
      check(reused.text == "Plain Default", "reused plain label must show new text")
      checkNoStaleAttributes(reused, context: "pooled PlainTypographyLabel")
    }

    // --- Case 2: Same-alignment, lineBreakMode-only change (Node 8 -> Node 5) ---
    if shouldRun("mode_only") {
      let label = PlainTypographyLabel(frame: CGRect(x: 0, y: 0, width: 200, height: 18))
      label.font = font
      host.applyLabel(label, 8)
      check(label.lineBreakMode == .byTruncatingTail, "setup must set ellipsis lineBreakMode")
      // Node 5 has identical alignment (.natural) and changes ONLY lineBreakMode (.byTruncatingTail -> .byWordWrapping).
      host.applyLabel(label, 5)
      check(label.text == "Plain Default", "mode-only transition must update text")
      check(label.lineBreakMode == .byWordWrapping, "mode-only transition must update lineBreakMode")
      checkNoStaleAttributes(label, context: "mode-only PlainTypographyLabel attributed->plain")
    }

    // --- Case 3: Direct attributed -> plain transition on PlainTypographyLabel (same align/mode & changed) ---
    if shouldRun("direct_plain") {
      let sameModePlain = PlainTypographyLabel(frame: CGRect(x: 0, y: 0, width: 200, height: 18))
      sameModePlain.font = font
      host.applyLabel(sameModePlain, 7)
      host.applyLabel(sameModePlain, 5)
      check(sameModePlain.text == "Plain Default", "same-mode plain transition must update text")
      checkNoStaleAttributes(sameModePlain, context: "direct PlainTypographyLabel same-mode attributed->plain")

      let directPlain = PlainTypographyLabel(frame: CGRect(x: 0, y: 0, width: 200, height: 18))
      directPlain.font = font
      host.applyLabel(directPlain, 1)
      host.applyLabel(directPlain, 2)
      check(directPlain.text == "Compact Label", "direct plain transition must update text")
      check(directPlain.textAlignment == .center, "direct plain transition must apply new alignment")
      check(directPlain.lineBreakMode == .byWordWrapping, "direct plain transition must apply new lineBreakMode")
      checkNoStaleAttributes(directPlain, context: "direct PlainTypographyLabel attributed->plain")
    }

    // --- Case 4: Direct attributed -> plain transition on TypographyLabel ---
    if shouldRun("direct_typo") {
      let sameModeTypo = TypographyLabel(frame: CGRect(x: 0, y: 0, width: 200, height: 18))
      sameModeTypo.font = font
      host.applyLabel(sameModeTypo, 7)
      check(sameModeTypo.lineHeight == 36, "direct TypographyLabel setup must have 36pt lineHeight")
      host.applyLabel(sameModeTypo, 5)
      check(sameModeTypo.text == "Plain Default", "direct TypographyLabel transition must update text")
      checkNoStaleAttributes(sameModeTypo, context: "direct TypographyLabel same-mode attributed->plain")

      let directTypo = TypographyLabel(frame: CGRect(x: 0, y: 0, width: 200, height: 18))
      directTypo.font = font
      host.applyLabel(directTypo, 1)
      host.applyLabel(directTypo, 2)
      check(directTypo.text == "Compact Label", "direct TypographyLabel align/clamp transition must update text")
      checkNoStaleAttributes(directTypo, context: "direct TypographyLabel attributed->plain")
    }

    // --- Case 5: Row-recycled TypographyLabel preserves identity across tracked -> untracked AND button suppression ---
    if shouldRun("row_recycle_identity") {
      // Standalone tracked TypographyLabel recycled for untracked plain text must remain eligible
      // in needsTypographyDraw (preserving view identity in SessionView.update) while dropping
      // all stale attributedText lineHeight/baselineOffset/kern.
      let standalone = TypographyLabel(frame: CGRect(x: 0, y: 0, width: 200, height: 18))
      standalone.font = font
      host.views[20] = standalone
      host.applyLabel(standalone, 3)
      let detachedStandalone = host.detachRecycledViews([(old: 20, new: 21)])
      check(standalone.attributedText == nil && standalone.text == nil, "detachRecycledViews must clear TypographyLabel text")
      host.adoptRecycledViews(detachedStandalone)
      snap.styles[21] = ExactSceneTextStyle()
      snap.texts[21] = "Untracked Replacement"
      // Mirrors ApplierApply.swift:804-810 class selection: needsTypographyDraw keeps TypographyLabel identity.
      let chosenType: UIView.Type = host.needsTypographyDraw(21) ? TypographyLabel.self : PlainTypographyLabel.self
      check(
        Swift.type(of: standalone) == chosenType,
        "adopted TypographyLabel must keep view identity on post-recycle update when changing tracked -> untracked"
      )
      host.applyLabel(standalone, 21)
      check(standalone.text == "Untracked Replacement", "recycled standalone TypographyLabel must apply new text")
      checkNoStaleAttributes(standalone, context: "row-recycled standalone TypographyLabel")

      // Paired TypographyLabel mounted inside SceneButton must preserve self-drawing suppression.
      let btn = SceneButton(type: .system)
      btn.frame = CGRect(x: 0, y: 0, width: 160, height: 40)
      let child = TypographyLabel(frame: CGRect(x: 0, y: 0, width: 160, height: 20))
      child.font = font
      child.textColor = .black
      child.layer.cornerRadius = 8
      child.layer.masksToBounds = true
      btn.addSubview(child)
      host.views[30] = btn
      host.views[31] = child
      host.applyLabel(child, 3)
      check(renderedAlphaSum(child) == 0, "button child TypographyLabel must suppress drawing before recycle")

      let detached = host.detachRecycledViews([(old: 30, new: 40), (old: 31, new: 41)])
      host.adoptRecycledViews(detached)
      check(child.superview === btn, "paired row recycle keeps child mounted in button")
      check(child.layer.cornerRadius == 0 && !child.layer.masksToBounds, "row recycle must reset label cornerRadius and masksToBounds")
      snap.styles[41] = ExactSceneTextStyle()
      snap.texts[41] = "Button Text"
      host.applyLabel(child, 41)
      checkNoStaleAttributes(child, context: "row-recycled button TypographyLabel")
      check(
        renderedAlphaSum(child) == 0,
        "mounted button child TypographyLabel must remain suppressed after row recycle (no double draw)"
      )
    }

    // --- Case 6: SceneButton titleLabel and LinkTextControl.label attributed -> plain ---
    if shouldRun("button_and_link") {
      let btn = SceneButton(type: .system)
      btn.frame = CGRect(x: 0, y: 0, width: 160, height: 40)
      host.views[50] = btn
      snap.subtrees[50] = [50, 6]
      host.buttonFace(50)
      if let tl = btn.titleLabel {
        let p = tl.attributedText?.attribute(.paragraphStyle, at: 0, effectiveRange: nil) as? NSParagraphStyle
        check((p?.maximumLineHeight ?? 0) == 36, "button setup must style titleLabel with 36pt lineHeight")
      }
      host.resetRecycledButton(btn)
      snap.subtrees[50] = [50, 51]
      snap.texts[51] = "Plain Button"
      host.buttonFace(50)
      if let tl = btn.titleLabel {
        check(tl.text == "Plain Button", "reused SceneButton must display new plain title, got \(tl.text ?? "nil")")
        checkNoStaleAttributes(tl, context: "recycled SceneButton.titleLabel")
      }

      do {
        var face = UIButton.Configuration.filled()
        if #available(iOS 26.0, *) { face = .prominentGlass() }
        face.title = "Plain Button"
        btn.tintColor = .systemIndigo
        btn.configuration = face
        btn.layoutIfNeeded()
        let title = btn.titleLabel!.attributedText
        let ink = btn.titleLabel!.textColor
        host.buttonFace(50)
        check(btn.titleLabel!.attributedText == title && btn.titleLabel!.textColor == ink,
              "a plain title write replaced the configured button label")
        face.title = "Next"
        btn.configuration = face
        btn.layoutIfNeeded()
        check(btn.titleLabel?.text == "Next", "a configuration change kept the old caption")
        host.resetRecycledButton(btn)
        check(btn.configuration == nil, "recycling kept a configured face")
        host.buttonFace(50)
        check(btn.titleLabel?.text == "Plain Button", "a plain button kept the configured title")
      }
      do {
        btn.setTitle(nil, for: .normal)
        snap.materials[50] = ExactSceneMaterial(button_style: 1)
        snap.slops[50] = ExactSceneSlop(top: 4, left: 6, bottom: 4, right: 6)
        host.buttonFace(50)
        check(
          btn.title(for: .normal) == nil,
          "legacy title writes must leave material buttons alone before configuration install"
        )
        check(
          btn.slop == UIEdgeInsets(top: -4, left: -6, bottom: -4, right: -6),
          "configured buttons must still update hit slop"
        )
        snap.materials.removeValue(forKey: 50)
        snap.slops.removeValue(forKey: 50)
      }

      let link = LinkTextControl(frame: CGRect(x: 0, y: 0, width: 160, height: 24))
      host.views[60] = link
      snap.styles[60] = snap.styles[6]
      snap.texts[60] = "Styled Link"
      host.hrefFace(60)
      let lp = link.label.attributedText?.attribute(.paragraphStyle, at: 0, effectiveRange: nil) as? NSParagraphStyle
      check((lp?.maximumLineHeight ?? 0) == 36, "link setup must apply 36pt lineHeight")
      snap.styles[60] = ExactSceneTextStyle()
      snap.texts[60] = "Plain Link"
      host.hrefFace(60)
      check(link.label.text == "Plain Link", "LinkTextControl must display new plain text")
      checkNoStaleAttributes(link.label, context: "LinkTextControl.label attributed->plain")
    }

    if shouldRun("insets") {
      let frame = CGRect(x: 0, y: 0, width: 220, height: 64)
      let format = UIGraphicsImageRendererFormat()
      format.scale = 1
      let renderer = UIGraphicsImageRenderer(size: frame.size, format: format)
      func ink(_ view: UILabel, at origin: CGPoint = .zero) -> CGRect {
        let image = renderer.image { ctx in
          ctx.cgContext.translateBy(x: origin.x, y: origin.y)
          view.layer.render(in: ctx.cgContext)
        }.cgImage!
        let data = image.dataProvider!.data!
        let pixels = CFDataGetBytePtr(data)!
        var rect = CGRect.null
        for y in 0..<image.height {
          for x in 0..<image.width where pixels[y * image.bytesPerRow + x * 4 + 3] > 100 {
            rect = rect.union(CGRect(x: x, y: y, width: 1, height: 1))
          }
        }
        return rect
      }
      for id: UInt32 in [5, 3] {
        let label = TypographyLabel(frame: frame)
        let control = TypographyLabel(frame: frame)
        host.applyLabel(control, id)
        let plain = ink(control)
        check(!plain.isNull, "control must draw text")
        snap.insets[id] = ExactSceneFieldInsets(top: 12, right: 8, bottom: 0, left: 24)
        check(host.needsTypographyDraw(id), "insets must select a drawing label")
        host.applyLabel(label, id)
        let box = frame.inset(by: UIEdgeInsets(top: 12, left: 24, bottom: 0, right: 8))
        control.frame = box
        let padded = ink(control, at: box.origin)
        check(padded != plain && ink(label) == padded, "text must draw in its content box, got \(ink(label)) versus \(padded)")
        snap.insets[id] = nil
        host.applyLabel(label, id)
        check(ink(label) == plain, "a cached label must drop its previous insets")
      }
    }

    if shouldRun("readout_recycle") {
      // Two equal-shape old/new pairs where one old label is bar-owned.
      // Only the non-bar pair may enter the recycle plan; releasing bar ownership admits both.
      let barLabel = UILabel()
      let plainLabel = UILabel()
      host.views[90] = barLabel
      host.views[91] = plainLabel
      host.barOwnedReadout = barLabel
      snap.nodesMap[90] = ExactSceneNode(node: 90, generation: 1, kind: 2, tier: 2)
      snap.nodesMap[91] = ExactSceneNode(node: 91, generation: 1, kind: 2, tier: 2)
      let rev = Revision()
      rev.header = ExactSceneHeader(whole: 0)
      rev.nodes = [
        ExactSceneNode(node: 92, generation: 2, kind: 2, tier: 2),
        ExactSceneNode(node: 93, generation: 2, kind: 2, tier: 2),
      ]
      rev.replaces = [
        ExactSceneReplace(from: 90, node: 92),
        ExactSceneReplace(from: 91, node: 93),
      ]
      let plan = host.prepareRowRecycle(snap, rev, [90, 91])
      check(
        plan.count == 1 && plan[0].old == 91 && plan[0].new == 93,
        "bar-owned readout must be excluded from paired row recycle plan (got \(plan))")
      let detached = host.detachRecycledViews(plan)
      check(
        detached.count == 1 && host.views[90] === barLabel,
        "detaching recycled rows must leave bar-owned readout view untouched")
      host.views[91] = plainLabel
      host.barOwnedReadout = nil
      let openPlan = host.prepareRowRecycle(snap, rev, [90, 91])
      check(
        openPlan.count == 2,
        "releasing bar ownership must allow both equal-shape pairs to recycle")
    }

    print("RECYCLED_LABEL_PASSED")
    exit(0)
  }
}
"##;

#[test]
#[ignore = "creates and deletes its own simulator; verifies recycled UILabel attributedText resets and W1 seeds"]
fn recycled_and_transitioned_labels_clear_stale_attributed_text_with_w1_seeds() {
    let swift_dir = repo_root().join("apple/swift");
    let recycle_src = fs::read_to_string(swift_dir.join("RowRecycle.swift")).unwrap();
    let typo_src = fs::read_to_string(swift_dir.join("Typography.swift")).unwrap();
    let text_style_src = fs::read_to_string(swift_dir.join("TextStyle.swift")).unwrap();
    let button_src = format!(
        "{}\n{}",
        fs::read_to_string(swift_dir.join("ButtonCaption.swift")).unwrap(),
        fs::read_to_string(swift_dir.join("Button.swift")).unwrap()
    );
    let href_src = fs::read_to_string(swift_dir.join("Href.swift")).unwrap();

    let tmp = tempfile::tempdir().unwrap();
    let recycle_path = tmp.path().join("RowRecycle.swift");
    let typo_path = tmp.path().join("Typography.swift");
    let text_style_path = tmp.path().join("TextStyle.swift");
    let button_path = tmp.path().join("Button.swift");
    let href_path = tmp.path().join("Href.swift");
    let harness_path = tmp.path().join("Harness.swift");
    let bin = tmp.path().join("recycled_label");
    let defines = [
        "TYPOGRAPHY",
        "TEXT_STYLES",
        "BUTTON",
        "NATIVE_HINTS",
        "APPEARANCE",
    ];

    fs::write(&recycle_path, &recycle_src).unwrap();
    fs::write(&typo_path, &typo_src).unwrap();
    fs::write(&text_style_path, &text_style_src).unwrap();
    fs::write(&button_path, &button_src).unwrap();
    fs::write(&href_path, &href_src).unwrap();
    fs::write(&harness_path, RECYCLED_LABEL_HARNESS).unwrap();
    let compile_recycle = |source: &Path, out: &Path| {
        compile_swift(
            &[
                source,
                &typo_path,
                &text_style_path,
                &button_path,
                &href_path,
                &harness_path,
            ],
            &defines,
            out,
        );
    };
    compile_recycle(&recycle_path, &bin);

    // Dropping the colour comparison would rewrite the same UIKit content on every scroll.
    let colour_seed = recycle_src.replace(
        "if label.textColor != colour { label.textColor = colour }",
        "label.textColor = colour",
    );
    assert_ne!(colour_seed, recycle_src);
    let colour_path = tmp.path().join("RowRecycleColour.swift");
    let colour_bin = tmp.path().join("recycled_label_colour");
    fs::write(&colour_path, colour_seed).unwrap();
    compile_recycle(&colour_path, &colour_bin);

    // W1 seed 1: omitting `resetRecycledLabel(self, view)` in RowRecycle.swift MUST fail pool.
    let recycle_seed_src = recycle_src.replacen("    resetRecycledLabel(self, view)\n", "", 1);
    assert_ne!(recycle_seed_src, recycle_src);
    let recycle_seed_path = tmp.path().join("RowRecycleSeed.swift");
    let recycle_seed_bin = tmp.path().join("recycled_label_recycle_seed");
    fs::write(&recycle_seed_path, &recycle_seed_src).unwrap();
    compile_recycle(&recycle_seed_path, &recycle_seed_bin);

    // The two labels share a setter. Skip the reset for each class independently.
    let reset = "      if label.attributedText != nil { label.attributedText = nil }\n";
    assert_eq!(typo_src.matches(reset).count(), 1);
    let plain_seed_src = typo_src.replace(
        reset,
        "      if typo != nil && label.attributedText != nil { label.attributedText = nil }\n",
    );
    assert_ne!(plain_seed_src, typo_src);
    let plain_seed_path = tmp.path().join("TypographyPlainSeed.swift");
    let plain_seed_bin = tmp.path().join("recycled_label_plain_seed");
    fs::write(&plain_seed_path, &plain_seed_src).unwrap();
    compile_swift(
        &[
            &recycle_path,
            &plain_seed_path,
            &text_style_path,
            &button_path,
            &href_path,
            &harness_path,
        ],
        &defines,
        &plain_seed_bin,
    );

    let typo_seed_src = typo_src.replace(
        reset,
        "      if typo == nil && label.attributedText != nil { label.attributedText = nil }\n",
    );
    assert_ne!(typo_seed_src, typo_src);
    let typo_seed_path = tmp.path().join("TypographySetTextSeed.swift");
    let typo_seed_bin = tmp.path().join("recycled_label_typo_seed");
    fs::write(&typo_seed_path, &typo_seed_src).unwrap();
    compile_swift(
        &[
            &recycle_path,
            &typo_seed_path,
            &text_style_path,
            &button_path,
            &href_path,
            &harness_path,
        ],
        &defines,
        &typo_seed_bin,
    );

    // W1 seed 4: omitting `clearAttributedForTypography(self, label)` before `label.textAlignment`
    // in TextStyle.swift MUST fail pool.
    let align_seed_src =
        text_style_src.replacen("      clearAttributedForTypography(self, label)\n", "", 1);
    assert_ne!(align_seed_src, text_style_src);
    let align_seed_path = tmp.path().join("TextStyleSeed.swift");
    let align_seed_bin = tmp.path().join("recycled_label_align_seed");
    fs::write(&align_seed_path, &align_seed_src).unwrap();
    compile_swift(
        &[
            &recycle_path,
            &typo_path,
            &align_seed_path,
            &button_path,
            &href_path,
            &harness_path,
        ],
        &defines,
        &align_seed_bin,
    );

    // W1 seed 5: omitting `clearAttributedWithoutKernScan(label)` before `label.lineBreakMode`
    // in Typography.swift MUST fail mode_only (same alignment, changed lineBreakMode).
    let mode_seed_src = typo_src.replacen("      clearAttributedWithoutKernScan(label)\n", "", 1);
    assert_ne!(mode_seed_src, typo_src);
    let mode_seed_path = tmp.path().join("TypographyModeSeed.swift");
    let mode_seed_bin = tmp.path().join("recycled_label_mode_seed");
    fs::write(&mode_seed_path, &mode_seed_src).unwrap();
    compile_swift(
        &[
            &recycle_path,
            &mode_seed_path,
            &text_style_path,
            &button_path,
            &href_path,
            &harness_path,
        ],
        &defines,
        &mode_seed_bin,
    );

    let reset = "    label.attributedText = nil\n";
    assert_eq!(typo_src.matches(reset).count(), 1);
    let read_first = typo_src.replace(
        reset,
        "    if label.attributedText != nil { label.attributedText = nil }\n",
    );
    let read_path = tmp.path().join("TypographyReadFirst.swift");
    fs::write(&read_path, read_first).unwrap();
    let read_bin = tmp.path().join("recycled_label_read_first");
    compile_swift(
        &[
            &recycle_path,
            &read_path,
            &text_style_path,
            &button_path,
            &href_path,
            &harness_path,
        ],
        &defines,
        &read_bin,
    );

    let plain = button_src.replace(
        "guard button.configuration == nil && !usesButtonMaterialStyle(self, id) else { return }",
        "guard !usesButtonMaterialStyle(self, id) else { return }",
    );
    assert_ne!(plain, button_src);
    let plain_path = tmp.path().join("ButtonPlainSeed.swift");
    fs::write(&plain_path, plain).unwrap();
    let plain_bin = tmp.path().join("recycled_label_plain_title");
    compile_swift(
        &[
            &recycle_path,
            &typo_path,
            &text_style_path,
            &plain_path,
            &href_path,
            &harness_path,
        ],
        &defines,
        &plain_bin,
    );

    // W1 seed 6: omitting the material-style guard in Button.swift MUST fail button_and_link.
    let button_seed_src = button_src.replacen(
        "guard button.configuration == nil && !usesButtonMaterialStyle(self, id) else { return }",
        "guard button.configuration == nil else { return }",
        1,
    );
    assert_ne!(button_seed_src, button_src);
    let button_seed_path = tmp.path().join("ButtonSeed.swift");
    let button_seed_bin = tmp.path().join("recycled_label_button_seed");
    fs::write(&button_seed_path, &button_seed_src).unwrap();
    compile_swift(
        &[
            &recycle_path,
            &typo_path,
            &text_style_path,
            &button_seed_path,
            &href_path,
            &harness_path,
        ],
        &defines,
        &button_seed_bin,
    );

    // W1 seed 7: removing the RowRecycle.swift bar-owned readout guard MUST fail readout_recycle.
    let readout_guard_old = "!(views[old].map { chromeOwnsReadoutView(self, old, $0) } ?? false),";
    assert_eq!(recycle_src.matches(readout_guard_old).count(), 1);
    let readout_seed_src = recycle_src.replacen(readout_guard_old, "true,", 1);
    let readout_seed_path = tmp.path().join("RowRecycleReadoutSeed.swift");
    let readout_seed_bin = tmp.path().join("recycled_label_readout_seed");
    fs::write(&readout_seed_path, &readout_seed_src).unwrap();
    compile_recycle(&readout_seed_path, &readout_seed_bin);

    let sim = Simulator::fresh_named("recycled-label").expect("owned simulator");
    let run = |path: &Path, extra_args: &[&str]| -> exact_apple_tool::Result<String> {
        let mut args = vec!["spawn", &sim.id, path.to_str().unwrap()];
        args.extend_from_slice(extra_args);
        simctl(&args)
    };

    let stdout = run(&bin, &[]).expect("recycled label probe must pass");
    assert!(
        stdout.contains("RECYCLED_LABEL_PASSED"),
        "missing pass sentinel in stdout:\n{stdout}"
    );

    let colour_err = run(&colour_bin, &["--only=ink"])
        .expect_err("writing an unchanged label colour on reuse must fail")
        .to_string();
    assert!(
        colour_err.contains("unexpected colour writes at 101"),
        "unexpected colour error: {colour_err}"
    );

    let read_err = run(&read_bin, &["--only=reset"])
        .expect_err("reading attributedText before resetting plain text must fail")
        .to_string();
    assert!(
        read_err.contains("recycling must not request an attributed copy"),
        "unexpected reset error: {read_err}"
    );

    let recycle_err = run(&recycle_seed_bin, &["--only=pool"])
        .expect_err("W1 recycle seed skipping resetRecycledLabel MUST fail")
        .to_string();
    assert!(
        recycle_err.contains("poolRemovedView must clear attributedText"),
        "unexpected recycle seed error: {recycle_err}"
    );

    let plain_err = run(&plain_seed_bin, &["--only=direct_plain"])
        .expect_err("W1 PlainTypographyLabel seed skipping attributedText=nil MUST fail")
        .to_string();
    assert!(
        plain_err.contains("stale NSParagraphStyle lineHeight retained"),
        "unexpected plain seed error: {plain_err}"
    );

    let typo_err = run(&typo_seed_bin, &["--only=direct_typo"])
        .expect_err("W1 TypographyLabel seed skipping attributedText=nil MUST fail")
        .to_string();
    assert!(
        typo_err.contains("stale NSParagraphStyle lineHeight retained"),
        "unexpected typo seed error: {typo_err}"
    );

    let align_err = run(&align_seed_bin, &["--only=pool"])
        .expect_err("W1 alignment-poisoning seed MUST fail")
        .to_string();
    assert!(
        align_err.contains("stale NSParagraphStyle lineHeight retained"),
        "unexpected align seed error: {align_err}"
    );

    let plain_err = run(&plain_bin, &["--only=button_and_link"])
        .expect_err("a legacy title write must disturb the configured label")
        .to_string();
    assert!(
        plain_err.contains("replaced the configured button label"),
        "unexpected title seed error: {plain_err}"
    );

    let mode_err = run(&mode_seed_bin, &["--only=mode_only"])
        .expect_err("W1 lineBreakMode-poisoning seed MUST fail")
        .to_string();
    assert!(
        mode_err.contains("stale NSParagraphStyle lineHeight retained"),
        "unexpected mode seed error: {mode_err}"
    );

    let button_err = run(&button_seed_bin, &["--only=button_and_link"])
        .expect_err("W1 Button.swift material-style seed MUST fail")
        .to_string();
    assert!(
        button_err.contains("legacy title writes must leave material buttons alone"),
        "unexpected button seed error: {button_err}"
    );
    let readout_err = run(&readout_seed_bin, &["--only=readout_recycle"])
        .expect_err("W1 readout-recycle guard seed MUST fail")
        .to_string();
    assert!(
        readout_err.contains("bar-owned readout must be excluded from paired row recycle plan"),
        "unexpected readout recycle seed error: {readout_err}"
    );
}
