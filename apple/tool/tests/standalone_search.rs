#![cfg(target_os = "macos")]

//! Compare standalone search editors with UIKit, including custom insets in both directions.
//! Mutations omit the search hint, field padding or local draft.

use exact_apple_tool::{root, simulator::Simulator};
use std::fs;
use std::path::Path;
use std::process::Command;

fn sim_sdk() -> String {
    let out = Command::new("xcrun")
        .args(["--sdk", "iphonesimulator", "--show-sdk-path"])
        .output()
        .expect("xcrun --sdk iphonesimulator --show-sdk-path");
    assert!(out.status.success());
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

fn sim_target() -> String {
    let arch = std::env::consts::ARCH;
    let swift_arch = if arch == "aarch64" { "arm64" } else { "x86_64" };
    format!("{swift_arch}-apple-ios16.0-simulator")
}

fn compile_swift(header: &Path, files: &[&Path], defines: &[&str], out_bin: &Path) {
    let sdk = sim_sdk();
    let triple = sim_target();
    let mut args = vec![
        "swiftc".to_owned(),
        "-parse-as-library".to_owned(),
        "-sdk".to_owned(),
        sdk,
        "-target".to_owned(),
        triple,
        "-swift-version".to_owned(),
        "5".to_owned(),
        "-import-objc-header".to_owned(),
        header.to_str().unwrap().to_owned(),
    ];
    for def in defines {
        args.push("-D".to_owned());
        args.push((*def).to_owned());
    }
    for file in files {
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

const HARNESS_SWIFT: &str = r#"
import Foundation
import ObjectiveC
import UIKit

final class ShownAuthority {
  let raw = OpaquePointer(bitPattern: 0x100)!
}
struct ShownTarget {
  var target: ExactSceneTarget
  let authority = ShownAuthority()
}
struct FieldCapture {
  var isSecure: Bool { false }
  static func editing(_ field: UITextField, allowed: Bool, marked: Bool) -> Self { Self() }
  func extending(_ field: UITextField) -> Self { self }
}
struct FieldComposition {
  var candidate: String?
  var atAssignment: String?
  var settlementText: String? { atAssignment ?? candidate }
}
func fieldComposition(_ text: String, _ capture: FieldCapture) -> FieldComposition {
  FieldComposition(candidate: text)
}
func exact_session_field_edit_queued(
  _ session: UnsafeMutableRawPointer, _ id: UInt32, _ generation: UInt32
) -> Bool { false }

func stringBytes(_ read: (UnsafeMutablePointer<Int>) -> UnsafePointer<UInt8>?) -> String {
  var count = 0
  guard let ptr = read(&count), count > 0 else { return "" }
  return String(decoding: UnsafeBufferPointer(start: ptr, count: count), as: UTF8.self)
}

func exact_snapshot_side_text(
  _ raw: UnsafeRawPointer?, _ table: UInt32, _ key: UInt64,
  _ count: UnsafeMutablePointer<Int>
) -> UnsafePointer<UInt8>? {
  guard let raw, table == SceneTable.fieldhints.rawValue else {
    count.pointee = 0
    return nil
  }
  let snap = Unmanaged<Snapshot>.fromOpaque(raw).takeUnretainedValue()
  guard let entry = snap.placeholderBuffers[UInt32(key)] else {
    count.pointee = 0
    return nil
  }
  count.pointee = entry.1
  return UnsafePointer(entry.0)
}

private final class NativeSearchMarker {
  static let key = unsafeBitCast(NativeSearchMarker.self, to: UnsafeRawPointer.self)
}

@MainActor func markNativeSearchField(_ field: UISearchTextField) {
  objc_setAssociatedObject(
    field, NativeSearchMarker.key, NativeSearchMarker(), .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
}

@MainActor func nativeSearchField(_ view: UIView?) -> Bool {
  guard let field = view as? UISearchTextField else { return false }
  return objc_getAssociatedObject(field, NativeSearchMarker.key) != nil
}

@MainActor func searchFieldOwner(_ field: UITextField) -> SessionView? { nil }
@MainActor func searchKeyboardDefaults(
    _ field: UITextField, _ keyboard: inout UIKeyboardType, _ correction: inout UITextAutocorrectionType
) {}

@MainActor func postFieldText(
  _ session: UnsafeMutableRawPointer, _ target: UnsafePointer<ExactSceneTarget>,
  _ identity: OpaquePointer, _ bytes: UnsafePointer<UInt8>?, _ count: Int,
  _ capture: FieldCapture, _ queued: UnsafeMutablePointer<Bool>
) -> Bool {
  let text =
    bytes.map { String(decoding: UnsafeBufferPointer(start: $0, count: count), as: UTF8.self) }
    ?? ""
  let host = Unmanaged<SessionView>.fromOpaque(session).takeUnretainedValue()
  host.postedTexts.append((target.pointee.node, text))
  queued.pointee = true
  return true
}

final class Snapshot {
  var raw: UnsafeMutableRawPointer { Unmanaged.passUnretained(self).toOpaque() }
  var header = ExactSceneHeader()
  var nodes: [UInt32: ExactSceneNode] = [:]
  var texts: [UInt32: String] = [:]
  var fonts: [UInt32: Float] = [:]
  var colours: [UInt32: ExactSceneTextColour] = [:]
  var insets: [UInt32: ExactSceneFieldInsets] = [:]
  var hints: [UInt32: ExactSceneFieldHints] = [:]
  var placeholderBuffers: [UInt32: (UnsafeMutablePointer<UInt8>, Int)] = [:]
  var inertIds = Set<UInt32>()

  init() {
    header.revision = 1
    header.generation = 1
  }

  deinit {
    for (_, (ptr, _)) in placeholderBuffers { ptr.deallocate() }
  }

  func setPlaceholder(_ id: UInt32, _ value: String) {
    if let old = placeholderBuffers.removeValue(forKey: id) { old.0.deallocate() }
    let bytes = Array(value.utf8)
    let buf = UnsafeMutablePointer<UInt8>.allocate(capacity: max(1, bytes.count))
    bytes.withUnsafeBufferPointer {
      if let base = $0.baseAddress { buf.initialize(from: base, count: bytes.count) }
    }
    placeholderBuffers[id] = (buf, bytes.count)
  }

  func node(_ id: UInt32) -> ExactSceneNode? { nodes[id] }
  func text(_ id: UInt32) -> String { texts[id] ?? "" }
  func font(_ id: UInt32) -> Float? { fonts[id] }
  func inert(_ id: UInt32) -> Bool { inertIds.contains(id) }
  func acceptsTarget(_ id: UInt32, generation: UInt32) -> Bool {
    !inert(id) && node(id)?.generation == generation
  }
  func shown(_ target: ExactSceneTarget) -> ShownTarget? { ShownTarget(target: target) }
  func row<T>(_ id: UInt32, _ table: SceneTable) -> T? {
    switch table {
    case .fieldhints: return hints[id] as? T
    case .textcolour: return colours[id] as? T
    case .fieldinsets: return insets[id] as? T
    default: return nil
    }
  }
}

final class SessionView: UIView {
  var session: UnsafeMutableRawPointer? { Unmanaged.passUnretained(self).toOpaque() }
  var postedTexts: [(UInt32, String)] = []
  var snapshot: Snapshot? = Snapshot()
  var views: [UInt32: UIView] = [:]
  var adoptedPromptFields = Set<UInt32>()
  var fieldValues: [UInt32: String] = [:]
  var dirtyFields: [UInt32: String?] = [:]
  var changeDrafts: [UInt32: FieldChangeDraft] = [:]
  var composingFields: [UInt32: FieldComposition] = [:]
  var postedRuns = 0
  var acknowledgement: CFRunLoopObserver?

  func worked(_ kind: String, _ id: UInt32) {}
  func listensToFieldEdits() -> Bool { true }
  func refuse(_ msg: String) {}
  func rememberFloatingSearch(_ field: UITextField) {}
  func sessionError() -> String { "err" }
  func runPosted(shown: Bool = false) {}
  func platformFont(_ id: UInt32) -> UIFont {
    UIFont.systemFont(ofSize: CGFloat(snapshot?.font(id) ?? 17))
  }
  func packedControlColour(_ light: UInt32, _ dark: UInt32) -> UIColor {
    UIColor(
      red: CGFloat(light >> 24 & 255) / 255, green: CGFloat(light >> 16 & 255) / 255,
      blue: CGFloat(light >> 8 & 255) / 255, alpha: CGFloat(light & 255) / 255)
  }
  func deliverFieldInput(
    _ session: UnsafeMutableRawPointer, _ target: ExactSceneTarget, _ delivered: String,
    _ capture: FieldCapture
  ) {
    guard let shown = snapshot?.shown(target) else { settleFields(); return }
    _ = deliverText(shown, delivered, capture: capture)
  }
  func compositionCapture(_ id: UInt32, extending capture: FieldCapture) -> FieldCapture { capture }
  func retainCompositionCapture(_ id: UInt32, _ capture: FieldCapture) {}
  func clearCompositionCapture(_ id: UInt32) {}
  func consumeQueuedFieldCapture(_ id: UInt32, _ capture: FieldCapture) {}
  func rememberFieldDelivery(_ id: UInt32, _ value: String) {}
  func settleFieldDelivery(_ id: UInt32, _ field: UITextField) {}
  func holdUnpostedFieldCapture(_ id: UInt32, _ field: UITextField, _ composition: FieldComposition) {}
  func clearUnpostedFieldCapture(_ field: UITextField) {}
}

#if UNPADDED
extension SessionView {
  typealias PlatformTextField = UITextField
  @inline(__always) func applyFieldInsets(_ field: UITextField, _ id: UInt32) {}
  @inline(__always) func fieldContentInsets(_ id: UInt32) -> UIEdgeInsets { .zero }
}
#endif

@MainActor
@main
struct Runner {
  static func fail(_ msg: String) -> Never {
    fputs("FAIL: \(msg)\n", stderr)
    exit(1)
  }
  static func check(_ cond: Bool, _ msg: String) {
    if !cond { fail(msg) }
  }
  static func near(_ a: CGRect, _ b: CGRect) -> Bool {
    abs(a.minX - b.minX) < 0.01 && abs(a.minY - b.minY) < 0.01
      && abs(a.width - b.width) < 0.01 && abs(a.height - b.height) < 0.01
  }
  static func makeNode(_ id: UInt32, flags: UInt32) -> ExactSceneNode {
    var n = ExactSceneNode()
    n.node = id
    n.generation = 1
    n.kind = SceneKind.field.rawValue
    n.flags = flags
    return n
  }
  static func makeHints(
    _ id: UInt32, keyboard: UInt32, returnkey: UInt32, search: UInt32
  ) -> ExactSceneFieldHints {
    var h = ExactSceneFieldHints()
    h.node = id
    h.capitalization = 1
    h.keyboard = keyboard
    h.returnkey = returnkey
    h.search = search
    return h
  }

  static func main() {
    for rtl in [false, true] {
      exercise(rtl)
      print("\(rtl ? "RTL" : "LTR") edits, drafts and adopted editors passed")
    }
    print("STANDALONE_SEARCH_SIM_PASSED")
  }

  static func exercise(_ rtl: Bool) {
    let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 390, height: 844))
    let host = SessionView(frame: window.bounds)
    let direction: UISemanticContentAttribute = rtl ? .forceRightToLeft : .forceLeftToRight
    window.addSubview(host)
    let snap = host.snapshot!
    let baseFlags = SceneFlag.editable | SceneFlag.fieldPolicy | SceneFlag.fieldInput | SceneFlag.fieldComputed

    // Node 1: standalone input type="search" with enterkeyhint="done" (1) & inputmode="numeric" (2).
    snap.nodes[1] = makeNode(1, flags: baseFlags)
    snap.hints[1] = makeHints(1, keyboard: 2, returnkey: 1, search: 1)
    snap.setPlaceholder(1, "Search foods")
    snap.texts[1] = ""

    let t1 = selectedViewType(host, snap.nodes[1]!)
    check(
      t1 == SessionView.PlatformSearchField.self,
      "standalone search input must select PlatformSearchField even with done/numeric overrides")
    let searchField = (t1!.init() as! UITextField)
    searchField.frame = CGRect(x: 24, y: 60, width: 340, height: 44)
    searchField.semanticContentAttribute = direction
    searchField.tag = 1
    host.views[1] = searchField
    host.addSubview(searchField)
    installEditor(host, searchField)
    searchField.font = .systemFont(ofSize: 29)
    searchField.adjustsFontForContentSizeCategory = false
    host.fieldFace(1)
    check(
      searchField.font == host.platformFont(1) && searchField.adjustsFontForContentSizeCategory,
      "standalone search must follow the scene font even when header search is linked")
    searchField.layoutIfNeeded()

    check(
      searchField is UISearchTextField,
      "standalone search input must mount a UISearchTextField")
    check(
      searchField.leftView != nil,
      "standalone UISearchTextField must expose the leading magnifier leftView")
    check(
      searchField.clearButtonMode != .never,
      "standalone UISearchTextField must keep the clear button enabled")
    check(
      searchField.keyboardType == .numberPad && searchField.returnKeyType == .done,
      "inputmode/enterkeyhint overrides must apply to the mounted UISearchTextField")
    check(
      searchField.placeholder == "Search foods",
      "standalone UISearchTextField must apply its placeholder")

    check(searchField.effectiveUserInterfaceLayoutDirection == (rtl ? .rightToLeft : .leftToRight),
      "wrong search editor direction")
    #if !UNPADDED
    var edges = ExactSceneFieldInsets()
    edges.node = 1
    edges.top = 6
    edges.right = 12
    edges.bottom = 8
    edges.left = 16
    snap.insets[1] = edges
    host.fieldFace(1)
    searchField.layoutIfNeeded()

    let base = UISearchTextField(frame: searchField.frame)
    base.semanticContentAttribute = direction
    base.font = searchField.font
    base.placeholder = searchField.placeholder
    host.addSubview(base)
    base.layoutIfNeeded()
    let bounds = base.bounds
    func magnifier(_ field: UITextField) -> CGRect {
      rtl ? field.rightViewRect(forBounds: bounds) : field.leftViewRect(forBounds: bounds)
    }
    func leading(_ rect: CGRect) -> CGFloat { rtl ? rect.maxX : rect.minX }
    func trailing(_ rect: CGRect) -> CGFloat { rtl ? rect.minX : rect.maxX }
    let shift: CGFloat = rtl ? -12 : 16
    func checkShift(_ name: String, _ measure: (UITextField) -> CGRect) {
      let start = leading(measure(base))
      let end = leading(measure(searchField))
      print("\(rtl ? "RTL" : "LTR") \(name) \(start) -> \(end)")
      check(abs(end - start - shift) < 0.5, "InsetSearchTextField \(name) shift")
    }
    checkShift("magnifier rect", magnifier)
    checkShift("magnifier frame") { $0.leftView!.frame }
    checkShift("text") { $0.textRect(forBounds: bounds) }
    checkShift("editing") { $0.editingRect(forBounds: bounds) }
    checkShift("placeholder") { $0.placeholderRect(forBounds: bounds) }
    let before = trailing(base.clearButtonRect(forBounds: bounds))
    let after = trailing(searchField.clearButtonRect(forBounds: bounds))
    print("clear \(before) -> \(after)")
    check(abs(after - before - (rtl ? 16 : -12)) < 0.5, "clear button shift")
    func gap(_ field: UITextField) -> CGFloat {
      abs(leading(field.textRect(forBounds: bounds)) - trailing(magnifier(field)))
    }
    print("gap \(gap(base)) -> \(gap(searchField))")
    check(abs(gap(searchField) - gap(base)) < 0.5, "magnifier to text gap changed")

    snap.insets.removeValue(forKey: 1)
    host.fieldFace(1)
    searchField.layoutIfNeeded()
    check(near(searchField.textRect(forBounds: bounds), base.textRect(forBounds: bounds)),
      "clearing insets must restore the text rectangle")
    check(near(searchField.leftView!.frame, base.leftView!.frame),
      "clearing insets must restore the magnifier frame")
    base.removeFromSuperview()
    #endif

    // Controlled edits and clearing on the standalone UISearchTextField.
    check(
      searchField.delegate === host,
      "installField must wire SessionView as delegate on standalone UISearchTextField")
    check(
      searchField.actions(forTarget: host, forControlEvent: .editingChanged)?.contains("edit:")
        == true,
      "installField must register edit(_:) for .editingChanged on standalone UISearchTextField")
    host.postedTexts.removeAll()
    searchField.text = "apple"
    host.edit(searchField)
    check(
      host.postedTexts.last?.0 == 1 && host.postedTexts.last?.1 == "apple",
      "typing in standalone UISearchTextField must post controlled edit")
    snap.texts[1] = "apple"
    host.fieldFace(1)
    host.settleFields()
    check(searchField.text == "apple", "controlled echo must preserve typed text")

    check(
      host.textFieldShouldClear(searchField),
      "editable standalone UISearchTextField must permit clear button")
    searchField.text = ""
    host.edit(searchField)
    check(
      host.postedTexts.last?.0 == 1 && host.postedTexts.last?.1 == "",
      "clearing standalone UISearchTextField must post empty edit")
    snap.texts[1] = ""
    host.fieldFace(1)
    host.settleFields()
    check((searchField.text ?? "").isEmpty, "controlled clear echo must empty text")

    snap.nodes[1] = makeNode(1, flags: baseFlags | SceneFlag.fieldReadonly)
    check(
      !host.textFieldShouldClear(searchField),
      "readonly standalone UISearchTextField must refuse clear button")
    snap.nodes[1] = makeNode(1, flags: baseFlags | SceneFlag.disabled)
    check(!host.textFieldShouldClear(searchField), "a disabled field must refuse clear")
    snap.nodes[1] = makeNode(1, flags: baseFlags)
    snap.inertIds.insert(1)
    check(!host.textFieldShouldClear(searchField), "an inert field must refuse clear")
    snap.inertIds.remove(1)

    // Node 2: input type="text" with enterkeyhint="search" (4) & inputmode="search" (7).
    snap.nodes[2] = makeNode(2, flags: baseFlags)
    snap.hints[2] = makeHints(2, keyboard: 7, returnkey: 4, search: 0)
    let t2 = selectedViewType(host, snap.nodes[2]!)
    check(
      t2 == SessionView.PlatformTextField.self,
      "input type=text with search keyboard/return hints must stay PlatformTextField")
    let textField = (t2!.init() as! UITextField)
    textField.semanticContentAttribute = direction
    textField.tag = 2
    host.views[2] = textField
    host.addSubview(textField)
    installEditor(host, textField)
    host.fieldFace(2)
    check(
      !(textField is UISearchTextField),
      "input type=text with search traits must not mount UISearchTextField")
    check(
      textField.keyboardType == .webSearch && textField.returnKeyType == .search,
      "input type=text still receives webSearch keyboard and search return key")

    // Node 3: input type="search" with appearance="none" (SceneFlag.fieldBare).
    let bareFlags = baseFlags | SceneFlag.fieldBare
    snap.nodes[3] = makeNode(3, flags: bareFlags)
    snap.hints[3] = makeHints(3, keyboard: 7, returnkey: 4, search: 1)
    let t3 = selectedViewType(host, snap.nodes[3]!)
    check(
      t3 == SessionView.PlatformTextField.self,
      "appearance=none search input must stay PlatformTextField")

    func updateEditor(_ id: UInt32) -> UITextField {
      let old = host.views[id] as! UITextField
      let next = selectedViewType(host, snap.nodes[id]!)!
      if type(of: old) == next { return old }
      host.retireField(id, old)
      old.removeFromSuperview()
      let field = next.init() as! UITextField
      field.semanticContentAttribute = direction
      field.tag = Int(id)
      host.views[id] = field
      host.addSubview(field)
      installEditor(host, field)
      host.fieldFace(id)
      var gates = Set<UInt32>()
      var geometry: [UInt32] = []
      var replaced: [UInt32] = []
      finishFieldSwap(host, old, id, &gates, &geometry, &replaced)
      check(gates == [id] && geometry == [id] && replaced == [id],
        "a replaced editor must refresh its frame, placement and gates")
      return field
    }
    check(tracksFieldSwaps(host), "the applier must track editor replacements")
    snap.hints[2]!.search = 1
    snap.nodes[2]!.flags &= ~SceneFlag.fieldComputed
    textField.setMarkedText("draft", selectedRange: NSRange(location: 5, length: 0))
    check(textField.markedTextRange != nil && updateEditor(2) === textField,
      "a type change must leave active composition alone")
    textField.unmarkText()
    textField.text = "local edit"
    let swapped = updateEditor(2)
    check(swapped is UISearchTextField && swapped.text == "local edit",
      "a field without a value binding must keep its draft")
    snap.nodes[2]!.flags = baseFlags
    snap.texts[2] = "scene value"
    snap.hints[2]!.search = 0
    let bound = updateEditor(2)
    check(!(bound is UISearchTextField) && bound.text == "scene value",
      "a bound field must use the scene value")
    bound.isSecureTextEntry = true
    bound.text = "private"
    snap.nodes[2]!.flags &= ~SceneFlag.fieldComputed
    snap.hints[2]!.search = 1
    let secure = updateEditor(2)
    check(secure is UISearchTextField && secure.text?.isEmpty != false,
      "a secure draft must stay out of the search editor")

    // Node 4: navigation-bar-adopted UISearchController editor stays untouched.
    let sc = UISearchController(searchResultsController: nil)
    let navEditor = sc.searchBar.searchTextField
    markNativeSearchField(navEditor)
    snap.nodes[4] = makeNode(4, flags: baseFlags)
    snap.hints[4] = makeHints(4, keyboard: 7, returnkey: 4, search: 1)
    host.views[4] = navEditor
    let headerFont = UIFont.systemFont(ofSize: 23)
    navEditor.font = headerFont
    navEditor.adjustsFontForContentSizeCategory = false
    host.fieldFace(4)
    check(
      navEditor.font == headerFont && !navEditor.adjustsFontForContentSizeCategory,
      "the header editor must keep its own font and scaling")
    snap.hints[4]!.search = 0
    check(updateEditor(4) === navEditor, "the search controller must retain its editor")

    snap.nodes[5] = makeNode(5, flags: baseFlags)
    snap.hints[5] = makeHints(5, keyboard: 7, returnkey: 4, search: 1)
    host.adoptedPromptFields.insert(5)
    let alert = UIAlertController(title: nil, message: nil, preferredStyle: .alert)
    alert.addTextField()
    for prompt in [alert.textFields!.first!, UITextField()] {
      host.views[5] = prompt
      check(updateEditor(5) === prompt, "a prompt must retain its adopted editor")
    }
    _ = window
  }
}
"#;

#[test]
fn standalone_search_field_mounts_uisearchtextfield_with_padding_and_controlled_edits() {
    let swift = root().join("apple/swift");
    let tmp = tempfile::tempdir().unwrap();
    let header = tmp.path().join("Scene.h");
    let scene = tmp.path().join("Scene.swift");
    let hooks = tmp.path().join("SearchHooks.swift");
    let harness = tmp.path().join("Harness.swift");
    fs::write(&header, exact_scene::NATIVE_C_HEADER).unwrap();
    fs::write(&scene, exact_scene::NATIVE_SWIFT).unwrap();
    fs::write(&harness, HARNESS_SWIFT).unwrap();
    let compile = |label: &str, padded: bool, mutation: Option<(&str, &str)>| {
        let mut defines = vec![
            "FIELD",
            "NATIVE_HINTS",
            "FIELD_POLICY",
            "FIELD_INPUT",
            "FIELD_CHANGE",
            "CAPTURED_SHOWN",
        ];
        let mut source = exact_apple_tool::build::standalone_search_hooks(padded);
        source.push_str(include_str!("../../swift/SearchField.swift"));
        let field = swift.join("Field.swift");
        let font = swift.join("SearchFont.swift");
        let insets = swift.join("InsetTextField.swift");
        let mut files: Vec<&Path> = vec![&scene, &field, &font, &hooks, &harness];
        if padded {
            files.push(&insets);
            source.push_str(include_str!("../../swift/InsetSearchTextField.swift"));
        } else {
            defines.push("UNPADDED");
        }
        if let Some((from, to)) = mutation {
            assert_eq!(source.matches(from).count(), 1, "{label}");
            source = source.replacen(from, to, 1);
        }
        fs::write(&hooks, source).unwrap();
        let bin = tmp.path().join(label);
        compile_swift(&header, &files, &defines, &bin);
        bin
    };
    let padded = compile("padded", true, None);
    let plain = compile("plain", false, None);
    let seeds = [
        (
            compile("hint", true, Some(("r.search != 0", "false"))),
            "must select PlatformSearchField",
        ),
        (
            compile(
                "insets",
                true,
                Some(("guard !insetting, contentInsets != .zero", "guard false")),
            ),
            "InsetSearchTextField magnifier rect shift",
        ),
        (
            compile(
                "draft",
                false,
                Some(("field.text = old.text", "field.text = nil")),
            ),
            "must keep its draft",
        ),
    ];
    let mut sim = Simulator::named(&format!("standalone-search-{}", std::process::id())).unwrap();
    for bin in [padded, plain] {
        let res = sim.run_probe(&bin).unwrap();
        let stdout = String::from_utf8_lossy(&res.stdout);
        let stderr = String::from_utf8_lossy(&res.stderr);
        assert!(
            res.status.success() && stdout.contains("STANDALONE_SEARCH_SIM_PASSED"),
            "{bin:?} failed: {:?}\n{stdout}\n{stderr}",
            res.status
        );
        eprintln!("{bin:?}\n{stdout}");
    }
    for (bin, reason) in seeds {
        let res = sim.run_probe(&bin).unwrap();
        let stderr = String::from_utf8_lossy(&res.stderr);
        assert!(
            !res.status.success() && stderr.contains(reason),
            "{bin:?}: {stderr}"
        );
        eprintln!("Rejected {bin:?} for {reason}");
    }
    sim.delete().unwrap();
}
