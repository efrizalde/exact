//! W1 parity and kerning-guard tests for `AsciiGlyphTable` in `TextMeasureTypography.swift`.
#![cfg(target_os = "macos")]

use std::fs;
use std::path::Path;
use std::process::Command;

const TEXT_MEASURE_TYPOGRAPHY: &str = include_str!("../swift/TextMeasureTypography.swift");

fn extract_ascii_glyph_table(source: &str) -> &str {
    let start = source
        .find("final class AsciiGlyphTable {")
        .expect("AsciiGlyphTable declaration in TextMeasureTypography.swift");
    let end = source[start..]
        .find("final class TextMeasurementResources {")
        .expect("TextMeasurementResources declaration after AsciiGlyphTable");
    &source[start..start + end]
}

const HARNESS: &str = r#"
import AppKit
import CoreText
import Foundation

typealias UIFont = NSFont

func makeTabularFont(_ size: CGFloat, weight: NSFont.Weight, italic: Bool = false) -> NSFont {
  let base = NSFont.systemFont(ofSize: size, weight: weight)
  let baseDesc =
    italic ? base.fontDescriptor.withSymbolicTraits(.italic) : base.fontDescriptor
  let feature: [NSFontDescriptor.FeatureKey: Int] = [
    .typeIdentifier: kNumberSpacingType,
    .selectorIdentifier: kMonospacedNumbersSelector,
  ]
  return NSFont(descriptor: baseDesc.addingAttributes([.featureSettings: [feature]]), size: size)!
}

func measureSlice(
  _ table: AsciiGlyphTable, _ bytes: UnsafeBufferPointer<UInt8>, start: Int, count: Int
) -> CGFloat? {
  let run = (text_offset: start, text_count: count)
  guard RUN_BOUNDS else { return nil }
  return table.size(bytes[start..<(start + count)])?.width
}

func measureFast(_ table: AsciiGlyphTable, _ text: String) -> CGFloat? {
  let bytes = Array(text.utf8)
  return bytes.withUnsafeBufferPointer { buf in
    measureSlice(table, buf, start: 0, count: buf.count)
  }
}

func fail(_ message: String) -> Never {
  fputs("FAIL: \(message)\n", stderr)
  exit(1)
}

func assertBitExact(_ label: String, _ font: NSFont, _ table: AsciiGlyphTable, _ text: String) {
  guard let fastWidth = measureFast(table, text) else {
    fail("\(label): expected fast-path hit for \"\(text)\"")
  }
  let reference = (text as NSString).size(withAttributes: [.font: font])
  if fastWidth.bitPattern != reference.width.bitPattern
    || table.height.bitPattern != reference.height.bitPattern
    || Float(ceil(fastWidth)).bitPattern != Float(ceil(reference.width)).bitPattern
    || Float(ceil(table.height)).bitPattern != Float(ceil(reference.height)).bitPattern
  {
    fail(
      "\(label): mismatch for \"\(text)\": fast=(\(fastWidth), \(table.height)) ref=(\(reference.width), \(reference.height))"
    )
  }
}

func assertRejected(_ label: String, _ table: AsciiGlyphTable, _ text: String) {
  if let fastWidth = measureFast(table, text) {
    fail("\(label): expected fast-path rejection for \"\(text)\", got \(fastWidth)")
  }
}

let alphabet = Array("0123456789.,+-:%$")

let numericSamples = [
  "0", "1", "9", "42", "100%", "-0.00", "+12.5%", "$1,234.56", "$1,234,567.89",
  "99:59", "12:34:56", "7.4", "1,000,000", "3.14159265358979",
  "111111", "888888", "0123456789.,+-:%$",
]

let kerningAndInvalidSamples = [
  "AV", "To", "Wa", "Ty", "12.34 USD", "1. 2", "1, 2", " 42", "42 ",
  "1\n2", "1\t2", "caf\u{00E9}", "",
]

for size: CGFloat in [11, 14, 17, 20, 24, 34] {
  for weight in [NSFont.Weight.regular, .medium, .semibold, .bold] {
    for italic in [false, true] {
      let tabFont = makeTabularFont(size, weight: weight, italic: italic)
      let tabTable = AsciiGlyphTable(tabFont)
      let label = "tabular(\(size), \(weight.rawValue), italic=\(italic))"
      for s in numericSamples {
        assertBitExact(label, tabFont, tabTable, s)
      }
      for s in kerningAndInvalidSamples {
        assertRejected(label, tabTable, s)
      }
    }
  }
}

// Exhaustive 17 x 17 pair sweep below and above the 20 pt optical-size boundary.
for size: CGFloat in [14, 17, 20, 24] {
  let tabFont = makeTabularFont(size, weight: .regular)
  let tabTable = AsciiGlyphTable(tabFont)
  for a in alphabet {
    for b in alphabet {
      assertBitExact("pair(\(size))", tabFont, tabTable, String([a, b]))
    }
  }
}

// Verify slice offsets and out-of-bounds rejection inside a larger arena buffer.
let tabFont17 = makeTabularFont(17, weight: .regular)
let tabTable17 = AsciiGlyphTable(tabFont17)
let arena = Array("AV $1,234.56 To".utf8)
let sliceWidth = arena.withUnsafeBufferPointer { buf in
  measureSlice(tabTable17, buf, start: 3, count: 9)
}
let expectedSlice = ("$1,234.56" as NSString).size(withAttributes: [.font: tabFont17]).width
guard let sliceWidth, sliceWidth.bitPattern == expectedSlice.bitPattern else {
  fail("slice measurement mismatch: \(String(describing: sliceWidth)) vs \(expectedSlice)")
}
let kerningSlice = arena.withUnsafeBufferPointer { buf in
  measureSlice(tabTable17, buf, start: 0, count: 2)
}
if kerningSlice != nil {
  fail("expected kerning slice \"AV\" to be rejected")
}
let oobSlice = arena.withUnsafeBufferPointer { buf in
  measureSlice(tabTable17, buf, start: 10, count: 20)
}
if oobSlice != nil {
  fail("expected out-of-bounds slice to be rejected")
}
"#;

fn run_swift_check(table_source: &str, tag: &str) -> std::process::Output {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let dir =
        std::env::temp_dir().join(format!("exact-ascii-measure-{}-{tag}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let table_file = dir.join("AsciiGlyphTable.swift");
    let main_file = dir.join("main.swift");
    let binary = dir.join("check");
    let cache = manifest.join("../target/swift-cache");
    fs::create_dir_all(&cache).unwrap();

    fs::write(
        &table_file,
        format!("import AppKit\nimport CoreText\n\n{table_source}\n"),
    )
    .unwrap();
    // The caller now validates the run before handing the table a slice.
    let (_, guard) = TEXT_MEASURE_TYPOGRAPHY
        .split_once("if simple, let run = runs.first, ")
        .expect("simple run guard");
    let (bounds, _) = guard.split_once('{').expect("simple run body");
    fs::write(&main_file, HARNESS.replace("RUN_BOUNDS", bounds.trim())).unwrap();

    let compile = Command::new("xcrun")
        .args(["swiftc", "-module-cache-path"])
        .arg(&cache)
        .arg("-o")
        .arg(&binary)
        .arg(&table_file)
        .arg(&main_file)
        .output()
        .expect("xcrun swiftc runs");
    assert!(
        compile.status.success(),
        "swiftc failed for {tag}:\n{}",
        String::from_utf8_lossy(&compile.stderr)
    );

    let result = Command::new(&binary).output().expect("test binary runs");
    let _ = fs::remove_dir_all(&dir);
    result
}

#[test]
fn ascii_fast_path_matches_nsstring_bit_exact_and_rejects_kerning() {
    // Non-tabular runs must not touch the ASCII glyph table cache (P9).
    let numeric_guard = "run.style.numeric == SceneKernelFontVariantNumeric.tabularnums.rawValue";
    assert_eq!(
        TEXT_MEASURE_TYPOGRAPHY.matches(numeric_guard).count(),
        1,
        "TextMeasureTypography.swift must gate AsciiGlyphTable on tabularnums"
    );

    let table = extract_ascii_glyph_table(TEXT_MEASURE_TYPOGRAPHY);
    let pass = run_swift_check(table, "clean");
    assert!(
        pass.status.success(),
        "clean AsciiGlyphTable check failed:\n{}",
        String::from_utf8_lossy(&pass.stderr)
    );

    // W1 seeded mutation 1: widening the alphabet to include "AV" and "To" admits kerning
    // pairs, which the test must refuse.
    let alphabet_line = r#"var chars = Array("0123456789.,+-:%$".utf16)"#;
    assert_eq!(
        table.matches(alphabet_line).count(),
        1,
        "expected unique tabular alphabet in AsciiGlyphTable"
    );
    let kerning_seed = table.replace(
        alphabet_line,
        r#"var chars = Array("0123456789.,+-:%$AVTo ".utf16)"#,
    );
    let kerning_fail = run_swift_check(&kerning_seed, "seed-kerning");
    assert!(
        !kerning_fail.status.success(),
        "seeded kerning mutation must fail the test"
    );

    // W1 seeded mutation 2: perturbing glyph advance breaks bit-exact parity with NSString.
    let advance_line = "if size.height == height { widths[Int(chars[i])] = size.width }";
    assert_eq!(
        table.matches(advance_line).count(),
        1,
        "expected unique advance assignment in AsciiGlyphTable"
    );
    let advance_seed = table.replace(
        advance_line,
        "if size.height == height { widths[Int(chars[i])] = size.width + 0.5 }",
    );
    let advance_fail = run_swift_check(&advance_seed, "seed-advance");
    assert!(
        !advance_fail.status.success(),
        "seeded advance mutation must fail the test"
    );
}

#[test]
fn apple_text_measurement_clamps_baseline_to_height_across_all_paths() {
    let applier = include_str!("../swift/Applier.swift");
    let label = include_str!("../swift/TextMeasureLabel.swift");
    let typo = include_str!("../swift/TextMeasureTypography.swift");
    assert!(
        applier.contains("func clampBaseline(_ baseline: CGFloat, height: Float) -> Float"),
        "Applier.swift must define shared clampBaseline"
    );
    assert_eq!(
        applier.matches("clampBaseline(").count(),
        3,
        "Applier.swift must define and invoke clampBaseline in both CoreText and UILabel paths"
    );
    assert_eq!(
        label.matches("clampBaseline(").count(),
        1,
        "TextMeasureLabel.swift must clamp baseline to measured height"
    );
    assert_eq!(
        typo.matches("clampBaseline(").count(),
        3,
        "TextMeasureTypography.swift must clamp baseline across fast, boundingRect, and TypographyLabel paths"
    );
}
